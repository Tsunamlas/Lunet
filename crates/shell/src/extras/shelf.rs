//! Temporary local files, folders and plain text. No bytes are staged
//! in the clipboard, the clipboard history or the settings file.
use super::{act, App, Command, State, F};
use crate::{
    state::What,
    ui::*,
    views::{deck::Deck, topic},
};
use lunet_core::{i18n::tr, Rect};
use std::path::Path;
mod options;
pub use options::*;
mod operations;
pub use operations::*;

#[derive(Default)]
pub struct Shelf {
    entries: Vec<Entry>,
    pub expanded: bool,
    pub(super) others: std::collections::VecDeque<Shelf>,
    pub preview: Option<String>,
    pub started: Option<std::time::Instant>,
    pub dim: u8,
    pub frame: Option<(isize, Rect)>,
}

pub type Grip = (i8, i8);
pub fn grip(r: Rect, x: f32, y: f32) -> Option<Grip> {
    if !r.contains(x, y) {
        return None;
    }
    let (x, y) = (x - r.x, y - r.y);
    let edge = |p: f32, len: f32, d: f32| {
        if p < d {
            -1
        } else if p > len - d {
            1
        } else {
            0
        }
    };
    let corner = x.min(r.w - x).max(y.min(r.h - y)) < 18.;
    let d = if corner { 18. } else { 8. };
    let g = (edge(x, r.w, d), edge(y, r.h, d));
    (g != (0, 0) || (y < 43. && x >= 46. && x < r.w - 47.)).then_some(g)
}

pub fn fit(mut r: Rect, w: f32, h: f32) -> Rect {
    r.w = r.w.clamp(182f32.min(w), w);
    r.h = r.h.clamp(160f32.min(h), h);
    r.x = r.x.clamp(0., (w - r.w).max(0.));
    r.y = r.y.clamp(0., (h - r.h).max(0.));
    r
}
pub fn drag(mut r: Rect, g: Grip, dx: f32, dy: f32, w: f32, h: f32) -> Rect {
    if g == (0, 0) {
        return fit(r.offset(dx, dy), w, h);
    }
    if g.0 < 0 {
        let right = r.right();
        r.x = (r.x + dx).clamp(0., (right - 182.).max(0.));
        r.w = right - r.x;
    }
    if g.0 > 0 {
        r.w = (r.w + dx).min(w - r.x);
    }
    if g.1 < 0 {
        let bottom = r.bottom();
        r.y = (r.y + dy).clamp(0., (bottom - 160.).max(0.));
        r.h = bottom - r.y;
    }
    if g.1 > 0 {
        r.h = (r.h + dy).min(h - r.y);
    }
    fit(r, w, h)
}

#[test]
fn frame_tracks_all_edges_and_excludes_close_and_files() {
    let r = lunet_core::rect(140., 110., 380., 210.);
    assert_eq!(grip(r, 220., 136.), Some((0, 0)));
    assert_eq!(grip(r, 492., 140.), None);
    assert_eq!(grip(r, 216., 234.), None);
    for x in [-1i8, 0, 1] {
        for y in [-1i8, 0, 1] {
            if (x, y) == (0, 0) {
                continue;
            }
            let pos = |a: f32, b: f32, v: i8| match v {
                -1 => a + 5.,
                1 => b - 5.,
                _ => (a + b) * 0.5,
            };
            assert_eq!(grip(r, pos(r.x, r.right(), x), pos(r.y, r.bottom(), y)), Some((x, y)));
            let a = drag(r, (x, y), x as f32 * 45., y as f32 * 50., 900., 600.);
            assert_eq!(a.w, 380. + 45. * x.abs() as f32);
            assert_eq!(a.h, 210. + 50. * y.abs() as f32);
        }
    }
    let a = drag(r, (-1, -1), 900., 999., 900., 600.);
    assert_eq!((a.right(), a.bottom(), a.w, a.h), (520., 320., 182., 160.));
    assert_eq!(drag(r, (0, 0), -500., 900., 900., 600.).y, 390.);
}
struct Entry {
    path: String,
    selected: bool,
    missing: bool,
}

fn local(path: &str) -> bool {
    let b = path.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || !matches!(b[2], b'\\' | b'/') || path[2..].contains([':', '\0']) {
        return false;
    }
    let drive = windows::core::HSTRING::from(format!("{}:\\", b[0] as char));
    let kind = unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(&drive) };
    // Removable, fixed, optical or RAM drive. No mapped or UNC network paths.
    matches!(kind, 2 | 3 | 5 | 6) && Path::new(path).exists()
}
impl Shelf {
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn new_stack(&mut self) {
        if !self.entries.is_empty() && self.others.len() < 7 {
            let mut others = std::mem::take(&mut self.others);
            self.expanded = false;
            self.preview = None;
            let frame = self.frame;
            others.push_back(std::mem::take(self));
            self.others = others;
            self.frame = frame;
        }
    }
    pub fn next_stack(&mut self) {
        if let Some(next) = self.others.pop_front() {
            self.new_stack();
            let rest = std::mem::take(&mut self.others);
            *self = next;
            self.others = rest;
            self.expanded = false;
            self.check();
        }
    }
    pub fn clear(&mut self) {
        self.preview = None;
        self.expanded = false;
        self.entries.clear()
    }
    // NUL cannot occur in a Windows path. Never pass text keys to the filesystem.
    pub(crate) fn add_text(&mut self, text: String) -> bool {
        if text.trim().is_empty() || text.len() > 32768 || text.contains('\0') {
            return true;
        }
        let path = format!("\0{text}");
        if self.entries.iter().any(|e| e.path == path) {
            return false;
        }
        if self.len() >= 64 {
            return true;
        }
        self.entries.push(Entry { path, selected: false, missing: false });
        false
    }
    pub(crate) fn add(&mut self, files: Vec<String>) -> bool {
        let mut skipped = false;
        for path in files {
            if self.entries.iter().any(|e| e.path.eq_ignore_ascii_case(&path)) {
                continue;
            }
            if self.len() >= 64 || !local(&path) {
                skipped = true;
                continue;
            }
            self.entries.push(Entry { path, selected: false, missing: false });
        }
        skipped
    }
    fn payload(&mut self, one: Option<&str>) -> Vec<String> {
        let only = one.filter(|name| self.entries.iter().any(|e| e.path == *name && !e.selected));
        if one.is_some_and(|name| !self.entries.iter().any(|e| e.path == name)) {
            return vec![];
        }
        let any = self.entries.iter().any(|e| e.selected);
        self.entries
            .iter_mut()
            .filter_map(|e| {
                e.missing = !e.path.starts_with('\0') && !local(&e.path);
                if e.missing || !only.map_or(!any || e.selected, |name| e.path == name) {
                    None
                } else {
                    Some(e.path.clone())
                }
            })
            .collect()
    }
    pub fn select(&mut self, which: Option<String>) {
        let any = self.entries.iter().any(|e| e.selected);
        for e in &mut self.entries {
            if which.is_none() {
                e.selected = !any
            } else if which.as_ref() == Some(&e.path) {
                e.selected ^= true;
            }
        }
    }
    pub fn remove(&mut self, path: &str) {
        self.entries.retain(|e| e.path != path);
    }
    pub fn check(&mut self) {
        for e in &mut self.entries {
            e.missing = !e.path.starts_with('\0') && !local(&e.path);
        }
    }
}
impl State {
    pub fn can_shelve(&self) -> bool {
        self.on(F::FileShelf) && !self.private_mode()
    }
}
impl App {
    pub fn hide_shelf(&mut self) {
        if let Some(p) = self.shown.shelf.take() {
            self.st.extra.more.shelf.preview = None;
            if self.shown.panel.is_none() && self.shown.menu.is_none() && self.before() != 0 && self.screen(p.monitor).is_some_and(|s| s.input == lunet_platform::wins::foreground()) {
                lunet_platform::util::foreground(lunet_platform::util::hwnd(self.before()));
            }
            self.dirty |= topic::VIEW;
            crate::win::shelf_cursor(None);
        }
    }
    pub fn show_shelf(&mut self, monitor: isize, anchor: Option<Rect>) {
        use crate::overlay::Panel;
        if !self.st.can_shelve() || self.shown.shelf.is_some() {
            return;
        }
        if !self.st.extra.more.shelf_loaded {
            if self.st.shelf_on(STORE) && !self.run.trial && !self.run.hands_off {
                self.st.extra.more.shelf.load_saved();
            }
            self.st.extra.more.shelf_loaded = true;
        }
        let saved = self.st.cfg.tools.extras.shelf_frame.as_ref();
        let Some(screen) = saved.and_then(|(name, _)| self.screens.iter().find(|s| s.m.name == *name)).or_else(|| self.screen(monitor)).or_else(|| self.screens.first()) else { return };
        let id = screen.m.id;
        let from = anchor.filter(|_| id == monitor).unwrap_or_else(|| lunet_core::rect(screen.ctx.w * 0.5, screen.ctx.h * 0.5, 1., 1.));
        let frame = saved.map(|(_, v)| lunet_core::rect(v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32));
        let rect = frame.map(|r| (id, fit(r, screen.ctx.w, screen.ctx.h)));
        self.st.extra.more.shelf.check();
        self.st.extra.more.shelf.frame = self.st.extra.more.shelf.frame.filter(|(m, _)| *m == id).or(rect);
        self.shown.shelf = Some(Panel { what: What::Deck(Deck::Shelf), monitor: id, from });
        self.dirty |= topic::VIEW;
    }
    pub fn save_shelf_frame(&mut self) {
        let Some((id, r)) = self.st.extra.more.shelf.frame else { return };
        let Some(s) = self.screen(id) else { return };
        let name = s.m.name.clone();
        let bounds = [r.x, r.y, r.w, r.h].map(|x| x.round() as i32);
        self.set(move |c| c.tools.extras.shelf_frame = Some((name, bounds)));
    }
    pub(super) fn to_shelf(&mut self, id: u64, monitor: isize) {
        use lunet_core::stash::StashKind;
        let files = match self.st.stash.get(id).map(|v| &v.kind) {
            Some(StashKind::Image(p)) => vec![p.clone()],
            Some(StashKind::Files(paths)) => paths.clone(),
            Some(StashKind::Text(text)) => {
                self.shelve_text(text.clone());
                self.close(false);
                self.show_shelf(monitor, None);
                return;
            }
            _ => return,
        };
        self.shelve(files);
        self.close(false);
        self.show_shelf(monitor, None);
    }
    pub fn shelve_text(&mut self, text: String) {
        if self.st.can_shelve() {
            if self.st.extra.more.shelf.add_text(text) {
                self.say(tr("File shelf"), tr("Some items did not fit"));
            }
            self.shelf_changed(false);
        }
    }
    pub fn shelve(&mut self, files: Vec<String>) {
        if !self.st.can_shelve() {
            return;
        }
        let shelf = &mut self.st.extra.more.shelf;
        if shelf.add(files) {
            self.say(tr("File shelf"), tr("Some items did not fit"));
        }
        self.shelf_changed(false);
    }
    pub fn drag_shelf(&mut self, one: Option<&str>, scale: f32) {
        if !self.st.can_shelve() || self.run.hands_off {
            return;
        }
        let files = self.st.extra.more.shelf.payload(one);
        self.dirty |= topic::VIEW;
        if files.is_empty() {
            crate::win::capture(None);
            return;
        }
        use lunet_core::stash::{StashItem, StashKind};
        let kind = if files.iter().all(|p| p.starts_with('\0')) {
            StashKind::Text(files.iter().map(|s| &s[1..]).collect::<Vec<_>>().join("\r\n"))
        } else if files.iter().any(|p| p.starts_with('\0')) {
            // One OLE drag cannot deliver both as separate items. Let the user choose.
            self.st.extra.more.shelf.expanded = true;
            self.st.extra.more.shelf.entries.iter_mut().for_each(|e| e.selected = false);
            crate::win::capture(None);
            return;
        } else {
            StashKind::Files(files)
        };
        let item = StashItem { id: 0, at: 0, pinned: false, kind, picture: None };
        self.carry_item(&item, &item.kind, scale);
    }
    pub fn shelf_enabled(&mut self, on: bool) {
        if !on {
            self.save_contents();
            self.st.extra.more.shelf_loaded = false;
            self.st.extra.more.shelf = Shelf::default();
            self.hide_shelf();
        }
    }
}
pub fn grip_bar(ui: &Ui) {
    let a = ui.p.area();
    ui.p.fill(lunet_core::rect(a.cx() - 19., 10., 38., 3.5), 2., ui.c.dim.alpha(0.48));
}
pub fn stack(ui: &mut Ui) {
    let s = &ui.st.extra.more.shelf;
    let mut a = ui.p.area().inset(9., 7.);
    let mut top = a.cut_top(30.);
    ui.icon_button(top.cut_right(30.), g::CLOSE, tr("Close"), act(Command::HideShelf));
    if !s.entries.is_empty() && s.others.len() < 7 {
        ui.icon_button(top.cut_left(30.), g::ADD, tr("New stack"), act(Command::NewStack));
    }
    if !s.others.is_empty() {
        let mut next = top.center(54., 24.).offset(0., 3.);
        ui.spot(next, tr("Next"), 10., act(Command::NextStack)).tip = Some(tr("Next").into());
        ui.p.icon(g::RIGHT, next.cut_right(18.), 10., ui.c.dim);
        ui.center(&(s.others.len() + 1).to_string(), next, 12., 500, ui.c.dim);
    }
    let mut tag = a.cut_bottom(32.);
    let Some(e) = s.entries.last() else {
        ui.p.fill(a.inset(4., 3.), 14., ui.c.accent.alpha(0.07));
        ui.p.icon(g::DOWNLOAD, a, 32., ui.c.accent);
        ui.center(tr("Drop on the shelf"), tag, 12., 500, ui.c.dim);
        return;
    };
    let n = s.entries.iter().filter(|x| x.selected).count();
    let label = if n > 0 {
        format!("{} / {}", n, s.len())
    } else if s.len() > 1 {
        format!("{} · {}", tr("File shelf"), s.len())
    } else {
        title(&e.path).to_owned()
    };
    let w = (ui.p.measure(&label, 12.5, 500) + 42.).min(tag.w);
    tag = tag.center(w, 29.);
    ui.p.fill(tag, 14.5, ui.c.track);
    ui.spot(tag, &label, 14.5, act(Command::ExpandShelf)).tip = Some(tr("List").into());
    ui.p.icon(g::DOWN, tag.cut_right(26.), 11., ui.c.dim);
    tag.cut_left(10.);
    ui.center(&label, tag, 12.5, 500, ui.c.text);
    cards(ui, s, a);
    ui.spot(a, tr("Drag it anywhere"), 10., act(Command::Carry(None))).tip = Some(tr("Drag it anywhere").into());
}
pub fn inactive(ui: &mut Ui, i: usize) {
    let Some(s) = ui.st.extra.more.shelf.other(i) else { return };
    grip_bar(ui);
    let mut a = ui.p.area().inset(9., 7.);
    a.cut_top(30.);
    let tag = a.cut_bottom(32.);
    if let Some(e) = s.entries.last() {
        ui.center(title(&e.path), tag, 12., 500, ui.c.text);
    }
    cards(ui, s, a);
}
fn cards(ui: &Ui, s: &Shelf, a: Rect) {
    let n = s.entries.len().min(3);
    let t = s.anim();
    let area = a.inset(if n > 1 { 14. } else { 1. }, if n > 1 { 9. } else { 3. });
    for (i, e) in s.entries.iter().rev().take(n).enumerate().rev() {
        let (angle, x, y) = match i {
            2 => (0.085, 8., -4.),
            1 => (-0.078, -8., -4.),
            _ => (0., 0., 4.),
        };
        let r = area.inset(0., i as f32 * 1.5).offset(x * t, y * t + 6. * (1. - t));
        ui.p.tilted(r, angle * t, || {
            ui.p.fill(r, 10., ui.c.solid);
            ui.p.fill(r, 10., ui.c.track);
            card(ui, &e.path, r, false);
            ui.p.stroke(r, 10., 0.8, ui.c.line);
        });
    }
}
fn card(ui: &Ui, path: &str, r: Rect, large: bool) {
    use lunet_core::stash::{StashItem, StashKind};
    if let Some(t) = path.strip_prefix('\0') {
        let mut body = r.inset(10., 7.);
        let line = if large { 22. } else { 17. };
        for text in t.lines().take((body.h / line) as usize) {
            ui.text(text, body.cut_top(line), if large { 15. } else { 12. }, 400, ui.c.text);
        }
    } else if lunet_core::stash::is_picture(path) || Path::new(path).extension().is_some_and(|e|e.eq_ignore_ascii_case("mp4")) {
        let prefix = if large { crate::icons::BIG } else { "preview:" };
        if let Some(b) = ui.st.icon(&format!("{prefix}{path}")) {
            if large {
                ui.p.image_fit(&b, r, 1.);
            } else {
                ui.p.image(&b, r, 10., 1.);
            }
        } else {
            ui.p.icon(g::PICTURE, r, 26., ui.c.dim);
        }
    } else {
        let item = StashItem { id: 0, at: 0, pinned: false, kind: StashKind::Files(vec![path.into()]), picture: None };
        crate::views::clips::tile(ui, &item, r, 10.);
    }
}
pub fn preview(ui: &mut Ui) {
    let Some(path) = ui.st.extra.more.shelf.preview.as_ref() else { return };
    let mut a = ui.p.area().inset(12., 12.);
    let mut head = a.cut_top(36.);
    ui.icon_button(head.cut_right(32.), g::CLOSE, tr("Close"), act(Command::ExpandShelf));
    ui.text(title(path), head, 14., 600, ui.c.text);
    card(ui, path, a, true);
}
fn title(path: &str) -> &str {
    if let Some(text) = path.strip_prefix('\0') {
        return text.trim().lines().next().unwrap_or("");
    }
    Path::new(path).file_name().and_then(|x| x.to_str()).unwrap_or(path)
}
pub fn header(ui: &mut Ui, a: &mut Rect) {
    let area = ui.p.area();
    ui.icon_button(lunet_core::rect(12., 14., 30., 30.), g::DOWN, tr("File shelf"), act(Command::ExpandShelf));
    for (dx, dy) in [(15., 15.), (19., 15.), (15., 19.)] {
        ui.p.fill(lunet_core::rect(area.w - dx, area.h - dy, 2., 2.), 1., ui.c.dim);
    }
    let s = &ui.st.extra.more.shelf;
    let mut row = a.cut_top(40.).inset(0., 3.);
    if s.entries.is_empty() {
        ui.p.fill(row, 9., ui.c.accent.alpha(0.13));
        ui.center(tr("Drop on the shelf"), row, 13., 600, ui.c.accent);
    } else {
        let n = s.entries.iter().filter(|e| e.selected).count();
        ui.icon_button(row.cut_right(36.), g::CLOSE, tr("Clear"), act(Command::ClearShelf));
        row.cut_right(4.);
        let name = if n == 0 { tr("Select all") } else { tr("Clear selection") };
        let w = (ui.p.measure(name, 12.5, 500) + 26.).min(row.w * 0.48);
        ui.button(row.cut_right(w), None, name, Kind::Normal, act(Command::SelectShelf));
        row.cut_right(6.);
        let label = format!("{} · {}", tr("Drag it anywhere"), if n == 0 { s.len() } else { n });
        ui.button(row, None, &label, Kind::Primary, act(Command::Carry(None))).tip = Some(tr("Drag it anywhere").into());
    }
}
pub fn rows(ui: &mut Ui, mut a: Rect) {
    if !ui.st.can_shelve() {
        return;
    }
    for entry in &ui.st.extra.more.shelf.entries {
        let mut r = a.cut_top(48.).inset(0., 2.);
        ui.icon_button(r.cut_right(32.).center(28., 28.), g::CLOSE, tr("Remove"), act(Command::RemoveShelf(entry.path.clone())));
        r.cut_right(4.);
        let path = Path::new(&entry.path);
        let name = title(&entry.path);
        let detail = if entry.path.starts_with('\0') {
            tr("Text")
        } else if entry.missing {
            tr("The file was moved or deleted")
        } else {
            path.parent().and_then(|x| x.to_str()).unwrap_or("")
        };
        if entry.selected {
            ui.p.fill(r, 9., ui.c.accent.alpha(0.14));
        }
        let spot = ui.spot(r, name, 9., act(Command::Carry(Some(entry.path.clone()))));
        spot.role = Role::Toggle(entry.selected);
        spot.tip = Some(entry.path.trim_start_matches('\0').into());
        ui.p.icon(if entry.selected { g::CHECK } else { g::FILE }, r.cut_left(36.), 16., if entry.selected { ui.c.accent } else { ui.c.dim });
        ui.text(name, r.cut_top(24.), 13., 500, ui.c.text);
        ui.text(detail, r, 11.5, 400, ui.c.dim);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switch_stacks_without_losing_entries_or_leaving_empty_stacks() {
        let mut s = Shelf::default();
        for n in 0..8 {
            s.add_text(n.to_string());
            s.new_stack();
        }
        assert_eq!(s.others.len(), 7);
        for n in 0..8 {
            s.next_stack();
            assert_eq!(title(&s.entries[0].path), n.to_string());
        }
        s.clear();
        s.next_stack();
        assert_eq!(s.others.len(), 6);
    }
    #[test]
    fn shelf_text_is_distinct_from_local_paths() {
        let mut s = Shelf::default();
        assert!(!s.add_text("https://example.org".into()));
        assert!(!s.add_text("https://example.org".into()));
        assert!(s.add_text("x".repeat(32769)));
        s.check();
        assert_eq!(s.payload(None), ["\0https://example.org"]);
        assert!(!s.add(vec![env!("CARGO_MANIFEST_DIR").into()]));
        assert_eq!(s.len(), 2);
    }
    #[test]
    fn multi_folder_batch_ignores_missing_and_clear_preserves_originals() {
        let one = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let two = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml").to_string_lossy().into_owned();
        let mut s = Shelf::default();
        assert!(s.add(vec![one.clone(), two.clone(), one.clone(), r"\\server\share\x".into()]));
        assert_eq!(s.payload(None), [one.clone(), two.clone()]);
        s.select(Some(one.clone()));
        assert_eq!(s.payload(None), [one.clone()]);
        assert_eq!(s.payload(Some(&two)), [two.clone()]);
        s.select(None);
        assert!(s.entries.iter().all(|e| !e.selected));
        s.select(None);
        assert!(s.entries.iter().all(|e| e.selected));
        s.select(Some(two.clone()));
        s.entries[0].path = Path::new(&one).with_extension("lunet-test-missing").to_string_lossy().into_owned();
        assert!(s.payload(None).is_empty() && s.entries[0].missing);
        s.clear();
        assert!(Path::new(&two).is_file() && Path::new(&one).is_file());
    }
}
