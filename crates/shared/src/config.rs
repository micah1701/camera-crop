//! The crop settings the UI app writes and the virtual camera reads.
//!
//! They live in `C:\ProgramData\CameraCrop\config.json` because the virtual camera runs
//! inside the Windows Frame Server service (as LOCAL SERVICE), which can't read files
//! under the user's profile.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Crop rectangle in normalized source coordinates (0.0..=1.0 on each axis).
/// `w == h` keeps the source aspect ratio, so the crop is a pure "zoom".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CropConfig {
    /// Friendly name of the physical camera to use. `None` = first camera found.
    pub camera_name: Option<String>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// While true, the virtual camera sends the full, uncropped frame.
    #[serde(default)]
    pub editing: bool,
    /// Turn the virtual camera's picture upside down. Some webcams (the NexiGo HD among
    /// them) deliver a 180°-rotated raw stream to the virtual camera, which Windows
    /// normally corrects for regular apps.
    #[serde(default)]
    pub rotate_180: bool,
}

impl Default for CropConfig {
    fn default() -> Self {
        Self { camera_name: None, x: 0.0, y: 0.0, w: 1.0, h: 1.0, editing: false, rotate_180: false }
    }
}

impl CropConfig {
    /// Zoom factor (1.0 = no crop).
    pub fn zoom(&self) -> f32 {
        1.0 / self.w.max(1e-3)
    }

    /// Set the zoom level, keeping the rectangle's center where it is.
    pub fn set_zoom(&mut self, zoom: f32) {
        let zoom = zoom.clamp(1.0, 8.0);
        let (cx, cy) = (self.x + self.w / 2.0, self.y + self.h / 2.0);
        self.w = 1.0 / zoom;
        self.h = 1.0 / zoom;
        self.x = cx - self.w / 2.0;
        self.y = cy - self.h / 2.0;
        self.clamp();
    }

    /// Keep the rectangle inside the frame.
    pub fn clamp(&mut self) {
        self.w = self.w.clamp(0.125, 1.0);
        self.h = self.h.clamp(0.125, 1.0);
        self.x = self.x.clamp(0.0, 1.0 - self.w);
        self.y = self.y.clamp(0.0, 1.0 - self.h);
    }

    /// The crop as whole pixels for a `width` x `height` frame. Left/top/size are even,
    /// so the same rectangle works on NV12 frames (whose color planes are half size).
    pub fn pixel_rect(&self, width: u32, height: u32) -> (u32, u32, u32, u32) {
        let even = |v: f32| ((v as u32) & !1).max(0);
        let w = even(self.w * width as f32).clamp(2, width);
        let h = even(self.h * height as f32).clamp(2, height);
        let x = even(self.x * width as f32).min(width - w);
        let y = even(self.y * height as f32).min(height - h);
        (x, y, w, h)
    }

    pub fn dir() -> PathBuf {
        let base = std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into());
        PathBuf::from(base).join("CameraCrop")
    }

    pub fn path() -> PathBuf {
        Self::dir().join("config.json")
    }

    /// Load the saved config, or the default if there is none (or it can't be read).
    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Save atomically (write a temp file, then rename) so the reader never sees half a file.
    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(Self::dir())?;
        let tmp = Self::dir().join("config.json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, Self::path())
    }
}

/// Friendly name of our virtual camera. Never used as a capture source (it would be
/// reading itself).
pub const VCAM_NAME: &str = "Camera Crop";

/// Windows lists virtual cameras with a suffix, e.g. "Camera Crop (Windows Virtual Camera)".
/// True if `device` is the camera called `wanted`, with or without such a suffix.
pub fn name_matches(device: &str, wanted: &str) -> bool {
    device == wanted || device.strip_prefix(wanted).is_some_and(|rest| rest.starts_with(" ("))
}

/// COM class id of the virtual camera DLL (the app passes it to `MFCreateVirtualCamera`).
pub const VCAM_CLSID: u128 = 0x7d1f3c2a_5b84_4e19_9c6e_2a4f8b1d6e53;

/// `VCAM_CLSID` as the "{XXXXXXXX-...}" string Windows APIs and the registry use.
pub fn vcam_clsid_string() -> String {
    let v = VCAM_CLSID;
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
        (v >> 96) as u32,
        (v >> 80) as u16,
        (v >> 64) as u16,
        (v >> 48) as u16,
        v & 0xFFFF_FFFF_FFFF
    )
}
