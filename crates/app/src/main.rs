#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Camera Crop: pick a camera, see it live, drag a crop rectangle.
mod preview;
mod vcam;

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2};
use preview::Preview;
use shared::capture::{self, CameraInfo};
use shared::config::CropConfig;
use shared::crop::Cropper;
use std::time::{Duration, Instant};

/// Name our virtual camera will register under; never offered as a source.
pub use shared::config::VCAM_NAME;
/// Width the output is scaled to (height follows the source aspect ratio).
const OUT_WIDTH: u32 = 1280;

fn main() -> eframe::Result {
    // No COM init here: winit needs this (UI) thread for single-threaded OLE.
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1200.0, 560.0]).with_title("Camera Crop"),
        ..Default::default()
    };
    eframe::run_native("Camera Crop", opts, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

struct App {
    cameras: Vec<CameraInfo>,
    config: CropConfig,
    preview: Preview,
    source_tex: Option<TextureHandle>,
    output_tex: Option<TextureHandle>,
    cropper: Option<Cropper>,
    last_frame_id: u64,
    dirty: bool,
    last_save: Instant,
    status: String,
    vcam: vcam::VirtualCamera,
    vcam_state: vcam::State,
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let cameras: Vec<_> =
            list_cameras().into_iter().filter(|c| !shared::config::name_matches(&c.name, VCAM_NAME)).collect();
        let mut config = CropConfig::load();
        if config.camera_name.as_ref().is_none_or(|n| !cameras.iter().any(|c| &c.name == n)) {
            config.camera_name = cameras.first().map(|c| c.name.clone());
        }
        let preview = Preview::start(config.camera_name.clone(), ctx.clone());
        Self {
            cameras,
            config,
            preview,
            source_tex: None,
            output_tex: None,
            cropper: None,
            last_frame_id: 0,
            dirty: true,
            last_save: Instant::now(),
            status: String::new(),
            vcam: vcam::VirtualCamera::new(),
            vcam_state: vcam::State::Stopped,
        }
    }

    fn update_textures(&mut self, ctx: &egui::Context) {
        let Some((id, frame)) = self.preview.latest() else { return };
        if id == self.last_frame_id {
            return;
        }
        self.last_frame_id = id;
        let size = [frame.width as usize, frame.height as usize];
        let img = egui::ColorImage::from_rgba_unmultiplied(size, &bgra_to_rgba(&frame.data));
        set_tex(ctx, &mut self.source_tex, "source", img);

        if !self.preview_is_full_frame() {
            // The preview already shows the virtual camera's (cropped) output.
            self.output_tex = None;
            return;
        }
        let out_h = (OUT_WIDTH * frame.height / frame.width) & !1;
        let cropper = self.cropper.get_or_insert_with(|| Cropper::new(OUT_WIDTH, out_h));
        if cropper.size() != (OUT_WIDTH, out_h) {
            *cropper = Cropper::new(OUT_WIDTH, out_h);
        }
        let out = cropper.process(&frame, &self.config);
        let img = egui::ColorImage::from_rgba_unmultiplied([OUT_WIDTH as usize, out_h as usize], &bgra_to_rgba(out));
        set_tex(ctx, &mut self.output_tex, "output", img);
    }

    /// True when the preview shows the whole camera picture (so the crop box applies).
    /// While the virtual camera runs, the preview shows its output instead, which is
    /// the full frame only in "adjust" mode.
    fn preview_is_full_frame(&self) -> bool {
        self.vcam_state != vcam::State::Running || self.config.editing
    }

    fn physical_camera_link(&self) -> Option<String> {
        let name = self.config.camera_name.as_ref()?;
        self.cameras.iter().find(|c| &c.name == name).map(|c| c.symbolic_link.clone())
    }

    /// React to the virtual camera starting or stopping.
    fn sync_vcam_state(&mut self) {
        let state = self.vcam.state();
        if state == self.vcam_state {
            return;
        }
        if state != vcam::State::Running {
            // Back to previewing the real camera directly.
            self.preview.switch(self.config.camera_name.clone());
            self.config.editing = false;
            self.dirty = true;
            self.source_tex = None;
        }
        self.vcam_state = state;
    }

    fn save_if_needed(&mut self) {
        if self.dirty && self.last_save.elapsed() > Duration::from_millis(100) {
            self.dirty = false;
            self.last_save = Instant::now();
            self.status = match self.config.save() {
                Ok(()) => format!("Saved to {}", CropConfig::path().display()),
                Err(e) => format!("Could not save config: {e}"),
            };
        }
    }

    /// The source preview with the draggable crop rectangle drawn over it.
    fn source_view(&mut self, ui: &mut egui::Ui, size: Vec2) {
        let Some(tex) = &self.source_tex else {
            ui.allocate_exact_size(size, Sense::hover());
            return;
        };
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        if !self.preview_is_full_frame() {
            return;
        }

        let to_screen = |x: f32, y: f32| rect.min + Vec2::new(x * rect.width(), y * rect.height());
        let c = self.config.clone();
        let crop = Rect::from_min_max(to_screen(c.x, c.y), to_screen(c.x + c.w, c.y + c.h));

        // Corner handles resize (opposite corner stays put); dragging inside moves.
        let mut handled = false;
        for (i, corner) in [crop.left_top(), crop.right_top(), crop.left_bottom(), crop.right_bottom()].into_iter().enumerate() {
            let h = ui.interact(Rect::from_center_size(corner, Vec2::splat(16.0)), ui.scope_id().with(("corner", i)), Sense::drag());
            if h.hovered() || h.dragged() {
                ui.ctx().set_cursor_icon(if i == 0 || i == 3 { egui::CursorIcon::ResizeNwSe } else { egui::CursorIcon::ResizeNeSw });
            }
            if h.dragged() {
                handled = true;
                if let Some(p) = h.interact_pointer_pos() {
                    let anchor = [crop.right_bottom(), crop.left_bottom(), crop.right_top(), crop.left_top()][i];
                    // Same normalized size on both axes keeps the source aspect ratio.
                    let nw = ((p.x - anchor.x).abs() / rect.width()).max((p.y - anchor.y).abs() / rect.height());
                    let nw = nw.clamp(0.125, 1.0);
                    let ax = (anchor.x - rect.min.x) / rect.width();
                    let ay = (anchor.y - rect.min.y) / rect.height();
                    self.config.w = nw;
                    self.config.h = nw;
                    self.config.x = if p.x < anchor.x { ax - nw } else { ax };
                    self.config.y = if p.y < anchor.y { ay - nw } else { ay };
                    self.config.clamp();
                    self.dirty = true;
                }
            }
        }
        if !handled && resp.dragged() {
            let d = resp.drag_delta();
            self.config.x += d.x / rect.width();
            self.config.y += d.y / rect.height();
            self.config.clamp();
            self.dirty = true;
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.config.set_zoom(self.config.zoom() * (1.0 + scroll * 0.002));
                self.dirty = true;
            }
        }

        // Dim everything outside the crop, then outline it.
        let c = &self.config;
        let crop = Rect::from_min_max(to_screen(c.x, c.y), to_screen(c.x + c.w, c.y + c.h));
        let shade = Color32::from_black_alpha(150);
        painter.rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.max.x, crop.min.y)), 0.0, shade);
        painter.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, crop.max.y), rect.max), 0.0, shade);
        painter.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, crop.min.y), Pos2::new(crop.min.x, crop.max.y)), 0.0, shade);
        painter.rect_filled(Rect::from_min_max(Pos2::new(crop.max.x, crop.min.y), Pos2::new(rect.max.x, crop.max.y)), 0.0, shade);
        painter.rect_stroke(crop, 0.0, Stroke::new(2.0, Color32::YELLOW), StrokeKind::Middle);
        for corner in [crop.left_top(), crop.right_top(), crop.left_bottom(), crop.right_bottom()] {
            painter.rect_filled(Rect::from_center_size(corner, Vec2::splat(10.0)), 2.0, Color32::YELLOW);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        self.sync_vcam_state();
        self.update_textures(ctx);
        if self.vcam_state != self.vcam.state() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        egui::Panel::top("controls").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Camera:");
                let current = self.config.camera_name.clone().unwrap_or_else(|| "(none)".into());
                let mut chosen = None;
                egui::ComboBox::from_id_salt("camera").selected_text(&current).show_ui(ui, |ui| {
                    for cam in &self.cameras {
                        if ui.selectable_label(cam.name == current, &cam.name).clicked() {
                            chosen = Some(cam.name.clone());
                        }
                    }
                });
                let running = self.vcam_state == vcam::State::Running;
                if let Some(name) = chosen.filter(|n| *n != current && !running) {
                    self.config.camera_name = Some(name.clone());
                    self.preview.switch(Some(name));
                    self.source_tex = None;
                    self.dirty = true;
                }

                ui.separator();
                let mut zoom = self.config.zoom();
                if ui.add(egui::Slider::new(&mut zoom, 1.0..=8.0).text("zoom").logarithmic(true)).changed() {
                    self.config.set_zoom(zoom);
                    self.dirty = true;
                }
                if ui.button("Reset").clicked() {
                    let name = self.config.camera_name.clone();
                    let (editing, rotate_180) = (self.config.editing, self.config.rotate_180);
                    self.config = CropConfig { camera_name: name, editing, rotate_180, ..Default::default() };
                    self.dirty = true;
                }

                ui.separator();
                if running {
                    if ui.button("Stop virtual camera").clicked() {
                        self.vcam.stop();
                    }
                    if ui
                        .checkbox(&mut self.config.rotate_180, "Rotate 180°")
                        .on_hover_text("Tick this if the virtual camera's picture is upside down.")
                        .changed()
                    {
                        self.dirty = true;
                    }
                    if ui
                        .checkbox(&mut self.config.editing, "Adjust crop")
                        .on_hover_text("Shows the whole picture so you can move the box. Zoom/Teams also see the whole picture until you untick this.")
                        .changed()
                    {
                        self.dirty = true;
                    }
                } else if ui.button("Start virtual camera").clicked() {
                    // The webcam can only feed one reader, so hand it to the virtual
                    // camera and preview through it instead.
                    self.preview.switch(Some(VCAM_NAME.to_string()));
                    self.source_tex = None;
                    self.vcam.start(self.physical_camera_link());
                }
            });
        });

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(self.preview.status());
                ui.separator();
                match &self.vcam_state {
                    vcam::State::Running => ui.colored_label(Color32::from_rgb(40, 160, 60), format!("Virtual camera \"{VCAM_NAME}\" is on")),
                    vcam::State::Failed(e) => ui.colored_label(Color32::RED, format!("Virtual camera failed: {e}")),
                    vcam::State::Stopped => ui.weak("Virtual camera off"),
                };
                ui.separator();
                ui.weak(&self.status);
            });
        });

        egui::CentralPanel::default().show(ui, |ui| {
            let aspect = self.source_tex.as_ref().map(|t| t.aspect_ratio()).unwrap_or(16.0 / 9.0);
            let avail = ui.available_size();
            let w = ((avail.x - 16.0) / 2.0).min((avail.y - 24.0) * aspect).max(64.0);
            let size = Vec2::new(w, w / aspect);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.label(if self.preview_is_full_frame() {
                        "Camera (drag the box, drag a corner, or scroll to zoom)"
                    } else {
                        "Virtual camera output (tick \"Adjust crop\" to move the box)"
                    });
                    self.source_view(ui, size);
                });
                ui.vertical(|ui| {
                    if !self.preview_is_full_frame() {
                        return;
                    }
                    ui.label("What Zoom / Teams will see");
                    match &self.output_tex {
                        Some(tex) => {
                            ui.image((tex.id(), size));
                        }
                        None => {
                            ui.allocate_exact_size(size, Sense::hover());
                        }
                    }
                });
            });
        });

        self.save_if_needed();
        if self.dirty {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }

    fn on_exit(&mut self) {
        self.config.editing = false;
        let _ = self.config.save();
    }
}

fn set_tex(ctx: &egui::Context, slot: &mut Option<TextureHandle>, name: &str, img: egui::ColorImage) {
    match slot {
        Some(t) => t.set(img, TextureOptions::LINEAR),
        None => *slot = Some(ctx.load_texture(name, img, TextureOptions::LINEAR)),
    }
}

fn bgra_to_rgba(bgra: &[u8]) -> Vec<u8> {
    let mut out = bgra.to_vec();
    for px in out.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    out
}

/// Enumerate cameras on a worker thread (Media Foundation wants multithreaded COM,
/// which the UI thread can't use).
fn list_cameras() -> Vec<CameraInfo> {
    std::thread::spawn(|| {
        let _ = capture::init_thread();
        capture::list_cameras().unwrap_or_default()
    })
    .join()
    .unwrap_or_default()
}
