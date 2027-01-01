//! Temporarily leave one monitor clear. Never change the registered work area.
use super::{App, State, F};
use crate::{app::Tick, views::topic, win};
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
pub const HOTKEY: i32 = 0x713;
#[derive(Default)]
pub struct Shortcut {
    wanted: bool,
    bound: Option<(u32, u16)>,
    pub unavailable: bool,
}
const DEFAULT: (u32, u16) = (MOD_CONTROL.0 | MOD_SHIFT.0, VK_SPACE.0);
fn base(k: u16) -> Option<String> {
    match k {
        0x30..=0x39 | 0x41..=0x5a => Some((k as u8 as char).to_string()),
        0x70..=0x7a => Some(format!("F{}", k - 0x70 + 1)),
        _ if k == VK_SPACE.0 => Some("Space".into()),
        _ => None,
    }
}
fn valid((m, k): (u32, u16)) -> bool {
    let allowed = MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0;
    m & !allowed == 0 && m & (MOD_CONTROL.0 | MOD_ALT.0) != 0 && base(k).is_some() && !(m & MOD_ALT.0 != 0 && k == VK_F4.0)
}
fn chosen(st: &State) -> (u32, u16) {
    st.cfg.tools.extras.shelf_key.filter(|p| valid(*p)).unwrap_or(DEFAULT)
}
impl State {
    pub fn shelf_label(&self) -> String {
        let (m, k) = chosen(self);
        let key = base(k).unwrap_or_default();
        let mut result = Vec::with_capacity(4);
        for (mask, s) in [(MOD_CONTROL, "Ctrl"), (MOD_ALT, "Alt"), (MOD_SHIFT, "Shift")] {
            if m & mask.0 != 0 {
                result.push(s);
            }
        }
        result.push(&key);
        result.join(" + ")
    }
}
#[test]
fn validate_shelf_binding() {
    assert!(valid(DEFAULT));
    assert!(valid((MOD_ALT.0 | MOD_CONTROL.0, VK_F.0)));
    assert!(!valid((MOD_SHIFT.0, VK_A.0)));
    assert!(!valid((MOD_ALT.0, VK_F4.0)));
    assert!(!valid((0xffff, 0xffff)));
}
pub struct Pass {
    monitor: isize,
    start: Instant,
    armed: bool,
    dragging: bool,
    foreground: isize,
}
impl Pass {
    fn finished(&mut self, down: bool, esc: bool, foreground: isize, elapsed: Duration) -> bool {
        if esc {
            return true;
        }
        // Don't steal the mouse-up that closes our menu, or show the bar mid-drag.
        if self.dragging {
            return !down;
        }
        if self.armed && down {
            self.dragging = true;
            return false;
        }
        if elapsed >= Duration::from_secs(8) {
            return true;
        }
        if !self.armed && !down && elapsed >= Duration::from_millis(75) {
            self.armed = true;
            self.foreground = foreground;
        }
        self.armed && self.foreground != 0 && foreground != 0 && self.foreground != foreground
    }
}
impl State {
    pub fn passing(&self, m: isize) -> bool {
        self.extra.more.pass.as_ref().is_some_and(|p| p.monitor == m)
    }
}
impl App {
    pub fn capture_shelf_key(&mut self, k: u16) {
        if k == VK_ESCAPE.0 {
            self.st.extra.more.recording_shelf = false;
            self.dirty |= topic::VIEW;
            return;
        }
        if base(k).is_none() {
            return;
        }
        let mut m = 0;
        for (key, mask) in [(VK_CONTROL, MOD_CONTROL), (VK_MENU, MOD_ALT), (VK_SHIFT, MOD_SHIFT)] {
            if win::held(key) {
                m |= mask.0;
            }
        }
        if valid((m, k)) {
            self.change_shelf_key(Some((m, k)));
        }
    }
    pub(super) fn change_shelf_key(&mut self, key: Option<(u32, u16)>) {
        let (m, k) = key.unwrap_or(DEFAULT);
        self.st.extra.more.recording_shelf = false;
        self.st.extra.more.shelf_conflict = false;
        self.dirty |= topic::VIEW;
        if chosen(&self.st) != (m, k) && !self.st.cfg.tools.extras.disable_shelf_key {
            unsafe {
                if RegisterHotKey(None, 0x715, HOT_KEY_MODIFIERS(m) | MOD_NOREPEAT, k.into()).is_err() {
                    self.st.extra.more.shelf_conflict = true;
                    return;
                }
                let _ = UnregisterHotKey(None, 0x715);
            }
        }
        self.set(move |c| c.tools.extras.shelf_key = key);
    }
    pub fn sync_pass(&mut self, host: isize) {
        let want = self.st.can_shelve() && !self.st.cfg.tools.extras.disable_shelf_key && !self.run.trial && !self.run.hands_off;
        let binding = want.then(|| chosen(&self.st));
        let key = &mut self.st.extra.more.shelf_key;
        if binding != key.bound {
            let h = Some(lunet_platform::util::hwnd(host));
            if key.bound.is_some() && !key.unavailable {
                unsafe {
                    let _ = UnregisterHotKey(h, super::SHELF_KEY);
                }
            }
            key.unavailable = binding.is_some_and(|(m, k)| unsafe { RegisterHotKey(h, super::SHELF_KEY, HOT_KEY_MODIFIERS(m) | MOD_NOREPEAT, k.into()) }.is_err());
            key.bound = binding;
        }
        let enabled = self.st.on(F::UnderBar) && !self.st.cfg.bar.continuous;
        let want = enabled && self.st.cfg.tools.extras.shortcut && !self.run.trial && !self.run.hands_off;
        let key = &mut self.st.extra.more.key;
        if want != key.wanted {
            let h = Some(lunet_platform::util::hwnd(host));
            if want {
                key.unavailable = unsafe { RegisterHotKey(h, HOTKEY, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, u32::from(VK_SPACE.0)) }.is_err();
            } else {
                if !key.unavailable {
                    unsafe {
                        let _ = UnregisterHotKey(h, HOTKEY);
                    }
                }
                key.unavailable = false;
            }
            key.wanted = want;
        }
        if self.st.extra.more.pass.as_ref().is_some_and(|p| !enabled || self.screen(p.monitor).is_none() || self.panel().is_some() || self.shown.menu.is_some()) {
            self.end_pass();
        }
    }
    fn end_pass(&mut self) {
        if self.st.extra.more.pass.take().is_some() {
            self.cancel(Tick::UnderBar);
            self.dirty |= topic::VIEW;
        }
    }
    pub fn start_pass(&mut self, m: isize) {
        if self.st.extra.more.pass.is_some() {
            self.end_pass();
            return;
        }
        if self.st.cfg.bar.continuous || !self.st.on(F::UnderBar) || self.run.hands_off || self.screen(m).is_none() {
            return;
        }
        self.close(false);
        self.st.extra.more.pass = Some(Pass { monitor: m, start: Instant::now(), armed: false, dragging: false, foreground: 0 });
        self.dirty |= topic::VIEW;
        self.after(Tick::UnderBar, 16);
        crate::uia::announce(self, lunet_core::i18n::tr("Click or drag once. Esc cancels."));
    }
    pub fn check_pass(&mut self) {
        let Some(p) = &mut self.st.extra.more.pass else { return };
        let down = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].into_iter().any(win::held);
        let fg = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as isize;
        if p.finished(down, win::held(VK_ESCAPE), fg, p.start.elapsed()) {
            self.end_pass()
        } else {
            self.after(Tick::UnderBar, 12);
        }
    }
}
#[test]
fn only_the_next_gesture_belongs_to_the_uncovered_window() {
    let new = || Pass { monitor: 1, start: Instant::now(), armed: false, dragging: false, foreground: 0 };
    let mut p = new();
    assert!(!p.finished(true, false, 1, Duration::ZERO));
    assert!(!p.finished(false, false, 2, Duration::from_millis(90)));
    assert!(!p.finished(true, false, 3, Duration::from_secs(1)));
    assert!(!p.finished(true, false, 3, Duration::from_secs(15)));
    assert!(p.finished(false, false, 3, Duration::from_secs(16)));
    assert!(new().finished(false, true, 1, Duration::ZERO));
    assert!(new().finished(false, false, 1, Duration::from_secs(9)));
    let mut p = new();
    assert!(!p.finished(false, false, 1, Duration::from_secs(1)));
    assert!(p.finished(false, false, 2, Duration::from_secs(2)));
}
