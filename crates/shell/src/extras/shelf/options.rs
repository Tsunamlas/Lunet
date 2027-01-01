use super::*;
use lunet_platform::util;
use std::time::Instant;
pub const OPTIONS: [&str; 15] = [
    "Expand on drag",
    "Independent shelves",
    "Remember shelf contents",
    "Paste with Ctrl+V",
    "Preview with Space",
    "Copy, move and create shortcuts",
    "Hide when emptied",
    "Drop browser images",
    "Item context menu",
    "Stack animations",
    "Sort by file type",
    "Snap to screen edges",
    "Create ZIP archive",
    "Ctrl+wheel opacity",
    "Move between displays",
];
pub const EXPAND: usize = 0;
pub const MULTI: usize = 1;
pub const STORE: usize = 2;
pub const PASTE: usize = 3;
pub const PREVIEW: usize = 4;
pub const OPS: usize = 5;
pub const HIDE: usize = 6;
pub const BROWSER: usize = 7;
pub const MENU: usize = 8;
pub const ANIMATE: usize = 9;
pub const SORT: usize = 10;
pub const SNAP: usize = 11;
pub const ZIP: usize = 12;
pub const OPACITY: usize = 13;
pub const MONITORS: usize = 14;

pub fn enabled(set: &std::collections::BTreeSet<String>, i: usize) -> bool {
    set.contains(OPTIONS[i]) ^ !matches!(i, EXPAND | STORE | SORT | HIDE)
}
impl State {
    pub fn shelf_on(&self, i: usize) -> bool {
        enabled(&self.cfg.tools.extras.shelf_options, i)
    }
}

fn file() -> std::path::PathBuf {
    util::data_dir().join("shelves.json")
}
type Saved = Vec<Vec<String>>;
impl Shelf {
    pub fn activate(&mut self, index: usize) {
        if index >= self.others.len() {
            return;
        }
        let mut rest = std::mem::take(&mut self.others);
        std::mem::swap(self, &mut rest[index]);
        self.others = rest;
        self.preview = None;
    }
    pub fn other(&self, i: usize) -> Option<&Shelf> {
        self.others.get(i)
    }
    pub fn current(&self) -> Option<&str> {
        self.entries.iter().rev().find(|e| e.selected).or(self.entries.last()).map(|e| e.path.as_str())
    }
    fn snapshot(&self) -> Saved {
        std::iter::once(self).chain(&self.others).filter(|s| s.len() > 0).map(|s| s.entries.iter().map(|e| e.path.clone()).collect()).collect()
    }
    fn restore(&mut self, data: Saved) {
        for group in data.into_iter().take(8) {
            if self.len() != 0 {
                self.new_stack();
            }
            for path in group.into_iter().take(64) {
                if let Some(t) = path.strip_prefix('\0') {
                    self.add_text(t.into());
                } else {
                    self.add(vec![path]);
                }
            }
        }
        if !self.others.is_empty() {
            self.next_stack();
        }
    }
    pub fn load_saved(&mut self) {
        let path = file();
        if path.is_file() && std::fs::metadata(&path).is_ok_and(|m| m.len() <= 104857600) {
            if let Ok(data) = std::fs::read(&path) {
                if let Ok(groups) = serde_json::from_slice::<Saved>(&data) {
                    self.restore(groups);
                }
            }
        }
    }
    pub fn persist(&self) -> bool {
        lunet_core::store::save(&file(), &self.snapshot()).is_ok()
    }
    pub fn forget_saved() {
        let _ = std::fs::remove_file(file());
    }
    pub fn sort(&mut self) {
        self.entries.sort_by_cached_key(|e| if e.path.starts_with('\0') { String::new() } else { Path::new(&e.path).extension().unwrap_or_default().to_string_lossy().to_lowercase() });
    }
    pub fn anim(&self) -> f32 {
        let t = self.started.map_or(1., |at| (at.elapsed().as_secs_f32() / 0.24).min(1.));
        1. - (1. - t).powi(3)
    }
}

impl App {
    pub fn shelf_changed(&mut self, emptied: bool) {
        use crate::app::Tick;
        let sort = self.st.shelf_on(SORT);
        let animate = self.st.shelf_on(ANIMATE) && !self.st.reduced();
        let hide = emptied && self.st.shelf_on(HIDE);
        let shelf = &mut self.st.extra.more.shelf;
        shelf.preview = None;
        if sort {
            shelf.sort();
        }
        if hide && shelf.entries.is_empty() {
            shelf.next_stack();
            if let (Some(panel), Some((id, _))) = (&mut self.shown.shelf, shelf.frame) {
                panel.monitor = id;
            }
        }
        if hide && shelf.entries.is_empty() {
            self.hide_shelf();
        } else if animate {
            shelf.started = Some(Instant::now());
            self.after(Tick::ShelfMotion, 16);
        }
        if self.st.shelf_on(STORE) && !self.run.trial && !self.run.hands_off {
            self.after(Tick::ShelfSave, 400);
        }
        self.dirty |= topic::VIEW;
    }
    pub fn save_contents(&mut self) {
        if self.st.shelf_on(STORE) && self.st.extra.more.shelf_loaded && !self.run.trial && !self.run.hands_off && !self.st.extra.more.shelf.persist() {
            self.say(tr("File shelf"), tr("Error"));
        }
    }
    pub fn activate_stack(&mut self, index: usize) {
        self.st.extra.more.shelf.activate(index);
        self.st.extra.more.shelf.expanded = false;
        if let (Some(p), Some((id, _))) = (&mut self.shown.shelf, self.st.extra.more.shelf.frame) {
            p.monitor = id;
        }
        self.dirty |= topic::VIEW;
    }
    pub fn shelf_layout(&mut self) {
        if self.shown.shelf.is_none() || !self.st.shelf_on(MULTI) {
            return;
        }
        let Some(panel) = &self.shown.shelf else { return };
        let Some(sc) = self.screen(panel.monitor) else { return };
        let (w, h) = (sc.ctx.w, sc.ctx.h);
        let frame = sc.surface(crate::overlay::Slot::Shelf).map(|s| (sc.m.id, s.rect));
        let shelf = &mut self.st.extra.more.shelf;
        if shelf.frame.is_none() {
            shelf.frame = frame;
        }
        for (i, other) in shelf.others.iter_mut().enumerate() {
            if other.frame.is_none_or(|(id, _)| !self.screens.iter().any(|s| s.m.id == id)) {
                other.frame = Some((panel.monitor, fit(lunet_core::rect(16. + (i % 4) as f32 * 224., 16. + (i / 4) as f32 * 224., 212., 212.), w, h)));
                self.dirty |= topic::VIEW;
            }
        }
    }
}
pub fn snap(mut r: Rect, w: f32, h: f32) -> Rect {
    if r.x < 16. {
        r.x = 0.
    } else if w - r.right() < 16. {
        r.x = w - r.w;
    }
    if r.y < 16. {
        r.y = 0.
    } else if h - r.bottom() < 16. {
        r.y = h - r.h;
    }
    r
}
#[test]
fn independent_persistent_stacks() {
    let mut s = Shelf::default();
    s.add_text("first".into());
    s.new_stack();
    s.add_text("second".into());
    let mut restored = Shelf::default();
    restored.restore(s.snapshot());
    assert_eq!(restored.snapshot(), s.snapshot());
    restored.activate(0);
    assert_eq!(restored.current(), Some("\0first"));
    assert_eq!(snap(lunet_core::rect(8., 385., 200., 200.), 800., 600.).y, 400.);
    for i in 0..OPTIONS.len() {
        let mut set = std::collections::BTreeSet::new();
        let was = enabled(&set, i);
        set.insert(OPTIONS[i].into());
        assert_ne!(was, enabled(&set, i));
    }
}

#[test]
fn shelf_is_compact_by_default_and_sort_is_stable(){
    let set=Default::default();
    assert!(!enabled(&set,EXPAND));
    let mut shelf=Shelf::default();
    assert!(!shelf.expanded);
    for path in ["x.png","b.jpg","c.jpg"] {shelf.entries.push(Entry{path:path.into(),missing:false,selected:false});}
    shelf.sort();
    assert_eq!(shelf.entries.iter().map(|e|e.path.as_str()).collect::<Vec<_>>(),["b.jpg","c.jpg","x.png"]);
    assert!(!shelf.expanded);
}

#[test]
fn shelf_animation_and_empty_stack(){
    let mut s=Shelf::default();
    s.started=Some(Instant::now()-std::time::Duration::from_millis(120));
    assert!(s.anim()>0.8 && s.anim()<1.);
    s.started=Some(Instant::now()-std::time::Duration::from_millis(300));
    assert_eq!(s.anim(),1.);
    s.add_text("saved".into());
    s.new_stack();
    s.add_text("clear".into());
    s.clear();s.next_stack();
    assert_eq!(s.len(),1);
    s.clear();s.next_stack();
    assert_eq!(s.len(),0);
}
