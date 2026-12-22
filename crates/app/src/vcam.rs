//! Registers our virtual camera with Windows while the app is running.
//!
//! `MFCreateVirtualCamera` with a *session* lifetime: the camera appears in every app's
//! camera list until we call `Remove` or this process exits. Media Foundation calls run
//! on a dedicated multithreaded-COM thread (the UI thread is single-threaded).
use shared::capture;
use shared::config::{VCAM_NAME, vcam_clsid_string};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Registry::*;
use windows::core::*;

enum Cmd {
    Start { physical_camera_link: Option<String> },
    Stop,
}

#[derive(Clone, Default, PartialEq)]
pub enum State {
    #[default]
    Stopped,
    Running,
    Failed(String),
}

pub struct VirtualCamera {
    tx: Sender<Cmd>,
    state: Arc<Mutex<State>>,
}

impl VirtualCamera {
    pub fn new() -> Self {
        let (tx, rx) = channel::<Cmd>();
        let state = Arc::new(Mutex::new(State::Stopped));
        let st = state.clone();
        std::thread::spawn(move || {
            let _ = capture::init_thread();
            let mut vcam: Option<IMFVirtualCamera> = None;
            for cmd in rx {
                if let Some(v) = vcam.take() {
                    let _ = unsafe { v.Remove() };
                }
                *st.lock().unwrap() = match cmd {
                    Cmd::Stop => State::Stopped,
                    Cmd::Start { physical_camera_link } => match create(physical_camera_link.as_deref()) {
                        Ok(v) => {
                            vcam = Some(v);
                            State::Running
                        }
                        Err(e) => State::Failed(e.message()),
                    },
                };
            }
            if let Some(v) = vcam {
                let _ = unsafe { v.Remove() };
            }
        });
        Self { tx, state }
    }

    pub fn start(&self, physical_camera_link: Option<String>) {
        let _ = self.tx.send(Cmd::Start { physical_camera_link });
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Cmd::Stop);
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }
}

fn create(physical_camera_link: Option<&str>) -> Result<IMFVirtualCamera> {
    if registered_dll().is_none() {
        return Err(Error::new(
            windows::Win32::Foundation::REGDB_E_CLASSNOTREG,
            "The virtual camera DLL isn't registered yet. Run scripts\\install-vcam.ps1 as administrator.",
        ));
    }
    unsafe {
        let v = MFCreateVirtualCamera(
            MFVirtualCameraType_SoftwareCameraSource,
            MFVirtualCameraLifetime_Session,
            MFVirtualCameraAccess_CurrentUser,
            &HSTRING::from(VCAM_NAME),
            &HSTRING::from(vcam_clsid_string()),
            None,
        )?;
        // Tell Windows which physical camera we wrap; the DLL gets it handed over.
        if let Some(link) = physical_camera_link {
            v.AddDeviceSourceInfo(&HSTRING::from(link))?;
        }
        v.Start(None)?;
        Ok(v)
    }
}

/// Path of the registered virtual camera DLL, if `regsvr32` has been run.
pub fn registered_dll() -> Option<String> {
    let key = HSTRING::from(format!("Software\\Classes\\CLSID\\{}\\InprocServer32", vcam_clsid_string()));
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, &key, PCWSTR::null(), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size))
    };
    r.is_ok().then(|| String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
}
