//! Per-app space for floating bars. Never change the display work area
//! for an allowlist. Keep windows maximised and their restore bounds intact.
use super::*;
use crate::util::Monitor;

#[derive(Clone, Copy)]
struct Fit {
    pid: u32,
    before: RECT,
    frame: RECT,
    placed: RECT,
    sent: Instant,
    attempts: u8,
    confirmed: bool,
}

#[derive(Default)]
pub struct Insets {
    adjusted: HashMap<isize, Fit>,
    repaired: HashMap<isize, (u32, RECT)>,
    strip: Option<(bool, i32)>,
    release: Option<Release>,
}

type Work = (i32, i32, i32, i32);
struct Release {
    work: Work,
    top: bool,
    started: Instant,
    windows: Vec<(isize, u32, RECT)>,
}

// Explorer broadcasts a work-area change, but some custom maximised windows
// ignore it. Move only frames still at our old edge, by the actual change in
// rcWork. Preserve invisible resize borders and any space owned by other bars.
fn released_bounds(outer: RECT, old: Work, new: Work, top: bool) -> Option<RECT> {
    if old.0 != new.0 || old.2 != new.2 || (if top { new.1 >= old.1 } else { new.3 <= old.3 }) {
        return None;
    }
    let r = RECT { top: outer.top + (new.1 - old.1), bottom: outer.bottom + (new.3 - old.3), ..outer };
    (r.bottom - r.top >= 100).then_some(r)
}

fn repaint(h: HWND) {
    // Queue a paint for child renderers too. Do not block on another app's UI.
    unsafe { let _ = RedrawWindow(Some(h), None, None, RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN); }
}

fn bounds(h: HWND) -> Option<RECT> {
    let mut outer = RECT::default();
    unsafe { GetWindowRect(h, &mut outer).ok()?; }
    Some(outer)
}

fn resize_without_focus(h: HWND, r: RECT, retry: bool) -> bool {
    // A maximised Chromium window clamps the proposed size back to rcWork
    // in WM_WINDOWPOSCHANGING. Still deliver the final WM_WINDOWPOSCHANGED
    // and WM_SIZE so the renderer lays out the whole client at the new size.
    let mut flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS | SWP_FRAMECHANGED | SWP_NOCOPYBITS;
    if retry || class(h).starts_with("Chrome_WidgetWin_") {
        flags |= SWP_NOSENDCHANGING;
    }
    unsafe {
        SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, flags).is_ok()
    }
}

fn visible_bounds(h: HWND) -> Option<RECT> {
    let mut frame = RECT::default();
    let mut client = RECT::default();
    let mut origin = POINT::default();
    unsafe {
        DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut frame as *mut _ as _, size_of::<RECT>() as u32).ok()?;
        GetClientRect(h, &mut client).ok()?;
        if !ClientToScreen(h, &mut origin).as_bool() { return None; }
    }
    if frame.bottom <= frame.top || client.bottom <= client.top { return None; }
    frame.top = frame.top.min(origin.y + client.top);
    frame.bottom = frame.bottom.max(origin.y + client.bottom);
    Some(frame)
}

fn clear_at(frame: RECT, top: bool, limit: i32) -> bool {
    if top { frame.top >= limit } else { frame.bottom <= limit }
}

// Work with *visible* frame bounds. A maximised window's resize border
// often extends several physical pixels outside the monitor.
fn fit_rect(mut outer: RECT, frame: RECT, top: bool, limit: i32) -> Option<RECT> {
    if top {
        if frame.top >= limit { return None; }
        outer.top += limit - frame.top;
    } else {
        if frame.bottom <= limit { return None; }
        outer.bottom -= frame.bottom - limit;
    }
    (outer.bottom - outer.top >= 100 && outer.right > outer.left).then_some(outer)
}

/// Only correct a maximised window still covering our confirmed AppBar
/// reservation. Do not resize a normal window, or borrow another bar's area.
fn reserved_fit(outer: RECT, frame: RECT, work: Work, top: bool, limit: i32) -> Option<RECT> {
    let edge = if top { work.1 } else { work.3 };
    let at = if top { frame.top } else { frame.bottom };
    if edge != limit || at.abs_diff(edge) <= 2 || frame.left > work.0 + 2 || frame.right < work.2 - 2 {
        return None;
    }
    fit_rect(outer, frame, top, limit)
}

#[test]
fn cold_launch_repairs_only_confirmed_reservations_at_physical_edges() {
    let frame = RECT { left: -1920, top: 0, right: 0, bottom: 1080 };
    let outer = RECT { left: -1928, top: -8, right: 8, bottom: 1088 };
    let work = (-1920, 0, 0, 1020);
    assert_eq!(reserved_fit(outer, frame, work, false, 1020), Some(RECT { bottom: 1028, ..outer }));
    assert_eq!(reserved_fit(outer, frame, (-1920, 60, 0, 1080), true, 60), Some(RECT { top: 52, ..outer }));
    assert!(reserved_fit(outer, frame, work, false, 1032).is_none());
    assert!(reserved_fit(outer, RECT { bottom: 1021, ..frame }, work, false, 1020).is_none());
    assert!(reserved_fit(outer, RECT { right: -960, ..frame }, work, false, 1020).is_none());
}

fn restore(id: isize, fit: Fit) {
    let h = hwnd(id);
    // A quick toggle can precede delivery of the first asynchronous resize.
    // Queue the undo behind it even if the window hasn't moved yet.
    if app_pid(h) == fit.pid && maximized(id) && !minimized(id) &&
        bounds(h).is_some_and(|r| r == fit.placed || (!fit.confirmed && r == fit.before)) && fullscreen(id).is_none() {
        if resize_without_focus(h, fit.before, fit.attempts > 1) { repaint(h); }
    }
}

impl Insets {
    pub fn clear(&mut self) {
        for (id, fit) in self.adjusted.drain() { restore(id, fit); }
    }

    pub fn pending(&self) -> bool {
        self.release.as_ref().is_some_and(|r| r.started.elapsed() < Duration::from_millis(400)) ||
            self.adjusted.values().any(|f| !f.confirmed && f.sent.elapsed() < Duration::from_millis(350))
    }

    /// Capture the previous work edge before queuing ABM_REMOVE or ABM_SETPOS.
    pub fn changing_strip(&mut self, m: &Monitor, next: Option<(bool, i32)>, wins: &[Win]) {
        if self.strip != next { self.repaired.clear(); }
        let Some((top, height)) = std::mem::replace(&mut self.strip, next) else { return; };
        if next.is_some_and(|(t, h)| t == top && h >= height) { return; }
        let Some(work) = crate::taskbar::work_area(m.id) else { return; };
        let edge = if top { work.1 } else { work.3 };
        if edge != (if top { m.y + height } else { m.y + m.h - height }) { return; }
        let windows: Vec<_> = wins.iter().filter_map(|w| {
            if w.monitor != m.id || w.minimized || w.pid == std::process::id() || !maximized(w.hwnd) { return None; }
            let h = hwnd(w.hwnd);
            let frame = visible_bounds(h)?;
            let at = if top { frame.top } else { frame.bottom };
            if at.abs_diff(edge) > 2 { return None; }
            Some((w.hwnd, w.pid, bounds(h)?))
        }).collect();
        if !windows.is_empty() {
            self.release = Some(Release { work, top, started: Instant::now(), windows });
        }
    }

    fn finish_release(&mut self, m: &Monitor, targets: &[&Win], top: bool, limit: i32) {
        let Some(release) = self.release.take() else { return; };
        let elapsed = release.started.elapsed();
        if elapsed >= Duration::from_secs(3) { return; }
        let Some(work) = crate::taskbar::work_area(m.id) else { return; };
        if elapsed < Duration::from_millis(125) || work == release.work {
            self.release = Some(release);
            return;
        }
        for (id, pid, old) in release.windows {
            let h = hwnd(id);
            if app_pid(h) != pid || !maximized(id) || minimized(id) || cloaked(h) || fullscreen(id).is_some()
                || unsafe { id_of(MonitorFromWindow(h, MONITOR_DEFAULTTONULL)) } != m.id { continue; }
            let Some(expanded) = released_bounds(old, release.work, work, release.top) else { continue; };
            let Some(current) = bounds(h) else { continue; };
            if current != old {
                if current == expanded { repaint(h); }
                continue;
            }
            let mut desired = expanded;
            // Switching All to Selected may keep this same window inset.
            // Store its full restore size even if no move is required now.
            if targets.iter().any(|w| w.hwnd == id && w.pid == pid) {
                let frame = RECT { left: work.0, top: work.1, right: work.2, bottom: work.3 };
                if let Some(placed) = fit_rect(expanded, frame, top, limit) {
                    desired = placed;
                    self.adjusted.insert(id, Fit { pid, before: expanded, frame, placed, sent: Instant::now(), attempts: 1, confirmed: current == placed });
                }
            }
            if current != desired && resize_without_focus(h, desired, true) { repaint(h); }
        }
    }

    // An asynchronous SetWindowPos success only means the work was queued.
    // Never put a solid band over the bottom of an unchanged window.
    pub fn clear_for_bar(id: isize, top: bool, limit: i32) -> bool {
        visible_bounds(hwnd(id)).is_some_and(|r| clear_at(r, top, limit))
    }

    pub fn repair_reserved(&mut self, m: &Monitor, work: Work, wins: &[Win]) {
        let Some((top, height)) = self.strip else { return; };
        let limit = if top { m.y + height } else { m.y + m.h - height };
        if (if top { work.1 } else { work.3 }) != limit { return; }
        let mut repaired = HashMap::new();
        for w in wins.iter().filter(|w| w.monitor == m.id && !w.minimized && w.pid != std::process::id()) {
            let id = w.hwnd;
            let h = hwnd(id);
            if !maximized(id) || minimized(id) { continue; }
            let Some(outer) = bounds(h) else { continue; };
            if clear_at(outer, top, limit) { continue; }
            let Some(frame) = visible_bounds(h) else { continue; };
            let Some(placed) = reserved_fit(outer, frame, work, top, limit) else { continue; };
            if app_pid(h) != w.pid || cloaked(h)
                || unsafe { id_of(MonitorFromWindow(h, MONITOR_DEFAULTTONULL)) } != m.id
                || fullscreen(id).is_some() { continue; }
            // Leave an app rejecting our asynchronous correction alone until
            // it changes size again. Never fight its renderer on every tick.
            let mark = (w.pid, outer);
            if self.repaired.get(&id) == Some(&mark) || resize_without_focus(h, placed, true) {
                repaired.insert(id, mark);
            }
        }
        self.repaired = repaired;
    }

    pub fn sync(&mut self, m: &Monitor, top: bool, height: i32, targets: &[&Win]) {
        let limit = if top { m.y + height } else { m.y + m.h - height };
        self.finish_release(m, targets, top, limit);
        self.adjusted.retain(|&id, fit| {
            if targets.iter().any(|w| w.hwnd == id && w.pid == fit.pid) { return true; }
            restore(id, *fit);
            false
        });
        for w in targets {
            let id = w.hwnd;
            let h = hwnd(id);
            if w.monitor != m.id || w.pid == std::process::id() || w.minimized || app_pid(h) != w.pid ||
                !maximized(id) || minimized(id) || fullscreen(id).is_some() || cloaked(h) {
                self.adjusted.remove(&id);
                continue;
            }
            let Some(outer) = bounds(h) else { continue; };
            let last = self.adjusted.get(&id).copied();
            // Calculate a changed bar height or edge from the original frame.
            // A settled window needs no extra DWM call or repositioning.
            if let Some(fit) = last.filter(|f| f.placed == outer) {
                let placed = fit_rect(fit.before, fit.frame, top, limit).unwrap_or(fit.before);
                if placed != outer {
                    if resize_without_focus(h, placed, fit.attempts > 1) {
                        self.adjusted.insert(id, Fit { placed, sent: Instant::now(), confirmed: false, ..fit });
                    }
                } else if !fit.confirmed && Self::clear_for_bar(id, top, limit) {
                    repaint(h);
                    self.adjusted.insert(id, Fit { confirmed: true, ..fit });
                }
                continue;
            }
            let Some(rect) = visible_bounds(h) else { continue; };
            let attempts = last.filter(|f| f.before == outer && f.sent.elapsed() < Duration::from_secs(2))
                .map_or(0, |f| f.attempts);
            if attempts >= 2 || last.is_some_and(|f| f.sent.elapsed() < Duration::from_millis(85)) {
                continue;
            }
            let Some(placed) = fit_rect(outer, rect, top, limit) else {
                self.adjusted.remove(&id);
                continue;
            };
            if resize_without_focus(h, placed, attempts > 0) {
                self.adjusted.insert(id, Fit { pid: w.pid, before: outer, frame: rect, placed, sent: Instant::now(), attempts: attempts + 1, confirmed: false });
            }
        }
    }
}

impl Drop for Insets {
    fn drop(&mut self) { self.clear(); }
}

#[test]
fn released_work_area_grows_only_at_the_former_edge() {
    let outer = RECT { left: -1928, top: -108, right: 8, bottom: 922 };
    let old = (-1920, -100, 0, 914);
    let full = (-1920, -100, 0, 980);
    assert_eq!(released_bounds(outer, old, full, false), Some(RECT { bottom: 988, ..outer }));
    assert_eq!(released_bounds(outer, old, (-1920, -100, 0, 960), false), Some(RECT { bottom: 968, ..outer }));
    // Also handle moving the reservation to the opposite side.
    let flipped = (-1920, -34, 0, 980);
    let shifted = RECT { top: -42, bottom: 988, ..outer };
    assert_eq!(released_bounds(outer, old, flipped, false), Some(shifted));
    assert_eq!(released_bounds(shifted, flipped, old, true), Some(outer));
    assert_eq!(released_bounds(outer, old, full, true), None);
    assert_eq!(released_bounds(outer, old, old, false), None);
    assert_eq!(released_bounds(outer, old, (0, -100, 1920, 980), false), None);
}

#[test]
fn visible_edges_are_adjusted_once_at_either_edge() {
    let f = RECT { left: -1920, top: -100, right: 0, bottom: 980 };
    let o = RECT { left: -1928, top: -108, right: 8, bottom: 988 };
    assert!(!clear_at(f, false, 914));
    assert!(clear_at(RECT {bottom: 914, ..f}, false, 914));
    assert!(!clear_at(f, true, -34));
    assert!(clear_at(RECT {top: -34, ..f}, true, -34));
    assert_eq!(fit_rect(o, f, false, 914), Some(RECT { bottom: 922, ..o }));
    assert_eq!(fit_rect(o, f, true, -34), Some(RECT { top: -42, ..o }));
    assert_eq!(fit_rect(o, RECT { bottom: 914, ..f }, false, 914), None);
    assert_eq!(fit_rect(o, RECT { top: -34, ..f }, true, -34), None);
    assert_eq!(fit_rect(o, f, true, 963), None);
}

// Run explicitly on an interactive desktop. A separate process owns two
// transparent, click-through, nonactivating test windows. No user window is used.
#[test]
#[ignore]
fn native_selected_app_keeps_its_restore_bounds_and_its_neighbour() {
    use std::{process::Command, thread::sleep};
    let wait = || sleep(Duration::from_millis(15));
    let var = "LUNET_INSET_PROBE";
    let parent = std::env::var(var).unwrap_or_else(|_| std::process::id().to_string());
    let title = |n| HSTRING::from(format!("Lunet native insets test {parent} {n}"));
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let m = crate::util::monitors().into_iter().find(|m| m.primary).unwrap();
        if std::env::var_os(var).is_some() {
            for n in 0..2 {
                let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED,
                    w!("STATIC"), &title(n), WS_OVERLAPPEDWINDOW | WS_MAXIMIZE, m.x + 90, m.y + 90, 360, 240,
                    None, None, None, None).unwrap();
                SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).unwrap();
                let _ = ShowWindow(h, SW_SHOWNA);
            }
            let start = Instant::now();
            let mut msg = MSG::default();
            while start.elapsed() < Duration::from_secs(10) {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&msg); }
                wait();
            }
            return;
        }
        struct Fixture(std::process::Child);
        impl Drop for Fixture {
            fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
        }
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        let fixture = Fixture(cmd.args(["--exact", "wins::insets::native_selected_app_keeps_its_restore_bounds_and_its_neighbour", "--ignored"])
            .env(var, &parent).spawn().unwrap());
        let window = |n| (0..150).find_map(|_| {
            wait();
            FindWindowW(w!("Static"), &title(n)).ok().filter(|h| pid(*h) == fixture.0.id() && IsWindowVisible(*h).as_bool())
        }).unwrap();
        let (a, b) = (window(0), window(1));
        let placement = || {
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            GetWindowPlacement(a, &mut p).unwrap();
            p.rcNormalPosition
        };
        let target = Win { hwnd: id(a), title: "probe".into(), aumid: String::new(), exe: "probe.exe".into(),
            pid: pid(a), minimized: false, monitor: m.id };
        let (original, neighbour, normal) = (bounds(a).unwrap(), bounds(b), placement());
        assert!(maximized(id(a)));
        let mut insets = Insets::default();
        for top in [false, true] {
            let rim = 160;
            insets.sync(&m, top, rim, &[&target]);
            for _ in 0..60 { wait(); if bounds(a) != Some(original) { break; } }
            let moved = bounds(a).unwrap();
            println!("top={top}: {original:?} -> {moved:?}");
            assert!(if top { moved.top > original.top } else { moved.bottom < original.bottom });
            assert!(maximized(id(a)));
            assert_eq!(normal, placement());
            assert_eq!(neighbour, bounds(b));
            insets.sync(&m, top, rim, &[&target]);
            wait();
            assert_eq!(bounds(a), Some(moved));
            // A smaller bar releases space immediately and the opposite
            // edge remains correct even without rebuilding the monitor.
            insets.sync(&m, top, rim - 30, &[&target]);
            for _ in 0..60 { wait(); if bounds(a) != Some(moved) { break; } }
            let smaller = bounds(a).unwrap();
            assert_eq!(smaller.bottom - smaller.top, moved.bottom - moved.top + 30);
            insets.sync(&m, !top, rim, &[&target]);
            for _ in 0..60 { wait(); if bounds(a) != Some(smaller) { break; } }
            let flipped = bounds(a).unwrap();
            assert_eq!(if top { flipped.top } else { flipped.bottom }, if top { original.top } else { original.bottom });
            assert!(if top { flipped.bottom < original.bottom } else { flipped.top > original.top });
            assert_eq!(neighbour, bounds(b));
            insets.clear();
            for _ in 0..60 { wait(); if bounds(a) == Some(original) { break; } }
            assert_eq!(bounds(a), Some(original));
            assert_eq!(normal, placement());
            assert_eq!(neighbour, bounds(b));
            // Simulate an app ignoring the shell's work-area change. The
            // test only resizes our own test window, never the real desktop.
            let mut old = crate::taskbar::work_area(m.id).unwrap();
            let mut stuck = original;
            if top { old.1 += 60; stuck.top += 60; } else { old.3 -= 60; stuck.bottom -= 60; }
            assert!(resize_without_focus(a, stuck, true));
            for _ in 0..60 { wait(); if bounds(a) == Some(stuck) { break; } }
            assert_eq!(bounds(a), Some(stuck));
            insets.release = Some(Release { work: old, top, started: Instant::now() - Duration::from_millis(200),
                windows: vec![(id(a), pid(a), stuck)] });
            insets.sync(&m, top, rim, &[]);
            for _ in 0..60 { wait(); if bounds(a) == Some(original) { break; } }
            assert_eq!(bounds(a), Some(original));
            assert_eq!(normal, placement());
            assert_eq!(neighbour, bounds(b));
        }
    }
}
