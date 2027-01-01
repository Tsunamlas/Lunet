//! Where pictures come from. A key is an app id, a path, or one of these prefixes.
use lunet_platform::image::Pixels;
use lunet_platform::{apps, image, wins};
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

/// Pixels of an app icon; depends on how fine the screens are.
pub static SIZE: AtomicI32 = AtomicI32::new(64);

/// Pictures that came with notifications.
pub const FACE: &str = "face:";

/// Pictures to look at closely: only a few of them are kept.
pub const BIG: &str = "big:";

fn preview(path: &str, edge: u32) -> Option<Pixels> {
    // Decode screenshot files straight to the requested thumbnail size.
    if std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("png") || e.eq_ignore_ascii_case("gif")) {
        if let Ok(bitmap) = image::load(path, edge) { return Some(bitmap); }
    }
    let b = apps::preview(path, i32::try_from(edge).ok()?)?;
    let long = b.w.max(b.h);
    if long <= edge { return Some(b); }
    Some(b.shrink((b.w * edge / long).max(1), (b.h * edge / long).max(1)))
}

fn transient(k: &str) -> bool {
    k.starts_with("tile:") || k.starts_with("preview:") || k.starts_with("wall:")
}

// Preserve the current view while painting. Active large previews have
// their own budget in App::thin_out and are never discarded here.
pub fn compact(st: &crate::state::State, idle: bool) {
    use std::time::{Duration, Instant};
    let mut images = st.icons.borrow_mut();
    let sticky = |key: &str| key.starts_with("tray:") || key.starts_with(BIG)
        || st.tasks.iter().any(|task| task.id == key);
    if idle {
        images.retain(|k,v| sticky(k) || (!transient(k) && v.is_some()));
    }
    let max_bytes = if idle { 1024 * 1024 } else { 6 * 1024 * 1024 };
    let max_count = if idle { 72 } else { 320 };
    let mut used = images.values().flatten().map(|b| b.bgra.capacity()).sum::<usize>();
    if used <= max_bytes && images.len() <= max_count { return; }
    let now = Instant::now();
    let mut candidates: Vec<_> = images.iter().filter_map(|(key, v)| {
        let bitmap = v.as_ref()?;
        let last = bitmap.last_used.get();
        if sticky(key) || (!idle && now.saturating_duration_since(last) < Duration::from_millis(1500)) { return None; }
        Some((last, key.clone(), bitmap.bgra.capacity()))
    }).collect();
    candidates.sort_unstable_by_key(|e| e.0);
    for (_, key, bytes) in candidates {
        if used <= max_bytes && images.len() <= max_count { break; }
        images.remove(&key);
        used = used.saturating_sub(bytes);
    }
    if idle && images.capacity() > 256 && images.len() * 3 < images.capacity() {
        images.shrink_to_fit();
    }
}

/// Slow; runs on a worker thread. `window` is one of the app's, if it has any.
pub fn load(key: &str, window: Option<isize>) -> Option<Pixels> {
    if let Some(p) = key.strip_prefix("tile:") {
        return preview(p, 96);
    }
    if let Some(p) = key.strip_prefix("preview:") {
        return preview(p, 256);
    }
    if let Some(p) = key.strip_prefix(BIG) {
        return image::load(p, crate::jobs::BIG).ok().or_else(|| apps::preview(p, 256));
    }
    if let Some(p) = key.strip_prefix("wall:") {
        return image::load(p, 280).ok();
    }
    if let Some(p) = key.strip_prefix(FACE) {
        return image::load(p, 128).ok();
    }
    if key.starts_with("tray:") || key.is_empty() {
        return None;
    }
    let ext = std::path::Path::new(key).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    // An icon chosen by the user.
    if key.contains(":\\") && ["png", "jpg", "jpeg", "ico", "webp", "bmp"].contains(&ext.as_str()) {
        return image::load(key, 96).ok();
    }
    // Without an icon in the program Windows would only give a blank one.
    let own = window.filter(|_| ext == "exe" && !apps::has_icon(key)).and_then(wins::icon);
    own.or_else(|| apps::icon(key, SIZE.load(Relaxed))).or_else(|| apps::sender_icon(key))
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    use lunet_compose::Bitmap;
    use std::time::{Duration, Instant};

    #[test]
    fn budgets_evict_cold_images_keep_recent_and_drop_closed_tiles() {
        let look = lunet_platform::util::SystemLook { dark:true, transparency:true, animations:true, h24:true, language:"uk", accent:None };
        let st = crate::state::State::new(Default::default(), look);
        for i in 0..64 {
            let b = Bitmap::new(256, 256, vec![0; 256 * 256 * 4]);
            b.last_used.set(Instant::now() - Duration::from_secs(5));
            st.icons.borrow_mut().insert(format!("preview:{i}"), Some(b));
        }
        st.icons.borrow_mut().insert("tile:loading".into(), None);
        st.icons.borrow_mut().insert("tray:0".into(), Some(Bitmap::new(2,2,vec![0;16])));
        let _ = st.icon("preview:1");
        compact(&st, false);
        assert!(crate::diagnostics::bitmap_bytes(&st) <= 6 * 1024 * 1024);
        assert!(st.icons.borrow().contains_key("preview:1"));
        assert!(st.icons.borrow().contains_key("tile:loading"));
        compact(&st, true);
        assert_eq!(st.icons.borrow().len(), 1);
        assert!(st.icons.borrow().contains_key("tray:0"));
    }
}


#[test]
fn gif_poster_skips_black_first_frame(){
    use windows::Win32::System::Com::*;
    unsafe{CoInitializeEx(None,COINIT_MULTITHREADED).ok().unwrap();}
    let mut b=b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\x00\x00".to_vec();
    for pixel in [0x44,0x4c]{
        b.extend_from_slice(b"\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02");
        b.extend_from_slice(&[pixel,1,0]);
    }
    b.push(0x3b);
    let file=std::env::temp_dir().join(format!("lunet-poster-{}.gif",std::process::id()));
    std::fs::write(&file,&b).unwrap();
    let thumb=preview(file.to_str().unwrap(),256).unwrap();
    std::fs::remove_file(file).unwrap();
    assert_eq!(thumb.bgra,[0,0,255,255]);
    assert_eq!(image::decode(&b,256).unwrap(),thumb);
    unsafe{CoUninitialize();}
}
