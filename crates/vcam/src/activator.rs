//! The object Frame Server creates first. It hands out our media source.
use crate::attributes::new_store;
use crate::producer::SharedCamera;
use crate::source::MediaSource;
use std::sync::Mutex;
use windows::Win32::Foundation::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::core::*;

#[implement(IMFActivate, IMFAttributes)]
pub struct Activator {
    attrs: IMFAttributes,
    source: Mutex<Option<IMFMediaSource>>,
}

delegate_attributes!(Activator_Impl, attrs);

impl Activator {
    pub fn create() -> Result<IMFActivate> {
        let attrs = new_store()?;
        unsafe {
            // Ask Windows to tell us which physical camera the app associated with us.
            attrs.SetUINT32(&MF_VIRTUALCAMERA_PROVIDE_ASSOCIATED_CAMERA_SOURCES, 1)?;
            attrs.SetGUID(&MFT_TRANSFORM_CLSID_Attribute, &crate::CLSID_VCAM)?;
        }
        Ok(Activator { attrs, source: Mutex::new(None) }.into())
    }

    /// The physical camera Windows associated with this virtual camera, activated now
    /// (as Microsoft's VirtualCamera sample does) so we use Windows' shared handle.
    fn associated_camera(&self) -> Option<SharedCamera> {
        unsafe {
            let coll: IMFCollection = self.attrs.GetUnknown(&MF_VIRTUALCAMERA_ASSOCIATED_CAMERA_SOURCES).ok()?;
            let n = coll.GetElementCount().ok()?;
            let act: IMFActivate = coll.GetElement(0).ok()?.cast().ok()?;
            let info = shared::capture::activate_info(&act);
            match act.ActivateObject::<IMFMediaSource>() {
                Ok(source) => {
                    log!("Activator: wrapping shared camera '{}' ({n} associated)", info.name);
                    Some(SharedCamera { source, info })
                }
                Err(e) => {
                    log!("Activator: could not activate associated camera '{}': {e}", info.name);
                    None
                }
            }
        }
    }
}

impl IMFActivate_Impl for Activator_Impl {
    fn ActivateObject(&self, riid: *const GUID, ppv: *mut *mut core::ffi::c_void) -> Result<()> {
        if ppv.is_null() {
            return Err(E_POINTER.into());
        }
        let mut slot = self.source.lock().unwrap();
        if slot.is_none() {
            log!("Activator::ActivateObject: creating media source ({} attributes)", unsafe { self.attrs.GetCount().unwrap_or(0) });
            let source = MediaSource::create(&self.attrs, self.associated_camera())
                .inspect_err(|e| log!("MediaSource::create failed: {e}"))?;
            *slot = Some(source);
        }
        unsafe { slot.as_ref().unwrap().query(riid, ppv).ok() }
    }

    fn ShutdownObject(&self) -> Result<()> {
        log!("Activator::ShutdownObject");
        Ok(())
    }

    fn DetachObject(&self) -> Result<()> {
        log!("Activator::DetachObject");
        *self.source.lock().unwrap() = None;
        Ok(())
    }
}

// Media Foundation interfaces are free-threaded and all mutable state above sits behind
// a Mutex, so this object may be called from any thread (ThreadingModel=Both).
unsafe impl Send for Activator {}
unsafe impl Sync for Activator {}
