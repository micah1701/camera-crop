//! File logging. The DLL runs inside a Windows service with no console, so this is
//! the main way to see what's going on: C:\ProgramData\CameraCrop\vcam.log
use std::io::Write;
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

pub fn write(msg: &str) {
    let _g = LOCK.lock();
    let line = format!("{} [{}] {msg}\n", timestamp(), std::process::id());
    let path = shared::config::CropConfig::dir().join("vcam.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
    let wide: Vec<u16> = line.encode_utf16().chain([0]).collect();
    unsafe { windows::Win32::System::Diagnostics::Debug::OutputDebugStringW(windows::core::PCWSTR(wide.as_ptr())) };
}

fn timestamp() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let s = t.as_secs();
    format!("{:02}:{:02}:{:02}.{:03}Z", (s / 3600) % 24, (s / 60) % 60, s % 60, t.subsec_millis())
}

macro_rules! log {
    ($($arg:tt)*) => { $crate::log::write(&format!($($arg)*)) };
}
