//! Crop a frame and scale it back up to an output size.
use crate::capture::Frame;
use crate::config::CropConfig;
use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

/// Reusable cropper: keeps its scratch buffers between frames.
pub struct Cropper {
    resizer: Resizer,
    out: Image<'static>,
}

impl Cropper {
    pub fn new(out_width: u32, out_height: u32) -> Self {
        Self { resizer: Resizer::new(), out: Image::new(out_width, out_height, PixelType::U8x4) }
    }

    /// Crop `src` to `cfg`'s rectangle and scale it to the output size. Returns BGRA.
    pub fn process(&mut self, src: &Frame, cfg: &CropConfig) -> &[u8] {
        let (x, y, w, h) = cfg.pixel_rect(src.width, src.height);
        let Ok(src_img) = ImageRef::new(src.width, src.height, &src.data, PixelType::U8x4) else {
            return self.out.buffer();
        };
        let opts = ResizeOptions::new()
            .crop(x as f64, y as f64, w as f64, h as f64)
            .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
        let _ = self.resizer.resize(&src_img, &mut self.out, &opts);
        self.out.buffer()
    }

    pub fn size(&self) -> (u32, u32) {
        (self.out.width(), self.out.height())
    }
}

/// Rotate a BGRA frame by 180° in place (reverse the pixel order).
pub fn rotate_180(frame: &mut Frame) {
    let px: &mut [[u8; 4]] = bytemuck_pixels(&mut frame.data);
    px.reverse();
}

fn bytemuck_pixels(data: &mut [u8]) -> &mut [[u8; 4]] {
    let (pre, px, post) = unsafe { data.align_to_mut::<[u8; 4]>() };
    debug_assert!(pre.is_empty() && post.is_empty());
    px
}

/// Convert top-down BGRA to NV12 (full Y plane, then interleaved U/V at half size).
/// `dst` must hold `w * h * 3 / 2` bytes; `w` and `h` must be even.
pub fn bgra_to_nv12(src: &[u8], w: usize, h: usize, dst: &mut [u8]) {
    let (y_plane, uv_plane) = dst.split_at_mut(w * h);
    for (yrow, srow) in y_plane.chunks_exact_mut(w).zip(src.chunks_exact(w * 4)) {
        for (yv, px) in yrow.iter_mut().zip(srow.chunks_exact(4)) {
            let (b, g, r) = (px[0] as i32, px[1] as i32, px[2] as i32);
            *yv = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
        }
    }
    for (cy, uvrow) in uv_plane.chunks_exact_mut(w).enumerate() {
        let r0 = &src[(cy * 2) * w * 4..][..w * 4];
        let r1 = &src[(cy * 2 + 1) * w * 4..][..w * 4];
        for cx in 0..w / 2 {
            let (mut b, mut g, mut r) = (0i32, 0i32, 0i32);
            for px in [&r0[cx * 8..cx * 8 + 4], &r0[cx * 8 + 4..cx * 8 + 8], &r1[cx * 8..cx * 8 + 4], &r1[cx * 8 + 4..cx * 8 + 8]] {
                b += px[0] as i32;
                g += px[1] as i32;
                r += px[2] as i32;
            }
            let (b, g, r) = (b / 4, g / 4, r / 4);
            uvrow[cx * 2] = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128).clamp(0, 255) as u8;
            uvrow[cx * 2 + 1] = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128).clamp(0, 255) as u8;
        }
    }
}

/// A synthetic BGRA frame (color grid + a moving bar) for testing without a camera.
pub fn test_pattern(width: u32, height: u32, frame_no: u64) -> Frame {
    let mut data = vec![0u8; (width * height * 4) as usize];
    let bar_x = (frame_no * 8 % width as u64) as u32;
    for y in 0..height {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            let cell = ((x / 120) + (y / 120)) % 2 == 0;
            let (b, g, r) = if x.abs_diff(bar_x) < 12 {
                (255, 255, 255)
            } else if cell {
                ((x * 255 / width) as u8, 80, (y * 255 / height) as u8)
            } else {
                (40, (x * 255 / width) as u8, 160)
            };
            data[i..i + 4].copy_from_slice(&[b, g, r, 255]);
        }
    }
    Frame { width, height, data }
}

/// NV12 (BT.601, limited range) to top-down BGRA. `pitch` is the row stride of
/// both planes; the UV plane starts right after `height` rows of Y.
pub fn nv12_to_bgra(src: &[u8], pitch: usize, width: usize, height: usize, dst: &mut [u8]) {
    let uv_plane = &src[pitch * height..];
    for y in 0..height {
        let yrow = &src[y * pitch..y * pitch + width];
        let uvrow = &uv_plane[(y / 2) * pitch..(y / 2) * pitch + width];
        let out = &mut dst[y * width * 4..(y + 1) * width * 4];
        for x in 0..width {
            let c = (yrow[x] as i32 - 16).max(0) * 298;
            let d = uvrow[x & !1] as i32 - 128;
            let e = uvrow[x | 1] as i32 - 128;
            let px = &mut out[x * 4..x * 4 + 4];
            px[0] = ((c + 516 * d + 128) >> 8).clamp(0, 255) as u8;
            px[1] = ((c - 100 * d - 208 * e + 128) >> 8).clamp(0, 255) as u8;
            px[2] = ((c + 409 * e + 128) >> 8).clamp(0, 255) as u8;
            px[3] = 255;
        }
    }
}
