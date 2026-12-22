//! Print what a camera reports: native format, rotation attribute, buffer layout.
use shared::capture::{self, Camera};
fn main() -> windows::core::Result<()> {
    capture::init_thread()?;
    let name = std::env::args().nth(1);
    let mut cam = Camera::open(name.as_deref(), &[])?;
    let frame = loop {
        if let Some(f) = cam.read_frame()? { break f; }
    };
    if let Some(out) = std::env::args().nth(2) {
        let (w, h) = (frame.width as usize, frame.height as usize);
        let mut bmp = Vec::new();
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&((54 + w * h * 4) as u32).to_le_bytes());
        bmp.extend_from_slice(&[0; 4]);
        bmp.extend_from_slice(&54u32.to_le_bytes());
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&(w as i32).to_le_bytes());
        bmp.extend_from_slice(&(-(h as i32)).to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&32u16.to_le_bytes());
        bmp.extend_from_slice(&[0; 24]);
        bmp.extend_from_slice(&frame.data);
        std::fs::write(&out, bmp).unwrap();
        println!("saved {out}");
    }
    println!("{}: {}x{} @ {:.0} fps, native {}, rotation attribute {:?}, {}", cam.info.name, cam.width, cam.height, cam.fps, cam.native_format, cam.rotation, cam.buffer_info);
    Ok(())
}
