//! Load the virtual camera DLL in this process (no Frame Server, no admin) and pull
//! frames from its media source with a Source Reader.
//! Usage: vcam_selftest <path to camera_crop_vcam.dll> [frames]
use shared::capture::{self, pack};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::IClassFactory;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::*;

type GetClassObject = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut core::ffi::c_void) -> HRESULT;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let dll = args.next().expect("usage: vcam_selftest <dll> [frames]");
    let frames: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(90);
    let save_bmp = args.next();
    capture::init_thread()?;
    unsafe {
        let module = LoadLibraryW(&HSTRING::from(dll))?;
        let get: GetClassObject = std::mem::transmute(GetProcAddress(module, s!("DllGetClassObject")).expect("no DllGetClassObject"));
        let clsid = GUID::from_u128(shared::config::VCAM_CLSID);
        let mut factory = std::ptr::null_mut();
        get(&clsid, &IClassFactory::IID, &mut factory).ok()?;
        let factory = IClassFactory::from_raw(factory);
        let activate: IMFActivate = factory.CreateInstance(None)?;
        println!("activator ok; attributes: {}", activate.GetCount()?);
        let source: IMFMediaSource = activate.ActivateObject()?;
        let attrs: IMFAttributes = source.cast()?;
        println!("media source ok; source attributes: {}", attrs.GetCount()?);

        let reader = MFCreateSourceReaderFromMediaSource(&source, None)?;
        let t = reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)?;
        let size = t.GetUINT64(&MF_MT_FRAME_SIZE)?;
        println!("stream type: subtype NV12={} size={}x{}", t.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_NV12, size >> 32, size as u32);
        assert_eq!(size, pack(1280, 720));

        let start = std::time::Instant::now();
        let mut got = 0;
        let mut luma_sum = 0u64;
        let mut last = Vec::new();
        while got < frames {
            let mut flags = 0u32;
            let mut sample = None;
            reader.ReadSample(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            let Some(sample) = sample else { continue };
            let buf = sample.ConvertToContiguousBuffer()?;
            let mut ptr = std::ptr::null_mut();
            let mut len = 0u32;
            buf.Lock(&mut ptr, None, Some(&mut len))?;
            let data = std::slice::from_raw_parts(ptr, len as usize);
            luma_sum = data[..1280 * 720].iter().step_by(97).map(|&v| v as u64).sum();
            last = data.to_vec();
            buf.Unlock()?;
            got += 1;
            if got == 1 || got % 30 == 0 {
                println!("frame {got}: {len} bytes, luma checksum {luma_sum}");
            }
        }
        let secs = start.elapsed().as_secs_f64();
        println!("read {got} frames in {secs:.2}s ({:.1} fps)", got as f64 / secs);
        source.Shutdown()?;
        if let Some(path) = save_bmp {
            write_bmp(&path, &last, 1280, 720);
            println!("saved last frame to {path}");
        }
        let _ = luma_sum;
    }
    Ok(())
}

/// Save an NV12 frame as a 24-bit BMP (for eyeballing the output).
fn write_bmp(path: &str, nv12: &[u8], w: usize, h: usize) {
    let row = w * 3;
    let mut out = Vec::with_capacity(54 + row * h);
    let size = (54 + row * h) as u32;
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(-(h as i32)).to_le_bytes()); // top-down
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for y in 0..h {
        for x in 0..w {
            let yy = nv12[y * w + x] as f32 - 16.0;
            let uv = w * h + (y / 2) * w + (x & !1);
            let (u, v) = (nv12[uv] as f32 - 128.0, nv12[uv + 1] as f32 - 128.0);
            let r = 1.164 * yy + 1.596 * v;
            let g = 1.164 * yy - 0.392 * u - 0.813 * v;
            let b = 1.164 * yy + 2.017 * u;
            out.extend([b, g, r].map(|c| c.clamp(0.0, 255.0) as u8));
        }
    }
    std::fs::write(path, out).expect("write bmp");
}
