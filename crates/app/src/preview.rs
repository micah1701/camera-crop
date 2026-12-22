//! Background thread that reads the camera and keeps the latest frame for the UI.
use eframe::egui;
use shared::capture::{self, Camera, Frame};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Shared {
    frame: Option<(u64, Arc<Frame>)>,
    status: String,
}

pub struct Preview {
    shared: Arc<Mutex<Shared>>,
    switch_tx: Sender<Option<String>>,
}

impl Preview {
    pub fn start(camera: Option<String>, ctx: egui::Context) -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (switch_tx, switch_rx) = channel();
        let s = shared.clone();
        std::thread::spawn(move || run(camera, switch_rx, s, ctx));
        Self { shared, switch_tx }
    }

    pub fn switch(&self, camera: Option<String>) {
        let _ = self.switch_tx.send(camera);
    }

    pub fn latest(&self) -> Option<(u64, Arc<Frame>)> {
        self.shared.lock().unwrap().frame.clone()
    }

    pub fn status(&self) -> String {
        self.shared.lock().unwrap().status.clone()
    }
}

fn run(mut camera: Option<String>, rx: Receiver<Option<String>>, shared: Arc<Mutex<Shared>>, ctx: egui::Context) {
    let _ = capture::init_thread();
    let set_status = |s: String| {
        shared.lock().unwrap().status = s;
        ctx.request_repaint();
    };
    let mut id = 0u64;
    if std::env::var_os("CAMCROP_TEST_PATTERN").is_some() {
        set_status("Test pattern (CAMCROP_TEST_PATTERN is set)".into());
        loop {
            id += 1;
            shared.lock().unwrap().frame = Some((id, Arc::new(shared::crop::test_pattern(1920, 1080, id))));
            ctx.request_repaint();
            std::thread::sleep(Duration::from_millis(33));
        }
    }
    'outer: loop {
        set_status(format!("Opening {}...", camera.as_deref().unwrap_or("camera")));
        let skip: &[&str] = if camera.as_deref() == Some(crate::VCAM_NAME) { &[] } else { &[crate::VCAM_NAME] };
        let mut cam = match Camera::open(camera.as_deref(), skip) {
            Ok(c) => c,
            Err(e) => {
                set_status(format!("Could not open camera: {}", e.message()));
                // Wait for a different camera to be picked, or retry in 2 seconds.
                match rx.recv_timeout(Duration::from_secs(2)) {
                    Ok(c) => camera = c,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => return,
                }
                continue;
            }
        };
        set_status(format!("{}: {}x{} @ {:.0} fps", cam.info.name, cam.width, cam.height, cam.fps));
        loop {
            match rx.try_recv() {
                Ok(c) => {
                    camera = c;
                    continue 'outer;
                }
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {}
            }
            match cam.read_frame() {
                Ok(Some(f)) => {
                    id += 1;
                    shared.lock().unwrap().frame = Some((id, Arc::new(f)));
                    ctx.request_repaint();
                }
                Ok(None) => {}
                Err(e) => {
                    set_status(format!("Camera error: {}", e.message()));
                    std::thread::sleep(Duration::from_secs(1));
                    continue 'outer;
                }
            }
        }
    }
}
