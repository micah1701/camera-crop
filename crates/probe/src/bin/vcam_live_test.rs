//! End-to-end test through Windows: register the virtual camera (like the app's Start
//! button), then open "Camera Crop" as a normal camera (like Teams would) and read frames.
//! Usage: vcam_live_test [frames] [out.bmp]   |   vcam_live_test hold <secs>
use shared::capture::{self, Camera};
use shared::config::{VCAM_NAME, vcam_clsid_string};
use windows::Win32::Media::MediaFoundation::*;
use windows::core::*;

fn main() -> Result<()> {
    // `vcam_live_test hold <secs>` only registers the camera, for testing other apps.
    let all: Vec<String> = std::env::args().skip(1).collect();
    let hold_secs = (all.first().map(String::as_str) == Some("hold")).then(|| all.get(1).and_then(|s| s.parse().ok()).unwrap_or(120u64));
    let mut args = all.into_iter().skip(if hold_secs.is_some() { 2 } else { 0 });
    let frames: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(90);
    let out = args.next();
    capture::init_thread()?;
    let physical = capture::list_cameras()?.into_iter().find(|c| c.name != VCAM_NAME);
    println!("physical camera: {:?}", physical.as_ref().map(|c| &c.name));
    unsafe {
        let v = MFCreateVirtualCamera(
            MFVirtualCameraType_SoftwareCameraSource,
            MFVirtualCameraLifetime_Session,
            MFVirtualCameraAccess_CurrentUser,
            &HSTRING::from(VCAM_NAME),
            &HSTRING::from(vcam_clsid_string()),
            None,
        )?;
        if let Some(p) = &physical {
            v.AddDeviceSourceInfo(&HSTRING::from(&p.symbolic_link))?;
        }
        v.Start(None)?;
        println!("virtual camera started");
        if let Some(secs) = hold_secs {
            println!("holding for {secs}s (open 'Camera Crop' in another app now)");
            std::thread::sleep(std::time::Duration::from_secs(secs));
            let _ = v.Remove();
            println!("virtual camera removed");
            return Ok(());
        }
        let result = read(frames, out.as_deref());
        let _ = v.Remove();
        println!("virtual camera removed");
        result
    }
}

fn read(frames: u32, out: Option<&str>) -> Result<()> {
    // The device can take a moment to show up.
    let mut cam = None;
    for _ in 0..20 {
        match Camera::open(Some(VCAM_NAME), &[]) {
            Ok(c) => { cam = Some(c); break; }
            Err(e) => {
                let names: Vec<_> = capture::list_cameras().unwrap_or_default().into_iter().map(|c| format!("{} [{}]", c.name, c.symbolic_link)).collect();
                println!("waiting for device: {} | devices: {names:?}", e.message());
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        }
    }
    let mut cam = cam.ok_or_else(|| Error::new(MF_E_NOT_FOUND, "virtual camera never appeared"))?;
    println!("opened '{}' {}x{} @ {:.0} fps, native rotation attribute: {:?}", cam.info.name, cam.width, cam.height, cam.fps, cam.rotation);
    let start = std::time::Instant::now();
    let (mut got, mut last) = (0, None);
    while got < frames {
        if let Some(f) = cam.read_frame()? {
            got += 1;
            last = Some(f);
        }
    }
    println!("read {got} frames in {:.2}s ({:.1} fps)", start.elapsed().as_secs_f64(), got as f64 / start.elapsed().as_secs_f64());
    if let (Some(path), Some(f)) = (out, last) {
        write_bmp(path, &f.data, f.width as usize, f.height as usize);
        println!("saved {path}");
    }
    Ok(())
}

fn write_bmp(path: &str, bgra: &[u8], w: usize, h: usize) {
    let mut out = Vec::new();
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((54 + w * h * 4) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(-(h as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    out.extend_from_slice(bgra);
    std::fs::write(path, out).expect("write bmp");
}
