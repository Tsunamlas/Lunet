//! The desktop picture: which it is, what it looks like, and changing it.
use crate::image::{self, Pixels};
use crate::util::take;
use windows::core::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

fn desktop() -> Result<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

/// The picture shown at a point of the desktop, or a plain colour if there is none.
pub enum Picture {
    File(String),
    Colour(u8, u8, u8),
}
pub fn current(x: i32, y: i32) -> Picture {
    let read = || -> Result<Picture> {
        unsafe {
            let d = desktop()?;
            let mut path = String::new();
            for i in 0..d.GetMonitorDevicePathCount()? {
                let m = d.GetMonitorDevicePathAt(i)?;
                let r: RECT = d.GetMonitorRECT(PCWSTR(m.0)).unwrap_or_default();
                let here = x >= r.left && x < r.right && y >= r.top && y < r.bottom;
                let p = if here { d.GetWallpaper(PCWSTR(m.0)).map(take).unwrap_or_default() } else { String::new() };
                CoTaskMemFree(Some(m.0 as _));
                if here {
                    path = p;
                    break;
                }
            }
            if path.is_empty() {
                path = d.GetWallpaper(PCWSTR::null()).map(take).unwrap_or_default();
            }
            if !path.is_empty() && std::path::Path::new(&path).is_file() {
                return Ok(Picture::File(path));
            }
            // Live wallpapers leave a copy of a frame here, and so does Windows itself.
            if let Some(a) = std::env::var_os("APPDATA") {
                let p = std::path::Path::new(&a).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
                if !path.is_empty() && p.is_file() {
                    return Ok(Picture::File(p.to_string_lossy().into_owned()));
                }
            }
            let c = d.GetBackgroundColor()?.0;
            Ok(Picture::Colour(c as u8, (c >> 8) as u8, (c >> 16) as u8))
        }
    };
    read().unwrap_or(Picture::Colour(20, 22, 30))
}

/// The desktop at `w`×`h`, cropped the way Windows fills the screen.
pub fn pixels(p: &Picture, w: u32, h: u32) -> Pixels {
    let plain = |r: u8, g: u8, b: u8| Pixels { w, h, bgra: [b, g, r, 255].repeat((w * h) as usize) };
    match p {
        Picture::Colour(r, g, b) => plain(*r, *g, *b),
        Picture::File(f) => match image::load_for_fill(f, w, h) {
            Ok(i) if (i.w, i.h) == (w, h) => i,
            Ok(i) => crop(&i, w, h),
            Err(_) => plain(20, 22, 30),
        },
    }
}
fn crop(i: &Pixels, w: u32, h: u32) -> Pixels {
    if (i.w, i.h) == (w, h) { return i.clone(); }
    // Fill with a centred crop. A pixel covers an area on shrink, two
    // neighbours on enlargement. Never sample a single corner of every block.
    let step = (i.w as f64 / w as f64).min(i.h as f64 / h as f64);
    let taps = |input: u32, output: u32| {
        let offset = (input as f64 - step * output as f64).max(0.) * 0.5;
        (0..output).map(|n| {
            let left = offset + n as f64 * step;
            if step <= 1. {
                let pos = (left + 0.5 * step - 0.5).clamp(0., (input - 1) as f64);
                let a = pos.floor() as u32;
                let b = (a + 1).min(input - 1);
                let weight = pos.fract() as f32;
                vec![(a,1. - weight),(b,weight)]
            } else {
                let right = left + step;
                (left.floor() as u32..(right.ceil() as u32).min(input)).map(|k| {
                    let weight = ((right.min(k as f64 + 1.) - left.max(k as f64)) / step) as f32;
                    (k,weight)
                }).collect()
            }
        }).collect::<Vec<_>>()
    };
    let cols = taps(i.w,w);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for rows in taps(i.h,h) {
        for col in &cols {
            let mut sum = [0f32; 4];
            for &(y, wy) in &rows {
                for &(x, wx) in col {
                    let at = ((y * i.w + x) * 4) as usize;
                    for (v, &src) in sum.iter_mut().zip(&i.bgra[at..at+4]) { *v += src as f32 * (wx * wy); }
                }
            }
            out.extend(sum.map(|v| v.round() as u8));
        }
    }
    Pixels { w, h, bgra: out }
}

#[test]
fn wallpaper_resampling_preserves_detail_without_stair_steps() {
    let ramp = Pixels { w: 2, h: 1, bgra: vec![0,0,0,255, 255,255,255,255] };
    let up = crop(&ramp, 4, 2);
    assert_eq!(up.bgra.as_chunks::<4>().0.iter().take(4).map(|p| p[0]).collect::<Vec<_>>(), [0,64,191,255]);
    let down = crop(&ramp, 1, 1);
    assert_eq!(down.bgra, [128,128,128,255]);
    let stripes = Pixels { w: 4, h: 2, bgra: ramp.bgra.repeat(4) };
    assert_eq!(crop(&stripes,2,1).bgra, [128,128,128,255].repeat(2));
    assert_eq!(crop(&stripes,4,2), stripes);
}

pub fn set(path: &str) -> bool {
    unsafe { desktop().and_then(|d| d.SetWallpaper(PCWSTR::null(), &HSTRING::from(path))).is_ok() }
}

/// Pictures to choose from: next to the current one, in Pictures\Wallpapers, and the ones that come with Windows.
pub fn choices(max: usize) -> Vec<String> {
    let mut dirs = vec![];
    if let Picture::File(f) = current(0, 0) {
        dirs.extend(std::path::Path::new(&f).parent().filter(|p| !p.ends_with("Themes")).map(|p| p.to_path_buf()));
    }
    if let Some(h) = std::env::var_os("USERPROFILE") {
        dirs.push(std::path::Path::new(&h).join(r"Pictures\Wallpapers"));
    }
    if let Some(w) = std::env::var_os("WINDIR") {
        let web = std::path::Path::new(&w).join(r"Web\Wallpaper");
        dirs.extend(std::fs::read_dir(web).into_iter().flatten().flatten().map(|d| d.path()));
    }
    let mut out: Vec<String> = vec![];
    for d in dirs {
        let mut v: Vec<_> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| ["jpg", "jpeg", "png", "bmp", "webp", "jxl"].contains(&e.to_string_lossy().to_lowercase().as_str())))
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        v.sort();
        for p in v {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out.truncate(max);
    out
}
