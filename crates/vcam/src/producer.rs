//! Background thread that reads the real webcam, crops it per the config file, and
//! keeps the latest NV12 frame ready for `RequestSample`. Falls back to a test
//! pattern whenever the camera can't be opened.
use crate::{HEIGHT, WIDTH};
use shared::capture::{self, Camera};
use shared::config::{CropConfig, VCAM_NAME};
use shared::crop::{Cropper, bgra_to_nv12, rotate_180, test_pattern};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::Media::MediaFoundation::IMFActivate;

/// IMFActivate handed to us by Windows. Media Foundation objects are free-threaded,
/// so moving one to the capture thread is fine.
#[derive(Clone)]
pub struct SendActivate(pub IMFActivate);
unsafe impl Send for SendActivate {}

const NV12_LEN: usize = (WIDTH * HEIGHT * 3 / 2) as usize;

pub fn black_frame() -> Arc<Vec<u8>> {
    let mut v = vec![16u8; NV12_LEN];
    v[(WIDTH * HEIGHT) as usize..].fill(128);
    Arc::new(v)
}

struct Shared {
    /// Latest frame and its sequence number (0 = nothing produced yet).
    frame: Mutex<(u64, Arc<Vec<u8>>)>,
    stop: AtomicBool,
}

/// Called on the producer thread each time a new frame is ready.
pub type OnFrame = Box<dyn Fn() + Send>;

/// Dropping the producer stops its thread.
pub struct Producer {
    shared: Arc<Shared>,
}

impl Producer {
    pub fn start(camera: Option<SendActivate>, on_frame: OnFrame) -> Producer {
        let shared = Arc::new(Shared { frame: Mutex::new((0, black_frame())), stop: AtomicBool::new(false) });
        let s = shared.clone();
        std::thread::spawn(move || run(camera, s, on_frame));
        Producer { shared }
    }

    /// The latest frame and its sequence number.
    pub fn latest(&self) -> (u64, Arc<Vec<u8>>) {
        self.shared.frame.lock().unwrap().clone()
    }
}

impl Drop for Producer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

fn config_mtime() -> Option<SystemTime> {
    std::fs::metadata(CropConfig::path()).and_then(|m| m.modified()).ok()
}

fn open_camera(associated: &Option<SendActivate>, cfg: &CropConfig) -> windows::core::Result<Camera> {
    if let Some(SendActivate(act)) = associated {
        match Camera::open_activate(act, capture::activate_info(act)) {
            Ok(c) => return Ok(c),
            Err(e) => log!("Associated camera failed to open ({e}); trying by name"),
        }
    }
    Camera::open(cfg.camera_name.as_deref(), &[VCAM_NAME])
}

fn run(associated: Option<SendActivate>, shared: Arc<Shared>, on_frame: OnFrame) {
    if let Err(e) = capture::init_thread() {
        log!("Producer: MFStartup failed: {e}");
    }
    log!("Producer thread started (associated camera: {})", associated.is_some());
    let mut cfg = CropConfig::load();
    let mut mtime = config_mtime();
    let mut last_check = Instant::now();
    let mut cam: Option<Camera> = None;
    let mut next_open = Instant::now();
    let mut cropper = Cropper::new(WIDTH, HEIGHT);
    let mut nv12 = vec![0u8; NV12_LEN];
    let (mut n, mut fps_start) = (0u64, Instant::now());
    let mut seq = 0u64;
    let mut logged_info = false;

    while !shared.stop.load(Ordering::Relaxed) {
        if last_check.elapsed() > Duration::from_millis(200) {
            last_check = Instant::now();
            let m = config_mtime();
            if m != mtime {
                mtime = m;
                cfg = CropConfig::load();
            }
        }
        if cam.is_none() && Instant::now() >= next_open {
            match open_camera(&associated, &cfg) {
                Ok(c) => {
                    log!("Producer: opened {} {}x{} @ {:.0} fps", c.info.name, c.width, c.height, c.fps);
                    cam = Some(c);
                }
                Err(e) => {
                    log!("Producer: could not open camera: {e}");
                    next_open = Instant::now() + Duration::from_secs(2);
                }
            }
        }

        match cam.as_mut() {
            Some(c) => match c.read_frame() {
                Ok(Some(mut frame)) => {
                    if cfg.rotate_180 {
                        rotate_180(&mut frame);
                    }
                    if !logged_info {
                        logged_info = true;
                        log!("Producer: first camera frame: {}; native format {}, rotation attribute {:?}", c.buffer_info, c.native_format, c.rotation);
                    }
                    let view = if cfg.editing { CropConfig::default() } else { cfg.clone() };
                    bgra_to_nv12(cropper.process(&frame, &view), WIDTH as usize, HEIGHT as usize, &mut nv12);
                }
                Ok(None) => continue,
                Err(e) => {
                    log!("Producer: camera error: {e}");
                    cam = None;
                    next_open = Instant::now() + Duration::from_secs(1);
                    continue;
                }
            },
            None => {
                let t0 = Instant::now();
                let tp = test_pattern(WIDTH, HEIGHT, seq);
                bgra_to_nv12(&tp.data, WIDTH as usize, HEIGHT as usize, &mut nv12);
                std::thread::sleep(Duration::from_millis(33).saturating_sub(t0.elapsed()));
            }
        }
        seq += 1;
        *shared.frame.lock().unwrap() = (seq, Arc::new(nv12.clone()));
        on_frame();

        n += 1;
        if fps_start.elapsed() > Duration::from_secs(10) {
            log!("Producer: {:.1} fps", n as f64 / fps_start.elapsed().as_secs_f64());
            (n, fps_start) = (0, Instant::now());
        }
    }
    log!("Producer thread stopped");
}
