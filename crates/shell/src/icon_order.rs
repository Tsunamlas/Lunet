//! Move a single button. Keep a stable snapshot of hit targets during
//! reflow, so a wide clock cannot push the pointer back across the threshold.
use crate::{app::App, overlay::Slot, state::State, views::topic};
use lunet_core::{
    config::Island,
    layout::{drop_index, move_item},
};
use lunet_core::tools::{quick_member, QUICK_STATUS};
use std::collections::BTreeMap;

/// The three hit targets belong to one visual, including during Ctrl-drag.
pub fn quick_bounds(spots: &[crate::ui::Spot]) -> Option<lunet_core::Rect> {
    spots.iter().filter(|s| s.unit.as_deref().is_some_and(quick_member)).map(|s| s.r).reduce(|mut a, b| {
        let end = a.right().max(b.right());
        a.x = a.x.min(b.x);
        a.w = end - a.x;
        a
    })
}

pub const START: &str = "start:";
pub const SETTINGS: &str = "lunet:settings";
pub const MORE: &str = "apps:overflow";

/// Separate surface so cursor tracking is independent of lane widths, clipping
/// and the spring motion of neighbouring controls.
pub const GHOST: Island = Island::Controls(u8::MAX);

pub fn lane(anchor: Island) -> Island {
    Island::Controls(Island::ALL.iter().position(|i| *i == anchor).expect("regular anchor") as u8)
}

fn anchor_of(group: Island) -> Option<Island> {
    if let Island::Controls(i) = group { Island::ALL.get(i as usize).copied() } else { None }
}

// Use a frozen snapshot, otherwise a new gap can push the intended destination
// out from under the pointer. A drop onto the tray restores the native group.
fn destination(bounds: &[(Island, f32, f32)], x: f32) -> Option<Island> {
    for &(island, left, right) in bounds {
        if (left..=right).contains(&x) && matches!(island, Island::Status | Island::Tray | Island::Controls(_)) {
            return anchor_of(island);
        }
    }
    if bounds.iter().any(|&(island, left, right)| {
        matches!(island, Island::Status | Island::Tray) && (left - 14.0..=right + 14.0).contains(&x)
    }) {
        return None;
    }
    let before = bounds.iter()
        .filter(|(island, _, _)| !matches!(island, Island::Controls(_)))
        .find(|(_, left, right)| x < (left + right) * 0.5)
        .map_or(Island::ShowDesktop, |b| b.0);
    Some(before)
}

use std::time::Instant;
use crate::app::Tick;
pub struct Slide {
    pub monitor:isize,
    started:Instant,
    offsets:BTreeMap<String,f32>,
}
impl Slide {
    fn new(monitor:isize)->Self{Self{monitor,started:Instant::now(),offsets:BTreeMap::new()}}
    fn remaining(&self)->f32{(1.-self.started.elapsed().as_secs_f32()/0.145).max(0.).powi(3)}
    pub fn offset(&self,key:&str)->f32{self.offsets.get(key).copied().unwrap_or_default()*self.remaining()}
}
pub struct Drag {
    width:f32,
    pub slide:Slide,
    pub id: String,
    pub apps: bool,
    pub monitor: isize,
    pub order: Vec<String>,
    initial: Vec<String>,
    centres: Vec<f32>,
    from: usize,
    to: usize,
    pub local_x: Option<(Island, f32)>,
    bounds: Vec<(Island, f32, f32)>,
    pub cursor: f32,
    pub anchor: Option<Island>,
    original_anchor: Option<Island>,
}

/// Restore just the visible keys in their original slots, keeping temporarily
/// missing senders and hidden controls at their previous positions.
fn replace_visible(all: &mut [String], order: &[String]) {
    let mut visible = order.iter().filter(|id| all.contains(id)).cloned().collect::<Vec<_>>().into_iter();
    for slot in all {
        if order.contains(slot) {
            if let Some(key) = visible.next() {
                *slot = key;
            }
        }
    }
}

pub fn reorder<T>(items: &mut [T], order: &[String], key: impl Fn(&T) -> &str) {
    // Newcomers (a mic indicator, a newly pinned tray app) keep their
    // normal slots. Only permute the keys saved by this user.
    if order.is_empty() { return; }
    let mut next = 0;
    for name in order {
        let Some(at) = items[next..].iter().position(|item| key(item) == name) else { continue };
        let at = next + at;
        while next < at && !order.iter().any(|k| k == key(&items[next])) { next += 1; }
        items.swap(at, next);
        next += 1;
        if next == items.len() { break; }
    }
}
pub fn active(st: &State, monitor: isize, apps: bool) -> Option<&Drag> {
    st.extra.reordering.as_ref().filter(|d| d.apps == apps && d.monitor == monitor)
}

pub fn app_slots(keys: &mut Vec<String>, special: &BTreeMap<String, u16>, settings: bool, more: bool) {
    let mut extra = vec![(START, 0)];
    if settings {
        extra.push((SETTINGS, 1));
    }
    if more {
        extra.push((MORE, u16::MAX));
    }
    for (name, idx) in &mut extra {
        if let Some(pos) = special.get(*name) {
            *idx = *pos;
        }
    }
    extra.sort_by_key(|(_, n)| *n);
    for (name, idx) in extra {
        keys.insert((idx as usize).min(keys.len()), name.into());
    }
}

impl Drag {
    fn new(id: String, monitor: isize, apps: bool, mut slots: Vec<(String, f32)>) -> Option<Self> {
        slots.sort_by(|a, b| a.1.total_cmp(&b.1));
        let (initial, centres): (Vec<_>, Vec<_>) = slots.into_iter().unzip();
        let from = initial.iter().position(|k| k == &id)?;
        Some(Self { width:0.,slide:Slide::new(monitor),id, apps, monitor, order: initial.clone(), initial, centres, from, to: from, local_x: None,
            bounds: Vec::new(), cursor: 0., anchor: None, original_anchor: None })
    }
    fn update(&mut self, x: f32) {
        self.cursor = x;
        if !self.bounds.is_empty() {
            self.anchor = destination(&self.bounds, x);
        }
        let to = drop_index(&self.centres, self.from, x);
        if self.to != to {
            if !self.apps {
                let mut next=Slide::new(self.monitor);
                for (i,key) in self.initial.iter().enumerate(){
                    if i==self.from {continue}
                    let shift=|target| if i>self.from && i<=target {-self.width}
                        else if i<self.from && i>=target {self.width}else{0.};
                    next.offsets.insert(key.clone(),self.slide.offset(key)+shift(self.to)-shift(to));
                }
                self.slide=next;
            }
            self.to = to;
            self.order.clone_from(&self.initial);
            move_item(&mut self.order, self.from, to);
        }
    }
}
impl App {
    pub(crate) fn begin_icon(&mut self, n: usize, island: Island, key: String, x: f32) {
        let apps = island == Island::Apps;
        let key = if !apps && quick_member(&key) { QUICK_STATUS.to_owned() } else { key };
        let screen = &self.screens[n];
        let mut slots = Vec::new();let mut width=0.;
        let mut bounds = Vec::new();
        for (i, bar) in &screen.bar {
            if !apps && *i != GHOST {
                bounds.push((*i, bar.rect.x, bar.rect.right()));
            }
            if if apps { *i != Island::Apps } else { !matches!(i, Island::Tray | Island::Status | Island::Controls(_)) || *i == GHOST } {
                continue;
            }
            if !apps {
                if let Some(r) = quick_bounds(&bar.page.out.spots) {
                    if key == QUICK_STATUS { width = r.w; }
                    slots.push((QUICK_STATUS.to_owned(), bar.rect.x + r.cx()));
                }
            }
            for p in &bar.page.out.spots {
                if let Some(id) = p.unit.as_ref().or_else(|| apps.then_some(p.drag.as_ref()).flatten()) {
                    if !apps && quick_member(id) { continue; }
                    if id==&key {width=p.r.w;} slots.push((id.clone(), bar.rect.x + p.r.cx()));
                }
            }
        }
        self.st.extra.reordering = Drag::new(key, screen.m.id, apps, slots);
        self.st.extra.settling=None;
        if let Some(d)=&mut self.st.extra.reordering {
            if !self.motion.reduced { d.width=width; }
            bounds.sort_by(|a, b| a.1.total_cmp(&b.1));
            d.bounds = bounds;
            d.original_anchor = anchor_of(island);
            if !apps { self.dirty |= topic::TRAY | topic::ICONS; }
        }
        self.move_icon(n, x);
    }

    pub(crate) fn move_icon(&mut self, n: usize, x: f32) {
        let Some(d) = self.st.extra.reordering.as_mut() else { return };
        if d.monitor != self.screens[n].m.id {
            return;
        }
        let before=(d.to, d.anchor);
        d.update(x);
        d.local_x = self.screens[n]
            .bar
            .iter()
            .find(|(i, b)| (if d.apps { *i == Island::Apps } else { *i != GHOST && matches!(i, Island::Status | Island::Tray | Island::Controls(_)) }) && x >= b.rect.x && x <= b.rect.right())
            .map(|(i, b)| (*i, x - b.rect.x));
        if d.apps {
            let id = d.id.clone();
            let motion=self.motion; let scale = self.screens[n].scale;
            let _ = self.screens[n].with(&self.st, self.motion, Slot::Bar(Island::Apps), |_, s| {
                s.page.held = Some(id.clone());
                s.page.carry(&id, x - s.rect.x, scale, motion.follow())
            });
            self.dirty |= topic::APPS;
        } else if before != (d.to, d.anchor) {
            self.dirty |= topic::TRAY | topic::ICONS;
            if before.0 != d.to && d.width > 0. { self.after(Tick::IconSlide,12); }
        }
        // Between slot changes, move the composited drag surface only.
        self.dirty |= topic::VIEW;
    }
    pub(crate) fn icon_frame(&mut self){
        self.dirty|=topic::TRAY|topic::ICONS;
        let active=self.st.extra.reordering.as_ref().filter(|d|!d.apps).map(|d|&d.slide).or(self.st.extra.settling.as_ref());
        if active.is_some_and(|s|s.remaining()>0.){self.after(Tick::IconSlide,12);}
        else{self.st.extra.settling=None;}
    }

    pub(crate) fn finish_icon(&mut self, commit: bool) {
        let Some(d) = self.st.extra.reordering.take() else { return };
        self.dirty |= topic::VIEW | topic::APPS;
        if d.apps {
            if let Some(screen) = self.screens.iter_mut().find(|s| s.m.id == d.monitor) {
                let _ = screen.with(&self.st, self.motion, Slot::Bar(Island::Apps), |_, s| s.page.held = None);
            }
        } else {
            self.dirty|=topic::TRAY|topic::ICONS;
            if commit && d.width>0. {
                let mut slide=Slide::new(d.monitor);
                for key in &d.initial {slide.offsets.insert(key.clone(),d.slide.offset(key));}
                if let Some((lane,x))=d.local_x {
                    if let Some(b)=self.screen(d.monitor).and_then(|s|s.surface(Slot::Bar(lane))){
                        let goal=d.centres[d.to]+if d.to==d.from {0.}else{
                            let spots = &b.page.out.spots;
                            let target = if d.initial[d.to] == QUICK_STATUS {
                                quick_bounds(spots).map_or(d.width, |r| r.w)
                            } else {
                                spots.iter().find(|p|p.unit.as_ref()==Some(&d.initial[d.to])).map_or(d.width,|p|p.r.w)
                            };
                            (target-d.width)*if d.to>d.from{0.5}else{-0.5}
                        };
                        slide.offsets.insert(d.id.clone(),(x+b.rect.x-goal).clamp(-d.width,d.width));
                    }
                }
                self.st.extra.settling=Some(slide);
                self.after(Tick::IconSlide,12);
            }
        }
        if !commit || (d.from == d.to && d.anchor == d.original_anchor) {
            return;
        }
        if d.apps {
            let mut special = self.st.cfg.tools.system_slots.clone();
            for name in [START, SETTINGS, MORE] {
                if let Some(i) = d.order.iter().position(|id| id == name) {
                    special.insert(name.into(), i as u16);
                }
            }
            replace_visible(&mut self.st.order, &d.order);
            let pins: Vec<_> = self.st.order.iter().filter(|id| self.st.pins().contains(id)).cloned().collect();
            let changed = pins != self.st.pins();
            self.set(move |c| {
                c.tools.system_slots = special;
                if changed {
                    c.bar.pins = Some(pins);
                }
            });
            self.windows();
        } else {
            self.set(move |c| {
                let order = &mut c.tools.icon_order;
                order.retain(|id| id.strip_prefix("pin:").is_none_or(|pin| c.bar.tray_pins.iter().any(|p| p == pin)));
                for key in d.initial {
                    if !order.contains(&key) {
                        order.push(key);
                    }
                }
                replace_visible(order, &d.order);
                if let Some(anchor) = d.anchor {
                    c.tools.icon_anchors.insert(d.id, anchor);
                } else {
                    c.tools.icon_anchors.remove(&d.id);
                }
                c.tools.icon_anchors.retain(|key, _| order.contains(key));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn items(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }
    #[test]
    fn first_control_can_leave_the_right_group_without_changing_index() {
        let mut d = Drag::new("discord".into(), 0, false,
            vec![("discord".into(), 630.), ("language".into(), 670.), ("clock".into(), 725.)]).unwrap();
        d.bounds = vec![(Island::Ai, 8., 138.), (Island::Pill, 146., 200.), (Island::Apps, 295., 566.),
            (Island::Status, 610., 760.), (Island::ShowDesktop, 768., 785.)];
        d.update(14.);
        assert_eq!(d.anchor, Some(Island::Ai));
        assert_eq!(d.to, d.from);
        d.update(235.);
        assert_eq!(d.anchor, Some(Island::Apps));
        d.update(687.);
        assert_eq!(d.anchor, None);
        assert_eq!(d.order, items("language discord clock"));
        d.bounds.insert(0, (lane(Island::Ai), 2., 6.));
        d.update(4.);
        assert_eq!(d.anchor, Some(Island::Ai));
    }

    #[test]
    fn neighbours_slide_from_previous_position() {
        let mut d=Drag::new("speech".into(),0,false,vec![("network".into(),15.),("speech".into(),50.),("clock".into(),108.)]).unwrap();
        d.width=36.;
        d.update(12.);
        assert_eq!(d.slide.offsets["network"],-36.);
        d.slide.started-=std::time::Duration::from_millis(200);
        assert_eq!(d.slide.offset("network"),0.);
        d.update(111.);
        assert_eq!(d.slide.offsets["network"],36.);
        assert_eq!(d.slide.offsets["clock"],36.);
    }
    #[test]
    fn ctrl_moves_one_tray_control_across_clock_and_pins() {
        let mut drag = Drag::new("sound".into(), 0, false, vec![("pin:A".into(), 10.), ("sound".into(), 40.), ("network".into(), 65.), ("time".into(), 120.)]).unwrap();
        drag.update(0.);
        assert_eq!(drag.order, items("sound pin:A network time"));
        drag.update(121.);
        assert_eq!(drag.order, items("pin:A network time sound"));
        drag.update(104.);
        assert_eq!(drag.order, items("pin:A network sound time"));
        drag.update(41.);
        assert_eq!(drag.order, drag.initial);
    }
    #[test]
    fn new_pins_and_temporary_mic_stay_in_their_slots() {
        let mut keys = items("pin:B pin:A weather mic network sound clock");
        reorder(&mut keys, &items("clock pin:A sound weather network"), |s| s);
        assert_eq!(keys, items("pin:B clock pin:A mic sound weather network"));
        reorder(&mut keys, &items("missing"), |s| s);
        assert_eq!(keys, items("pin:B clock pin:A mic sound weather network"));
    }

    #[test]
    fn hidden_buttons_keep_their_position() {
        let mut all = items("battery pin:A mic network sound time");
        replace_visible(&mut all, &items("sound pin:A time network"));
        assert_eq!(all, items("battery sound mic pin:A time network"));
    }
    #[test]
    fn start_and_settings_are_independent_of_programs() {
        let mut controls = items("app1 app2 app3");
        app_slots(&mut controls, &BTreeMap::from([(START.into(), 2), (SETTINGS.into(), 0)]), true, true);
        assert_eq!(controls, items("lunet:settings app1 start: app2 app3 apps:overflow"));
        let mut tasks = items("app1 other app2 app3");
        replace_visible(&mut tasks, &items("lunet:settings app3 start: app1 app2 apps:overflow"));
        assert_eq!(tasks, items("app3 other app1 app2"));
    }
}
