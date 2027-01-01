//! What was copied: keeping it, choosing from it, putting it where the user was writing, and offering
//! a screenshot in the pill.
use crate::app::{file, App, Tick};
use crate::icons::BIG;
use crate::jobs::Copied;
use crate::overlay::Slot;
use crate::state::*;
use crate::surface::Place;
use crate::take::{self, Load};
use crate::ui::Ui;
use crate::views::{clips, topic};
use crate::win;
use lunet_compose::Bitmap;
use lunet_core::config::Island;
use lunet_core::edit::TextBox;
use lunet_core::i18n::tr;
use lunet_core::rect;
use lunet_core::stash::{is_shot, Picture, Sort, StashKind};
use lunet_platform::image::Pixels;
use lunet_platform::{apps, clipboard, keys, util, wins};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// On its way to where the user was writing.
pub struct Pasting {
    what: Option<StashKind>,
    to: isize,
    since: Instant,
    /// Since when that window has the keyboard.
    there: Option<Instant>,
}
/// On the pointer, on its way into another program.
pub struct Taking {
    id: u64,
    /// What hangs on the pointer, and how large.
    look: Rc<Bitmap>,
    pub size: (f32, f32),
    /// The picture itself, if it is one.
    face: Option<Rc<Bitmap>>,
    pub at: (i32, i32),
    when: Instant,
    /// How fast it goes to the right, in pixels a second, and how far it leans for that.
    speed: f32,
    lean: f32,
}
/// A picture that is about to fly into the pill, and from where.
pub struct Flight {
    pub picture: Rc<Bitmap>,
    pub at: (i32, i32),
    pub width: f32,
    /// It has not been seen yet.
    pub fresh: bool,
}
/// How long a screenshot stays after somebody looked at it, and after a drag that came to nothing.
const LINGER: Duration = Duration::from_millis(2500);
const AGAIN: Duration = Duration::from_secs(5);
/// The Snipping Tool tells about its screenshot too.
const SNIPPING: &str = "Microsoft.ScreenSketch_";
/// Cache only nearby full previews. A path can be backed by an uncompressed
/// bitmap much larger than the PNG, so use bytes, not an item count.
const LARGE_BYTES: usize = 4 * 1024 * 1024;

impl App {
    /// Something was copied somewhere.
    pub fn copied(&mut self, c: Copied) {
        // A code that was just offered is already there.
        if let (StashKind::Text(t), Some(code)) = (&c.kind, &self.st.code) {
            if *t == code.digits {
                return;
            }
        }
        if !self.st.cfg.feeds.clipboard {
            return;
        }
        let shot = c.picture.is_some_and(|p| p.shot);
        // Its editor copies after every stroke. Only the last version is worth keeping.
        let front = wins::foreground();
        let editing = shot && self.st.wins.iter().any(|w| w.hwnd == front && is_shot(&w.exe, None));
        if let Some(old) = self.sketch.take().filter(|_| editing) {
            if self.st.stash.items.first().is_some_and(|i| i.id == old && !i.pinned && i.kind != c.kind) {
                let gone = self.st.stash.remove(old);
                self.forget_pictures(gone);
            }
        }
        self.keep_as(c.kind, c.picture);
        let Some(id) = self.st.stash.items.first().map(|i| i.id) else { return };
        if editing {
            self.sketch = Some(id);
        } else if let Some(p) = c.small.filter(|_| shot&&!self.st.private_mode()) {
            self.offer(id, p);
        }
    }
    pub fn keep(&mut self, k: StashKind) {
        self.keep_as(k, None);
    }
    pub(crate) fn keep_as(&mut self, k: StashKind, p: Option<Picture>) {
        let gone = self.st.stash.push(k, util::now(), p);
        self.forget_pictures(gone);
    }
    /// The list has changed, and these pictures are no longer in it.
    pub fn forget_pictures(&mut self, gone: Vec<String>) {
        let st = &mut self.st;
        st.marked.retain(|id| st.stash.get(*id).is_some());
        let ours = file("stash");
        for p in gone {
            let path = std::path::Path::new(&p);
            if path.starts_with(&ours) {
                let mut icons = self.st.icons.borrow_mut();
                icons.remove(&format!("preview:{p}"));
                icons.remove(&format!("tile:{p}"));
                icons.remove(&format!("{BIG}{p}"));
                let _ = std::fs::remove_file(path);
                // Its folder goes with it; one that is not empty stays by itself.
                if let Some(dir) = path.parent().filter(|d| *d != ours) {
                    let _ = std::fs::remove_dir(dir);
                }
            }
        }
        if self.st.shot.is_some_and(|s| self.st.stash.get(s.id).is_none()) {
            self.drop_shot();
        }
        if self.panel() == Some(&What::Clips) {
            self.list_clips();
        }
        self.unsaved.stash = true;
        self.after(Tick::Save, 500);
        self.dirty |= topic::LISTS;
    }
    /// Large pictures come in one by one while somebody goes through the list.
    pub fn thin_out(&mut self) {
        let st = &self.st;
        let key = |id| st.stash.get(id)?.face().map(|path| format!("{BIG}{path}"));
        let shot = st.shot.and_then(|s| key(s.id));
        let mut icons = st.icons.borrow_mut();
        let mut keep = std::collections::HashSet::new();
        let mut budget = LARGE_BYTES;
        let viewing = self.panel() == Some(&What::Clips);
        if viewing {
            // The selection always wins, followed by the two closest neighbours.
            for at in [Some(st.selected), st.selected.checked_sub(1), st.selected.checked_add(1)].into_iter().flatten() {
                let Some(k) = st.clips.get(at).and_then(|id| key(*id)) else { continue };
                let Some(Some(image)) = icons.get(&k) else { continue };
                if at == st.selected || image.bgra.len() <= budget {
                    budget = budget.saturating_sub(image.bgra.len());
                    keep.insert(k);
                }
            }
        }
        // A missing bitmap is still being loaded. Keep the in-flight entry
        // to avoid asking for it again on every paint while scrolling.
        icons.retain(|k, image| !k.starts_with(BIG) || shot.as_ref() == Some(k) || (viewing && (image.is_none() || keep.contains(k))));
    }

    // The list.

    pub fn add_files(&mut self, files: Vec<String>) {
        let kind = StashKind::Files(files);
        if !self.put(&kind) { return; }
        if self.st.cfg.feeds.clipboard {
            self.keep(kind);
            if self.panel() == Some(&What::Clips) {
                self.st.drafts.insert(Field::Clips, TextBox::default());
                self.sort_clips(Sort::All);
            }
        }
        self.say(tr("Files copied"), tr("Ctrl+V puts it where you want it"));
    }
    pub fn mark_clip(&mut self, id: u64, ctrl: bool, shift: bool) {
        let full = self.panel() == Some(&What::Clips);
        let st = &mut self.st;
        let order = if full { st.clips.clone() } else { st.stash.items.iter().map(|i| i.id).collect() };
        let Some(at) = order.iter().position(|v| *v == id) else { return };
        if full { st.selected = at; }
        mark(&order, &mut st.marked, &mut st.mark_anchor, at, ctrl, shift);
        if full {
            if let Some(at) = st.marked.last().filter(|_| !st.marked.contains(&id)).and_then(|i| order.iter().position(|x| x == i)) { st.selected = at; }
        }
        self.dirty |= topic::VIEW;
    }
    fn chosen_clip(&self, id: u64) -> Option<StashKind> {
        let st = &self.st;
        if matches!(self.panel(), Some(What::Home | What::Clips)) && st.marked.len() > 1 && st.marked.contains(&id) {
            return combine(st.marked.iter().filter_map(|i| st.stash.get(*i).map(|item| &item.kind)));
        }
        st.stash.get(id).map(|i| i.kind.clone())
    }
    /// Look up what the list shows, and stay with what was selected.
    pub fn list_clips(&mut self) {
        let st = &mut self.st;
        let on = st.clips.get(st.selected).copied();
        rebuild_tree(st);
        st.marked.retain(|id|st.clips.contains(id));
        if st.mark_anchor.is_some_and(|id|!st.clips.contains(&id)) {st.mark_anchor=None;}
        let at = on.and_then(|o| st.clips.iter().position(|c| *c == o));
        st.selected = at.unwrap_or(st.selected.min(st.clips.len().saturating_sub(1)));
        self.dirty |= topic::LISTS;
    }
    pub fn toggle_shots(&mut self,id:u64) {
        if !self.st.shot_roots.contains(&id) {return;}
        if !self.st.open_shots.remove(&id) {self.st.open_shots.insert(id);}
        self.list_clips();
        if let Some(at) = self.st.clips.iter().position(|&v|v==id) { self.st.selected=at; }
        self.reveal = true;
        self.dirty |= topic::VIEW;
    }
    pub fn open_clips(&mut self) {
        self.st.drafts.insert(Field::Clips, TextBox::default());
        self.st.now = util::local_now();
        self.sort_clips(Sort::All);
        self.set_field(Some(Field::Clips));
    }
    pub fn sort_clips(&mut self, s: Sort) {
        self.st.sort = s;
        self.first_clip();
    }
    /// Another list: begin at its top.
    pub fn first_clip(&mut self) {
        self.st.marked.clear();
        self.st.mark_anchor = None;
        self.st.clips.clear();
        self.list_clips();
        self.st.selected = self.st.newest();
        self.reveal = true;
        self.dirty |= topic::VIEW;
    }
    /// The pointer has moved: what it is on is selected.
    pub fn point_clip(&mut self) {
        if !self.st.marked.is_empty() || win::held(VK_SHIFT) || win::held(VK_CONTROL) { return; }
        if self.panel() != Some(&What::Clips) || self.shown.menu.is_some() {
            return;
        }
        let Some((h, slot, Some(place @ Place::Body(_)))) = self.hover else { return };
        let Some(Act::Paste(id) | Act::ToggleShots(id) | Act::ShotStack(id)) = self.screens.iter().find(|s| s.input == h).and_then(|s| s.spot(slot, place)).map(|(s, _)| s.act.clone()) else { return };
        if let Some(i) = self.st.clips.iter().position(|c| *c == id).filter(|i| *i != self.st.selected) {
            self.st.selected = i;
            // Move the frame before repainting the large image preview.
            if let Some(screen) = self.screens.iter_mut().find(|s|s.input==h) {
                let _ = screen.with(&self.st,self.motion,slot,|cx,s|s.page.select_clip(cx,place));
            }
            self.dirty |= topic::VIEW;
        }
    }
    /// The keyboard in the list; `false` when the key means nothing there.
    pub fn clips_key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        if self.panel() != Some(&What::Clips) || self.focus.is_some() || self.shown.menu.is_some() {
            return false;
        }
        let (n, at) = (self.st.clips.len(), self.st.selected);
        let grid = self.st.sort == Sort::Pictures;
        let row = if grid { clips::COLS } else { 1 };
        let last = n.saturating_sub(1);
        let on = self.st.clips.get(at).copied();
        if k == VK_A && ctrl && self.st.draft(Field::Clips).is_empty() {
            self.st.open_shots.extend(self.st.shot_roots.iter().copied());
            self.list_clips();
            self.st.marked = self.st.clips.clone();
            self.st.mark_anchor = on;
            self.dirty |= topic::VIEW;
            return true;
        }
        if let Some(id) = on.filter(|_| !grid && !ctrl && !shift && self.st.draft(Field::Clips).is_empty()) {
            if k==VK_LEFT {
                if let Some(&(root,_))=self.st.shot_children.get(&id) {self.toggle_shots(root);return true;}
                if self.st.open_shots.contains(&id) {self.toggle_shots(id);return true;}
            } else if k==VK_RIGHT && self.st.shot_roots.contains(&id) && !self.st.open_shots.contains(&id) {
                self.toggle_shots(id);
                return true;
            }
        }
        let to = match k {
            VK_UP if at >= row => at - row,
            // The last row may be a short one.
            VK_DOWN if at / row < last / row => (at + row).min(last),
            VK_UP | VK_DOWN => at,
            VK_LEFT if grid => at.saturating_sub(1),
            VK_RIGHT if grid => (at + 1).min(last),
            VK_PRIOR => at.saturating_sub(row * clips::PAGE),
            VK_NEXT => (at + row * clips::PAGE).min(last),
            VK_HOME if ctrl => 0,
            VK_END if ctrl => last,
            VK_TAB if ctrl => {
                let i = Sort::ALL.iter().position(|s| *s == self.st.sort).unwrap_or(0);
                self.sort_clips(Sort::ALL[(i + 1) % Sort::ALL.len()]);
                return true;
            }
            _ => {
                let Some(id) = on else { return false };
                let text = self.st.drafts.get(&Field::Clips);
                let act = match k {
                    VK_RETURN if ctrl => Act::StashCopy(id),
                    VK_RETURN => Act::Paste(id),
                    VK_P if ctrl => Act::StashPin(id),
                    // These belong to the text of the search as long as they can do something there.
                    VK_C if ctrl && text.is_none_or(|t| t.selected().is_empty()) => Act::StashCopy(id),
                    VK_DELETE if text.is_none_or(|t| t.selected().is_empty() && t.caret == t.len()) => Act::StashDelete(id),
                    _ => return false,
                };
                self.act(act, self.keyboard());
                return true;
            }
        };
        if shift && n > 0 {
            if self.st.mark_anchor.is_none() { self.st.mark_anchor = on; }
            self.mark_clip(self.st.clips[to], ctrl, true);
        } else {
            self.st.marked.clear();
            self.st.mark_anchor = self.st.clips.get(to).copied();
        }
        self.st.selected = to;
        self.reveal = true;
        self.dirty |= topic::VIEW;
        true
    }

    // Using it.

    /// Put it on the clipboard, if it is still there.
    pub(crate) fn put(&mut self, k: &StashKind) -> bool {
        // Automatic checks leave the user's clipboard alone.
        if self.run.hands_off {
            return true;
        }
        let clip = match k {
            StashKind::Text(t) | StashKind::Code { code: t, .. } => Some(clipboard::Clip::Text(t.clone())),
            StashKind::Files(f) => Some(f.iter().filter(|f| std::path::Path::new(f).exists()).cloned().collect::<Vec<_>>()).filter(|f| !f.is_empty()).map(clipboard::Clip::Files),
            StashKind::Image(p) => std::fs::read(p).ok().map(clipboard::Clip::Png),
        };
        match clip {
            Some(c) => clipboard::write(self.link_host(), &c),
            None => {
                self.say(tr("It is no longer there"), tr("The file was moved or deleted"));
                false
            }
        }
    }
    pub fn copy_item(&mut self, id: u64) {
        let Some(k) = self.chosen_clip(id) else { return };
        if self.put(&k) {
            if self.st.marked.len() < 2 { self.keep(k); }
            self.close(true);
            self.say(tr("Copied"), "");
        }
    }
    /// Copy it, go back to the window the user was in, and press Ctrl+V there.
    pub fn paste_speech(&mut self, text: String) {
        let to = self.before();
        let pid = wins::pid(util::hwnd(to));
        if to == 0 || !wins::exists(to) || pid == std::process::id() || wins::is_shell(pid)
            || wins::elevated(pid) && !wins::elevated(std::process::id()) || self.run.hands_off {
            if self.copy(&text) { self.say(tr("Copied"), tr("Ctrl+V puts it where you want it")); }
            return;
        }
        self.close(false);
        self.pasting = Some(Pasting { what: Some(StashKind::Text(text)), to, since: Instant::now(), there: None });
        self.later(Tick::Paste, 0);
    }
    pub fn paste(&mut self, id: u64) {
        let Some(k) = self.chosen_clip(id) else { return };
        let to = self.before();
        // Windows does not pass keys on to a program that may do more than we may.
        let blocked = to == 0 || !wins::exists(to) || wins::is_shell(wins::pid(util::hwnd(to))) || wins::elevated(wins::pid(util::hwnd(to))) && !wins::elevated(std::process::id());
        if blocked || self.run.hands_off {
            return self.copy_item(id);
        }
        // Moving up is for when nobody is looking any more.
        let batch = self.st.marked.len() > 1;
        self.close(false);
        if !batch { self.keep(k.clone()); }
        self.pasting = Some(Pasting { what: Some(k), to, since: Instant::now(), there: None });
        self.later(Tick::Paste, 0);
    }
    /// The next step on the way. It waits for the keys that chose it to be released: an Enter that is
    /// still down would repeat in the other window, and in a chat that sends the message.
    pub fn go_on_pasting(&mut self) {
        let Some(mut p) = self.pasting.take() else { return };
        if let Some(k) = p.what.take() {
            if !self.put(&k) {
                return;
            }
            wins::activate(p.to);
        }
        if p.since.elapsed() > Duration::from_secs(3) || !wins::exists(p.to) {
            return self.say(tr("Copied"), tr("Ctrl+V puts it where you want it"));
        }
        if wins::foreground() != p.to {
            p.there = None;
        } else if !keys::busy() {
            // The window needs a moment to give the keyboard to the field that had it.
            if p.there.get_or_insert_with(Instant::now).elapsed() >= Duration::from_millis(30) {
                return keys::paste();
            }
        }
        self.pasting = Some(p);
        self.after(Tick::Paste, 12);
    }

    // A screenshot on offer.

    fn offer(&mut self, id: u64, p: Pixels) {
        if !self.st.cfg.alerts.shots || self.game {
            return;
        }
        let Some(path) = self.st.stash.get(id).and_then(|i| i.face()).map(str::to_string) else { return };
        let now = Instant::now();
        if !self.shots.accept(id, now) {
            return;
        }
        self.stop_flight();
        let b = Bitmap::new(p.w, p.h, p.bgra);
        self.st.icons.borrow_mut().insert(format!("{BIG}{path}"), Some(b.clone()));
        if self.st.toast.as_ref().is_some_and(|t| t.note.aumid.starts_with(SNIPPING)) {
            self.st.toast = None;
        }
        // The old one makes room.
        if self.panel() == Some(&What::Shot) {
            self.close(false);
        }
        let away = !self.motion.flight().is_zero();
        let until = now + Duration::from_secs(self.st.cfg.alerts.seconds as u64) + self.motion.flight();
        self.st.shot = Some(Shot { id, until, away });
        self.flight = away.then(|| Flight { picture: b, at: self.pointer(), width: 230.0, fresh: true });
        self.dirty |= topic::PILL | topic::NOTES;
    }
    /// The pill knows where the picture goes, so off it flies.
    pub fn take_off(&mut self) {
        let Some(f) = self.flight.take() else { return };
        let m = util::monitor_at(f.at.0, f.at.1);
        let (st, motion) = (&self.st, self.motion);
        let time = self.screens.iter_mut().find(|s| s.m.id == m).and_then(|s| s.fly(st, motion, &f));
        // Switch from the moving picture to the thumbnail in the same compositor update.
        self.at(Tick::Land, Instant::now() + time.unwrap_or_default());
    }
    pub fn land(&mut self) {
        let Some(s) = self.st.shot.as_mut().filter(|s| s.away) else { return };
        s.away = false;
        self.dirty |= topic::PILL;
        for screen in &mut self.screens {
            if screen.end_flight() {
                screen.land(Island::Pill, self.motion);
            }
        }
    }

    fn stop_flight(&mut self) {
        self.cancel(Tick::Land);
        self.flight = None;
        for screen in &mut self.screens {
            screen.end_flight();
        }
    }

    /// Its time is up, unless somebody is busy with it.
    pub fn shot_expires(&mut self) {
        let now = Instant::now();
        let Some(s) = self.st.shot.filter(|s| s.until <= now) else { return };
        let looking = self.panel() == Some(&What::Shot) || self.taking.is_some() || matches!(self.hover, Some((_, Slot::Bar(Island::Pill), _)));
        if looking {
            self.st.shot = Some(Shot { until: now + LINGER, ..s });
        } else {
            self.drop_shot();
        }
    }
    pub fn drop_shot(&mut self) {
        if self.st.shot.take().is_some() {
            self.stop_flight();
            if self.panel() == Some(&What::Shot) {
                self.close(false);
            }
            self.dirty |= topic::PILL | topic::NOTES;
            self.thin_out();
            self.later(Tick::Trim, 2400);
        }
    }
    /// Is this the Snipping Tool telling what the pill already shows?
    pub fn told_by_shot(&self, aumid: &str) -> bool {
        aumid.starts_with(SNIPPING) && self.shots.recent(Instant::now())
    }
    pub fn draw_on(&mut self, path: String) {
        self.expect();
        self.close(false);
        self.drop_shot();
        util::thread("edit", move || {
            apps::draw_on(&path);
        });
    }

    // Dragging it into another program.

    pub fn stack_payload(&self, id: u64) -> Option<StashKind> {
        let stash = &self.st.stash;
        let batch = shot_stack(&stash.items, id);
        if batch.len() < 2 { return None; }
        combine(batch.iter().rev().map(|item| &item.kind))
    }
    pub fn take_out(&mut self, id: u64, scale: f32, stack: bool) {
        let Some(item) = self.st.stash.get(id).cloned() else { return };
        let Some(payload) = (if stack { self.stack_payload(id) } else { self.chosen_clip(id) }) else { return };
        self.carry_item(&item,&payload,scale);
    }
    pub fn carry_item(&mut self,item:&lunet_core::stash::StashItem,payload:&StashKind,scale:f32){
        let id=item.id;
        let load = match payload {
            StashKind::Text(t) | StashKind::Code { code: t, .. } => Load::Text(t.clone()),
            StashKind::Files(f) => Load::Files(f.clone()),
            StashKind::Image(p) => Load::Files(vec![p.clone()]),
        };
        // What hangs on the pointer: the picture, or a scrap with the text or the name on it.
        let face = item.face().and_then(|p| [BIG, "preview:"].iter().find_map(|k| self.st.icons.borrow().get(&format!("{k}{p}")).cloned().flatten()));
        let (w, h) = match &face {
            Some(b) => {
                let k = (200.0 / b.w as f32).min(150.0 / b.h as f32).min(1.0);
                ((b.w as f32 * k).max(24.0), (b.h as f32 * k).max(24.0))
            }
            None => ((self.gfx.shared.measure(&clips::title(&item), 13.0, 400, None).0 + 62.0).clamp(90.0, 280.0), 44.0),
        };
        let (pw, ph) = ((w * scale).ceil() as u32, (h * scale).ceil() as u32);
        let (st, monitor) = (&self.st, self.st.monitor);
        let drawn = self.gfx.offscreen(pw, ph, scale, |p| {
            let a = p.area();
            match &face {
                Some(b) => {
                    p.image(b, a, 12.0, 1.0);
                    p.stroke(a, 12.0, 1.0, st.pal.line);
                }
                None => {
                    let mut ui = Ui::new(p, st, crate::ui::Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 0, monitor, w, h });
                    let c = ui.c;
                    ui.p.fill(a, 13.0, if c.dark { lunet_core::color::rgb(0x26262b) } else { lunet_core::color::rgb(0xf6f6f8) });
                    let mut r = a.inset(7.0, 7.0);
                    clips::tile(&ui, &item, r.cut_left(30.0), 9.0);
                    r.cut_left(9.0);
                    ui.text(&clips::title(&item), rect(r.x, r.y, r.w, r.h), 13.0, 400, c.text);
                    ui.out = Default::default();
                }
            }
            if let Load::Files(files) = &load {
                if files.len() > 1 {
                    let ui = Ui::new(p, st, crate::ui::Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 0, monitor, w, h });
                    let badge = rect(a.right()-38.0,4.0,34.0,24.0);
                    ui.p.fill(badge,12.0,ui.c.accent);
                    ui.center(&files.len().to_string(),badge,12.0,600,ui.c.on_accent);
                }
            }
        });
        let Ok(bgra) = drawn else { return };
        win::capture(None);
        // Back to the program the user came from, which is often where it goes.
        self.close(true);
        // It is on the pointer now, and no longer in the pill.
        if let Some(s) = self.st.shot.as_mut().filter(|s| s.id == id) {
            s.away = true;
            self.stop_flight();
            self.dirty |= topic::PILL;
        }
        self.taking = Some(Taking { id, look: Bitmap::new(pw, ph, bgra), size: (w, h), face, at: self.pointer(), when: Instant::now(), speed: 0.0, lean: 0.0 });
        self.aside();
        self.hang();
        if self.run.hands_off || !take::start(&self.link, load) {
            self.taken(false);
        }
    }
    /// The pointer goes somewhere with it.
    pub fn drag_on(&mut self) {
        let (at, calm) = (self.pointer(), self.motion.flight().is_zero());
        if self.taking.is_some() && crate::take::OURS.load(std::sync::atomic::Ordering::Relaxed) {
            self.track_own_drag(Some(at));
        }
        let Some(t) = self.taking.as_mut().filter(|t| t.at != at) else { return };
        let secs = t.when.elapsed().as_secs_f32().max(0.001);
        // Smoothed over some 50 ms, because single steps of a mouse say little.
        t.speed += ((at.0 - t.at.0) as f32 / secs - t.speed) * (secs / 0.05).min(1.0);
        let lean = if calm { 0.0 } else { (t.speed * -0.006).clamp(-10.0, 10.0) };
        // Small differences are not worth a new start of the spring.
        if (lean - t.lean).abs() > 1.0 {
            t.lean = lean;
        }
        let other = util::monitor_at(at.0, at.1) != util::monitor_at(t.at.0, t.at.1);
        (t.at, t.when) = (at, Instant::now());
        self.later(Tick::Level, 70);
        if other {
            self.aside();
        }
        self.hang();
    }
    /// The pointer has stopped.
    pub fn level(&mut self) {
        if let Some(t) = &mut self.taking {
            (t.speed, t.lean) = (0.0, 0.0);
            self.hang();
        }
    }
    fn hang(&mut self) {
        let Some(t) = &self.taking else { return };
        for s in &mut self.screens {
            let _ = s.hold(self.motion, &t.look, t.size, t.at, t.lean);
        }
    }
    /// It was let go of, over a program that took it or not.
    pub fn taken(&mut self, yes: bool) {
        let Some(t) = self.taking.take() else { return };
        self.track_own_drag(None);
        self.cancel(Tick::Level);
        let shot = self.st.shot.filter(|s| s.id == t.id);
        // A screenshot nobody wanted returns to the pill.
        let back = t.face.filter(|_| shot.is_some() && !yes && !self.motion.flight().is_zero());
        for s in &mut self.screens {
            s.let_go(self.motion, back.is_none());
        }
        if let Some(s) = shot {
            if yes {
                self.drop_shot();
            } else {
                self.st.shot = Some(Shot { until: Instant::now() + AGAIN, away: back.is_some(), ..s });
                self.flight = back.map(|picture| Flight { picture, at: self.pointer(), width: t.size.0, fresh: false });
                self.dirty |= topic::PILL | topic::NOTES;
            }
        }
        self.aside();
    }
}

// Only the newest shot in a consecutive burst gets a handle. Do not reach past
// unrelated clipboard entries, gaps over 30 seconds or a 90-second session.
pub fn rebuild_tree(st:&mut State) {
    st.clips = st.stash.find(st.draft(Field::Clips),st.sort);
    st.shot_children.clear();
    st.shot_roots.clear();
    if st.sort!=Sort::All || !st.draft(Field::Clips).trim().is_empty() {return;}
    for shot in st.stash.items.iter().filter(|item|item.shot()) {
        let id = shot.id;
        if st.shot_children.contains_key(&id) {continue;}
        let group = shot_stack(&st.stash.items,id);
        if group.len()<2 || group.iter().any(|v|v.pinned!=group[0].pinned) {continue;}
        st.shot_roots.insert(id);
        for (n,child) in group.iter().enumerate().skip(1) {
            st.shot_children.insert(child.id,(id,n+1==group.len()));
        }
    }
    st.open_shots.retain(|id|st.shot_roots.contains(id));
    st.clips.retain(|id|st.shot_children.get(id).is_none_or(|(root,_)|st.open_shots.contains(root)));
}

pub fn shot_stack(items: &[lunet_core::stash::StashItem], id:u64) -> &[lunet_core::stash::StashItem] {
    let mut start = 0;
    while start < items.len() {
        let first = &items[start];
        if !first.shot() || !matches!(first.kind, StashKind::Image(_)) { start += 1; continue; }
        let mut end = start+1;
        while end < items.len() {
            let next = &items[end];
            if !next.shot() || !matches!(next.kind, StashKind::Image(_))
                || items[end-1].at.abs_diff(next.at) > 30 || first.at.abs_diff(next.at) > 90 { break; }
            end += 1;
        }
        if first.id == id { return &items[start..end]; }
        start = end;
    }
    &[]
}

fn mark(order: &[u64], marked: &mut Vec<u64>, anchor: &mut Option<u64>, at: usize, ctrl: bool, shift: bool) {
    let id = order[at];
    if shift {
        let start = anchor.and_then(|k| order.iter().position(|n| *n == k)).unwrap_or(0);
        *anchor = Some(order[start]);
        if !ctrl { marked.clear(); }
        for &k in &order[start.min(at)..=start.max(at)] {
            if !marked.contains(&k) { marked.push(k); }
        }
    } else {
        *anchor = Some(id);
        if let Some(i) = marked.iter().position(|k| *k == id) { marked.remove(i); }
        else { marked.push(id); }
    }
    if marked.is_empty() { *anchor = None; }
}

fn combine<'a>(items: impl Iterator<Item=&'a StashKind>) -> Option<StashKind> {
    let mut lines = Vec::new();
    let mut text = false;
    for k in items {
        match k {
            StashKind::Text(t) | StashKind::Code { code: t, .. } => { text = true; lines.push(t.clone()); }
            StashKind::Files(paths) => lines.extend(paths.iter().cloned()),
            StashKind::Image(path) => lines.push(path.clone()),
        }
    }
    if lines.is_empty() { return None; }
    if text { return Some(StashKind::Text(lines.join("\r\n"))); }
    let mut seen = std::collections::HashSet::new();
    lines.retain(|p| seen.insert(p.clone()));
    Some(StashKind::Files(lines))
}

#[cfg(test)]
mod selection_tests {
    use super::*;
    #[test]
    fn tree_preserves_rows_on_expand_and_keeps_pins_visible() {
        let mut st=State::new(Default::default(),lunet_platform::util::SystemLook {dark:true,transparency:true,animations:true,h24:true,language:"uk",accent:None});
        for n in [1,2,3] { st.stash.push(StashKind::Image(format!("{n}.png")),n*10,Some(Picture{shot:true,..Default::default()})); }
        rebuild_tree(&mut st);
        assert_eq!(st.clips.len(),1);
        let root=st.clips[0];
        st.open_shots.insert(root);
        rebuild_tree(&mut st);
        assert_eq!(st.clips.len(),3);
        assert_eq!(st.shot_children[&st.clips[2]],(root,true));
        st.open_shots.clear();
        st.stash.items[1].pinned=true;
        rebuild_tree(&mut st);
        assert_eq!(st.clips.len(),3);
        assert_eq!(st.clips[0],st.stash.items[1].id);
    }
    #[test]
    fn screenshot_stack_stops_at_boundaries() {
        use lunet_core::stash::StashItem;
        let shot = |id,at| StashItem { id, at, kind:StashKind::Image(id.to_string()),pinned:false,picture:Some(Picture {shot:true,..Default::default()}) };
        let mut items = [shot(5,100),shot(4,80),shot(3,65),shot(2,20),shot(1,0)];
        assert_eq!(shot_stack(&items,5).len(),3);
        assert!(shot_stack(&items,4).is_empty());
        assert_eq!(shot_stack(&items,2).len(),2);
        items[1].picture = None;
        assert_eq!(shot_stack(&items,5).len(),1);
    }
    #[test]
    fn toggle_range_and_extend() {
        let (mut marked,mut anchor)=(vec![],None);
        let order = [7,1,8,3,2];
        mark(&order,&mut marked,&mut anchor,3,true,false);
        mark(&order,&mut marked,&mut anchor,1,false,true);
        assert_eq!(marked,[1,8,3]);
        mark(&order,&mut marked,&mut anchor,2,false,true);
        assert_eq!(marked,[8,3]);
        mark(&order,&mut marked,&mut anchor,0,true,false);
        mark(&order,&mut marked,&mut anchor,1,true,true);
        assert_eq!(marked,[8,3,7,1]);
        mark(&order,&mut marked,&mut anchor,2,true,false);
        assert_eq!(marked,[3,7,1]);
    }
    #[test]
    fn combine_files_images_and_text() {
        use StashKind::*;
        let f = Files(vec!["a".into(),"b".into()]);
        let png = Image("x.png".into());
        let t = Text("one".into());
        let u = Text("two".into());
        assert_eq!(combine([&f,&png,&f].into_iter()), Some(Files(vec!["a".into(),"b".into(),"x.png".into()])));
        assert_eq!(combine([&t,&u].into_iter()),Some(Text("one\r\ntwo".into())));
        assert_eq!(combine([&t,&png].into_iter()),Some(Text("one\r\nx.png".into())));
    }
}
