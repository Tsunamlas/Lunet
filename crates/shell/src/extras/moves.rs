use super::*;
use lunet_core::{config::Island, tools::Group};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, PartialEq)]
struct Order {
    islands: Vec<Island>,
    pins: Option<Vec<String>>,
    running: Vec<String>,
    groups: Vec<Group>,
    icons: Vec<String>,
    anchors: BTreeMap<String, Island>,
    slots: BTreeMap<String, u16>,
    tray: Vec<String>,
    tray_groups: Vec<Vec<String>>,
    fixed: Vec<String>,
    quick: Vec<usize>,
}
impl Order {
    fn capture(cfg: &Config, running: &[String]) -> Self {
        let (t, b) = (&cfg.tools, &cfg.bar);
        Self {
            islands: b.order.clone(),
            pins: b.pins.clone(),
            running: running.to_vec(),
            groups: t.groups.clone(),
            icons: t.icon_order.clone(),
            anchors: t.icon_anchors.clone(),
            slots: t.system_slots.clone(),
            tray: b.tray_order.clone(),
            tray_groups: b.tray_groups.clone(),
            fixed: b.tray_pins.clone(),
            quick: b.quick_order.clone(),
        }
    }
    fn apply(self, cfg: &mut Config) {
        let (t, b) = (&mut cfg.tools, &mut cfg.bar);
        b.order = self.islands;
        b.pins = self.pins;
        t.groups = self.groups;
        t.icon_order = self.icons;
        t.icon_anchors = self.anchors;
        t.system_slots = self.slots;
        b.tray_order = self.tray;
        b.tray_groups = self.tray_groups;
        b.tray_pins = self.fixed;
        b.quick_order = self.quick;
    }
}
#[derive(Default)]
pub struct Moves {
    undo: VecDeque<Order>,
    redo: Vec<Order>,
    start: Option<Order>,
    restoring: bool,
}
impl Moves {
    pub fn can(&self, redo: bool) -> bool {
        if redo {
            !self.redo.is_empty()
        } else {
            !self.undo.is_empty()
        }
    }
    fn record(&mut self, o: Order) {
        if self.undo.len() == 10 {
            self.undo.pop_front();
        }
        self.undo.push_back(o);
        self.redo.clear();
    }
    fn take(&mut self, redo: bool, now: Order) -> Option<Order> {
        if redo {
            let o = self.redo.pop()?;
            self.undo.push_back(now);
            Some(o)
        } else {
            let o = self.undo.pop_back()?;
            self.redo.push(now);
            Some(o)
        }
    }
}
fn replace(keys: &mut Vec<String>, old: &str, new: &str) {
    if !keys.iter().any(|v| v == old) {
        return;
    }
    keys.retain(|v| v != new);
    for k in keys.iter_mut() {
        if k == old {
            *k = new.into()
        }
    }
}
fn rebind(c: &mut Config, old: &str, new: &str) {
    let b = &mut c.bar;
    if old == new || !b.tray_pins.iter().any(|k| k == old) || b.tray_pins.iter().any(|k| k == new) {
        return;
    }
    replace(&mut b.tray_pins, old, new);
    replace(&mut b.tray_order, old, new);
    for g in &mut b.tray_groups {
        g.retain(|k| k != new);
        replace(g, old, new);
    }
    b.tray_groups.retain(|g| g.len() >= 2);
    let (prev, next) = (format!("pin:{old}"), format!("pin:{new}"));
    replace(&mut c.tools.icon_order, &prev, &next);
    c.tools.icon_anchors.remove(&next);
    if let Some(anchor) = c.tools.icon_anchors.remove(&prev) {
        c.tools.icon_anchors.insert(next, anchor);
    }
}
impl App {
    pub fn begin_layout(&mut self) {
        if self.st.on(F::UndoMove) && self.st.extra.more.moves.start.is_none() {
            self.st.extra.more.moves.start = Some(Order::capture(&self.st.cfg, &self.st.order));
        }
    }
    pub fn end_layout(&mut self) {
        if let Some(old) = self.st.extra.more.moves.start.take() {
            if old != Order::capture(&self.st.cfg, &self.st.order) {
                self.st.extra.more.moves.record(old);
            }
        }
    }
    pub(super) fn moves_changed(&mut self, was: &Config, now: &Config) {
        let history = &mut self.st.extra.more.moves;
        if history.restoring || history.start.is_some() {
            return;
        }
        if !now.on(F::UndoMove) && !now.on(F::Rebind) {
            *history = Moves::default();
            return;
        }
        if was.on(F::UndoMove) != now.on(F::UndoMove) || was.on(F::Rebind) != now.on(F::Rebind) {
            *history = Moves::default();
            return;
        }
        if was.bar.order != now.bar.order
            || was.bar.pins != now.bar.pins
            || was.tools.groups != now.tools.groups
            || was.tools.icon_order != now.tools.icon_order
            || was.tools.icon_anchors != now.tools.icon_anchors
            || was.tools.system_slots != now.tools.system_slots
            || was.bar.tray_order != now.bar.tray_order
            || was.bar.tray_pins != now.bar.tray_pins
            || was.bar.tray_groups != now.bar.tray_groups
            || was.bar.quick_order != now.bar.quick_order
        {
            if now.on(F::UndoMove) || self.st.extra.more.replace.is_some() {
                history.record(Order::capture(was, &self.st.order))
            } else {
                *history = Moves::default()
            }
        }
    }
    pub fn undo_layout(&mut self, redo: bool) {
        if !self.st.on(F::UndoMove) && !self.st.on(F::Rebind) {
            return;
        }
        let now = Order::capture(&self.st.cfg, &self.st.order);
        let h = &mut self.st.extra.more.moves;
        if h.start.is_some() {
            return;
        }
        let Some(order) = h.take(redo, now) else { return };
        h.restoring = true;
        self.st.extra.more.replace = None;
        // Only reorder entries which are still present. Never resurrect a closed app.
        crate::icon_order::reorder(&mut self.st.order, &order.running, |x| x.as_str());
        self.set(move |c| order.apply(c));
        self.st.extra.more.moves.restoring = false;
        self.st.extra.settling = None;
        self.st.tray_group = None;
        self.windows();
        self.dirty = topic::ALL;
    }
    pub(super) fn bind_tray(&mut self, new: String) {
        let Some(old) = self.st.extra.more.replace.clone() else { return };
        let present = |k: &str| self.st.tray.iter().any(|i| i.available() && i.pin_key == k);
        if !present(&old) && present(&new) {
            self.set(|c| rebind(c, &old, &new));
            self.st.tray_group = None
        }
        self.st.extra.more.replace = None;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_identity_keeps_its_slot_after_restart() {
        let mut c = Config::default();
        c.bar.tray_pins = vec!["a".into(), "old".into()];
        c.bar.tray_groups = vec![vec!["old".into(), "a".into()], vec!["new".into(), "b".into()]];
        c.bar.tray_order = vec!["old".into(), "a".into(), "new".into()];
        c.tools.icon_order = vec!["pin:old".into(), "language".into()];
        c.tools.icon_anchors.insert("pin:old".into(), Island::Apps);
        let mut h = Moves::default();
        h.record(Order::capture(&c, &[]));
        rebind(&mut c, "old", "new");
        let mut c2: Config = serde_json::from_slice(&serde_json::to_vec(&c).unwrap()).unwrap();
        c2.repair();
        assert_eq!(c2.bar.tray_pins, ["a", "new"]);
        assert_eq!(c2.bar.tray_order, ["new", "a"]);
        assert_eq!(c2.bar.tray_groups, [["new", "a"]]);
        assert_eq!(c2.tools.icon_anchors["pin:new"], Island::Apps);
        h.take(false, Order::capture(&c, &[])).unwrap().apply(&mut c);
        assert_eq!(c.bar.tray_pins, ["a", "old"]);
        h.take(true, Order::capture(&c, &[])).unwrap().apply(&mut c);
        assert_eq!(c.bar.tray_pins, ["a", "new"]);
    }
    #[test]
    fn edits_coalesce_and_discard_redo_after_next_drag() {
        let mut h = Moves::default();
        let c = Config::default();
        for i in 0..15 {
            h.record(Order::capture(&c, &[i.to_string()]));
        }
        assert_eq!(h.undo.len(), 10);
        h.take(false, Order::capture(&c, &[]));
        assert!(h.can(true));
        h.record(Order::capture(&c, &[]));
        assert!(!h.can(true));
    }
}
