//! Step 0: ask each webcam whether it supports zoom/pan/tilt in firmware (UVC camera controls).
use windows::Win32::Media::DirectShow::*;
use windows::Win32::Media::MediaFoundation::{CLSID_SystemDeviceEnum, CLSID_VideoInputDeviceCategory};
use windows::Win32::System::Com::StructuredStorage::IPropertyBag;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;
use windows::core::*;

fn main() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let dev_enum: ICreateDevEnum = CoCreateInstance(&CLSID_SystemDeviceEnum, None, CLSCTX_INPROC_SERVER)?;
        let mut enum_mon: Option<IEnumMoniker> = None;
        dev_enum.CreateClassEnumerator(&CLSID_VideoInputDeviceCategory, &mut enum_mon, 0)?;
        let Some(enum_mon) = enum_mon else {
            println!("No video capture devices found.");
            return Ok(());
        };
        loop {
            let mut mons = [None];
            if enum_mon.Next(&mut mons, None) != windows::Win32::Foundation::S_OK {
                break;
            }
            let mon = mons[0].take().unwrap();
            let name = friendly_name(&mon).unwrap_or_else(|_| "<unknown>".into());
            println!("== {name}");
            let filter: IBaseFilter = match mon.BindToObject(None, None) {
                Ok(f) => f,
                Err(e) => { println!("   could not open: {e}"); continue; }
            };
            match filter.cast::<IAMCameraControl>() {
                Ok(cc) => {
                    for (label, prop) in [
                        ("Zoom", CameraControl_Zoom), ("Pan", CameraControl_Pan), ("Tilt", CameraControl_Tilt),
                        ("Focus", CameraControl_Focus), ("Exposure", CameraControl_Exposure),
                    ] {
                        let (mut min, mut max, mut step, mut def, mut flags) = (0, 0, 0, 0, 0);
                        match cc.GetRange(prop.0, &mut min, &mut max, &mut step, &mut def, &mut flags) {
                            Ok(()) => println!("   {label:9} SUPPORTED  min={min} max={max} step={step} default={def}"),
                            Err(_) => println!("   {label:9} not supported"),
                        }
                    }
                }
                Err(_) => println!("   no IAMCameraControl interface"),
            }
        }
    }
    Ok(())
}

unsafe fn friendly_name(mon: &IMoniker) -> Result<String> {
    unsafe {
        let bag: IPropertyBag = mon.BindToStorage(None, None)?;
        let mut v = VARIANT::default();
        bag.Read(w!("FriendlyName"), &mut v, None)?;
        Ok(v.to_string())
    }
}
