//! Pixel operations are local, bounded, and always write a new stash item.
use crate::image::{self, Pixels};
mod ocr;
pub use ocr::{recognize, Word};

const LIMIT: u64 = 32 * 1024 * 1024;
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Crop,
    Arrow,
    Highlight,
    Redact,
    Pencil,
}
#[derive(Clone, Debug)]
pub struct Mark {
    pub tool: Tool,
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub color: u32,
    pub stroke: Vec<[f32; 2]>,
}

impl Mark {
    pub fn new(tool: Tool, from: [f32; 2], to: [f32; 2], color: u32) -> Self {
        Self { tool, from, to, color, stroke: Vec::new() }
    }
}

pub fn load_full(path: &str) -> Option<Pixels> {
    let (w, h) = image::dimensions(path).ok()?;
    if u64::from(w) * u64::from(h) > LIMIT || w.max(h) > 32768 {
        return None;
    }
    image::load(path, 0).ok()
}
fn pixels(w: u32, h: u32) -> Option<Pixels> {
    let size = u64::from(w) * u64::from(h);
    if size == 0 || size > LIMIT || w.max(h) > 32768 {
        return None;
    }
    Some(Pixels { w, h, bgra: vec![0; size as usize * 4] })
}
pub fn join(paths: &[String], across: bool) -> Option<Pixels> {
    if !(2..=16).contains(&paths.len()) {
        return None;
    }
    let dims: Vec<_> = paths.iter().map(|s| image::dimensions(s).ok()).collect::<Option<_>>()?;
    let (mut w, mut h) = (0u32, 0u32);
    for &(x, y) in &dims {
        if across {
            w = w.checked_add(x)?;
            h = h.max(y);
        } else {
            h = h.checked_add(y)?;
            w = w.max(x);
        }
    }
    let mut result = pixels(w, h)?;
    let (mut x, mut y) = (0, 0);
    for (path, dim) in paths.iter().zip(dims) {
        let p = load_full(path)?;
        if dim != (p.w, p.h) {
            return None;
        }
        let pos = if across { (x, (h - p.h) / 2) } else { ((w - p.w) / 2, y) };
        copy(&p, &mut result, (0, 0), pos, (p.w, p.h));
        if across {
            x += p.w
        } else {
            y += p.h
        }
    }
    Some(result)
}
fn copy(src: &Pixels, out: &mut Pixels, (fx, fy): (u32, u32), (tx, ty): (u32, u32), (w, h): (u32, u32)) {
    for row in 0..h {
        let first = ((fy + row) * src.w + fx) as usize * 4;
        let dst = ((ty + row) * out.w + tx) as usize * 4;
        let n = w as usize * 4;
        out.bgra[dst..dst + n].copy_from_slice(&src.bgra[first..first + n]);
    }
}
fn ink(p: &mut Pixels, x: u32, y: u32, tool: Tool, color: u32) {
    let i = ((y * p.w + x) * 4) as usize;
    let px = &mut p.bgra[i..i + 4];
    let bgra = [color as u8, (color >> 8) as u8, (color >> 16) as u8, 255];
    if tool == Tool::Highlight {
        for (v, tint) in px.iter_mut().zip(bgra) {
            *v = ((*v as u16 * 5 + tint as u16 * 3) / 8) as u8;
        }
    } else {
        px.copy_from_slice(&bgra);
    }
}
pub fn arrow(from: [f32; 2], to: [f32; 2], width: f32) -> [[f32; 2]; 2] {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let len = dx.hypot(dy).max(1.);
    let s = (width * 4.5).min(len * 0.45) / len;
    [-1., 1.].map(|k| [to[0] - s * (dx + 0.58 * dy * k), to[1] - s * (dy - 0.58 * dx * k)])
}
fn line(p: &mut Pixels, a: [f32; 2], b: [f32; 2], width: f32, color: u32) {
    let n = (b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil().max(1.) as u32;
    let r = (width / 2.).round() as i32;
    for step in 0..=n {
        let t = step as f32 / n as f32;
        let (x, y) = ((a[0] + (b[0] - a[0]) * t).round() as i32, (a[1] + (b[1] - a[1]) * t).round() as i32);
        for dy in -r..=r {
            for dx in -r..=r {
                let (i, j) = ((x + dx) as u32, (y + dy) as u32);
                if i < p.w && j < p.h && dx * dx + dy * dy <= r * r {
                    ink(p, i, j, Tool::Arrow, color)
                }
            }
        }
    }
}
pub fn apply(p: &mut Pixels, m: &Mark) {
    let (pw, ph) = (p.w, p.h);
    let point = |z: [f32; 2]| [z[0].clamp(0., 1.) * pw as f32, z[1].clamp(0., 1.) * ph as f32];
    let (a, b) = (point(m.from), point(m.to));
    let (x, y) = (a[0].min(b[0]).floor() as u32, a[1].min(b[1]).floor() as u32);
    let (w, h) = ((a[0].max(b[0]).ceil() as u32).min(p.w) - x, (a[1].max(b[1]).ceil() as u32).min(p.h) - y);
    match m.tool {
        Tool::Crop => {
            if let Some(mut out) = pixels(w, h) {
                copy(p, &mut out, (x, y), (0, 0), (w, h));
                *p = out;
            }
        }
        Tool::Arrow => {
            let width = (p.w.max(p.h) as f32 / 290.).clamp(2., 28.);
            line(p, a, b, width, m.color);
            for tip in arrow(a, b, width) {
                line(p, b, tip, width, m.color);
            }
        }
        Tool::Pencil => {
            let mut last = a;
            let width = (pw.max(ph) as f32 / 490.).clamp(1.5, 16.);
            for pt in m.stroke.iter().copied().chain([m.to]) {
                let next = point(pt);
                line(p, last, next, width, m.color);
                last = next;
            }
        }
        tool => {
            for j in y..(y + h) {
                for i in x..(x + w) {
                    ink(p, i, j, tool, m.color);
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a local OCR language and a test image"]
    fn windows_reads_local_fixture_and_stitches_both_ways() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let path = std::env::var("LUNET_OCR_SAMPLE").unwrap();
        let p = load_full(&path).unwrap();
        let pair = [path.clone(), path.clone()];
        let v = join(&pair, false).unwrap();
        let h = join(&pair, true).unwrap();
        assert_eq!((h.w, h.h), (p.w * 2, p.h));
        assert_eq!((v.w, v.h), (p.w, p.h * 2));
        assert_eq!(&v.bgra[p.bgra.len()..], p.bgra);
        let text = recognize(&path, false).unwrap().into_iter().map(|w| w.text).collect::<Vec<_>>().join(" ");
        assert!(text.contains("7319"), "unexpected recognition result {text:?}");
    }
    #[test]
    fn backwards_crop_keeps_correct_rows_and_blackout_is_opaque() {
        let mut p = pixels(12, 8).unwrap();
        p.bgra.fill(220);
        apply(&mut p, &Mark::new(Tool::Redact, [1., 1.], [0.5, 0.], 0x101010));
        apply(&mut p, &Mark::new(Tool::Crop, [0.75, 0.75], [0.25, 0.25], 0));
        assert_eq!((p.w, p.h), (6, 4));
        for line in p.bgra.as_chunks::<24>().0 {
            assert_eq!(&line[..12], &[220; 12]);
            assert_eq!(&line[12..16], &[16, 16, 16, 255]);
        }
        apply(&mut p, &Mark::new(Tool::Arrow, [0., 0.], [1., 1.], 0xf45044));
        assert!(p.bgra.as_chunks::<4>().0.contains(&[68, 80, 244, 255]));
    }
    #[test]
    fn pencil_follows_all_points_and_keeps_color() {
        let mut p = pixels(64, 64).unwrap();
        let mut pen = Mark::new(Tool::Pencil, [0.25, 0.25], [0.75, 0.25], 0x123456);
        pen.stroke.push([0.5, 0.75]);
        apply(&mut p, &pen);
        let pixels = p.bgra.as_chunks::<4>().0;
        for at in [16 * 64 + 16, 48 * 64 + 32, 16 * 64 + 48] {
            assert_eq!(pixels[at], [0x56, 0x34, 0x12, 255]);
        }
        assert_eq!(pixels[16 * 64 + 32], [0; 4]);
    }
    #[test]
    fn image_limits_prevent_empty_and_oversized_outputs() {
        assert!(pixels(u32::MAX, u32::MAX).is_none());
        assert!(pixels(0, 9).is_none());
        assert!(join(&[], false).is_none());
    }
}
