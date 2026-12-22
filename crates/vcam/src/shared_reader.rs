//! Reads frames straight from the shared camera source Windows hands to our
//! virtual camera, without a Source Reader in between (same approach as
//! Microsoft's VirtualCamera sample: start the source, request samples from its
//! stream, collect them from the stream's event queue).
use shared::capture::Frame;
use shared::crop::nv12_to_bgra;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantClear};
use windows::Win32::System::Variant::VT_UNKNOWN;
use windows::core::*;

pub struct SharedReader {
    source: IMFMediaSource,
    stream: IMFMediaStream,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub format: String,
    pub buffer_info: String,
}

const WAIT: Duration = Duration::from_secs(3);

fn ctx(what: &'static str) -> impl Fn(Error) -> Error {
    move |e| Error::new(e.code(), format!("{what}: {}", e.message()))
}

/// The event's value as an interface (for MENewStream and MEMediaSample).
unsafe fn event_unknown(ev: &IMFMediaEvent) -> Option<IUnknown> {
    unsafe {
        let mut v: PROPVARIANT = ev.GetValue().ok()?;
        let inner = &v.Anonymous.Anonymous;
        let unk = if inner.vt == VT_UNKNOWN { (*inner.Anonymous.punkVal).clone() } else { None };
        let _ = PropVariantClear(&mut v);
        unk
    }
}

/// Wait for one event from `events`, polling so we can't hang forever.
unsafe fn next_event(events: &IMFMediaEventGenerator, deadline: Instant) -> Result<IMFMediaEvent> {
    loop {
        match unsafe { events.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
            Ok(ev) => return Ok(ev),
            Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {
                if Instant::now() > deadline {
                    return Err(Error::new(MF_E_NO_EVENTS_AVAILABLE, "timed out waiting for the camera"));
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(e) => return Err(e),
        }
    }
}

impl SharedReader {
    pub fn open(source: &IMFMediaSource) -> Result<SharedReader> {
        unsafe {
            let pd = source.CreatePresentationDescriptor().map_err(ctx("CreatePresentationDescriptor"))?;
            let mut chosen = None;
            for i in 0..pd.GetStreamDescriptorCount()? {
                let mut sel = BOOL(0);
                let mut sd = None;
                pd.GetStreamDescriptorByIndex(i, &mut sel, &mut sd)?;
                let Some(sd) = sd else { continue };
                let handler = sd.GetMediaTypeHandler()?;
                if chosen.is_none() && handler.GetMajorType()? == MFMediaType_Video {
                    // Largest mode that runs at 25+ fps, preferring NV12.
                    let mut best: Option<(IMFMediaType, u32, u32, f32, bool)> = None;
                    for t in 0..handler.GetMediaTypeCount()? {
                        let mt = handler.GetMediaTypeByIndex(t)?;
                        let (w, h) = unpack(mt.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
                        let (n, d) = unpack(mt.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
                        let fps = if d == 0 { 0.0 } else { n as f32 / d as f32 };
                        let nv12 = mt.GetGUID(&MF_MT_SUBTYPE).ok() == Some(MFVideoFormat_NV12);
                        if fps < 24.9 || !nv12 {
                            continue;
                        }
                        if best.as_ref().is_none_or(|b| (w * h, fps) > (b.1 * b.2, b.3)) {
                            best = Some((mt, w, h, fps, nv12));
                        }
                    }
                    let Some((mt, w, h, fps, _)) = best else {
                        return Err(Error::new(MF_E_INVALIDMEDIATYPE, "shared camera offers no NV12 mode at 25+ fps"));
                    };
                    handler.SetCurrentMediaType(&mt).map_err(ctx("SetCurrentMediaType"))?;
                    pd.SelectStream(i)?;
                    chosen = Some((sd.GetStreamIdentifier()?, w, h, fps));
                } else {
                    pd.DeselectStream(i)?;
                }
            }
            let Some((stream_id, width, height, fps)) = chosen else {
                return Err(Error::new(MF_E_INVALIDMEDIATYPE, "shared camera has no video stream"));
            };

            source.Start(&pd, &GUID::zeroed(), &PROPVARIANT::default()).map_err(ctx("Start"))?;

            // Collect the stream object and wait until the source says it started.
            let events: IMFMediaEventGenerator = source.cast()?;
            let deadline = Instant::now() + WAIT;
            let (mut stream, mut started) = (None, false);
            while stream.is_none() || !started {
                let ev = next_event(&events, deadline).map_err(ctx("waiting for start"))?;
                ev.GetStatus()?.ok().map_err(ctx("source start event"))?;
                let t = ev.GetType()?;
                if t == MENewStream.0 as u32 || t == MEUpdatedStream.0 as u32 {
                    if let Some(s) = event_unknown(&ev).and_then(|u| u.cast::<IMFMediaStream>().ok()) {
                        let sid = s.GetStreamDescriptor()?.GetStreamIdentifier()?;
                        if sid == stream_id {
                            stream = Some(s);
                        }
                    }
                } else if t == MESourceStarted.0 as u32 {
                    started = true;
                } else if t == MEError.0 as u32 {
                    return Err(Error::new(ev.GetStatus()?, "camera reported an error while starting"));
                }
            }
            Ok(SharedReader {
                source: source.clone(),
                stream: stream.unwrap(),
                width,
                height,
                fps,
                format: "NV12".into(),
                buffer_info: String::new(),
            })
        }
    }

    /// Block until the next frame arrives, converted to BGRA.
    pub fn read_frame(&mut self) -> Result<Option<Frame>> {
        unsafe {
            // Drain source-level events so an error there isn't missed.
            let src_gen: IMFMediaEventGenerator = self.source.cast()?;
            while let Ok(ev) = src_gen.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                let t = ev.GetType()?;
                if t == MEError.0 as u32 || t == MESourceStopped.0 as u32 {
                    return Err(Error::new(ev.GetStatus().unwrap_or(E_FAIL), format!("camera source event {t}")));
                }
            }

            self.stream.RequestSample(None).map_err(ctx("RequestSample"))?;
            let events: IMFMediaEventGenerator = self.stream.cast()?;
            let deadline = Instant::now() + WAIT;
            loop {
                let ev = next_event(&events, deadline).map_err(ctx("waiting for a frame"))?;
                let status = ev.GetStatus()?;
                let t = ev.GetType()?;
                if t == MEMediaSample.0 as u32 {
                    status.ok().map_err(ctx("sample event"))?;
                    let Some(sample) = event_unknown(&ev).and_then(|u| u.cast::<IMFSample>().ok()) else {
                        return Ok(None);
                    };
                    return self.convert(&sample).map(Some);
                } else if t == MEStreamTick.0 as u32 {
                    return Ok(None);
                } else if t == MEError.0 as u32 || t == MEEndOfStream.0 as u32 || t == MEStreamStopped.0 as u32 {
                    return Err(Error::new(if status.is_ok() { E_FAIL } else { status }, format!("camera stream event {t}")));
                }
                // MEStreamStarted, format changes and the like: keep waiting.
            }
        }
    }

    unsafe fn convert(&mut self, sample: &IMFSample) -> Result<Frame> {
        unsafe {
            let (w, h) = (self.width as usize, self.height as usize);
            let mut data = vec![0u8; w * h * 4];
            let buffer = sample.GetBufferByIndex(0)?;
            if let Ok(b2d) = buffer.cast::<IMF2DBuffer>() {
                let mut ptr = std::ptr::null_mut();
                let mut pitch = 0i32;
                b2d.Lock2D(&mut ptr, &mut pitch)?;
                if self.buffer_info.is_empty() {
                    self.buffer_info = format!("2D buffer, pitch {pitch}");
                }
                if pitch > 0 {
                    let len = pitch as usize * (h + h / 2);
                    nv12_to_bgra(std::slice::from_raw_parts(ptr, len), pitch as usize, w, h, &mut data);
                }
                b2d.Unlock2D()?;
            } else {
                let mut ptr = std::ptr::null_mut();
                let mut len = 0u32;
                buffer.Lock(&mut ptr, None, Some(&mut len))?;
                if self.buffer_info.is_empty() {
                    self.buffer_info = format!("1D buffer, {len} bytes");
                }
                if len as usize >= w * (h + h / 2) {
                    nv12_to_bgra(std::slice::from_raw_parts(ptr, len as usize), w, w, h, &mut data);
                }
                buffer.Unlock()?;
            }
            Ok(Frame { width: self.width, height: self.height, data })
        }
    }
}

impl Drop for SharedReader {
    fn drop(&mut self) {
        // Stop, never Shutdown: the source belongs to Windows and is reopened later.
        unsafe {
            let _ = self.source.Stop();
        }
    }
}

fn unpack(v: u64) -> (u32, u32) {
    ((v >> 32) as u32, v as u32)
}
