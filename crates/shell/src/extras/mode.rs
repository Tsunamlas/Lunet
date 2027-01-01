//! Manual scenes layer over the live profile; leaving never writes an old
//! Config back over changes made in Settings during a session.
use super::{App, State, F};
use crate::{app::Tick, views::topic};
use lunet_core::i18n::tr;
use lunet_platform::{util, wins};
use windows::Win32::{
    Foundation::RECT,
    UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsZoomed},
};
pub fn modes() -> [&'static str; 3] {
    [tr("Work"), tr("Game"), tr("Streaming")]
}
#[derive(Default)]
pub struct Session {
    pub index: Option<usize>,
    pub editing: usize,
    pub list: Option<bool>,
    pub(crate) moved: Vec<Moved>,
    mixed: bool,
}
pub(crate) struct Moved {
    h: isize,
    pid: u32,
    was: String,
    old: [i32; 4],
    zoom: bool,
    minimized: bool,
    to: String,
    expected: [i32; 4],
    max: bool,
}
fn same_place(actual: [i32; 4], wanted: [i32; 4]) -> bool {
    actual.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 3)
}
impl Moved {
    pub(crate) fn capture(w: &wins::Win, monitors: &[util::Monitor], dest: &util::Monitor, landing: &wins::Landing, max: bool) -> Option<Self> {
        if w.pid == std::process::id() {
            return None;
        }
        let was = monitors.iter().find(|m| m.id == w.monitor)?.name.clone();
        let old = if w.minimized { [0; 4] } else { wins::capture_window(w.hwnd)? };
        let r = landing.seen;
        let expected = [r.x as i32, r.y as i32, r.w as i32, r.h as i32];
        Some(Self { h: w.hwnd, pid: w.pid, was, old, zoom: unsafe { IsZoomed(util::hwnd(w.hwnd)).as_bool() }, to: dest.name.clone(), expected, max, minimized: w.minimized })
    }
    fn restore(&self, monitors: &[util::Monitor]) {
        let h = util::hwnd(self.h);
        if wins::pid(h) != self.pid {
            return;
        }
        let Some(source) = monitors.iter().find(|m| m.name == self.was) else { return };
        let Some(dest) = monitors.iter().find(|m| m.name == self.to) else { return };
        let mut r = RECT::default();
        unsafe {
            if IsIconic(h).as_bool() || IsZoomed(h).as_bool() != self.max || GetWindowRect(h, &mut r).is_err() {
                return;
            }
        }
        if util::monitor_at(r.left + (r.right - r.left) / 2, r.top + (r.bottom - r.top) / 2) != dest.id {
            return;
        }
        if !self.max && !same_place([r.left, r.top, r.right - r.left, r.bottom - r.top], self.expected) {
            return;
        }
        if self.minimized {
            wins::minimize(self.h);
            return;
        }
        if let Some(l) = wins::workspace_landing(source, self.old, self.zoom) {
            wins::move_to(self.h, &l);
        }
    }
}
impl State {
    pub fn active_mode(&self) -> Option<&lunet_core::extras::Mode> {
        if !self.on(F::Scenes) {
            return None;
        }
        self.cfg.tools.extras.modes.get(self.extra.more.scene.index?)
    }
}
impl App {
    pub fn leave_mode(&mut self) {
        let session = &mut self.st.extra.more.scene;
        if session.index.take().is_none() {
            return;
        }
        let mixed = std::mem::take(&mut session.mixed);
        let moved = std::mem::take(&mut session.moved);
        if self.st.extra.pending.as_ref().is_some_and(|p| p.scene) {
            self.cancel(Tick::Workspaces);
            self.st.extra.pending = None;
        }
        if mixed {
            self.use_mix(None, true);
        }
        if !moved.is_empty() {
            let monitors = util::monitors();
            for w in moved {
                w.restore(&monitors)
            }
        }
        self.dirty |= topic::ALL;
    }
    pub(super) fn choose_mode(&mut self, i: Option<usize>) {
        if !self.st.on(F::Scenes) || self.run.hands_off {
            return;
        }
        self.leave_mode();
        let Some(i) = i.filter(|n| *n < 3) else { return };
        let options = &self.st.cfg.tools.extras.modes[i];
        let audio = (!options.mix.is_empty() && self.st.on(F::Mixes)).then(|| self.st.cfg.tools.extras.mixes.iter().position(|p| p.name == options.mix)).flatten();
        let layout = (!options.workspace.is_empty() && self.st.on(F::Spaces)).then(|| self.st.cfg.tools.spaces.iter().position(|w| w.name == options.workspace)).flatten();
        self.st.extra.more.scene.index = Some(i);
        self.st.extra.more.scene.editing = i;
        self.sync_privacy();
        if let Some(n) = audio {
            self.st.extra.more.scene.mixed = self.use_mix(Some(n), true);
        }
        if let Some(n) = layout {
            self.open_workspace(n);
            if let Some(p) = self.st.extra.pending.as_mut() {
                p.scene = true;
            }
        }
        self.dirty |= topic::ALL;
    }
}
#[test]
fn preserve_manually_repositioned_or_resized_windows() {
    let r = [0, 30, 900, 600];
    assert!(same_place([0, 31, 901, 600], r));
    assert!(!same_place([70, 30, 900, 600], r));
    assert!(!same_place([0, 30, 900, 700], r));
}
