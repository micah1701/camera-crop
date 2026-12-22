//! Webcam capture through Media Foundation's Source Reader.
//!
//! Every frame comes out as tightly packed, top-down BGRA (4 bytes per pixel), whatever
//! the camera sends natively (MJPG, YUY2, NV12...). The Source Reader adds the decoder
//! and color converter for us.
use std::ptr::null_mut;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::core::*;

const FIRST_VIDEO_STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

#[derive(Clone, Debug, PartialEq)]
pub struct CameraInfo {
    pub name: String,
    pub symbolic_link: String,
}

/// One video frame: top-down BGRA, `width * 4` bytes per row.
#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// Call once per thread that uses capture (initializes COM and Media Foundation).
pub fn init_thread() -> Result<()> {
    unsafe {
        // S_FALSE (already initialized) is fine; RPC_E_CHANGED_MODE means the thread
        // already chose a different COM mode, which also works for us.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL)
    }
}

/// All video capture devices. Virtual cameras show up too, including our own.
pub fn list_cameras() -> Result<Vec<CameraInfo>> {
    Ok(enum_devices()?.into_iter().map(|(info, _)| info).collect())
}

fn enum_devices() -> Result<Vec<(CameraInfo, IMFActivate)>> {
    unsafe {
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.unwrap();
        attrs.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;

        let mut devices: *mut Option<IMFActivate> = null_mut();
        let mut count = 0u32;
        MFEnumDeviceSources(&attrs, &mut devices, &mut count)?;
        let mut out = Vec::new();
        if !devices.is_null() {
            for slot in std::slice::from_raw_parts_mut(devices, count as usize) {
                if let Some(act) = slot.take() {
                    let name = get_string(&act, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME).unwrap_or_default();
                    let symbolic_link =
                        get_string(&act, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK).unwrap_or_default();
                    out.push((CameraInfo { name, symbolic_link }, act));
                }
            }
            CoTaskMemFree(Some(devices as *const _));
        }
        Ok(out)
    }
}

/// Read the name and symbolic link of a device activation object.
pub fn activate_info(act: &IMFActivate) -> CameraInfo {
    unsafe {
        CameraInfo {
            name: get_string(act, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME).unwrap_or_default(),
            symbolic_link: get_string(act, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK).unwrap_or_default(),
        }
    }
}

unsafe fn get_string(attrs: &IMFActivate, key: &GUID) -> Result<String> {
    unsafe {
        let mut p = PWSTR::null();
        let mut len = 0u32;
        attrs.GetAllocatedString(key, &mut p, &mut len)?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        Ok(s)
    }
}

/// An open camera. Not `Send`: create it on the thread that reads from it.
pub struct Camera {
    reader: IMFSourceReader,
    pub info: CameraInfo,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    stride: i32,
    /// How frames arrive (buffer kind and row pitch), filled in on the first frame.
    pub buffer_info: String,
    /// MF_MT_VIDEO_ROTATION of the camera's native format (degrees clockwise), if set.
    pub rotation: Option<u32>,
    /// FourCC of the camera's native format (e.g. "MJPG", "YUY2", "NV12").
    pub native_format: String,
}

impl Camera {
    /// Open the camera named `name` (an error if it isn't connected), or the first one
    /// if `None`. `skip` names devices never to pick (so the virtual camera can't open itself).
    pub fn open(name: Option<&str>, skip: &[&str]) -> Result<Camera> {
        let devices: Vec<_> = enum_devices()?
            .into_iter()
            .filter(|(i, _)| !skip.iter().any(|s| crate::config::name_matches(&i.name, s)))
            .collect();
        let idx = match name {
            Some(n) => devices.iter().position(|(i, _)| crate::config::name_matches(&i.name, n)).ok_or_else(|| Error::new(MF_E_NOT_FOUND, format!("'{n}' is not connected")))?,
            None => 0,
        };
        let Some((info, act)) = devices.into_iter().nth(idx) else {
            return Err(Error::new(MF_E_NOT_FOUND, "no camera found"));
        };
        Self::open_activate(&act, info)
    }

    /// Open a camera from a device activation object (as Windows hands to a virtual camera).
    pub fn open_activate(act: &IMFActivate, info: CameraInfo) -> Result<Camera> {
        let source: IMFMediaSource = unsafe { act.ActivateObject()? };
        Self::open_source(&source, info, false)
    }

    /// Read from an already-created media source. With `keep_source`, closing this
    /// Camera leaves the source running so it can be read again (the Source Reader
    /// otherwise shuts its source down when released).
    pub fn open_source(source: &IMFMediaSource, info: CameraInfo, keep_source: bool) -> Result<Camera> {
        unsafe {
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 2)?;
            let attrs = attrs.unwrap();
            // Lets the reader decode MJPG and convert to RGB32 for us.
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            if keep_source {
                attrs.SetUINT32(&MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN, 1)?;
            }
            let reader = MFCreateSourceReaderFromMediaSource(source, &attrs)?;

            // Pick the camera's largest mode that still runs at 25+ fps.
            let mut best: Option<(IMFMediaType, u32, u32, f32)> = None;
            let mut i = 0;
            while let Ok(mt) = reader.GetNativeMediaType(FIRST_VIDEO_STREAM, i) {
                i += 1;
                let (w, h) = unpack(mt.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
                let (n, d) = unpack(mt.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
                let fps = if d == 0 { 0.0 } else { n as f32 / d as f32 };
                if fps < 24.9 {
                    continue;
                }
                if let Some(want) = std::env::var_os("CAMCROP_FORCE_FORMAT") {
                    let sub = mt.GetGUID(&MF_MT_SUBTYPE).map(|g| fourcc(g.data1)).unwrap_or_default();
                    if sub != want.to_string_lossy() {
                        continue;
                    }
                }
                let better = match &best {
                    None => true,
                    Some((_, bw, bh, bf)) => (w * h, fps) > (bw * bh, *bf),
                };
                if better {
                    best = Some((mt, w, h, fps));
                }
            }
            let Some((native, width, height, fps)) = best else {
                return Err(Error::new(MF_E_INVALIDMEDIATYPE, "camera has no usable video mode"));
            };
            let rotation = native.GetUINT32(&MF_MT_VIDEO_ROTATION).ok();
            let native_format = native.GetGUID(&MF_MT_SUBTYPE).map(|g| fourcc(g.data1)).unwrap_or_default();
            reader.SetCurrentMediaType(FIRST_VIDEO_STREAM, None, &native)?;

            let out = MFCreateMediaType()?;
            out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            out.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
            reader.SetCurrentMediaType(FIRST_VIDEO_STREAM, None, &out)?;

            let cur = reader.GetCurrentMediaType(FIRST_VIDEO_STREAM)?;
            let (width, height) = unpack(cur.GetUINT64(&MF_MT_FRAME_SIZE)?);
            let stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or(width as i32 * 4);

            Ok(Camera { reader, info, width, height, fps, stride, buffer_info: String::new(), rotation, native_format })
        }
    }

    /// Block until the next frame arrives. `Ok(None)` means the reader skipped a beat
    /// (a gap or format change) and the caller should just try again.
    pub fn read_frame(&mut self) -> Result<Option<Frame>> {
        unsafe {
            let mut flags = 0u32;
            let mut sample: Option<IMFSample> = None;
            self.reader.ReadSample(FIRST_VIDEO_STREAM, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Err(Error::new(MF_E_END_OF_STREAM, "camera stopped"));
            }
            let Some(sample) = sample else { return Ok(None) };
            let buffer = sample.ConvertToContiguousBuffer()?;
            let row = self.width as usize * 4;
            let mut data = vec![0u8; row * self.height as usize];

            // Prefer the 2D lock: it tells us the true row pitch and orientation.
            if let Ok(b2d) = buffer.cast::<IMF2DBuffer>() {
                let mut ptr = null_mut();
                let mut pitch = 0i32;
                b2d.Lock2D(&mut ptr, &mut pitch)?;
                if self.buffer_info.is_empty() {
                    self.buffer_info = format!("2D buffer, pitch {pitch}, type stride {}", self.stride);
                }
                copy_rows(ptr, pitch as isize, row, self.height, &mut data);
                b2d.Unlock2D()?;
            } else {
                let mut ptr = null_mut();
                buffer.Lock(&mut ptr, None, None)?;
                if self.buffer_info.is_empty() {
                    self.buffer_info = format!("1D buffer, type stride {}", self.stride);
                }
                let first = if self.stride < 0 { ptr.offset(-(self.stride as isize) * (self.height as isize - 1)) } else { ptr };
                copy_rows(first, self.stride as isize, row, self.height, &mut data);
                buffer.Unlock()?;
            }
            // RGB32's 4th byte is undefined; make it opaque.
            for px in data.chunks_exact_mut(4) {
                px[3] = 255;
            }
            Ok(Some(Frame { width: self.width, height: self.height, data }))
        }
    }
}

unsafe fn copy_rows(first_row: *const u8, pitch: isize, row: usize, height: u32, dst: &mut [u8]) {
    for y in 0..height as usize {
        let src = unsafe { std::slice::from_raw_parts(first_row.offset(pitch * y as isize), row) };
        dst[y * row..(y + 1) * row].copy_from_slice(src);
    }
}

fn unpack(v: u64) -> (u32, u32) {
    ((v >> 32) as u32, v as u32)
}

pub fn pack(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | lo as u64
}

fn fourcc(v: u32) -> String {
    let b = v.to_le_bytes();
    if b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b' ') { String::from_utf8_lossy(&b).into_owned() } else { format!("0x{v:08X}") }
}

