//! The media source: describes our one video stream and starts/stops it.
use crate::attributes::new_store;
use crate::producer::SharedCamera;
use crate::stream::MediaStream;
use std::sync::Mutex;
use windows::Win32::Foundation::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::*;

#[implement(IMFMediaSourceEx, IMFMediaSource, IMFAttributes, IMFGetService, IKsControl, IMFSampleAllocatorControl)]
pub struct MediaSource {
    attrs: IMFAttributes,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    queue: Option<IMFMediaEventQueue>,
    descriptor: Option<IMFPresentationDescriptor>,
    stream: Option<ComObject<MediaStream>>,
    /// The wrapped physical camera's source; shut down together with ours.
    device: Option<IMFMediaSource>,
}

delegate_attributes!(MediaSource_Impl, attrs);

impl MediaSource {
    pub fn create(activator_attrs: &IMFAttributes, camera: Option<SharedCamera>) -> Result<IMFMediaSource> {
        unsafe {
            let attrs = new_store()?;
            activator_attrs.CopyAllItems(&attrs)?;

            // Same sensor profiles as VCamSample (some apps look for them).
            let profiles = MFCreateSensorProfileCollection()?;
            let p = MFCreateSensorProfile(&KSCAMERAPROFILE_Legacy, 0, PCWSTR::null())?;
            p.AddProfileFilter(0, w!("((RES==;FRT<=30,1;SUT==))"))?;
            profiles.AddProfile(&p)?;
            let p = MFCreateSensorProfile(&KSCAMERAPROFILE_HighFrameRate, 0, PCWSTR::null())?;
            p.AddProfileFilter(0, w!("((RES==;FRT>=60,1;SUT==))"))?;
            profiles.AddProfile(&p)?;
            attrs.SetUnknown(&MF_DEVICEMFT_SENSORPROFILE_COLLECTION, &profiles)?;

            let source = ComObject::new(MediaSource { attrs, inner: Mutex::new(Inner::default()) });
            let device = camera.as_ref().map(|c| c.source.clone());
            let stream = MediaStream::create(source.to_interface::<IMFMediaSource>(), camera)?;
            let descriptor = MFCreatePresentationDescriptor(Some(&[Some(stream.descriptor()?)]))?;
            descriptor.SelectStream(0)?; // selected by default, like a real camera
            {
                let mut inner = source.inner.lock().unwrap();
                inner.queue = Some(MFCreateEventQueue()?);
                inner.descriptor = Some(descriptor);
                inner.stream = Some(stream);
                inner.device = device;
            }
            log!("MediaSource created");
            Ok(source.to_interface())
        }
    }

    fn queue(&self) -> Result<IMFMediaEventQueue> {
        self.inner.lock().unwrap().queue.clone().ok_or_else(|| MF_E_SHUTDOWN.into())
    }

    fn stream(&self) -> Result<ComObject<MediaStream>> {
        self.inner.lock().unwrap().stream.clone().ok_or_else(|| MF_E_SHUTDOWN.into())
    }
}

impl IMFMediaEventGenerator_Impl for MediaSource_Impl {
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

impl IMFMediaSource_Impl for MediaSource_Impl {
    fn GetCharacteristics(&self) -> Result<u32> {
        Ok(MFMEDIASOURCE_IS_LIVE.0 as u32)
    }

    fn CreatePresentationDescriptor(&self) -> Result<IMFPresentationDescriptor> {
        let inner = self.inner.lock().unwrap();
        unsafe { inner.descriptor.as_ref().ok_or(Error::from(MF_E_SHUTDOWN))?.Clone() }
    }

    fn Start(&self, pd: Ref<IMFPresentationDescriptor>, time_format: *const GUID, _start: *const PROPVARIANT) -> Result<()> {
        let pd = pd.ok()?;
        unsafe {
            if !time_format.is_null() && *time_format != GUID::zeroed() {
                return Err(E_INVALIDARG.into());
            }
            let (queue, descriptor, stream) = {
                let inner = self.inner.lock().unwrap();
                let shut = || Error::from(MF_E_SHUTDOWN);
                (inner.queue.clone().ok_or_else(shut)?, inner.descriptor.clone().ok_or_else(shut)?, inner.stream.clone().ok_or_else(shut)?)
            };
            let mut selected = BOOL(0);
            let mut desc = None;
            pd.GetStreamDescriptorByIndex(0, &mut selected, &mut desc)?;
            let desc = desc.ok_or(Error::from(E_INVALIDARG))?;
            let running = stream.is_running();
            log!("MediaSource::Start selected={} running={running}", selected.as_bool());
            if selected.as_bool() && !running {
                descriptor.SelectStream(0)?;
                queue.QueueEventParamUnk(MENewStream.0 as u32, &GUID::zeroed(), S_OK, &stream.to_interface::<IUnknown>())?;
                let media_type = desc.GetMediaTypeHandler()?.GetCurrentMediaType()?;
                stream.start(Some(media_type))?;
            } else if !selected.as_bool() && running {
                descriptor.DeselectStream(0)?;
                stream.stop()?;
            }
            let now = PROPVARIANT::from(MFGetSystemTime());
            queue.QueueEventParamVar(MESourceStarted.0 as u32, &GUID::zeroed(), S_OK, &now)?;
        }
        Ok(())
    }

    fn Stop(&self) -> Result<()> {
        log!("MediaSource::Stop");
        let (queue, stream) = (self.queue()?, self.stream()?);
        if stream.is_running() {
            stream.stop()?;
        }
        unsafe {
            if let Some(d) = &self.inner.lock().unwrap().descriptor {
                d.DeselectStream(0)?;
            }
            let now = PROPVARIANT::from(MFGetSystemTime());
            queue.QueueEventParamVar(MESourceStopped.0 as u32, &GUID::zeroed(), S_OK, &now)
        }
    }

    fn Pause(&self) -> Result<()> {
        Err(MF_E_INVALID_STATE_TRANSITION.into())
    }

    fn Shutdown(&self) -> Result<()> {
        log!("MediaSource::Shutdown");
        let inner = std::mem::take(&mut *self.inner.lock().unwrap());
        if let Some(q) = inner.queue {
            let _ = unsafe { q.Shutdown() };
        }
        if let Some(s) = inner.stream {
            s.shutdown();
        }
        if let Some(d) = inner.device {
            let _ = unsafe { d.Shutdown() };
        }
        Ok(())
    }
}

impl IMFMediaSourceEx_Impl for MediaSource_Impl {
    fn GetSourceAttributes(&self) -> Result<IMFAttributes> {
        Ok(self.to_interface())
    }

    fn GetStreamAttributes(&self, id: u32) -> Result<IMFAttributes> {
        if id != 0 {
            return Err(E_INVALIDARG.into());
        }
        Ok(self.stream()?.to_interface())
    }

    fn SetD3DManager(&self, _manager: Ref<IUnknown>) -> Result<()> {
        // We only produce frames in system memory; ignoring the GPU manager keeps the
        // sample allocator on the CPU path.
        Ok(())
    }
}

impl IMFGetService_Impl for MediaSource_Impl {
    fn GetService(&self, _service: *const GUID, _riid: *const GUID, _ppv: *mut *mut core::ffi::c_void) -> Result<()> {
        Err(MF_E_UNSUPPORTED_SERVICE.into())
    }
}

impl IMFSampleAllocatorControl_Impl for MediaSource_Impl {
    fn SetDefaultAllocator(&self, id: u32, allocator: Ref<IUnknown>) -> Result<()> {
        if id != 0 {
            return Err(E_INVALIDARG.into());
        }
        self.stream()?.set_allocator(allocator.ok()?.cast()?);
        Ok(())
    }

    fn GetAllocatorUsage(&self, id: u32, input_id: *mut u32, usage: *mut MFSampleAllocatorUsage) -> Result<()> {
        if input_id.is_null() || usage.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            *input_id = id;
            *usage = MFSampleAllocatorUsage_UsesProvidedAllocator;
        }
        Ok(())
    }
}

impl IKsControl_Impl for MediaSource_Impl {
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
unsafe impl Send for MediaSource {}
unsafe impl Sync for MediaSource {}
