//! Named layouts store only app keys and relative positions. Imports can
//! never inject launch arguments, privileged flags or arbitrary executables.
use crate::app::{App, Tick};
use crate::state::Field;
use lunet_core::i18n::tr;
use lunet_core::tools::{Feature, LayoutEntry, Workspace};
use lunet_platform::{apps, util, wins};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

pub struct Pending {
    pub scene:bool,
    initial: BTreeSet<(isize,u32)>,
    deadline: Instant,
    entries: Vec<LayoutEntry>,
    taken: BTreeSet<isize>,
    skipped: usize,
}
impl App {
    pub fn capture_workspace(&mut self) {
        if !self.st.on(Feature::Spaces) {
            return;
        }
        let mut name: String = self.st.draft(Field::Workspace).trim().chars().take(42).collect();
        let st = &self.st;
        let displays = util::monitors();
        let windows: Vec<_> = st
            .wins
            .iter()
            .filter(|w| !w.minimized && w.pid != std::process::id())
            .filter_map(|w| {
                let app = st.owner.get(&w.hwnd)?.clone();
                let device = displays.iter().find(|m| m.id == w.monitor)?.name.clone();
                let bounds = wins::capture_window(w.hwnd)?;
                let maximized = unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(util::hwnd(w.hwnd)).as_bool() };
                Some(LayoutEntry { app, device, bounds, maximized })
            })
            .take(48)
            .collect();
        if windows.is_empty() {
            self.say(tr("Workspaces"), tr("No windows"));
            return;
        }
        if name.is_empty() {
            name = format!("{} {}", tr("Workspaces"), st.cfg.tools.spaces.len() + 1);
        }
        if st.cfg.tools.spaces.iter().any(|w|w.name.eq_ignore_ascii_case(&name)){
            self.say(tr("Workspaces"),tr("Choose another name"));return
        }
        self.set(|c| c.tools.spaces.insert(0, Workspace { name, windows }));
        self.st.drafts.remove(&Field::Workspace);
        self.set_field(None);
    }
    pub fn open_workspace(&mut self, i: usize) {
        if !self.st.on(Feature::Spaces) {
            return;
        }
        let Some(ws) = self.st.cfg.tools.spaces.get(i).cloned() else { return };
        self.close(false);
        self.windows();
        let mut launch = BTreeSet::new();
        let mut skipped = 0;
        let mut entries = Vec::new();
        for e in ws.windows {
            if !self.st.owner.values().any(|v| v == &e.app) {
                if self.st.app(&e.app).is_none() {
                    skipped += 1;
                    continue;
                }
                launch.insert(e.app.clone());
            }
            entries.push(e);
        }
        if !launch.is_empty() {
            util::thread("open workspace", move || {
                for app in launch {
                    apps::launch(&app, false);
                }
            });
        }
        self.cancel(Tick::Workspaces);
        let initial=self.st.wins.iter().map(|w|(w.hwnd,w.pid)).collect();
        self.st.extra.pending = Some(Pending { scene:false,initial,deadline: Instant::now() + Duration::from_secs(18), entries, taken: BTreeSet::new(), skipped });
        self.after(Tick::Workspaces, 50);
    }
    pub fn arrange_workspace(&mut self) {
        let Some(mut pending) = self.st.extra.pending.take() else { return };
        if !self.st.on(Feature::Spaces) {
            return;
        }
        self.windows();
        let monitors = util::monitors();
        let st = &self.st;
        let mut moved=Vec::new();
        pending.entries.retain(|e| {
            let Some(w) = st.wins.iter().find(|w| w.pid != std::process::id() && !pending.taken.contains(&w.hwnd) && st.owner.get(&w.hwnd) == Some(&e.app)) else { return true };
            let Some(m) = monitors.iter().find(|m| m.name == e.device).or_else(|| monitors.iter().find(|m| m.primary)) else { return true };
            let Some(l) = wins::workspace_landing(m, e.bounds, e.maximized) else { return true };
            if pending.scene && wins::fullscreen(w.hwnd).is_some(){pending.skipped+=1;return false}
            let before=if pending.scene && st.active_mode().is_some()&&pending.initial.contains(&(w.hwnd,w.pid)){
                crate::extras::mode::Moved::capture(w,&monitors,m,&l,e.maximized)
            }else{None};
            if wins::pid(util::hwnd(w.hwnd)) != w.pid || !wins::move_to(w.hwnd, &l) {
                return true;
            }
            pending.taken.insert(w.hwnd);
            if let Some(old)=before{moved.push(old);}
            false
        });
        self.st.extra.more.scene.moved.extend(moved);
        if !pending.entries.is_empty() && Instant::now() < pending.deadline {
            self.st.extra.pending = Some(pending);
            self.after(Tick::Workspaces, 450);
        } else if pending.skipped > 0 || !pending.entries.is_empty() {
            self.say(tr("Workspaces"), tr("Some windows could not be restored"));
        }
    }
}
