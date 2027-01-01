//! The mouse and the keyboard.
use crate::acts::At;
use crate::extras::shelf as shf;
use crate::app::{App, Tick};
use crate::overlay::{Cargo, Panel, Side, Slot};
use crate::state::*;
use crate::surface::{Place, Poke};
use crate::ui::Role;
use crate::uia::Ask;
use crate::views::topic;
use crate::win::{self, Button, Ev};
use lunet_core::config::{Bar, Island};
use lunet_core::edit::{Move, TextBox};
use lunet_core::i18n::tr;
use lunet_core::layout::{drop_index, move_item};
use lunet_core::{rect, Rect};
use lunet_platform::{audio, clipboard, keys, taskbar, tray, util, wins};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

// Labels (network name, volume and song) can change between down and up.
// Use the owner and control, so a repaint cannot drop the click or redirect
// it to a different program which happens to have the same tooltip.
#[derive(PartialEq)]
pub enum PressTarget {
    Tray(isize, u32, String),
    Control(String),
    Player(String),
    Label(String),
}

fn press_target(st: &State, spot: &crate::ui::Spot) -> PressTarget {
    if let Act::Tray(i) = spot.act {
        if let Some(icon) = st.tray.get(i) {
            return PressTarget::Tray(icon.hwnd, icon.uid, icon.pin_key.clone());
        }
    }
    if matches!(spot.act, Act::Toggle(What::Player)) {
        if let Some(t) = &st.track {
            return PressTarget::Player(t.app.clone());
        }
    }
    if let Some(key) = spot.unit.as_ref().or(spot.drag.as_ref()) {
        return PressTarget::Control(key.clone());
    }
    PressTarget::Label(spot.label.clone())
}

/// What the held mouse button is doing. Screens are given by their input window.
pub enum Grab {
    Picture(lunet_core::Rect),
    Icon,
    None,
    // For the player which has replaced the track under the first click.
    TrackAgain(At, String, String),
    CodexAgain(At),
    /// Pressed on a place; it counts when released on the same one.
    Press {
        win: isize,
        slot: Slot,
        place: Place,
        target: PressTarget,
        button: Button,
        x: f32,
        y: f32,
        drag: Option<String>,
        take: Option<u64>,
        shelf: Option<Option<String>>,
        stack: bool,
        ctrl_icon: bool,
        // Capture the actual ID before a tray refresh can move the hit index.
        unit: Option<String>,
    },
    /// The slider and its box, and whether it is one of the thick ones.
    Slide(Slide, Rect, bool),
    Text(Field, Slot),
    /// An app being moved along the bar.
    App(String, isize),
    QuickMove(Slot),
    Settings { monitor: isize, dx: f32, dy: f32 },
    ShelfFrame { grip: (i8,i8), rect: lunet_core::Rect, start: (f32,f32) },
    FolderApp,
    FolderTile,
    Island(Island),
    /// A window hanging on the pointer by its picture.
    Window,
}

/// Pointer travel that turns a click into a drag.
const APP_DRAG: f32 = 5.0;
const ISLAND_DRAG: f32 = 9.0;
const TAKE_DRAG: f32 = 6.0;
/// A click on a preview may be a hurried one.
const WINDOW_DRAG: f32 = 14.0;
/// How far one notch of the wheel scrolls.
const NOTCH: f32 = 92.0;

fn single_control(slot: Slot, unit: bool, shift: bool, ctrl: bool, enabled: bool) -> bool {
    match slot {
        Slot::Bar(Island::Status | Island::Tray) => unit && !shift,
        Slot::Bar(Island::Controls(_)) => unit,
        Slot::Bar(_) => ctrl && enabled,
        _ => false,
    }
}

#[test]
fn drag_controls_individually_and_shift_drag_the_block() {
    for slot in [Slot::Bar(Island::Tray), Slot::Bar(Island::Status)] {
        for ctrl in [true, false] {
            for enabled in [true, false] {
                assert!(single_control(slot, true, false, ctrl, enabled));
                assert!(!single_control(slot, false, false, ctrl, enabled));
                assert!(!single_control(slot, true, true, ctrl, enabled));
            }
        }
    }
    assert!(!single_control(Slot::Bar(Island::Apps), true, false, false, true));
    assert!(single_control(Slot::Bar(Island::Apps), true, false, true, true));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CodexGesture {
    Limits,
    Switch,
    Consumed,
}

fn codex_gesture(open_on_hover: bool, second_click: bool) -> CodexGesture {
    match (open_on_hover, second_click) {
        (true, false) | (false, true) => CodexGesture::Switch,
        (false, false) => CodexGesture::Limits,
        // An old-style double click must not immediately undo the new single click.
        (true, true) => CodexGesture::Consumed,
    }
}

/// Opening the limits popup on the first click can transfer focus to Lunet.
/// An unrelated foreground window always wins over the previous selection.
fn codex_should_minimize(target: isize, minimized: bool, front: isize, lunet_has_focus: bool, previous: isize) -> bool {
    !minimized && target != 0 && target == if lunet_has_focus { previous } else { front }
}

pub(crate) fn drag_target(st: &State, monitor: isize, slot: Slot, act: &Act) -> Option<isize> {
    match act {
        Act::App(id) => st.windows_on(id, monitor).first().map(|w| w.hwnd),
        // The Codex limit replaces its regular task button. Hover can only
        // restore a running window. A drag must never launch a new process.
        Act::Toggle(What::Widget(Island::Ai))
            if slot == Slot::Bar(Island::Ai) && crate::views::bar::codex_shortcut(st) =>
        {
            match crate::views::bar::codex_target(st) {
                Act::Window(hwnd) => Some(hwnd),
                _ => None,
            }
        }
        _ => None,
    }
}

impl App {
    fn index(&self, win: isize) -> Option<usize> {
        self.screens.iter().position(|s| s.input == win)
    }

    pub fn input(&mut self, e: Ev) {
        match e {
            Ev::Move(h, x, y) => self.moved(h, x, y),
            Ev::Leave(h) => {
                // Automatic checks only pretend to have a pointer, so Windows says it is not here.
                if matches!(self.grab, Grab::None) && !self.run.hands_off {
                    if let Some(n) = self.index(h) {
                        self.point(n, None);
                    }
                }
            }
            Ev::ShelfShake => {
                use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState,VK_LBUTTON};
                if self.can_shake() && !crate::take::OURS.load(Relaxed)
                    && unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 } {
                    let id=self.here();
                    let (sx,sy)=self.pointer();
                    if let Some(screen)=self.screen(id) {
                        let (x,y)=screen.desktop_point(sx,sy);
                        let (w,h)=self.st.cfg.tools.extras.shelf_frame.as_ref()
                            .map_or((212,212), |(_,v)|(v[2],v[3]));
                        let frame=crate::extras::shelf::fit(rect(x+18.,y-h as f32*0.5,w as f32,h as f32),screen.ctx.w,screen.ctx.h);
                        self.show_shelf(id,None);
                        if let Some(p)=self.shown.shelf.as_mut() {
                            p.monitor=id;
                            self.st.extra.more.shelf.frame=Some((id,frame));
                        }
                    }
                }
            }
            Ev::GapMenu(h, sx, sy) => {
                let Some(n) = self.index(h) else { return; };
                let screen = &self.screens[n];
                if !screen.gap_band(&self.st).is_some_and(|b| crate::gap::contains(b, sx, sy)) { return; }
                let monitor = screen.m.id;
                let (x, y) = screen.desktop_point(sx, sy);
                self.hide_tip();
                self.show_focus(None);
                self.open_menu(What::Menu(Menu::Bar), monitor, x, y);
            }
            Ev::Press(h, b, x, y) => self.press(h, b, x, y),
            Ev::Release(h, b, x, y) => self.release(h, b, x, y),
            // Letting go ourselves also reports this, perhaps after the next press.
            Ev::Lost if !win::captured() => self.let_go(),
            Ev::Wheel(h, d, x, y) => self.wheel(h, d, x, y),
            Ev::Key(k) => self.key_down(k),
            Ev::Char(c) => self.typed(c),
            Ev::Ime(ime) => self.ime(ime),
            _ => {}
        }
    }

    // The mouse.

    /// The pointer moved on screen `n`; if the bar is away, see whether it is being called.
    fn at_the_edge(&mut self, n: usize) {
        // What is full screen has the edge to itself: a video has buttons there, and in a game the
        // pointer goes anywhere without being seen.
        if self.screens[n].side == Side::Here || self.waiting(Tick::Reveal) || self.covered.contains(&self.screens[n].m.id) {
            return;
        }
        // While the bar is away, a panel in the middle of the screen hears the pointer too.
        if !self.at_edge(&self.screens[n]) {
            return;
        }
        let x = self.screens[n].point(self.last.0 - self.screens[n].m.x, 0).0;
        self.screens[n].touched(&self.st, self.motion, x);
        self.after(Tick::Reveal, 30);
    }
    fn moved(&mut self, h: isize, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        let pos = (sx, sy);
        self.last = pos;
        if self.switch_cursor.is_some() && pointer_moved(&mut self.switch_cursor, pos) && matches!(self.hover, Some((_, Slot::Sheet, _))) {
            // Re-evaluate hover if a synthetic move already cached the spot under the still cursor.
            self.hover = None;
        }
        if matches!(self.grab, Grab::Window) {
            return self.haul();
        }
        self.at_the_edge(n);
        let (x, y) = self.screens[n].desktop_point(sx, sy);
        match &self.grab {
            Grab::None => {
                self.point(n, Some((x, y)));
                self.point_clip();
            }
            Grab::Press {slot,place,x:px,y:py,shelf:Some(path),button:Button::Left,..}=>{
                if (x-px).hypot(y-py)>TAKE_DRAG{
                    let (path,slot,place)=(path.clone(),*slot,*place);
                    self.grab=Grab::None;
                    self.squeeze(n,slot,false);self.feel(n,slot,place,None);self.point(n,None);
                    self.drag_shelf(path.as_deref(),self.screens[n].scale);
                }
            }
            Grab::Press { slot, place, x: px, y: py, take: Some(id), stack, button: Button::Left, .. } => {
                if (x - px).hypot(y - py) > TAKE_DRAG {
                    let (id, slot, place, scale, stack) = (*id, *slot, *place, self.screens[n].scale, *stack);
                    self.grab = Grab::None;
                    self.squeeze(n, slot, false);
                    self.feel(n, slot, place, None);
                    self.point(n, None);
                    self.take_out(id, scale, stack);
                }
            }
            Grab::Press { slot, place, x: px, y: py, drag, button, ctrl_icon, unit, .. } => {
                let far = (x - px).hypot(y - py);
                if *button != Button::Left {
                    return;
                }
                if far > APP_DRAG && single_control(*slot, unit.is_some(), win::held(VK_SHIFT),
                    *ctrl_icon || ctrl_held(), self.st.on(lunet_core::tools::Feature::Move)) {
                    if let Slot::Bar(i) = *slot {
                        let p=*place;
                        if matches!(i,Island::Apps|Island::Status|Island::Tray|Island::Controls(_)) {
                            let id=unit.clone().or_else(||drag.clone());
                            self.tray_click=None;
                            self.cancel(Tick::TrayClick);
                            self.hide_tip();
                            self.squeeze(n,Slot::Bar(i),false);
                            self.feel(n,Slot::Bar(i),p,None);
                            self.grab=Grab::Icon;
                            if let Some(id)=id { self.begin_icon(n,i,id,x); }
                            return;
                        }
                        if i != Island::ShowDesktop && self.shown.panel.is_none() {
                            self.hide_tip();
                            self.squeeze(n, Slot::Bar(i), false);
                            self.feel(n, Slot::Bar(i), p, None);
                            self.grab = Grab::Island(i);
                            self.begin_layout();
                            self.drag_island(n, i, x);
                            return;
                        }
                    }
                }
                if far > APP_DRAG && self.tray_click.as_ref().is_some_and(|p| p.profile) {
                    self.tray_click = None;
                }
                if far>APP_DRAG && self.panel()==Some(&What::Quick(Quick::Main)) {
                    if let Some(key)=drag.clone().filter(|k|k.starts_with("q:") || k.starts_with("t:") || k.starts_with("g:")) {
                        let (slot,place)=(*slot,*place);
                        self.hide_tip();
                        self.feel(n,slot,place,None);
                        self.grab=Grab::QuickMove(slot);
                        self.st.quick_drag=Some((key,0.,0.));
                        self.follow_quick(n,slot,x,y);
                        return;
                    }
                }
                match (slot, drag.clone()) {
                    (Slot::Pop, None) if far > APP_DRAG && self.panel() == Some(&What::Start) && self.st.editing_folder.is_none() => {
                        let place = *place;
                        let Some((spot,_)) = self.screens[n].spot(Slot::Pop,place) else {return};
                        let (id,favorite) = match spot.act {
                            Act::StartFolder(id) => (id,false),
                            Act::OpenFavorite(id) => (id,true),
                            _ => return,
                        };
                        self.st.drag_favorite = favorite;
                        self.hide_tip();
                        self.feel(n,Slot::Pop,place,None);
                        self.grab = Grab::FolderTile;
                        self.st.moving_tile = Some(id);
                        self.follow_folder_drag(n,x,y);
                        self.dirty |= topic::VIEW;
                        self.point(n,Some((x,y)));
                    }
                    (Slot::Pop, Some(key)) if far > APP_DRAG && self.panel() == Some(&What::Start) && self.st.editing_folder.is_none() => {
                        let place = *place;
                        self.hide_tip();
                        self.feel(n, Slot::Pop, place, None);
                        self.grab = Grab::FolderApp;
                        self.st.drag_favorite = !self.st.start_all && self.st.start_folder.is_none();
                        self.st.moving_app = Some(key);
                        self.follow_folder_drag(n,x,y);
                        self.dirty |= topic::VIEW;
                    }
                    (Slot::Bar(Island::Apps), Some(key)) if far > APP_DRAG => {
                        let place = *place;
                        self.hide_tip();
                        self.feel(n, Slot::Bar(Island::Apps), place, None);
                        self.grab = Grab::App(key, h);
                        self.begin_layout();
                        self.drag_app(n, x, y);
                    }
                    (Slot::Bar(i), None) if far > ISLAND_DRAG && *i != Island::Pill && self.shown.panel.is_none() => {
                        let i = *i;
                        let place = *place;
                        self.hide_tip();
                        self.squeeze(n, Slot::Bar(i), false);
                        self.feel(n, Slot::Bar(i), place, None);
                        self.grab = Grab::Island(i);
                        self.begin_layout();
                        self.drag_island(n, i, x);
                    }
                    (Slot::Pop, None) if far > WINDOW_DRAG && matches!(self.panel(), Some(What::Windows(_))) => {
                        let (place, px, py) = (*place, *px, *py);
                        let Some((Act::Window(win), r)) = self.screens[n].spot(Slot::Pop, place).map(|(s, r)| (s.act.clone(), r)) else { return };
                        let home = self.screens[n].nest(&self.st).unwrap_or_default();
                        self.feel(n, Slot::Pop, place, None);
                        self.close(false);
                        self.point(n, None);
                        // An earlier press does not count.
                        util::pressed(VK_ESCAPE);
                        self.grab = Grab::Window;
                        self.shown.cargo = Some(Cargo { win, at: self.last, grip: (px - r.x, py - r.y), home, to: None });
                        self.haul();
                    }
                    _ => {}
                }
            }
            Grab::Picture(r)=>self.mark_pic(*r,x,y,false),
            Grab::Slide(s, r, thick) => {
                let (s, r, thick) = (s.clone(), *r, *thick);
                self.slide(&s, r, thick, x);
            }
            Grab::Text(f, slot) => {
                let (f, slot) = (*f, *slot);
                self.place_caret(n, slot, f, x, true);
            }
            Grab::FolderTile | Grab::FolderApp => { self.follow_folder_drag(n,x,y); self.point(n,Some((x,y))); }
            Grab::QuickMove(slot)=>self.follow_quick(n,*slot,x,y),
            Grab::ShelfFrame{grip,rect,start}=>{
                let Some(panel)=self.shown.shelf.as_mut() else{return};
                let target=if *grip==(0,0)&&self.st.shelf_on(shf::MONITORS){self.screens.iter().find(|s|inside_monitor(&s.m,pos)).unwrap_or(&self.screens[n])}else{&self.screens[n]};
                let r=shelf_drag(*rect,*grip,*start,pos,&target.m,target.scale,target.ctx.w,target.ctx.h);
                let r=if *grip==(0,0)&&self.st.shelf_on(shf::SNAP){shf::snap(r,target.ctx.w,target.ctx.h)}else{r};
                if panel.monitor!=target.m.id{
                    self.shown.relocating_settings=true;
                    panel.monitor=target.m.id;
                    self.dirty|=topic::VIEW;
                }
                self.st.extra.more.shelf.frame=Some((target.m.id,r));
                self.dirty|=topic::SHEET_POSITION;
            }
            Grab::Settings { monitor, dx, dy } => {
                if self.screens[n].m.id != *monitor { return; }
                let Some(panel) = self.shown.panel.as_mut().filter(|p| matches!(p.what, What::Settings(_))) else { return };
                // The window with capture remains on the originating monitor.
                // Use desktop pixels and the target's own DPI, not the bar size.
                let owner = self.screens.iter().find(|s| s.m.id == panel.monitor);
                let target = self.screens.iter().find(|s| inside_monitor(&s.m, pos))
                    .or(owner).unwrap_or(&self.screens[n]);
                let origin = Some(settings_drag_origin(&target.m, pos, (*dx, *dy)));
                if target.m.id != panel.monitor {
                    if let Some(sheet) = owner.and_then(|s| s.surface(Slot::Sheet)) {
                        self.st.settings_scroll = sheet.page.scroll_position();
                    }
                    panel.monitor = target.m.id;
                    self.st.monitor = target.m.id;
                    self.shown.relocating_settings = true;
                    self.shown.tip = None;
                    self.focus = None;
                    self.hover = None;
                    self.pointer = None;
                    self.dirty |= topic::VIEW;
                }
                if self.st.settings_origin != origin {
                    self.st.settings_origin = origin;
                    self.dirty |= topic::SHEET_POSITION;
                }
            }
            Grab::Icon=> self.move_icon(n,x),
            Grab::App(..) => self.drag_app(n, x, y),
            Grab::Island(i) => {
                let i = *i;
                self.drag_island(n, i, x);
            }
            Grab::Window | Grab::TrackAgain(..) | Grab::CodexAgain(_) => {}
        }
    }

    /// The window on the pointer follows it, and where it would go is marked.
    pub fn haul(&mut self) {
        let Some(mut c) = self.shown.cargo else { return };
        // The keyboard belongs to another program, so nobody tells us about its keys.
        self.later(Tick::Haul, 60);
        if util::pressed(VK_ESCAPE) || !wins::exists(c.win) {
            win::capture(None);
            return self.let_go();
        }
        c.at = self.last;
        let (x, y) = c.at;
        let glass = |s: &crate::overlay::Overlay| {
            let (x, y) = s.point(x - s.m.x, y - s.m.y);
            s.hit(&self.st, x, y).is_some()
        };
        let back = c.home.contains(x as f32, y as f32) || self.screens.iter().any(glass);
        c.to = if back { None } else { wins::landing(c.win, x, y) };
        self.shown.cargo = Some(c);
        if self.dirty == 0 {
            // Nothing else has changed, so there is no need to look at everything.
            self.aside();
            for s in &mut self.screens {
                if s.haul(&self.st, self.motion, Some(&c), 0).is_err() {
                    self.dirty |= topic::VIEW;
                }
            }
        }
    }
    fn drop_window(&mut self) {
        self.dirty |= topic::VIEW;
        let Some((win, to)) = self.shown.cargo.take().and_then(|c| Some((c.win, c.to?))) else { return };
        if wins::move_to(win, &to) {
            if !self.run.hands_off {
                wins::front(win);
            }
            self.after(Tick::Windows, 200);
        } else {
            self.say(tr("This window stays where it is"), tr("It runs as administrator, so Windows does not let others move it."));
        }
    }

    /// The pointer is at a point of screen `n`, or has left it.
    pub fn point(&mut self, n: usize, at: Option<(f32, f32)>) {
        let win = self.screens[n].input;
        let hit = at.and_then(|(x, y)| self.screens[n].hit(&self.st, x, y)).filter(|(s, _)| self.shown.menu.is_none() || *s == Slot::Menu).map(|(s, p)| (win, s, p));
        if self.st.on(lunet_core::tools::Feature::Light) {
            let slot = hit.map(|v| v.1);
            if let Some((old, _, _)) = self.pointer.filter(|p| p.0 != win) {
                if let Some(k) = self.index(old) {
                    self.screens[k].light(None, None, true);
                }
            }
            self.screens[n].light(if self.st.reduced() { None } else { slot }, at, self.st.look.animations);
        }
        self.pointer = at.map(|(x, y)| (win, x, y));
        let over_apps = matches!(hit, Some((_, Slot::Bar(Island::Apps), _)));
        let grip=at.filter(|_|matches!(hit,Some((_,Slot::Shelf,None))))
            .and_then(|(x,y)|crate::extras::shelf::grip(self.screens[n].surface(Slot::Shelf)?.rect,x,y));
        win::shelf_cursor(grip);
        if hit == self.hover {
            if let (true, Some((x, _))) = (over_apps, at) {
                self.screens[n].lens_to(x);
            }
            return;
        }
        let was = std::mem::replace(&mut self.hover, hit);
        // Another surface than before: that one loses its highlight.
        if let Some((w, slot, _)) = was.filter(|w| hit.is_none_or(|h| (h.0, h.1) != (w.0, w.1))) {
            if let Some(k) = self.index(w) {
                let _ = self.screens[k].with(&self.st, self.motion, slot, |cx, s| s.page.hover(cx, None));
                if let Slot::Bar(i) = slot {
                    self.screens[k].lift(&self.st, i, false, self.motion);
                }
                if slot == Slot::Bar(Island::Apps) {
                    self.screens[k].magnify(None, self.motion);
                }
            }
        }
        if let Some((_, slot, place)) = hit {
            let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
                let paint = place.or_else(|| {
                    let (x,y) = at?;
                    if slot != Slot::Menu {return None;}
                    crate::views::menu::separator_hover(&s.page.out.spots,x-s.rect.x,y-s.rect.y)
                });
                s.page.hover(cx, paint)
            });
            if let (Slot::Bar(i), true) = (slot, was.is_none_or(|w| (w.0, w.1) != (win, slot))) {
                self.screens[n].lift(&self.st, i, true, self.motion);
            }
            if over_apps && !matches!(was, Some((w, Slot::Bar(Island::Apps), _)) if w == win) {
                self.screens[n].magnify(at.map(|a| a.0), self.motion);
            }
        }
        let spot = hit.and_then(|(_, s, p)| self.screens[n].spot(s, p?)).map(|(s, _)| s.clone());
        win::text_cursor(spot.as_ref().is_some_and(|s| s.role == Role::Field));
        // Pointing chooses in the switcher only after the cursor has moved.
        if let (Some(What::Switcher), Some(Act::Window(w))) = (self.panel(), spot.as_ref().map(|s| &s.act)) {
            if self.switch_cursor.is_none() {
                if let Some(i) = self.st.switch.iter().position(|x| x == w).filter(|i| *i != self.st.selected) {
                    self.st.selected = i;
                    self.dirty |= topic::VIEW;
                }
            }
        }
        self.previews(hit, spot.map(|s| (s.act, s.tip)));
    }

    /// Tooltips, and pictures of an app's windows when pointing at it.
    fn previews(&mut self, hit: Option<(isize, Slot, Option<Place>)>, spot: Option<(Act, Option<String>)>) {
        self.hide_tip();
        // Whoever has just called the bar is still looking for something, not pointing at it.
        let calling = self.revealed.is_some() && self.screens.iter().any(|s| self.at_edge(s));
        let rest = if calling { 1000 } else { 450 };
        let windows = match &spot {
            Some((Act::App(id), _)) if matches!(hit, Some((_, Slot::Bar(_), _))) => self.st.tasks.iter().find(|t| t.id == *id).filter(|t| !t.windows.is_empty()).map(|t| t.id.clone()),
            _ => None,
        };
        let limits = self.st.cfg.ai.open_on_hover && matches!(hit, Some((_, Slot::Bar(Island::Ai), _)))
            && matches!(&spot, Some((Act::Toggle(What::Widget(Island::Ai)), _)));
        if limits && (self.soft || self.panel().is_none()) {
            self.cancel(Tick::Unhover);
            if self.panel() != Some(&What::Widget(Island::Ai)) {
                self.after(Tick::Tip, if calling { 390 } else { 220 });
            }
            return;
        }
        if self.soft {
            let over_it = matches!(hit, Some((_, s, _)) if s == Slot::Pop || matches!(s, Slot::Bar(i) if self.panel().and_then(crate::overlay::panel_owner) == Some(i)));
            match (&windows, self.panel()) {
                (Some(a), Some(What::Windows(b))) if a == b => self.cancel(Tick::Unhover),
                // From one app to the next without waiting.
                (Some(_), Some(What::Windows(_))) => {
                    self.cancel(Tick::Unhover);
                    self.after(Tick::Tip, 28);
                }
                (Some(_), Some(What::Widget(Island::Ai))) => {
                    self.cancel(Tick::Unhover);
                    self.after(Tick::Tip, 110);
                }
                _ if over_it => self.cancel(Tick::Unhover),
                _ => self.after(Tick::Unhover, if matches!(self.panel(),Some(What::Windows(_))) { 460 } else { 260 }),
            }
            if self.panel() == Some(&What::Widget(Island::Ai)) && over_it { return; }
            if windows.is_none() && spot.as_ref().is_some_and(|s| s.1.is_some()) {
                self.after(Tick::Tip, rest);
            }
        } else if self.shown.panel.is_none() && matches!(spot, Some((Act::Open(What::Shot), _))) {
            // Long enough for a pointer that only passes by.
            self.after(Tick::Tip, 140);
        } else if windows.is_some() && self.shown.panel.is_none() {
            self.after(Tick::Tip, if calling { 360 } else { 160 });
        } else if windows.is_none() && spot.is_some_and(|s| s.1.is_some()) {
            self.after(Tick::Tip, rest);
        }
    }
    pub fn session_feedback(&mut self,id:String,value:Option<u8>) {
        let Some((win,slot,Some(place))) = self.hover else {return};
        let Some(n) = self.index(win) else {return};
        let Some((spot,from)) = self.screens[n].spot(slot,place) else {return};
        if self.shown.menu.is_some() {return;}
        let name = match (slot,&spot.act) {
            (Slot::Bar(Island::Apps), Act::App(k)) if k == &id => self.st.app_name(&id).to_string(),
            (_, Act::Tray(i)) if self.st.tray.get(*i).is_some_and(|t| tray_wheel_id(t) == id) =>
                if self.st.tray[*i].pin_key.starts_with("app:profilebrightnesstray:") ||
                    matches!(tray::wheel_target(&self.st.tray[*i]), tray::WheelTarget::Brightness) {
                    crate::views::quick::profile_name(&spot.label).to_owned()
                } else {
                    spot.label.clone()
                },
            _ => return,
        };
        let monitor = self.screens[n].m.id;
        let level = value.map_or_else(||tr("No audio session").to_string(),lunet_core::i18n::percent);
        let text = format!("{name} · {level}");
        if self.soft && matches!(slot, Slot::Bar(Island::Apps | Island::Tray | Island::Status | Island::Controls(_))) {self.close(false);}
        self.cancel(Tick::Tip);
        self.shown.tip = Some(Panel {what:What::Tip(text),monitor,from});
        self.dirty |= topic::VIEW;
        self.after(Tick::SessionTip,1200);
    }
    fn hide_tip(&mut self) {
        self.cancel(Tick::SessionTip);
        self.cancel(Tick::Tip);
        if self.shown.tip.take().is_some() {
            self.dirty |= topic::VIEW;
        }
    }
    /// The pointer has rested on something long enough.
    // Repaint a visible reading in place. Do not restart the hover delay
    // when Windows reports a change from a keyboard or external device.
    pub fn refresh_speaker_tip(&mut self) {
        let Some((win, slot @ Slot::Bar(Island::Status | Island::Tray | Island::Controls(_)), Some(place))) = self.hover else { return };
        if self.shown.tip.is_none() || !self.st.cfg.bar.show_sound { return; }
        let Some((s, _)) = self.index(win).and_then(|n| self.screens[n].spot(slot, place)) else { return };
        if !matches!(s.unit.as_deref(), Some("sound")) { return; }
        
        if let Some(Panel { what: What::Tip(value), .. }) = &mut self.shown.tip {
            let new_value = crate::views::bar::speaker_tip(&self.st);
            
            if *value != new_value {
                *value = new_value;
                self.dirty |= topic::VIEW;
            }
        }
    }
    pub fn show_tip(&mut self) {
        let Some((win, slot, Some(place))) = self.hover else { return };
        let Some(n) = self.index(win) else { return };
        if !matches!(self.grab, Grab::None) || self.shown.menu.is_some() {
            return;
        }
        let Some((s, r)) = self.screens[n].spot(slot, place).map(|(s, r)| (s.clone(), r)) else { return };
        let mon = self.screens[n].m.id;
        if slot == Slot::Bar(Island::Ai) && self.st.cfg.ai.open_on_hover &&
            matches!(s.act, Act::Toggle(What::Widget(Island::Ai))) && (self.soft || self.panel().is_none()) {
            if self.widget_click.is_none() && self.panel() != Some(&What::Widget(Island::Ai)) {
                self.open_soft(What::Widget(Island::Ai), mon, r);
                // Reuse the live local reader. Hovering repeatedly must never
                // launch an account request or reset the completion marker.
                self.st.expanded_limit = None;
                self.refresh_spend(false);
            }
            return;
        }
        if let (Act::App(id), Slot::Bar(_)) = (&s.act, slot) {
            if self.st.tasks.iter().any(|t| t.id == *id && !t.windows.is_empty()) {
                if self.soft || self.shown.panel.is_none() {
                    self.open_soft(What::Windows(id.clone()), mon, r);
                }
                return;
            }
        }
        if matches!(s.act, Act::Open(What::Shot)) && self.shown.panel.is_none() {
            return self.open_soft(What::Shot, mon, r);
        }
        let tip = if matches!(slot, Slot::Bar(Island::Status | Island::Tray | Island::Controls(_))) && s.unit.as_deref() == Some("battery") {
            if self.power() { self.refresh_power(); }
            self.st.battery.as_ref().map(crate::views::bar::battery_tip)
        } else { s.tip };
        if let Some(t) = tip.filter(|t| !t.is_empty()) {
            if self.soft {
                self.close(false);
            }
            self.shown.tip = Some(Panel { what: What::Tip(t), monitor: mon, from: r });
            self.dirty |= topic::VIEW;
        }
    }

    fn press(&mut self, h: isize, button: Button, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        self.widget_click = None;
        self.cancel(Tick::WidgetClick);
        if matches!(self.grab, Grab::Window) {
            // Any other button means "never mind".
            win::capture(None);
            return self.let_go();
        }
        let (x, y) = self.screens[n].desktop_point(sx, sy);
        self.point(n, Some((x, y)));
        self.hide_tip();
        self.show_focus(None);
        let hit = self.screens[n].hit(&self.st, x, y);
        if let Some(last) = self.tray_click.as_ref().filter(|p| p.profile) {
            let same = hit.is_some_and(|(slot,place)| {
                let Some((spot,_)) = place.and_then(|p| self.screens[n].spot(slot,p)) else { return false; };
                let Act::Tray(i) = spot.act else { return false; };
                self.st.tray.get(i).is_some_and(|t| last.accepts(t,self.screens[n].m.id,slot))
            });
            if button != Button::Left || !same {
                self.tray_click = None;
                self.cancel(Tick::TrayClick);
            }
        }
        if self.shown.menu.is_some() && !matches!(hit, Some((Slot::Menu, _))) {
            self.close_menu();
            // The menu was in the way of whatever is under it: this click only closed it.
            return;
        }
        // Catch the second press in the original artwork even if an embedded
        // widget has already replaced it or the percentage changed in between.
        if let Some((when, at)) = self.codex_click {
            if button == Button::Left && when.elapsed() <= tray::double_click_time()
                && at.monitor == self.screens[n].m.id && (x-at.x).hypot(y-at.y) <= 6.
                && crate::views::bar::codex_shortcut(&self.st)
                && (self.panel() == Some(&What::Widget(Island::Ai)) || matches!(hit, Some((Slot::Bar(Island::Ai), _)))) {
                self.codex_click = None;
                self.grab = Grab::CodexAgain(at);
                win::capture(Some(h));
                return;
            }
        }
        // An embedded player can also replace the track under the pointer.
        if !self.st.cfg.bar.floating_panels && self.panel() == Some(&What::Player) {
            if let Some((when, at, app, title)) = self.track_click.take() {
                if button == Button::Left && when.elapsed() <= lunet_platform::tray::double_click_time()
                    && at.monitor == self.screens[n].m.id && (x - at.x).hypot(y - at.y) <= 5.0
                    && self.st.track.as_ref().is_some_and(|t| t.app == app && t.title == title)
                    && crate::views::home::track_target(&self.st, &app, &title).is_some()
                {
                    self.grab = Grab::TrackAgain(at, app, title);
                    win::capture(Some(h));
                    return;
                }
            }
        }
        if let Some((slot @ (Slot::Shelf|Slot::Stack(_)),place))=hit{
            if !self.run.hands_off && self.shown.panel.is_none() && wins::foreground()!=h {
                self.before=wins::foreground();
                win::focus(h);
            }
            if let Slot::Stack(i)=slot {
                let r=self.screens[n].surface(slot).unwrap().rect;
                self.activate_stack(i);
                if button==Button::Left {
                    if let Some(grip)=shf::grip(r,x,y){
                        self.grab=Grab::ShelfFrame{grip,rect:r,start:(x,y)};
                        win::capture(Some(h));
                    }
                    return;
                }
            }
            if button==Button::Right && self.st.shelf_on(shf::MENU) {
                let key=place.and_then(|p|self.screens[n].spot(slot,p)).and_then(|(spot,_)|match &spot.act{
                    Act::Tool(crate::tools::Action::Extra(crate::extras::Command::Carry(Some(k))))=>Some(k.clone()),
                    _=>None,
                }).or_else(||self.st.extra.more.shelf.current().map(str::to_owned));
                self.open_menu(What::Menu(Menu::Shelf(key)),self.screens[n].m.id,x,y);
                return;
            }
        }
        if button==Button::Left && matches!(hit,Some((Slot::Shelf,None))) && self.shown.menu.is_none(){
            if let Some(s)=self.screens[n].surface(Slot::Shelf){
                if let Some(grip)=crate::extras::shelf::grip(s.rect,x,y){
                    self.grab=Grab::ShelfFrame{grip,rect:s.rect,start:(x,y)};
                    self.shown.tip=None;
                    win::shelf_cursor(Some(grip));
                    win::capture(Some(h));
                    return;
                }
            }
        }
        let Some((slot, place)) = hit else {
            if (self.screens[n].full_width() || !self.st.cfg.bar.continuous) && self.screens[n].side == crate::overlay::Side::Here {
                if button == Button::Right {
                    self.open_menu(What::Menu(Menu::Bar), self.screens[n].m.id, x, y);
                } else if button == Button::Left && self.shown.panel.is_some() {
                    self.close(false);
                }
            }
            return;
        };
        let Some((spot, r)) = place.and_then(|p| self.screens[n].spot(slot, p)).map(|(s, r)| (s.clone(), r)) else {
            // Only empty chrome can grab the sheet. Search, close, minimize and
            // all navigation buttons already have their own hit targets.
            if slot == Slot::Sheet && button == Button::Left && matches!(self.panel(),Some(What::Settings(_))) {
                let screen = &self.screens[n];
                if let Some(sheet) = screen.surface(slot) {
                    let k = screen.scale / screen.m.scale;
                    let (dx,dy) = (x*k-sheet.rect.x,y*k-sheet.rect.y);
                    if (0.0..66.0).contains(&dy) {
                        self.grab = Grab::Settings { monitor: screen.m.id, dx, dy };
                        if wins::foreground() != h { self.keep_open(h); }
                        win::capture(Some(h));
                        return;
                    }
                }
            }
            // On an empty part of the bar the right button still means the bar's menu.
            if self.is_island(n, slot) && button == Button::Right {
                self.open_menu(What::Menu(Menu::Bar), self.screens[n].m.id, x, y);
            } else {
                self.set_field(self.home_field());
            }
            return;
        };
        let place = place.unwrap();
        if button == Button::Left && matches!(self.panel(), Some(What::Home | What::Clips)) {
            if let Some(id) = spot.take {
                let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
                if ctrl || shift {
                    self.mark_clip(id, ctrl, shift);
                    return;
                }
            }
        }
        if button != Button::Left || !matches!(spot.act, Act::Toggle(What::Widget(Island::Ai))) {
            self.codex_click = None;
        }
        if button != Button::Left || !matches!(spot.act, Act::Toggle(What::Player)) {
            self.track_click = None;
        }
        // A tray right-click hands focus over on release, after the click is confirmed.
        if button != Button::Right || !matches!(spot.alt, Act::TrayMenu(_)) {
            self.resume_tray_input(h);
        }
        // Using a panel that opened by itself makes it stay, and gives it the keyboard.
        if self.soft && button == Button::Left && (matches!(spot.act, Act::Field(_))
            || slot == Slot::Pop && self.panel() == Some(&What::Widget(Island::Ai))) {
            self.keep_open(h);
        }
        // Back from another window to one of ours that stayed open.
        if slot == Slot::Sheet && matches!(self.panel(), Some(What::Settings(_) | What::Welcome(_))) && wins::foreground() != h {
            self.keep_open(h);
        }
        win::capture(Some(h));
        self.grab = match (&spot.act, button) {
            (Act::Tool(crate::tools::Action::Picture(crate::picture_editor::Command::Canvas)), Button::Left) => {
                self.mark_pic(r, x, y, false);
                Grab::Picture(r)
            }
            (Act::Slide(s), Button::Left) => {
                let thick = spot.r.h > 26.0;
                self.slide(s, r, thick, x);
                Grab::Slide(s.clone(), r, thick)
            }
            (Act::Field(f), Button::Left) => {
                self.set_field(Some(*f));
                self.place_caret(n, slot, *f, x, win::held(VK_SHIFT));
                Grab::Text(*f, slot)
            }
            _ => {
                if button == Button::Left && matches!(slot, Slot::Bar(_)) {
                    self.squeeze(n, slot, true);
                }
                self.feel(n, slot, place, Some((x, y)));
                let shelf=match &spot.act{
                    Act::Tool(crate::tools::Action::Extra(crate::extras::Command::Carry(p)))=>Some(p.clone()),
                    _=>None
                };
                Grab::Press { win: h, slot, place, target: press_target(&self.st, &spot), button, x, y, drag: spot.drag.clone(), take: spot.take, shelf,stack: matches!(spot.act, Act::ShotStack(_)), ctrl_icon: ctrl_held(), unit: spot.unit.clone() }
            }
        };
    }
    /// What was pressed gives way and lights up at that point; `None` when it is let go.
    fn feel(&mut self, n: usize, slot: Slot, place: Place, at: Option<(f32, f32)>) {
        let k = self.screens[n].scale / self.screens[n].surface_scale(slot);
        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
            s.page.press(cx, place, at.map(|(x, y)| (x * k - s.rect.x, y * k - s.rect.y)))?;
            match s.page.spot(place).and_then(|p| p.pic.as_ref()) {
                Some(key) => s.page.poke(cx, key, if at.is_some() { Poke::Down } else { Poke::Up }),
                None => Ok(()),
            }
        });
    }
    /// A panel that has grown out of an island takes its place, but is not the bar.
    fn is_island(&self, n: usize, slot: Slot) -> bool {
        matches!(slot, Slot::Bar(_)) && matches!(self.screens[n].surface(slot).map(|s| &s.what), Some(What::Island(_)))
    }
    /// The glass gives way a little under the finger.
    fn squeeze(&mut self, n: usize, slot: Slot, down: bool) {
        let on = if down { self.motion.feedback() } else { self.motion.bounce() };
        let island = matches!(self.screens[n].surface(slot).map(|s| &s.what), Some(What::Island(i)) if !matches!(*i, Island::Apps | Island::Ai | Island::Pill));
        // Letting go always counts, whatever the island has become since.
        if !down || island && !self.motion.reduced {
            let _ = self.screens[n].with(&self.st, self.motion, slot, |_, s| s.glass.press(down, on));
        }
    }

    fn first_widget_click(&mut self, at: At, what: What) {
        if !self.soft && self.panel() == Some(&what) {
            self.act(Act::Toggle(what), at);
            return;
        }
        // Coalesce Codex presses before starting the lifetime usage scan.
        self.widget_click = Some((at, what, wins::foreground()));
        self.after(Tick::WidgetClick, (tray::double_click_time().as_millis() as u64).min(210));
    }

    fn click_codex(&mut self, n: usize, at: At, second: bool) {
        if !second { self.codex_click = Some((Instant::now(), at)); }
        match codex_gesture(self.st.cfg.ai.open_on_hover, second) {
            CodexGesture::Limits => self.first_widget_click(at, What::Widget(Island::Ai)),
            CodexGesture::Switch => self.launch_from_widget(n, at, crate::views::bar::codex_target(&self.st)),
            CodexGesture::Consumed => {}
        }
    }

    fn launch_from_widget(&mut self, n: usize, at: At, target: Act) {
        self.hide_tip();
        self.cancel(Tick::Unhover);
        let minimize = match (&target, at.slot) {
            (Act::Window(hwnd), Slot::Bar(Island::Ai)) => {
                let front = wins::root_owner(wins::foreground());
                let ours = self.screens.iter().any(|s| s.input == front);
                let previous = if self.before != 0 { wins::root_owner(self.before) } else { self.st.active };
                codex_should_minimize(*hwnd, wins::minimized(*hwnd), front, ours, previous)
            }
            _ => false,
        };
        if let Slot::Bar(island) = at.slot {
            let action = if minimize { Poke::Dip } else { Poke::Raise };
            let animate = self.st.cfg.look.animate_windows && !self.motion.reduced;
            self.screens[n].launch_pending = animate.then_some((island, action));
            self.dirty |= topic::VIEW;
        }
        // Dispatch exactly one native action on release, even if the hover
        // panel is visible. Icon feedback has no timer that can reactivate it.
        if let Act::Window(hwnd) = target {
            self.close(false);
            if minimize { wins::minimize(hwnd); } else { wins::activate(hwnd); }
        } else {
            self.act(target, at);
        }
    }

    fn release(&mut self, h: isize, button: Button, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        if matches!(self.grab, Grab::Window | Grab::Settings {..} | Grab::ShelfFrame{..}) {
            self.moved(h, sx, sy);
        }
        let (x, y) = self.screens[n].desktop_point(sx, sy);
        let monitor = self.screens[n].m.id;
        let grab = std::mem::replace(&mut self.grab, Grab::None);
        win::capture(None);
        match grab {
            Grab::ShelfFrame{..} => {
                win::shelf_cursor(None);
                self.save_shelf_frame();
            }
            Grab::Settings { .. } => {
                win::shelf_cursor(None);
                let target = self.shown.panel.as_ref().filter(|p| matches!(p.what, What::Settings(_)))
                    .and_then(|p| self.screen(p.monitor)).filter(|s| s.input != h);
                if let Some(dest) = target {
                    if !self.run.hands_off && wins::foreground() == h { win::focus(dest.input); }
                    return;
                }
            }
            Grab::CodexAgain(at) => {
                if button == Button::Left && at.monitor == monitor && (x-at.x).hypot(y-at.y) <= 7. {
                    return self.click_codex(n, at, true);
                }
            }
            Grab::TrackAgain(at, app, title) => {
                if button == Button::Left && at.monitor == monitor && (x - at.x).hypot(y - at.y) <= 6.0
                    && self.st.track.as_ref().is_some_and(|t| t.app == app && t.title == title)
                {
                    if let Some(target) = crate::views::home::track_target(&self.st, &app, &title) {
                        return self.launch_from_widget(n, at, target);
                    }
                }
            }
            Grab::Press { win, slot, place, target, button: b, .. } if win == h && b == button => {
                self.squeeze(n, slot, false);
                self.feel(n, slot, place, None);
                let hit = self.screens[n].hit(&self.st, x, y);
                let Some((spot, from)) = self.screens[n].spot(slot, place).map(|(s, r)| (s.clone(), r)) else { return };
                // The page may have changed in the meantime; then this is a different button.
                if hit != Some((slot, Some(place))) || press_target(&self.st, &spot) != target {
                    return;
                }
                let at = At { monitor, slot, from, x, y };
                match button {
                    Button::Left => {
                        // Leave real notification icons alone. Only Lunet's
                        // voice button and Discord task button have this shortcut.
                        if self.voice_button(&spot.act, spot.unit.as_deref(), at) { return; }
                        if matches!(slot,Slot::Bar(Island::Ai)) && matches!(spot.act,Act::Toggle(What::Widget(Island::Ai)))
                            && crate::views::bar::codex_shortcut(&self.st) {
                            let from = self.screens[n].surface(slot).and_then(|s| s.launch_rect()).unwrap_or(at.from);
                            let at = At { from, ..at };
                            return self.click_codex(n, at, false);
                        }
                        if matches!(slot,Slot::Bar(Island::Pill)) && matches!(spot.act,Act::Toggle(What::Player)) {
                            if let Some(t) = &self.st.track {
                                if let Some((_, original, _, _)) = self.track_click.take().filter(|(time,m,app,title)|
                                    time.elapsed() <= tray::double_click_time() && m.monitor == monitor &&
                                    (x-m.x).hypot(y-m.y) <= 7. && *app == t.app && *title == t.title) {
                                    if let Some(target) = crate::views::home::track_target(&self.st,&t.app,&t.title) {
                                        return self.launch_from_widget(n, original, target);
                                    }
                                }
                                let from = self.screens[n].surface(slot).and_then(|s| s.launch_rect()).unwrap_or(at.from);
                                let at = At { from, ..at };
                                self.track_click = Some((Instant::now(), at, t.app.clone(), t.title.clone()));
                                // TrackAgain catches a second click even after an embedded
                                // player has replaced its source. No double-click timeout here.
                                return self.act(Act::Toggle(What::Player), at);
                            }
                        }
                        self.act(spot.act, at)
                    },
                    Button::Right => {
                        // The menu is about this one, so the card next to the results should be too.
                        if let Act::Result(i) = spot.act {
                            self.st.selected = i;
                            self.dirty |= topic::SEARCH;
                        }
                        let act = match (&spot.alt, slot) {
                            (_,Slot::Bar(Island::Ai)) if crate::views::bar::codex_shortcut(&self.st) => Act::Open(What::Menu(Menu::Codex)),
                            (Act::None, _) if self.is_island(n, slot) => Act::Open(What::Menu(Menu::Bar)),
                            (Act::TrayMenu(i), _) if win::held(VK_SHIFT) => {
                                let Some(icon) = self.st.tray.get(*i) else { return };
                                let pid = lunet_platform::tray::owner_pid(icon);
                                let end = (pid != 0 && !wins::is_shell(pid)).then_some(pid);
                                Act::Open(What::Menu(Menu::Tray(end, icon.pin_key.clone())))
                            }
                            _ => spot.alt,
                        };
                        self.act(act, at);
                    }
                    Button::Middle => match spot.act {
                        Act::App(id) if slot == Slot::Bar(Island::Apps) && self.st.cfg.bar.middle_click_closes => self.act(Act::CloseApp(id), at),
                        Act::App(id) => self.act(Act::NewWindow(id), at),
                        Act::Tray(i) => self.tray_icon(i,at,lunet_platform::tray::Click::Middle),
                        Act::Window(w) => self.act(Act::CloseWindow(w), at),
                        _ => {}
                    },
                }
            }
            Grab::Press { slot, place, .. } => {
                self.squeeze(n, slot, false);
                self.feel(n, slot, place, None);
            }
            Grab::Slide(s, ..) => self.slide_end(&s),
            Grab::FolderTile | Grab::FolderApp => {
                use crate::views::start::{dragging,Favorite};
                let hit = self.start_drop(n,x,y);
                let source = std::mem::take(&mut self.st.drag_favorite);
                let item = dragging(&self.st);
                self.st.moving_app = None;
                self.st.moving_tile = None;
                self.st.tile_target = None;
                self.st.favorite_target = None;
                if matches!(button,Button::Left) && self.panel()==Some(&What::Start) {
                    match (item,hit) {
                        (Some(item),Some(Act::FavoriteSlot(i))) => {
                            self.set_favorite(item,Some(i));
                            self.st.start_all = false;
                            self.st.start_folder = None;
                            self.st.from_favorites = false;
                            self.set_field(Some(Field::Search));
                        }
                        (Some(item),Some(Act::UnfavoriteDrop)) if source => self.set_favorite(item,None),
                        (Some(Favorite::Folder(from)),Some(Act::StartFolder(to))) if !source => {
                            self.act(Act::MoveTile(from,to),self.keyboard());
                        }
                        (Some(Favorite::App(id)),Some(Act::StartFolder(i))) if i < crate::views::start::folder_count(&self.st) => {
                            self.set(|c| { c.search.app_folders.insert(id,i); });
                            self.st.start_all = false;
                            self.st.from_favorites = false;
                            self.st.start_folder = Some(i);
                            self.st.folder_page = 0;
                            self.set_field(None);
                        }
                        _ => {}
                    }
                }
                self.dirty |= topic::VIEW;
            }
            Grab::Picture(r)=>self.mark_pic(r,x,y,true),
            Grab::QuickMove(source) => {
                let drag=self.st.quick_drag.take();
                self.dirty |= topic::VIEW;
                if button!=Button::Left || self.panel()!=Some(&What::Quick(Quick::Main)){return}
                let Some((slot,Some(place)))=self.screens[n].hit(&self.st,x,y) else{return};
                if slot!=source {return}
                let Some((spot,r))=self.screens[n].spot(slot,place) else{return};
                if let (Some((key,..)),Some(to))=(drag,spot.drag.clone()) {
                    let mut bar=self.st.cfg.bar.clone();
                    let order=crate::views::quick::tray_keys(&self.st);
                    if crate::views::quick::reorder(&mut bar,order,&key,&to,(x-r.cx()).abs()<11.0 && (y-r.cy()).abs()<12.0,self.st.tray_group.is_some()) {
                        if to=="out" {self.st.tray_group=None;}
                        self.set(|c| c.bar=bar);
                    }
                }
            }
            Grab::Icon => {self.move_icon(n,x);self.finish_icon(button==Button::Left);}
            Grab::App(id, _) => self.drop_app(n, &id),
            Grab::Island(..) => {
                self.end_layout();
                self.shown.held = None;
                self.dirty |= topic::VIEW;
            }
            Grab::Window => self.drop_window(),
            _ => {}
        }
        // What was pressed may have taken the bar off this screen.
        if let Some(n) = self.screens.iter().position(|s| s.m.id == monitor) {
            self.point(n, Some((x, y)));
        }
    }
    /// The button was released where we could not see it.
    pub fn let_go(&mut self) {
        match std::mem::replace(&mut self.grab, Grab::None) {
            Grab::None | Grab::TrackAgain(..) | Grab::CodexAgain(_) => {}
            Grab::Press { win, slot, place, .. } => {
                if let Some(n) = self.index(win) {
                    self.squeeze(n, slot, false);
                    self.feel(n, slot, place, None);
                }
            }
            Grab::Slide(s, ..) => self.slide_end(&s),
            Grab::FolderTile | Grab::FolderApp => {
                self.st.moving_tile = None;
                self.st.tile_target = None;
                self.st.drag_favorite = false;
                self.st.favorite_target = None;
                self.st.moving_app = None;
                self.dirty |= topic::VIEW;
            }
            Grab::Picture(_)=>if let Some(e)=&mut self.st.extra.pictures.editor {e.drag=None;self.dirty|=topic::VIEW;},
            Grab::QuickMove(_) => {self.st.quick_drag=None;self.dirty |= topic::VIEW;}
            Grab::Icon=>self.finish_icon(false),
            Grab::App(id, win) => {
                self.st.extra.drop_target=None;
                if let Some(n) = self.index(win) {
                    self.drop_app(n, &id);
                }
                self.end_layout();
            }
            Grab::Island(..) => {
                self.end_layout();
                self.shown.held = None;
                self.dirty |= topic::VIEW;
            }
            Grab::Window => {
                self.shown.cargo = None;
                self.dirty |= topic::VIEW;
            }
            Grab::ShelfFrame{..}=>win::shelf_cursor(None),
            Grab::Text(..) | Grab::Settings {..} => {}
        }
    }

    fn slide(&mut self, s: &Slide, r: Rect, thick: bool, x: f32) {
        let v = if thick { (x - r.x - r.h / 2.0) / (r.w - r.h) } else { (x - r.x) / r.w };
        self.slide_to(s, v.clamp(0.0, 1.0));
    }
    pub fn slide_to(&mut self, s: &Slide, v: f32) {
        match s {
            Slide::Volume => {
                if self.st.sound.muted && v > 0.0 {
                    let _ = self.to.audio.send(audio::Cmd::ToggleMute);
                }
                (self.st.sound.volume, self.st.sound.muted) = (v, false);
                let _ = self.to.audio.send(audio::Cmd::Volume(v));
                self.dirty |= topic::SOUND;
            }
            Slide::App(exe) => {
                for x in self.st.sound.sessions.iter_mut().filter(|x| x.exe == *exe) {
                    x.volume = v;
                }
                let _ = self.to.audio.send(audio::Cmd::Session(exe.clone(), v));
                self.dirty |= topic::SOUND;
            }
            Slide::Brightness(m) => {
                for x in self.st.screens.iter_mut().filter(|x| x.monitor == *m) {
                    x.level = v;
                }
                let _ = self.to.light.send(lunet_platform::power::Cmd::Set(*m, v));
                if let Some(profile) = self.st.armoury.filter(|a| self.st.cfg.bar.brightness_sync && a.monitor == *m) {
                    self.set(|c| c.bar.brightness_levels[profile.selected] = (v * 100.0).round() as u8);
                }
                self.dirty |= topic::SOUND;
            }
            Slide::Preset(m, index, asus) => {
                let value = (v * 100.0).round() as u8;
                if *asus {
                    self.set(|c| c.bar.brightness_levels[*index] = value);
                    if self.st.cfg.bar.brightness_sync && self.st.armoury.is_some_and(|a| a.monitor == *m && a.selected == *index) {
                        self.slide_to(&Slide::Brightness(*m), v);
                    }
                } else {
                    self.set(|c| c.bar.brightness_presets[*index] = value);
                }
            }
            Slide::Seek => {
                if let Some(t) = &mut self.st.track {
                    (t.position, t.at) = (t.duration * v as f64, Instant::now());
                    self.dirty |= topic::MEDIA;
                }
            }
            Slide::Width=>{self.st.extra.more.test_width=Some(v);self.dirty|=topic::VIEW;}
            Slide::Shape(p)=>self.set(|c|p.assign(&mut c.tools.shape,v)),
            Slide::Tint => self.set(|c| c.look.tint = 0.3 + 0.65 * v),
            Slide::StripChannel(n, i) => {
                let mut rgba = self.st.strip_rgba(*n);
                rgba[*i] = (v * 255.0).round() as u8;
                self.set(|c| {
                    let bg = &mut c.bar.backgrounds[*n];
                    if bg.style == lunet_core::config::StripStyle::Opaque && *i == 3 && rgba[3] < 255 {
                        bg.style = lunet_core::config::StripStyle::Clear;
                    }
                    bg.color = Some(rgba);
                });
            }
            // A cubic scale leaves space at the bottom for precise small radii.
            Slide::StripRadius(n) => self.set(|c| {
                let bg = &mut c.bar.backgrounds[*n];
                bg.blur_radius = (750.0 * v.powi(3)).round();
                if !matches!(bg.style, lunet_core::config::StripStyle::Blur | lunet_core::config::StripStyle::Acrylic) {
                    bg.style = lunet_core::config::StripStyle::Blur;
                }
            }),
            Slide::IconSize => self.set(|c| c.bar.icon_size = (Bar::ICON_SIZE_MIN + (Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN) * v).round()),
            Slide::PreviewSize => self.set(|c| c.bar.set_preview_slider(v)),
        }
    }
    fn slide_end(&mut self, s: &Slide) {
        // A song is moved once, when the finger lifts.
        if let (Slide::Seek, Some(t)) = (s, &self.st.track) {
            let _ = self.to.media.send(lunet_platform::media::Cmd::Seek(t.position));
        }
    }

    fn follow_quick(&mut self,n:usize,slot:Slot,x:f32,y:f32) {
        if let (Some((_,px,py)),Some(s))=(&mut self.st.quick_drag,self.screens[n].surface(slot)) {
            *px=x-s.rect.x;
            *py=y-s.rect.y;
            self.dirty|=topic::VIEW;
        }
    }
    fn start_drop(&self,n:usize,x:f32,y:f32) -> Option<Act> {
        let (Slot::Pop,Some(place)) = self.screens[n].hit(&self.st,x,y)? else {return None};
        Some(self.screens[n].spot(Slot::Pop,place)?.0.act.clone())
    }

    fn follow_folder_drag(&mut self,n:usize,x:f32,y:f32) {
        let Some(panel) = self.screens[n].surface(Slot::Pop) else {return};
        self.st.drag_at = (x-panel.rect.x,y-panel.rect.y);
        let hit = self.start_drop(n,x,y);
        let favorite = match hit {Some(Act::FavoriteSlot(i))=>Some(i),_=>None};
        if self.st.favorite_target != favorite {
            self.st.favorite_target = favorite;
            self.dirty |= topic::VIEW;
        }
        if self.st.moving_tile.is_some() && !self.st.drag_favorite {
            let next = match hit {Some(Act::StartFolder(i))=>Some(i),_=>None};
            if next != self.st.tile_target {
                self.st.tile_target = next;
                self.dirty |= topic::VIEW;
            }
        }
        let _ = self.screens[n].with(&self.st,self.motion,Slot::Pop,|cx,s| s.page.follow_drag(cx));
    }

    fn drag_app(&mut self, n: usize, x: f32, y:f32) {
        let Grab::App(id, _) = &self.grab else { return };
        let id = id.clone();
        let motion=self.motion; let scale = self.screens[n].scale;
        let _ = self.screens[n].with(&self.st, self.motion, Slot::Bar(Island::Apps), |_, s| {
            s.page.held = Some(id.clone());
            s.page.carry(&id, x - s.rect.x, scale, motion.follow())
        });
        // The others make room.
        let Some(s) = self.screens[n].surface(Slot::Bar(Island::Apps)) else { return };
        let centres: Vec<(String, f32)> = s.page.out.spots.iter().filter_map(|p| Some((p.drag.clone()?, p.r.cx() + s.rect.x))).collect();
        let Some(from) = centres.iter().position(|c| c.0 == id) else { return };
        if self.st.on(lunet_core::tools::Feature::Groups) && self.st.group(&id).is_none(){
            let target=s.page.out.spots.iter().find(|p|p.drag.as_ref().is_some_and(|v|v!=&id)
                && (p.r.cx()+s.rect.x-x).abs() < p.r.w*0.29 && (p.r.cy()+s.rect.y-y).abs()<=p.r.h*0.6)
                .and_then(|p|p.drag.clone());
            if target!=self.st.extra.drop_target{self.st.extra.drop_target=target;self.dirty|=topic::APPS;}
            if self.st.extra.drop_target.is_some(){return}
        }
        let to = drop_index(&centres.iter().map(|c| c.1).collect::<Vec<_>>(), from, x);
        if to != from {
            let place = |st: &State, k: &str| st.order.iter().position(|o| o == k);
            if let (Some(a), Some(b)) = (place(&self.st, &id), place(&self.st, &centres[to].0)) {
                move_item(&mut self.st.order, a, b);
                self.windows();
            }
        }
    }
    fn drop_app(&mut self, n: usize, _id: &str) {
        self.commit_app_move(n,_id);
        self.end_layout();
    }
    fn commit_app_move(&mut self, n:usize, _id:&str) {
        let _ = self.screens[n].with(&self.st, self.motion, Slot::Bar(Island::Apps), |_, s| s.page.held = None);
        self.dirty |= topic::APPS;
        if let Some(target)=self.st.extra.drop_target.take().filter(|_|self.st.on(lunet_core::tools::Feature::Groups)) {
            let name=format!("{} {}",lunet_core::i18n::tr("Folder"),self.st.cfg.tools.groups.len()+1);
            let mut pins=self.st.pins().to_vec();
            for id in [target.as_str(),_id] {if !pins.iter().any(|a|a==id){pins.push(id.into());}}
            self.set(|c|{c.tools.move_into(_id,&target,name);c.bar.pins=Some(pins);});
            return
        }
        let pins: Vec<String> = self.st.order.iter().filter(|o| self.st.pins().contains(o)).cloned().collect();
        if pins != self.st.pins() {
            self.set(|c| c.bar.pins = Some(pins));
        }
    }
    fn drag_island(&mut self, n: usize, i: Island, x: f32) {
        if matches!(i, Island::ShowDesktop | Island::Controls(_)) { return; }
        self.shown.held = Some((i, x));
        self.dirty |= topic::VIEW;
        // The first island to the right of the pointer comes after it.
        let next = self.screens[n].bar.iter().filter(|b| b.0 != i && !matches!(b.0, Island::Controls(_)) && b.1.rect.cx() > x).min_by(|a, b| a.1.rect.x.total_cmp(&b.1.rect.x)).map(|b| b.0);
        let mut order = self.st.cfg.bar.order.clone();
        order.retain(|o| *o != i);
        let at = next.and_then(|k| order.iter().position(|o| *o == k)).unwrap_or(order.len());
        order.insert(at, i);
        if order != self.st.cfg.bar.order {
            self.set(|c| c.bar.order = order);
        }
    }

    fn wheel(&mut self, h: isize, delta: i32, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        let (x, y) = self.screens[n].desktop_point(sx, sy);
        let Some((slot, place)) = self.screens[n].hit(&self.st, x, y) else { return };
        if matches!(slot,Slot::Shelf|Slot::Stack(_)) && ctrl_held() && self.st.shelf_on(shf::OPACITY) {
            if let Slot::Stack(i)=slot{self.activate_stack(i);}
            let dim=&mut self.st.extra.more.shelf.dim;
            *dim=(*dim as i32-delta.signum()*5).clamp(0,65) as u8;
            self.dirty|=topic::VIEW;
            return;
        }
        if self.screens[n].surface(slot).is_some_and(|s| s.what == What::Switcher) {
            let steps = wheel_steps(&mut self.session_wheel, "switcher", delta, 120);
            if steps != 0 {
                self.choose(-(steps as isize));
            }
            return;
        }
        if let Some((spot,from))=place.and_then(|p|self.screens[n].spot(slot,p)) {
            if matches!(spot.act,Act::Tool(crate::tools::Action::Audio)) && self.st.on(lunet_core::tools::Feature::Output) && ctrl_held() {
                self.cycle_output(delta);return;
            }
            if let Act::Slide(s @ (Slide::Brightness(_) | Slide::Preset(..))) = &spot.act {
                self.brightness_wheel += delta;
                let steps = self.brightness_wheel / 120;
                self.brightness_wheel %= 120;
                if steps != 0 {
                    let level = spot.value + steps as f32 * self.st.cfg.bar.brightness_step as f32 / 100.0;
                    self.slide_to(&s.clone(), level.clamp(0.0, 1.0));
                }
                return;
            }
            if let Act::Tray(i)=spot.act {
                let monitor=self.screens[n].m.id;
                if self.tray_click.as_ref().is_some_and(|p| p.profile) {
                    self.tray_click = None;
                    self.cancel(Tick::TrayClick);
                }
            self.cancel(Tick::Tip);
                // Pinned icons and the background grid (including open
                // groups) expose the same Act::Tray and the same owner.
                let Some(icon) = self.st.tray.get(i).cloned() else {return};
                let id = tray_wheel_id(&icon);
                match tray::wheel_target(&icon) {
                    tray::WheelTarget::Brightness => {
                        if let Some(s) = self.st.screens.iter().find(|s| s.monitor == monitor) {
                            let steps = wheel_steps(&mut self.session_wheel, &id, delta, 120);
                            if steps == 0 { return; }
                            let v = (s.level + steps as f32 * tray::profile_step(&icon) as f32 / 100.).clamp(0.,1.);
                            self.slide_to(&Slide::Brightness(monitor), v);
                            self.point(n,Some((x,y)));
                            self.session_feedback(id, Some((v*100.).round() as u8));
                            return;
                        }
                    }
                    tray::WheelTarget::Native => {}
                }
                self.hide_tip();
                self.tray_icon(i,At{monitor,slot,from,x,y},tray::Click::Wheel(delta));
                return;
            }
        }
        if slot == Slot::Bar(Island::Apps) {
            let ctx = self.screens[n].ctx;
            if self.st.on(lunet_core::tools::Feature::Pages) && ctx.apps > 0 && !ctrl_held() {
                let pages = self.st.tasks_on(ctx.monitor, ctx.codex_shortcut).len().div_ceil(ctx.apps);
                if pages > 1 {
                    self.st.extra.row_delta -= delta;
                    let steps = self.st.extra.row_delta / 120;
                    self.st.extra.row_delta %= 120;
                    if steps != 0 {
                        let next = (self.st.page_index(ctx.monitor, pages) as i32 + steps).rem_euclid(pages as i32);
                        self.st.extra.page.insert(ctx.monitor, next as usize);
                        self.hide_tip();
                        self.cancel(Tick::Tip);
                        self.dirty |= topic::APPS | topic::VIEW;
                    }
                    return;
                }
            }
            let Some((spot,_)) = place.and_then(|p|self.screens[n].spot(slot,p)) else {return};
            let Act::App(id) = &spot.act else {return};
            let id = id.clone();
            let steps = wheel_steps(&mut self.session_wheel, &id, delta, 60);
            if steps!=0 {
                let mut paths:Vec<_> = self.st.windows_on(&id,self.screens[n].m.id).into_iter()
                    .map(|w|w.exe.clone()).filter(|p|!p.is_empty()).collect();
                if let Some(a) = self.st.app(&id).filter(|a|a.target.to_lowercase().ends_with(".exe")) {
                    paths.push(a.target.clone());
                }
                self.point(n,Some((x,y)));
                self.cancel(Tick::Tip);
                let _ = self.to.audio.send(audio::Cmd::SessionStep(id,paths,steps));
            }
            return;
        }
        let surface = self.screens[n].surface(slot);
        if surface.is_some_and(|s| matches!(s.what, What::Home) &&
            s.page.out.calendar.is_some_and(|a| a.contains(x - s.rect.x, y - s.rect.y))) {
            self.calendar_wheel += delta;
            let steps = self.calendar_wheel / 120;
            self.calendar_wheel %= 120;
            if steps != 0 {
                self.hide_tip();
                self.st.day = crate::views::home::calendar_step(self.st.day, self.st.month, -steps);
                self.dirty |= topic::VIEW;
            }
            return;
        }
        if surface.is_some_and(|s| matches!(s.what, What::Start)) && self.st.moving_app.is_none() {
            if let Some(i) = self.st.start_folder {
                let h = self.screens[n].surface(slot).map_or(0.0,|s|s.rect.h);
                let pages = crate::views::start::folder_pages(&self.st,i,h);
                self.folder_wheel += delta;
                let steps = self.folder_wheel/120;
                self.folder_wheel %= 120;
                self.st.folder_page = (self.st.folder_page as i32 - steps).clamp(0,pages as i32-1) as usize;
                self.dirty |= topic::VIEW;
                return;
            }
        }
        let bar = matches!(self.screens[n].surface(slot).map(|s| &s.what), Some(What::Island(Island::Pill | Island::Status | Island::Tray | Island::Controls(_))));
        if bar {
            // Fine wheels send many small steps.
            self.turned += delta;
            let steps = self.turned / 60;
            if steps != 0 {
                self.turned -= steps * 60;
                self.volume(steps);
            }
            return;
        }
        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
            let what = s.what.clone();
            s.page.scroll(cx, &what, -delta as f32 / 120.0 * NOTCH)
        });
        self.hover = None;
        self.point(n, Some((x, y)));
        self.point_clip();
    }
    /// Louder or quieter, and show how much.
    pub fn volume(&mut self, steps: i32) {
        let _ = self.to.audio.send(audio::Cmd::Step(steps));
        self.st.sound.volume = (self.st.sound.volume + steps as f32 / 100.0).clamp(0.0, 1.0);
        if steps > 0 {
            self.st.sound.muted = false;
        }
        self.volume_shown();
    }
    pub fn volume_shown(&mut self) {
        self.refresh_speaker_tip();
        self.st.volume_until = Some(Instant::now() + Duration::from_millis(1500));
        self.dirty |= topic::SOUND | topic::PILL;
    }

    // Text.

    /// The field that has the caret when nothing else does.
    fn home_field(&self) -> Option<Field> {
        match self.panel()? {
            What::Start if self.st.editing_folder.is_some() => Some(Field::FolderName),
            What::Start if self.st.start_folder.is_some() => None,
            What::Start => Some(Field::Search),
            What::Clips => Some(Field::Clips),
            _ => None,
        }
    }
    fn composing(&self) -> bool {
        self.st.field.and_then(|f| self.st.drafts.get(&f)).is_some_and(TextBox::composing)
    }
    fn cancel_ime(&mut self) {
        if let Some(f) = self.st.field {
            if let Some(t) = self.st.drafts.get_mut(&f) {
                if t.preedit.take().is_some() {
                    self.dirty |= topic::EDIT;
                }
            }
        }
        if let Some((n, _)) = self.front() {
            win::cancel_ime(self.screens[n].input);
        }
    }
    pub fn set_field(&mut self, f: Option<Field>) {
        if self.st.field == f {
            return;
        }
        self.cancel_ime();
        self.commit_field();
        self.st.field = f;
        if let Some(f) = f {
            self.st.drafts.entry(f).or_default();
        }
        self.dirty |= topic::EDIT;
    }
    fn place_caret(&mut self, n: usize, slot: Slot, f: Field, x: f32, select: bool) {
        if self.composing() {
            self.cancel_ime();
        }
        let x = x * self.screens[n].scale / self.screens[n].surface_scale(slot);
        let Some((left, size)) = self.screens[n].surface(slot).and_then(|s| s.page.edit(f).map(|(r, q)| (r.x + s.rect.x, q))) else { return };
        let sh = self.gfx.shared.clone();
        let Some(t) = self.st.drafts.get_mut(&f) else { return };
        let shown = if f == Field::WifiPassword { "•".repeat(t.len()) } else { t.text.clone() };
        t.place(sh.char_at(&shown, size, 400, x - left), select);
        self.dirty |= topic::EDIT;
    }
    /// Typing into a field; `true` when it changed the text.
    fn edit_key(&mut self, f: Field, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let host = self.link_host();
        let t = self.st.drafts.entry(f).or_default();
        let before = t.text.clone();
        match k {
            VK_LEFT => t.go(if ctrl { Move::WordLeft } else { Move::Left }, shift),
            VK_RIGHT => t.go(if ctrl { Move::WordRight } else { Move::Right }, shift),
            VK_HOME => t.go(Move::Start, shift),
            VK_END => t.go(Move::End, shift),
            VK_BACK => t.delete(if ctrl { Move::WordLeft } else { Move::Left }),
            VK_DELETE => t.delete(if ctrl { Move::WordRight } else { Move::Right }),
            VK_A if ctrl => t.select_all(),
            VK_C | VK_X | VK_INSERT if ctrl => {
                let s = t.selected();
                // A password is never copied out.
                if !s.is_empty() && f != Field::WifiPassword {
                    clipboard::write(host, &clipboard::Clip::Text(s));
                    if k == VK_X {
                        t.insert("");
                    }
                }
            }
            VK_V if ctrl => {
                if let Some(clipboard::Clip::Text(s)) = clipboard::read(host) {
                    t.insert(&s);
                }
            }
            _ => return false,
        }
        self.dirty |= topic::EDIT;
        self.st.drafts[&f].text != before
    }
    pub fn ime(&mut self, ime: win::Ime) {
        if self.shown.menu.is_some() {
            return;
        }
        if self.st.field.is_none() {
            self.set_field(self.home_field());
        }
        let Some(f) = self.st.field else { return };
        self.show_focus(None);
        match ime {
            win::Ime::Preedit(s, cursor) => {
                self.st.drafts.entry(f).or_default().set_preedit(&s, cursor);
                self.dirty |= topic::EDIT;
            }
            win::Ime::Commit(s) => {
                let changed = !s.is_empty();
                self.st.drafts.entry(f).or_default().commit_preedit(&s);
                self.dirty |= topic::EDIT;
                if changed {
                    self.edited(f);
                }
            }
            win::Ime::End => {
                if let Some(t) = self.st.drafts.get_mut(&f) {
                    if t.preedit.take().is_some() {
                        self.dirty |= topic::EDIT;
                    }
                }
            }
        }
    }
    pub fn typed(&mut self, c: char) {
        if self.key_used || c.is_control() || win::held(VK_CONTROL) && !win::held(VK_MENU) {
            return;
        }
        if self.shown.menu.is_some() {
            return;
        }
        if self.st.field.is_none() {
            self.set_field(self.home_field());
        }
        let Some(f) = self.st.field else { return };
        self.show_focus(None);
        self.st.drafts.entry(f).or_default().insert(c.encode_utf8(&mut [0; 4]));
        self.dirty |= topic::EDIT;
        self.edited(f);
    }
    /// The text of a field is different now.
    pub fn edited(&mut self, f: Field) {
        match f {
            Field::Search => {
                (self.st.results, self.st.selected) = (crate::search::results(&self.st, self.st.draft(f)), 0);
                self.later(Tick::Files, 120);
                self.dirty |= topic::SEARCH;
            }
            Field::SettingsQuery => {
                self.st.setting_hit = None;
                self.st.settings_scroll = 0.;
                if let Some((n, Slot::Sheet)) = self.front() {
                    let _ = self.screens[n].with(&self.st, self.motion, Slot::Sheet, |cx, s| {
                        if s.page.scroll_position() > 0. { let _ = s.page.scroll(cx, &s.what, -1e6); }
                    });
                }
                self.dirty |= topic::VIEW;
            }
            Field::Town => self.later(Tick::Towns, 350),
            Field::Filter => self.filter_switcher(),
            Field::Clips => self.first_clip(),
            _ => {}
        }
    }

    // The keyboard.

    fn key_down(&mut self, k: u16) {
        if self.st.extra.more.recording_shelf {
            self.key_used=true;
            self.capture_shelf_key(k);
            return
        }
        let k = VIRTUAL_KEY(k);
        self.key_used = false;
        if self.composing() {
            return;
        }
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        if self.shown.panel.is_none() && self.shown.menu.is_none() {
            if self.shown.shelf.is_some() && self.st.can_shelve(){
                let key=match k {
                    VK_V if ctrl && self.st.shelf_on(shf::PASTE)=>Some(shf::Op::Paste),
                    VK_SPACE if !ctrl && self.st.shelf_on(shf::PREVIEW)=>Some(shf::Op::Preview),
                    VK_ESCAPE if self.st.extra.more.shelf.preview.is_some()=>Some(shf::Op::Preview),
                    _=>None,
                };
                if let Some(op)=key{
                    self.key_used=true;
                    let path=self.screens.iter().find_map(|sc|{
                        let (x,y)=sc.desktop_point(self.last.0,self.last.1);
                        let (Slot::Shelf,Some(place))=sc.hit(&self.st,x,y)? else{return None};
                        let (spot,_)=sc.spot(Slot::Shelf,place)?;
                        if let Act::Tool(crate::tools::Action::Extra(crate::extras::Command::Carry(Some(k))))=&spot.act{Some(k.clone())}else{None}
                    });
                    self.shelf_op(op,path);
                }
            }
            return;
        }
        let menu = self.shown.menu.is_some();
        let searching = self.panel() == Some(&What::Start) && !self.st.draft(Field::Search).trim().is_empty();
        if ctrl && matches!(k,VK_Z|VK_Y) && self.st.field.is_none()
            && self.st.on(lunet_core::tools::Feature::UndoMove)
            && (matches!(self.panel(),Some(What::Settings(Page::Bar|Page::Tray|Page::Apps)|What::Quick(Quick::Tray)))
                || self.shown.menu.as_ref().is_some_and(|m|m.what==What::Menu(Menu::Bar))) {
            self.undo_layout(k==VK_Y || shift);
            self.key_used=true;
            return
        }
        match k {
            VK_ESCAPE if menu => return self.close_menu(),
            VK_A | VK_C | VK_Z | VK_ESCAPE if (ctrl || k==VK_ESCAPE) && !menu && self.panel()==Some(&What::Deck(crate::views::deck::Deck::Picture)) => {
                use crate::picture_editor::Command;
                self.picture_command(match k { VK_A=>Command::AllText,VK_C=>Command::CopyText,VK_Z=>Command::Undo,_=>Command::Back });
                self.dirty |= topic::VIEW;
                return;
            }
            VK_F if ctrl && !menu && matches!(self.panel(),Some(What::Settings(_))) => {
                self.show_focus(None);
                self.set_field(Some(Field::SettingsQuery));
                self.st.drafts.entry(Field::SettingsQuery).or_default().select_all();
                self.dirty |= topic::EDIT;
                return;
            }
            VK_ESCAPE if matches!(self.panel(),Some(What::Settings(_))) && !self.st.draft(Field::SettingsQuery).is_empty() => {
                return self.act(Act::ClearSettingsQuery, self.keyboard());
            }
            VK_DOWN if !menu && self.st.field==Some(Field::SettingsQuery) && !self.st.draft(Field::SettingsQuery).trim().is_empty() => {
                if let Some((n,slot))=self.front() {
                    if self.screens[n].spot(slot,Place::Body(0)).is_some() {self.focus_on(n,slot,Place::Body(0));}
                }
                return;
            }
            VK_ESCAPE if !self.st.marked.is_empty() && matches!(self.panel(), Some(What::Clips | What::Home)) => {
                self.st.marked.clear();
                self.st.mark_anchor = None;
                self.dirty |= topic::VIEW;
                return;
            }
            VK_C if ctrl && self.panel() == Some(&What::Home) && self.st.tab == Tab::Stash && !self.st.marked.is_empty() && self.st.field.is_none() => {
                return self.copy_item(self.st.marked[0]);
            }
            VK_ESCAPE if self.st.quick_drag.is_some() => { self.let_go(); win::capture(None); }
            VK_ESCAPE if self.panel() == Some(&What::Start) && (self.st.moving_app.is_some() || self.st.moving_tile.is_some()) => {
                self.let_go();
                win::capture(None);
                return;
            }
            VK_ESCAPE if self.panel() == Some(&What::Start) && self.st.editing_folder.is_some() => {
                return self.act(Act::CancelFolder,self.keyboard());
            }
            VK_ESCAPE if self.panel() == Some(&What::Start) && self.st.start_folder.is_some() => {
                return self.act(Act::StartAll(false),self.keyboard());
            }
            VK_ESCAPE if self.panel() == Some(&What::Start) && self.st.start_system.is_some() && !searching => {
                return self.act(Act::StartSystem(None,0), self.keyboard());
            }
            VK_ESCAPE if self.panel() == Some(&What::Start) && self.st.start_all && !searching => {
                self.st.start_all = false;
                self.st.start_folder = None;
                self.dirty |= topic::VIEW;
                return;
            }
            VK_ESCAPE => {
                match self.st.field {
                    Some(f) if !self.st.draft(f).is_empty() && matches!(f, Field::Search | Field::Filter | Field::Clips) => {
                        self.st.drafts.insert(f, TextBox::default());
                        self.dirty |= topic::EDIT;
                        self.edited(f);
                    }
                    Some(Field::WifiPassword) => {
                        self.set_field(None);
                        self.forget_password();
                        self.dirty |= topic::VIEW;
                    }
                    _ => self.close(true),
                }
                return;
            }
            _ if self.clips_key(k, ctrl, shift) => return,
            VK_TAB => return self.step(if shift { -1 } else { 1 }),
            VK_UP | VK_DOWN if menu => return self.step(if k == VK_UP { -1 } else { 1 }),
            VK_UP | VK_DOWN if searching && self.focus.is_none() => {
                let n = self.st.results.len().min(crate::views::start::ROWS);
                if n > 0 {
                    self.st.selected = (self.st.selected + if k == VK_UP { n - 1 } else { 1 }) % n;
                    self.dirty |= topic::SEARCH;
                }
                return;
            }
            VK_RETURN if self.focus.is_none() => {
                if searching {
                    let hit = self.st.results.get(self.st.selected).cloned();
                    if let Some(h) = hit {
                        let admin = h.more.iter().find(|m| ctrl && matches!(m.2, Act::Admin(_))).map(|m| m.2.clone());
                        self.act(admin.unwrap_or(h.act), self.keyboard());
                    }
                } else if let Some(f) = self.st.field {
                    self.submit(f);
                } else if let Some(What::Welcome(n)) = self.panel() {
                    let next = if *n < 2 { Act::Open(What::Welcome(n + 1)) } else { Act::Close };
                    self.act(next, self.keyboard());
                }
                return;
            }
            VK_RETURN | VK_SPACE if self.focus.is_some() => {
                self.key_used = true;
                return self.press_focus(false);
            }
            VK_APPS | VK_F10 if (k == VK_APPS || shift) && !menu => return self.press_focus(true),
            _ => {}
        }
        if let (Some(f), None) = (self.st.field, self.focus) {
            if self.edit_key(f, k, ctrl, shift) {
                self.edited(f);
            }
            if !matches!(k, VK_UP | VK_DOWN) {
                return;
            }
        }
        match k {
            VK_LEFT | VK_RIGHT if self.nudge(if k == VK_LEFT { -0.05 } else { 0.05 }) => {}
            VK_LEFT => self.go(-1.0, 0.0),
            VK_RIGHT => self.go(1.0, 0.0),
            VK_UP => self.go(0.0, -1.0),
            VK_DOWN => self.go(0.0, 1.0),
            _ => {}
        }
    }
    /// An action started from the keyboard happens on the open panel.
    pub fn keyboard(&self) -> At {
        let monitor = self.shown.panel.as_ref().map_or(self.st.monitor, |p| p.monitor);
        let r = self.screens.iter().find(|s| s.m.id == monitor).and_then(|s| {
            s.island(Island::Pill).or_else(|| s.island(Island::Status))
        }).unwrap_or_default();
        At { monitor, slot: Slot::Pop, from: r, x: r.cx(), y: r.y }
    }
    /// The surface that has the keyboard.
    pub fn front(&self) -> Option<(usize, Slot)> {
        let p = self.shown.menu.as_ref().or(self.shown.panel.as_ref())?;
        let n = self.screens.iter().position(|s| s.m.id == p.monitor)?;
        let slot = [Slot::Menu, Slot::Sheet, Slot::Pop].into_iter().find(|s| self.screens[n].surface(*s).is_some());
        Some((n, slot.or_else(|| crate::overlay::grows_from(&self.st, &p.what).map(Slot::Bar))?))
    }
    /// Move the focus along the reading order.
    fn step(&mut self, by: isize) {
        let Some((n, slot)) = self.front() else { return };
        let Some(s) = self.screens[n].surface(slot) else { return };
        let all = s.page.order();
        if all.is_empty() {
            return;
        }
        let now = self.focus.filter(|f| f.1 == slot).and_then(|f| all.iter().position(|p| *p == f.2));
        let next = match now {
            Some(i) => (i as isize + by).rem_euclid(all.len() as isize) as usize,
            None if by < 0 => all.len() - 1,
            // From a field to what comes after it.
            None => {
                let field = self.st.field.and_then(|f| all.iter().position(|p| matches!(s.page.spot(*p).map(|s| &s.act), Some(Act::Field(g)) if *g == f)));
                field.map_or(0, |i| (i + 1) % all.len())
            }
        };
        self.focus_on(n, slot, all[next]);
    }
    /// Move the focus to the nearest place in a direction.
    fn go(&mut self, dx: f32, dy: f32) {
        let Some((n, slot)) = self.front() else { return };
        let Some(s) = self.screens[n].surface(slot) else { return };
        let all: Vec<(Place, Rect)> = s.page.order().into_iter().filter_map(|p| Some((p, s.page.place(p)?))).collect();
        let here = match self.focus.filter(|f| f.1 == slot).and_then(|f| s.page.place(f.2)) {
            Some(r) => r,
            None => match self.st.field.and_then(|f| s.page.edit(f)) {
                Some((r, _)) => r,
                None => return self.step(1),
            },
        };
        let best = all
            .into_iter()
            .filter_map(|(p, r)| {
                let (ox, oy) = (r.cx() - here.cx(), r.cy() - here.cy());
                let (along, across) = if dx != 0.0 { (ox * dx, (oy.abs() - (r.h + here.h) / 2.0).max(0.0)) } else { (oy * dy, (ox.abs() - (r.w + here.w) / 2.0).max(0.0)) };
                let edge = if dx != 0.0 { along - (r.w + here.w) / 2.0 } else { along - (r.h + here.h) / 2.0 };
                (edge > -4.0 && along > 1.0).then(|| (p, edge.max(0.0) + across * 3.0 + if dx != 0.0 { oy.abs() } else { ox.abs() } * 0.2))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((p, _)) = best {
            self.focus_on(n, slot, p);
        }
    }
    fn focus_on(&mut self, n: usize, slot: Slot, p: Place) {
        let act = self.screens[n].spot(slot, p).map(|s| s.0.act.clone());
        if let Some(Act::Field(f)) = act {
            // A field shows its own caret.
            self.show_focus(None);
            self.set_field(Some(f));
            return;
        }
        if self.st.field.is_some() && self.st.field != self.home_field() {
            self.set_field(None);
        }
        self.show_focus(Some((self.screens[n].input, slot, p)));
    }
    pub fn show_focus(&mut self, f: Option<(isize, Slot, Place)>) {
        if f.is_none() && self.focus.is_none() {
            return;
        }
        if let Some((w, slot, _)) = self.focus.filter(|o| f.is_none_or(|n| (n.0, n.1) != (o.0, o.1))) {
            if let Some(n) = self.index(w) {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.focus(cx, &s.what.clone(), None));
            }
        }
        self.focus = f;
        if let Some((w, slot, p)) = f {
            if let Some(n) = self.index(w) {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.focus(cx, &s.what.clone(), Some(p)));
                self.focus_name = self.screens[n].spot(slot, p).map(|s| s.0.label.clone()).unwrap_or_default();
            }
        }
        crate::uia::focused(self);
    }
    fn press_focus(&mut self, menu: bool) {
        let Some((w, slot, p)) = self.focus else { return };
        let Some(n) = self.index(w) else { return };
        let Some((s, r)) = self.screens[n].spot(slot, p).map(|(s, r)| (s.clone(), r)) else { return };
        // Shift+F10 opens the normal menu, never the Shift+right click action (End task).
        let act = if menu { s.alt } else { s.act };
        let (x, y) = if matches!(act, Act::Tray(_) | Act::TrayMenu(_)) { r.center_point() } else { (r.x, r.bottom()) };
        self.act(act, At { monitor: self.screens[n].m.id, slot, from: r, x, y });
    }
    /// Arrow keys on a slider change it.
    fn nudge(&mut self, by: f32) -> bool {
        let Some((w, slot, p)) = self.focus else { return false };
        let Some(n) = self.index(w) else { return false };
        let Some((Act::Slide(s), v)) = self.screens[n].spot(slot, p).map(|(s, _)| (s.act.clone(), s.value)) else { return false };
        let step = if s == Slide::PreviewSize { by.signum() / f32::from(Bar::PREVIEW_MAX - Bar::PREVIEW_MIN) } else { by };
        self.slide_to(&s, (v + step).clamp(0.0, 1.0));
        self.slide_end(&s);
        true
    }
    /// After repainting: places have new numbers or are gone, and pages may be new.
    pub fn check_focus(&mut self) {
        // A list changed under its chrome: a place kept by number would be another control.
        let swapped: Vec<(isize, Slot)> = self.screens.iter_mut().flat_map(|s| s.swapped().into_iter().map(move |slot| (s.input, slot))).collect();
        if let Some((w, slot, p)) = self.focus.filter(|f| swapped.contains(&(f.0, f.1))) {
            // The tab that was pressed is still there, and the keyboard goes on from it.
            let name = self.index(w).and_then(|n| self.screens[n].spot(slot, p)).map(|s| s.0.label.as_str());
            if name != Some(self.focus_name.as_str()) {
                self.show_focus(None);
            }
        }
        if self.hover.is_some_and(|h| swapped.contains(&(h.0, h.1))) {
            self.hover = None;
        }
        if std::mem::take(&mut self.focus_tray) && self.panel() == Some(&What::Quick(Quick::Main)) && self.shown.menu.is_none() {
            if let Some((n, slot)) = self.front() {
                let p = self.screens[n].surface(slot).and_then(|s| first_tray(s.page.order().into_iter().filter_map(|p| Some((p, &s.page.spot(p)?.act)))));
                if let Some(p) = p {
                    self.focus_on(n, slot, p);
                }
            }
        } else if let Some((w, slot, p)) = self.focus {
            let there = self.index(w).is_some_and(|n| self.screens[n].spot(slot, p).is_some());
            self.show_focus(there.then_some((w, slot, p)));
        }
        if let (Some((w, x, y)), Grab::None) = (self.pointer, &self.grab) {
            if let Some(n) = self.index(w) {
                let over = self.hover;
                let hit = self.screens[n].hit(&self.st, x, y).map(|(s, p)| (w, s, p));
                if hit == over {
                    if let Some((_, slot, place)) = over {
                        // The hovered slot can be repainted without a mouse
                        // move (layout changes, call status, network, etc.).
                        // Keep the tooltip in sync without resetting its delay
                        // or overwriting temporary wheel feedback.
                        if !self.waiting(Tick::SessionTip) {
                            if let Some(Panel { what: What::Tip(old), .. }) = &self.shown.tip {
                                let current = place.and_then(|p| self.screens[n].spot(slot,p))
                                    .filter(|(s,_)| matches!(s.act, Act::Tray(_)) || s.unit.is_some())
                                    .and_then(|(s,_)| s.tip.as_deref());
                                if current.is_some_and(|t| !t.is_empty() && t != old) {
                                    self.after(Tick::Tip, 0);
                                }
                            }
                        }
                        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
                            let paint = place.or_else(|| {
                                if slot != Slot::Menu {return None;}
                                crate::views::menu::separator_hover(&s.page.out.spots,x-s.rect.x,y-s.rect.y)
                            });
                            s.page.hover(cx,paint)
                        });
                    }
                } else {
                    self.point(n, Some((x, y)));
                }
            }
        }
        if self.st.field.is_some() {
            if let Some((n, slot)) = self.front() {
                let s = &self.screens[n];
                if let Some(r) = s.surface(slot).and_then(|f| Some(f.page.caret()?.offset(f.rect.x, f.rect.y))) {
                    let r = crate::surface::px(r, s.surface_scale(slot));
                    win::caret(s.input, r.x as i32 - s.input_bounds.0, r.y as i32 - s.input_bounds.1, r.h as i32);
                }
            }
        }
    }

    // Keys pressed anywhere, from the hook.

    pub fn key(&mut self, k: keys::Key) {
        use keys::Key;
        let toggle = |a: &mut App, w: What, any: bool| {
            let here = a.here();
            let open = a.shown.panel.as_ref().filter(|_| !a.soft).map(|p| (&p.what, p.monitor));
            match answer(open, &w, here, any) {
                Answer::Close => a.close(true),
                Answer::Open => a.open(w, Some(here), None),
                Answer::Move => {
                    // The keyboard goes back to the same window as before.
                    let before = a.before;
                    a.close(false);
                    a.before = before;
                    a.open(w, Some(here), None)
                }
            }
        };
        match k {
            Key::LayoutHint => self.layout_hint(),
            Key::Win => toggle(self, What::Start, true),
            Key::Search => toggle(self, What::Start, false),
            Key::Clips => toggle(self, What::Clips, false),
            Key::Sound => toggle(self, What::Quick(Quick::Sound), false),
            Key::Quick => toggle(self, What::Quick(Quick::Main), false),
            Key::Notifications => {
                if self.panel() == Some(&What::Home) && self.st.tab != Tab::Notes {
                    self.set_field(None);
                    self.st.tab = Tab::Notes;
                    self.open(What::Home, Some(self.here()), None);
                } else {
                    self.st.tab = Tab::Notes;
                    toggle(self, What::Home, false);
                }
            }
            Key::Tray => {
                self.open(What::Quick(Quick::Main), Some(self.here()), None);
                // The icons only have places once Quick settings has been painted.
                self.focus_tray = true;
            }
            Key::App(n, new) => {
                // Counted along the bar of the main screen, whatever the others show.
                let at = At { monitor: self.st.main, ..self.keyboard() };
                let Some(screen) = self.screens.iter().find(|s| s.m.id == at.monitor) else { return };
                if let Some(id) = self.st.bar_tasks(screen.ctx).get(n).map(|t| t.id.clone()) {
                    self.act(if new { Act::NewWindow(id) } else { Act::App(id) }, at);
                }
            }
            Key::VolumeUp => self.volume(2),
            Key::VolumeDown => self.volume(-2),
            Key::Mute => {
                let _ = self.to.audio.send(audio::Cmd::ToggleMute);
                self.st.sound.muted ^= true;
                self.volume_shown();
            }
            Key::Switch(back) => {
                if self.switch_all.is_empty() {
                    self.windows();
                    self.switch_all = self.st.wins.iter().map(|w| w.hwnd).collect();
                    self.st.switch = self.switch_all.clone();
                    // From the desktop there is no current tile to skip.
                    self.st.selected = self.st.switch.iter().position(|h| *h == self.st.active)
                        .unwrap_or_else(|| if back { 0 } else { self.st.switch.len().saturating_sub(1) });
                    self.st.drafts.remove(&Field::Filter);
                    // A quick press switches at once, without showing anything.
                    self.after(Tick::Switcher, 90);
                }
                self.choose(if back { -1 } else { 1 });
            }
            Key::Native(k, shift) => self.native(VIRTUAL_KEY(k), shift),
            Key::SwitchKey(k) => self.switch_key(VIRTUAL_KEY(k)),
            Key::SwitchDone => {
                let to = self.st.switch.get(self.st.selected).copied();
                self.end_switch(to.is_none());
                if let Some(h) = to {
                    wins::activate(h);
                }
            }
        }
    }
    /// What Windows does with Win and a letter. Only asked for when Windows did not get to see the keys.
    fn native(&mut self, k: VIRTUAL_KEY, shift: bool) {
        let program = match k {
            VK_L => return util::session::lock(),
            VK_UP | VK_DOWN => return wins::resize(wins::foreground(), k == VK_UP),
            VK_S if shift => "ms-screenclip:",
            VK_G => "ms-gamebar:",
            VK_I => "ms-settings:",
            VK_P => "DisplaySwitch.exe",
            VK_E => "explorer.exe",
            VK_R => {
                self.close(false);
                return util::thread("run", || {
                    taskbar::run_dialog();
                });
            }
            VK_D | VK_M => return self.show_desktop(),
            _ => return,
        };
        self.close(false);
        util::thread("open", move || {
            util::run(program, "", false);
        });
    }
    pub fn sync_switcher(&mut self) {
        if self.switch_all.is_empty() {
            return;
        }
        let len = self.switch_all.len();
        self.switch_all.retain(|h| self.st.owner.contains_key(h));
        if self.switch_all.len() != len {
            let current = self.st.switch.get(self.st.selected).copied();
            self.st.switch.retain(|h| self.st.owner.contains_key(h));
            let index = current.and_then(|h| self.st.switch.iter().position(|w| *w == h)).unwrap_or(self.st.selected);
            self.switch_to_index(index);
            if self.switch_all.is_empty() {
                self.end_switch(true);
            }
        }
    }
    pub fn switch_to_index(&mut self, index: usize) {
        self.st.selected = index.min(self.st.switch.len().saturating_sub(1));
        if self.panel() == Some(&What::Switcher) {
            // Repainting a different page under a stationary pointer must not select its tile.
            self.switch_cursor = Some(self.pointer());
        }
        self.dirty |= topic::VIEW;
    }
    fn switch_page(&self) -> Option<crate::views::switcher::Page> {
        let monitor = if self.panel() == Some(&What::Switcher) { self.st.monitor } else { self.here() };
        Some(crate::views::switcher::page(self.st.switch.len(), self.st.selected, self.screen(monitor)?.ctx))
    }
    fn choose(&mut self, by: isize) {
        let n = self.st.switch.len();
        if n > 0 {
            self.switch_to_index((self.st.selected as isize + by).rem_euclid(n as isize) as usize);
        }
    }
    pub fn open_switcher(&mut self) {
        if keys::SWITCHING.load(Relaxed) && !self.switch_all.is_empty() {
            self.open(What::Switcher, Some(self.here()), None);
        }
    }
    fn end_switch(&mut self, back: bool) {
        if self.panel() == Some(&What::Switcher) {
            self.close(back);
        } else {
            self.clear_switch();
        }
    }
    pub fn clear_switch(&mut self) {
        self.switch_pointer = None;
        self.cancel(Tick::SwitchPointer);
        self.cancel(Tick::Switcher);
        if self.session_wheel.0 == "switcher" {
            self.session_wheel.1 = 0;
        }
        keys::SWITCHING.store(false, Relaxed);
        self.st.switch.clear();
        self.switch_all.clear();
    }
    fn switch_key(&mut self, k: VIRTUAL_KEY) {
        let filter = !self.st.draft(Field::Filter).is_empty();
        match k {
            VK_ESCAPE => return self.end_switch(true),
            VK_LEFT => return self.choose(-1),
            VK_RIGHT => return self.choose(1),
            VK_HOME => return self.switch_to_index(0),
            VK_END => return self.switch_to_index(self.st.switch.len().saturating_sub(1)),
            VK_PRIOR | VK_NEXT => {
                if let Some(page) = self.switch_page() {
                    if k == VK_PRIOR && page.first > 0 {
                        self.switch_to_index(self.st.selected - page.capacity);
                    } else if k == VK_NEXT && page.end < self.st.switch.len() {
                        self.switch_to_index(self.st.selected + page.capacity);
                    }
                }
                return;
            }
            VK_UP | VK_DOWN => return self.go_switcher(if k == VK_UP { -1.0 } else { 1.0 }),
            VK_DELETE => {
                if let Some(h) = self.st.switch.get(self.st.selected).copied() {
                    self.act(Act::CloseWindow(h), self.keyboard());
                }
                return;
            }
            VK_RETURN => return self.key(keys::Key::SwitchDone),
            VIRTUAL_KEY(0x31..=0x39) if !filter => {
                let Some(page) = self.switch_page() else { return };
                let i = page.first + (k.0 - VK_1.0) as usize;
                if i < page.end {
                    self.st.selected = i;
                    self.key(keys::Key::SwitchDone);
                }
                return;
            }
            VK_BACK => self.st.drafts.entry(Field::Filter).or_default().delete(Move::Left),
            _ => {
                let c = unsafe { char::from_u32(MapVirtualKeyW(k.0 as u32, MAPVK_VK_TO_CHAR) & 0xffff) };
                let Some(c) = c.filter(|c| c.is_alphanumeric() || *c == ' ') else { return };
                self.st.drafts.entry(Field::Filter).or_default().insert(&c.to_lowercase().to_string());
            }
        }
        self.filter_switcher();
    }
    /// One row up or down.
    fn go_switcher(&mut self, dy: f32) {
        let Some((n, slot)) = self.front() else { return };
        let Some(s) = self.screens[n].surface(slot) else { return };
        // Close buttons and the filter field are not window indices.
        let tiles = s.page.out.spots.iter().filter(|spot| matches!(spot.act, Act::Window(_)));
        let Some(&current) = self.st.switch.get(self.st.selected) else { return };
        let Some(here) = tiles.clone().find(|s| matches!(s.act, Act::Window(h) if h == current)).map(|s| s.r) else { return };
        let best = tiles.filter(|s| (s.r.y - here.y) * dy > 1.0).min_by(|a, b| {
            let d = |r: &Rect| (r.y - here.y).abs() * 10.0 + (r.cx() - here.cx()).abs();
            d(&a.r).total_cmp(&d(&b.r))
        });
        if let Some(Act::Window(h)) = best.map(|s| &s.act) {
            if let Some(i) = self.st.switch.iter().position(|w| w == h) {
                self.switch_to_index(i);
            }
        } else if let Some(page) = self.switch_page() {
            if dy > 0.0 && page.end < self.st.switch.len() {
                self.switch_to_index(page.end);
            } else if dy < 0.0 && page.first > 0 {
                self.switch_to_index(page.first - 1);
            }
        }
    }
    fn filter_switcher(&mut self) {
        let q = self.st.draft(Field::Filter).trim().to_string();
        let st = &self.st;
        let fits = |h: &isize| {
            let Some(w) = st.wins.iter().find(|w| w.hwnd == *h) else { return false };
            let app = st.owner.get(h).map(|o| st.app_name(o)).unwrap_or_default();
            q.is_empty() || lunet_core::search::score(&q, &app).max(lunet_core::search::score(&q, &st.window_caption(w))).is_some()
        };
        let v: Vec<isize> = self.switch_all.iter().filter(|h| fits(h)).copied().collect();
        self.st.switch = v;
        self.switch_to_index(0);
        self.dirty |= topic::EDIT;
        if self.waiting(Tick::Switcher) {
            self.later(Tick::Switcher, 0);
        }
    }

    /// Put a panel that opened by itself under the user's control.
    fn keep_open(&mut self, h: isize) {
        self.soft = false;
        self.cancel(Tick::Unhover);
        if !self.run.hands_off {
            let front = wins::foreground();
            if !self.screens.iter().any(|s| s.input == front) {
                self.before = front;
            }
            win::focus(h);
        }
    }

    // Lunet's own drop target refuses its outgoing files. Track the pointer
    // from the OLE source too, even when DragOver is no longer called.
    pub fn track_own_drag(&mut self, at: Option<(i32, i32)>) {
        let hit = at.and_then(|(x, y)| {
            self.last = (x, y);
            let monitor = util::monitor_at(x, y);
            let n = self.screens.iter().position(|s| s.m.id == monitor)?;
            self.at_the_edge(n);
            let (x, y) = self.screens[n].desktop_point(x, y);
            self.screens[n].hit(&self.st, x, y).map(|h| (n, h))
        });
        self.drag_hover(hit);
    }

    fn drag_hover(&mut self, hit: Option<(usize, (Slot, Option<Place>))>) {
        let target = hit.and_then(|(n, (slot, p))| {
            let screen = &self.screens[n];
            let (spot, _) = screen.spot(slot, p?)?;
            drag_target(&self.st, screen.m.id, slot, &spot.act)
        });
        if self.drag_restore != target {
            self.cancel(Tick::DragRestore);
            self.drag_restore = target;
            if target.is_some() {
                self.after(Tick::DragRestore, 380);
            }
        }
    }

    // Dragging from other programs.

    pub fn dragged(&mut self, h: isize, at: Option<(i32, i32)>,files:bool) {
        let Some(n) = self.index(h) else { return };
        match at {
            Some((sx, sy)) => {
                self.last = (sx, sy);
                self.at_the_edge(n);
                let (x, y) = self.screens[n].desktop_point(sx, sy);
                let hit=self.screens[n].hit(&self.st,x,y);
                if let Some((Slot::Stack(i),_))=hit {
                    if self.st.shelf_on(shf::EXPAND){self.activate_stack(i);}
                }
                if matches!(hit,Some((Slot::Shelf|Slot::Stack(_),_)))&&self.st.shelf_on(shf::EXPAND)
                    && !self.st.extra.more.shelf.expanded && self.st.extra.more.shelf.len()>0 && !crate::take::OURS.load(Relaxed){
                    self.st.extra.more.shelf.expanded=true;
                    self.shelf_changed(false);
                }
                self.drag_hover(hit.map(|h| (n, h)));
                let on_pill = matches!(hit, Some((Slot::Bar(Island::Pill), _))) && !crate::take::OURS.load(std::sync::atomic::Ordering::Relaxed);
                if files && self.st.can_shelve() && self.shown.panel.is_none() && (on_pill||win::held(VK_SHIFT)) {
                    let r=self.screens[n].island(Island::Pill).unwrap_or_else(||rect(x,y,1.,1.));
                    self.show_shelf(self.screens[n].m.id,Some(r));
                }else if on_pill && self.shown.panel.is_none() && self.st.cfg.home.stash {
                    (self.st.tab, self.st.day) = (Tab::Stash, self.st.today());
                    if let (m, Some(r)) = (self.screens[n].m.id, self.screens[n].island(Island::Pill)) {
                        self.open_soft(What::Home, m, r);
                    }
                }
                self.cancel(Tick::Unhover);
            }
            None => {
                self.drag_hover(None);
                self.after(Tick::Unhover,350);
            }
        }
    }
    pub fn dropped(&mut self, h: isize, files: Vec<String>, text: Option<String>,sx:i32,sy:i32,pic:Option<clipboard::Clip>) {
        use lunet_core::stash::StashKind;
        if let Some(n)=self.index(h){
            let s=&self.screens[n];
            let(x,y)=s.desktop_point(sx,sy);
            let shelf=self.shown.shelf.as_ref().is_some_and(|p|p.monitor==s.m.id);
            let target=s.hit(&self.st,x,y).map(|p|p.0);
            // The first OLE DragEnter and Drop can arrive in the same UI tick.
            // Never write shelf files to history even if the popover hasn't painted yet.
            let direct=self.st.can_shelve()&&!files.is_empty()&&self.shown.panel.is_none()&&
                (matches!(target,Some(Slot::Bar(Island::Pill)))||win::held(VK_SHIFT));
            if let Some(Slot::Stack(i))=target {self.activate_stack(i);}
            if direct || matches!(target,Some(Slot::Stack(_))) || shelf && (matches!(target,Some(Slot::Shelf|Slot::Bar(Island::Pill))) || win::held(VK_SHIFT)){
                if direct {
                    self.show_shelf(self.screens[n].m.id,Some(rect(x,y,1.,1.)));
                }
                self.cancel(Tick::Unhover);
                if let Some(pic)=pic.filter(|_|self.st.shelf_on(shf::BROWSER)){self.shelf_clip(pic);}
                else if !files.is_empty(){self.shelve(files)}
                else if let Some(t) = text { self.shelve_text(t); }
                return
            }
        }
        if !files.is_empty() {
            self.add_files(files);
        } else if let Some(t) = text.filter(|t| !t.trim().is_empty()) {
            self.keep(StashKind::Text(t));
        }
        self.after(Tick::Unhover, 1200);
    }
    /// Asked for by a screen reader.
    pub fn asked(&mut self, h: isize, id: usize, what: Ask) {
        let Some((slot, place)) = crate::uia::decode(id) else { return };
        let Some(n) = self.index(h) else { return };
        let Some((s, r)) = self.screens[n].spot(slot, place).map(|(s, r)| (s.clone(), r)) else { return };
        match (what, &s.act) {
            (Ask::Focus, _) => self.focus_on(n, slot, place),
            (Ask::Value(v), Act::Slide(x)) => {
                self.slide_to(x, v);
                self.slide_end(x);
            }
            (Ask::Text(t), Act::Field(f)) => {
                self.set_field(Some(*f));
                self.st.drafts.insert(*f, TextBox::new(&t));
                self.dirty |= topic::EDIT;
                self.edited(*f);
            }
            _ => self.act(s.act, At { monitor: self.screens[n].m.id, slot, from: r, x: r.x, y: r.bottom() }),
        }
    }

    /// Beside the pointer, far enough for its shadow not to change the colour being picked.
    pub fn cursor_tip(&mut self, text: String, x: i32, y: i32) {
        let id = util::monitor_at(x, y);
        let Some(s) = self.screens.iter().find(|s| s.m.id == id) else { return };
        let (ux, uy) = s.point(x - s.m.x, y - s.m.y);
        let side = if ux + 180.0 > s.ctx.w { -90.0 } else { 90.0 };
        self.shown.picker = Some(Panel { what: What::Tip(text), monitor: id, from: rect(ux + side - 20.0, uy + 10.0, 40.0, 20.0) });
        self.dirty |= topic::VIEW;
    }
}

fn shelf_drag(r:Rect,grip:shf::Grip,start:(f32,f32),pos:(i32,i32),m:&util::Monitor,scale:f32,w:f32,h:f32)->Rect{
    let x=(pos.0-m.x) as f32/scale;
    let y=(pos.1-m.y) as f32/scale;
    shf::drag(r,grip,x-start.0,y-start.1,w,h)
}
fn inside_monitor(m: &util::Monitor, (x,y): (i32,i32)) -> bool {
    (m.x..m.x.saturating_add(m.w)).contains(&x) && (m.y..m.y.saturating_add(m.h)).contains(&y)
}

fn settings_drag_origin(m: &util::Monitor, (x,y): (i32,i32), (dx,dy): (f32,f32)) -> (isize,f32,f32) {
    let k = m.scale;
    (m.id, ((x-m.x) as f32 - dx*k).round()/k, ((y-m.y) as f32 - dy*k).round()/k)
}

fn tray_wheel_id(icon: &tray::Icon) -> String {
    format!("tray-wheel:{}:{}", icon.hwnd, icon.uid)
}

pub(crate) fn ctrl_held() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
    unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 }
}
fn wheel_steps(wheel: &mut (String,i32), id:&str, delta:i32, unit:i32) -> i32 {
    if wheel.0 != id { *wheel = (id.to_owned(),0); }
    wheel.1 += delta;
    let steps = wheel.1 / unit;
    wheel.1 %= unit;
    steps
}

fn first_tray<'a>(mut spots: impl Iterator<Item = (Place, &'a Act)>) -> Option<Place> {
    spots.find_map(|(p, a)| matches!(a, Act::Tray(_)).then_some(p))
}

/// What a key for a panel does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Open,
    Close,
    /// What is open is on another screen than the pointer.
    Move,
}
/// `open`: the panel that is open and its screen. `any`: the key closes every panel, not only its own.
fn answer(open: Option<(&What, isize)>, key: &What, here: isize, any: bool) -> Answer {
    match open {
        Some((w, _)) if !any && w != key => Answer::Open,
        Some((_, screen)) if screen == here => Answer::Close,
        Some(_) => Answer::Move,
        None => Answer::Open,
    }
}

fn pointer_moved(origin: &mut Option<(i32, i32)>, at: (i32, i32)) -> bool {
    match *origin {
        Some(start) if (at.0 - start.0).abs().max((at.1 - start.1).abs()) <= 4 => false,
        Some(_) => {
            *origin = None;
            true
        }
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_drag_across_displays_preserves_grip(){
        let m=util::Monitor{id:2,name:"left".into(),x:-2560,y:-220,w:2560,h:1440,scale:1.5,primary:false};
        for k in [1.,1.25,1.5,2.]{
            let r=shelf_drag(rect(1200.,300.,244.,258.),(0,0),(1300.,320.),(-1960,180),&m,k,2560./k,1440./k);
            assert!(((r.x+100.)*k-600.).abs()<0.01);
            assert!(((r.y+20.)*k-400.).abs()<0.01);
        }
    }
    #[test]
    fn settings_drag_preserves_the_grip_on_negative_and_fractional_displays() {
        let mut m = util::Monitor { id: 12, name: "left".into(), x: -2560, y: -220, w: 2560, h: 1440, scale: 1., primary: false };
        assert!(inside_monitor(&m, (-2560, -220)));
        assert!(inside_monitor(&m, (-1, 1219)));
        assert!(!inside_monitor(&m, (0, 900)));
        assert!(!inside_monitor(&m, (-230, 1220)));
        for k in [1., 1.125, 1.25, 1.5, 1.75, 2., 2.25, 3.] {
            m.scale = k;
            let (id,x,y) = settings_drag_origin(&m, (-1531, 118), (209.4, 27.31));
            assert_eq!(id, 12);
            for (value, delta, expected) in [(x,209.4,1029.), (y,27.31,338.)] {
                assert!((value*k - (value*k).round()).abs() < 0.0003);
                assert!(((value+delta)*k - expected).abs() <= 0.5002);
            }
        }
    }

    #[test]
    fn codex_has_one_activation_per_gesture_in_both_modes() {
        use CodexGesture::*;
        assert_eq!(codex_gesture(true, false), Switch);
        assert_eq!(codex_gesture(true, true), Consumed);
        assert_eq!(codex_gesture(false, false), Limits);
        assert_eq!(codex_gesture(false, true), Switch);
    }

    #[test]
    fn codex_only_minimizes_the_foreground_window() {
        assert!(codex_should_minimize(12,false,12,false,0));
        assert!(codex_should_minimize(12,false,7,true,12));
        assert!(!codex_should_minimize(12,false,99,false,12));
        assert!(!codex_should_minimize(12,false,7,true,99));
        assert!(!codex_should_minimize(12,true,7,true,12));
    }

    #[test]
    fn precision_wheel_steps_stay_with_the_hovered_tray_icon() {
        let mut wheel = (String::new(),0);
        assert_eq!(wheel_steps(&mut wheel, "tray-wheel:1:7", 30, 60),0);
        assert_eq!(wheel_steps(&mut wheel, "tray-wheel:1:8", 30, 60),0);
        assert_eq!(wheel_steps(&mut wheel, "tray-wheel:1:8", 30, 60),1);
        assert_eq!(wheel_steps(&mut wheel, "tray-wheel:1:8", -120, 60),-2);
        assert_eq!(wheel_steps(&mut wheel, "tray-wheel:2:1", 120, 120),1);
    }

    #[test]
    fn win_b_skips_controls_and_hidden_icons() {
        let controls = [(Place::Chrome(0), &Act::Wifi(true))];
        assert_eq!(first_tray(controls.into_iter()), None);
        let icons = [(Place::Chrome(1), &Act::Tray(3)), (Place::Chrome(2), &Act::Tray(6))];
        assert_eq!(first_tray(controls.into_iter().chain(icons)), Some(Place::Chrome(1)));
    }

    #[test]
    fn a_key_opens_its_panel_where_the_pointer_is() {
        let (start, home, clips) = (What::Start, What::Home, What::Clips);
        assert_eq!(answer(None, &start, 1, true), Answer::Open);
        assert_eq!(answer(Some((&start, 1)), &start, 1, true), Answer::Close);
        assert_eq!(answer(Some((&start, 1)), &start, 2, true), Answer::Move);
        // The Windows key closes whatever is open, but only on its own screen.
        assert_eq!(answer(Some((&home, 1)), &start, 1, true), Answer::Close);
        assert_eq!(answer(Some((&home, 1)), &start, 2, true), Answer::Move);
        assert_eq!(answer(Some((&start, 1)), &clips, 1, false), Answer::Open);
        assert_eq!(answer(Some((&clips, 1)), &clips, 2, false), Answer::Move);
    }

    #[test]
    fn switcher_ignores_still_cursor_until_it_moves() {
        let mut origin = Some((500, 300));
        assert!(!pointer_moved(&mut origin, (500, 300)));
        assert!(!pointer_moved(&mut origin, (504, 297)));
        assert_eq!(origin, Some((500, 300)));
        assert!(pointer_moved(&mut origin, (505, 300)));
        assert_eq!(origin, None);
        assert!(pointer_moved(&mut origin, (500, 300)));
    }
}
