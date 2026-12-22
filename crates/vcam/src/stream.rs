//! The media stream: hands one NV12 frame to Windows each time it asks (`RequestSample`).
use crate::attributes::new_store;
use crate::producer::{Producer, SharedCamera};
use crate::{FPS, HEIGHT, WIDTH};
use shared::capture::pack;
use std::sync::Mutex;
use windows::Win32::Foundation::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::*;

#[implement(IMFMediaStream2, IMFMediaStream, IMFAttributes, IKsControl)]
pub struct MediaStream {
    attrs: IMFAttributes,
    inner: Mutex<Inner>,
}

struct Inner {
    source: Option<IMFMediaSource>,
    queue: Option<IMFMediaEventQueue>,
    descriptor: Option<IMFStreamDescriptor>,
    allocator: Option<IMFVideoSampleAllocatorEx>,
    media_type: Option<IMFMediaType>,
    state: MF_STREAM_STATE,
    producer: Option<Producer>,
    camera: Option<SharedCamera>,
    frames: u64,
    /// Frame requests waiting for the next new frame (each holds its optional token).
    pending: std::collections::VecDeque<Option<IUnknown>>,
    /// Sequence number of the last frame handed out.
    last_seq: u64,
}

delegate_attributes!(MediaStream_Impl, attrs);

fn nv12_type() -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pack(WIDTH, HEIGHT))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pack(FPS, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        t.SetUINT32(&MF_MT_DEFAULT_STRIDE, WIDTH)?;
        t.SetUINT32(&MF_MT_AVG_BITRATE, WIDTH * HEIGHT * 3 / 2 * 8 * FPS)?;
        Ok(t)
    }
}

impl MediaStream {
    pub fn create(source: IMFMediaSource, camera: Option<SharedCamera>) -> Result<ComObject<MediaStream>> {
        unsafe {
            let attrs = new_store()?;
            attrs.SetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY, &PINNAME_VIDEO_CAPTURE)?;
            attrs.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, 0)?;
            attrs.SetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED, 1)?;
            attrs.SetUINT32(&MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES, MFFrameSourceTypes_Color.0 as u32)?;

            let t = nv12_type()?;
            let descriptor = MFCreateStreamDescriptor(0, &[Some(t.clone())])?;
            descriptor.GetMediaTypeHandler()?.SetCurrentMediaType(&t)?;

            Ok(ComObject::new(MediaStream {
                attrs,
                inner: Mutex::new(Inner {
                    source: Some(source),
                    queue: Some(MFCreateEventQueue()?),
                    descriptor: Some(descriptor),
                    allocator: None,
                    media_type: Some(t),
                    state: MF_STREAM_STATE_STOPPED,
                    producer: None,
                    camera,
                    frames: 0,
                    pending: Default::default(),
                    last_seq: 0,
                }),
            }))
        }
    }

}

impl MediaStream_Impl {
    pub fn descriptor(&self) -> Result<IMFStreamDescriptor> {
        self.inner.lock().unwrap().descriptor.clone().ok_or_else(|| MF_E_SHUTDOWN.into())
    }

    pub fn is_running(&self) -> bool {
        self.inner.lock().unwrap().state == MF_STREAM_STATE_RUNNING
    }

    pub fn set_allocator(&self, allocator: IMFVideoSampleAllocatorEx) {
        log!("MediaStream: got sample allocator");
        self.inner.lock().unwrap().allocator = Some(allocator);
    }

    pub fn start(&self, media_type: Option<IMFMediaType>) -> Result<()> {
        let mut inner = self.inner.lock().unwrap();
        let queue = inner.queue.clone().ok_or(Error::from(MF_E_SHUTDOWN))?;
        if let Some(t) = media_type {
            inner.media_type = Some(t);
        }
        unsafe {
            if let (Some(a), Some(t)) = (&inner.allocator, &inner.media_type) {
                a.InitializeSampleAllocator(10, t)?;
            }
            if inner.producer.is_none() {
                // The producer thread calls back into this stream for every new frame.
                let me = self.to_object();
                inner.producer = Some(Producer::start(inner.camera.clone(), Box::new(move || me.deliver_pending())));
            }
            queue.QueueEventParamVar(MEStreamStarted.0 as u32, &GUID::zeroed(), S_OK, std::ptr::null())?;
        }
        inner.state = MF_STREAM_STATE_RUNNING;
        log!("MediaStream started");
        Ok(())
    }

    pub fn stop(&self) -> Result<()> {
        let mut inner = self.inner.lock().unwrap();
        let queue = inner.queue.clone().ok_or(Error::from(MF_E_SHUTDOWN))?;
        unsafe {
            if let Some(a) = &inner.allocator {
                let _ = a.UninitializeSampleAllocator();
            }
            queue.QueueEventParamVar(MEStreamStopped.0 as u32, &GUID::zeroed(), S_OK, std::ptr::null())?;
        }
        inner.producer = None; // stops the capture thread
        inner.pending.clear();
        inner.state = MF_STREAM_STATE_STOPPED;
        log!("MediaStream stopped after {} frames", inner.frames);
        Ok(())
    }

    pub fn shutdown(&self) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(q) = inner.queue.take() {
            let _ = unsafe { q.Shutdown() };
        }
        inner.producer = None;
        inner.pending.clear();
        inner.source = None;
        inner.descriptor = None;
        inner.allocator = None;
        inner.state = MF_STREAM_STATE_STOPPED;
    }

    /// Answer the oldest waiting frame request if a frame newer than the last one we
    /// sent is ready. Called from `RequestSample` and from the producer thread.
    pub fn deliver_pending(&self) {
        let mut inner = self.inner.lock().unwrap();
        let Some(producer) = &inner.producer else { return };
        let (seq, frame) = producer.latest();
        if seq == inner.last_seq || inner.pending.is_empty() {
            return;
        }
        let token = inner.pending.pop_front().unwrap();
        inner.last_seq = seq;
        if let Err(e) = Self::send_sample(&inner, &frame, token) {
            log!("MediaStream: failed to send frame: {e}");
            return;
        }
        inner.frames += 1;
        if inner.frames == 1 || inner.frames % 300 == 0 {
            log!("MediaStream: delivered {} frames", inner.frames);
        }
    }

    fn send_sample(inner: &Inner, frame: &[u8], token: Option<IUnknown>) -> Result<()> {
        let queue = inner.queue.as_ref().ok_or(Error::from(MF_E_SHUTDOWN))?;
        let len = frame.len() as u32;
        unsafe {
            let sample = match &inner.allocator {
                Some(a) => a.AllocateSample()?,
                None => {
                    let s = MFCreateSample()?;
                    s.AddBuffer(&MFCreateMemoryBuffer(len)?)?;
                    s
                }
            };
            sample.SetSampleTime(MFGetSystemTime())?;
            sample.SetSampleDuration(10_000_000 / FPS as i64)?;

            let buffer = sample.GetBufferByIndex(0)?;
            if let Ok(b2) = buffer.cast::<IMF2DBuffer2>() {
                let (mut scan, mut pitch, mut start, mut blen) = (std::ptr::null_mut(), 0i32, std::ptr::null_mut(), 0u32);
                b2.Lock2DSize(MF2DBuffer_LockFlags_Write, &mut scan, &mut pitch, &mut start, &mut blen)?;
                copy_nv12(frame, scan, pitch as isize);
                b2.Unlock2D()?;
            } else {
                let mut ptr = std::ptr::null_mut();
                buffer.Lock(&mut ptr, None, None)?;
                copy_nv12(frame, ptr, WIDTH as isize);
                buffer.Unlock()?;
                buffer.SetCurrentLength(len)?;
            }
            if let Some(t) = &token {
                sample.SetUnknown(&MFSampleExtension_Token, t)?;
            }
            queue.QueueEventParamUnk(MEMediaSample.0 as u32, &GUID::zeroed(), S_OK, &sample)
        }
    }

    fn queue(&self) -> Result<IMFMediaEventQueue> {
        self.inner.lock().unwrap().queue.clone().ok_or_else(|| MF_E_SHUTDOWN.into())
    }
}

/// Copy a tightly packed NV12 frame into a buffer whose rows are `pitch` bytes apart.
fn copy_nv12(src: &[u8], dst: *mut u8, pitch: isize) {
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    for row in 0..h + h / 2 {
        unsafe { std::ptr::copy_nonoverlapping(src.as_ptr().add(row * w), dst.offset(row as isize * pitch), w) };
    }
}

impl IMFMediaEventGenerator_Impl for MediaStream_Impl {
    fn GetEvent(&self, flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS) -> Result<IMFMediaEvent> {
        unsafe { self.queue()?.GetEvent(flags.0) }
    }
    fn BeginGetEvent(&self, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> Result<()> {
        unsafe { self.queue()?.BeginGetEvent(callback.as_ref(), state.as_ref()) }
    }
    fn EndGetEvent(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
        unsafe { self.queue()?.EndGetEvent(result.as_ref()) }
    }
    fn QueueEvent(&self, met: u32, ext: *const GUID, hr: HRESULT, value: *const PROPVARIANT) -> Result<()> {
        unsafe { self.queue()?.QueueEventParamVar(met, ext, hr, value) }
    }
}

impl IMFMediaStream_Impl for MediaStream_Impl {
    fn GetMediaSource(&self) -> Result<IMFMediaSource> {
        self.inner.lock().unwrap().source.clone().ok_or_else(|| MF_E_SHUTDOWN.into())
    }

    fn GetStreamDescriptor(&self) -> Result<IMFStreamDescriptor> {
        self.descriptor()
    }

    fn RequestSample(&self, token: Ref<IUnknown>) -> Result<()> {
        {
            let mut inner = self.inner.lock().unwrap();
            if inner.queue.is_none() {
                return Err(MF_E_SHUTDOWN.into());
            }
            inner.pending.push_back(token.cloned());
        }
        self.deliver_pending();
        Ok(())
    }
}

impl IMFMediaStream2_Impl for MediaStream_Impl {
    fn SetStreamState(&self, value: MF_STREAM_STATE) -> Result<()> {
        let current = self.inner.lock().unwrap().state;
        if current == value {
            return Ok(());
        }
        match value {
            MF_STREAM_STATE_PAUSED if current == MF_STREAM_STATE_RUNNING => {
                self.inner.lock().unwrap().state = value;
                Ok(())
            }
            MF_STREAM_STATE_RUNNING => self.start(None),
            MF_STREAM_STATE_STOPPED => self.stop(),
            _ => Err(MF_E_INVALID_STATE_TRANSITION.into()),
        }
    }

    fn GetStreamState(&self) -> Result<MF_STREAM_STATE> {
        Ok(self.inner.lock().unwrap().state)
    }
}

impl IKsControl_Impl for MediaStream_Impl {
    fn KsProperty(&self, _p: *const KSIDENTIFIER, _pl: u32, _d: *mut core::ffi::c_void, _dl: u32, _r: *mut u32) -> Result<()> {
        Err(ERROR_SET_NOT_FOUND.to_hresult().into())
    }
    fn KsMethod(&self, _p: *const KSIDENTIFIER, _pl: u32, _d: *mut core::ffi::c_void, _dl: u32, _r: *mut u32) -> Result<()> {
        Err(ERROR_SET_NOT_FOUND.to_hresult().into())
    }
    fn KsEvent(&self, _p: *const KSIDENTIFIER, _pl: u32, _d: *mut core::ffi::c_void, _dl: u32, _r: *mut u32) -> Result<()> {
        Err(ERROR_SET_NOT_FOUND.to_hresult().into())
    }
}

// Media Foundation interfaces are free-threaded and all mutable state above sits behind
// a Mutex, so this object may be called from any thread (ThreadingModel=Both).
unsafe impl Send for MediaStream {}
unsafe impl Sync for MediaStream {}
