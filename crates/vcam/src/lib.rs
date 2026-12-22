//! The virtual camera: a COM DLL that Windows' Frame Server service loads.
//!
//! Object graph (port of smourier/VCamSample):
//!   ClassFactory -> Activator (IMFActivate) -> MediaSource (IMFMediaSourceEx) -> MediaStream (IMFMediaStream2)
//! The stream hands out NV12 frames produced by `producer`, which reads the real webcam
//! and crops it using the shared config.
#![allow(non_snake_case)]
// The MSVC linker notes that Dll* exports "should be PRIVATE"; harmless for a COM DLL.
#![allow(linker_messages)]

#[macro_use]
mod log;
#[macro_use]
mod attributes;
mod activator;
mod producer;
mod shared_reader;
mod source;
mod stream;

use std::sync::OnceLock;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::core::*;

/// Our COM class id. The app passes the same value to `MFCreateVirtualCamera`.
pub const CLSID_VCAM: GUID = GUID::from_u128(shared::config::VCAM_CLSID);

pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
pub const FPS: u32 = 30;

static MODULE: OnceLock<usize> = OnceLock::new();

#[unsafe(no_mangle)]
extern "system" fn DllMain(module: HINSTANCE, reason: u32, _: *mut core::ffi::c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        let _ = MODULE.set(module.0 as usize);
    }
    TRUE
}

#[implement(IClassFactory)]
struct ClassFactory;

impl IClassFactory_Impl for ClassFactory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, riid: *const GUID, ppv: *mut *mut core::ffi::c_void) -> Result<()> {
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let activator = activator::Activator::create().inspect_err(|e| log!("Activator::create failed: {e}"))?;
        unsafe { activator.query(riid, ppv).ok() }
    }

    fn LockServer(&self, _lock: BOOL) -> Result<()> {
        Ok(())
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn DllGetClassObject(clsid: *const GUID, riid: *const GUID, ppv: *mut *mut core::ffi::c_void) -> HRESULT {
    unsafe {
        if ppv.is_null() {
            return E_POINTER;
        }
        *ppv = std::ptr::null_mut();
        log!("DllGetClassObject {:?} in {}", *clsid, process_name());
        if *clsid != CLSID_VCAM {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = ClassFactory.into();
        factory.query(riid, ppv)
    }
}

/// We never unload: simpler and safe (Frame Server keeps us loaded anyway).
#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

fn module_path() -> String {
    let mut buf = [0u16; 1024];
    let module = HMODULE(*MODULE.get().unwrap_or(&0) as *mut _);
    let n = unsafe { GetModuleFileNameW(Some(module), &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

fn process_name() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
}

fn clsid_key() -> String {
    format!("Software\\Classes\\CLSID\\{}", shared::config::vcam_clsid_string())
}

/// `regsvr32` entry point. A virtual camera *must* be registered under HKEY_LOCAL_MACHINE
/// so the Frame Server can find it, which means this needs an elevated prompt.
#[unsafe(no_mangle)]
extern "system" fn DllRegisterServer() -> HRESULT {
    let r = (|| -> Result<()> {
        let path = format!("{}\\InprocServer32", clsid_key());
        let mut key = HKEY::default();
        unsafe {
            RegCreateKeyW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), &mut key).ok()?;
            set_str(key, None, &module_path())?;
            set_str(key, Some("ThreadingModel"), "Both")?;
            let _ = RegCloseKey(key);
        }
        log!("Registered {}", module_path());
        Ok(())
    })();
    r.map(|_| S_OK).unwrap_or_else(|e| e.code())
}

#[unsafe(no_mangle)]
extern "system" fn DllUnregisterServer() -> HRESULT {
    let r = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(clsid_key())) };
    if r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND { S_OK } else { r.to_hresult() }
}

unsafe fn set_str(key: HKEY, name: Option<&str>, value: &str) -> Result<()> {
    let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
    let name = name.map(HSTRING::from);
    let name_ptr = name.as_ref().map(|n| PCWSTR(n.as_ptr())).unwrap_or(PCWSTR::null());
    unsafe { RegSetValueExW(key, name_ptr, None, REG_SZ, Some(bytes)).ok() }
}
