//! Optional features. No integration starts as a side effect of upgrading.
use crate::config::{AppSpacing, Config, Island, Look, Size, Strip};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Feature {
    Refraction,
    Resize,
    Light,
    Album,
    Style,
    Themes,
    Move,
    Groups,
    Pages,
    Downloads,
    Rules,
    Spaces,
    Codex,
    Forecast,
    Sensors,
    Discord,
    Output,
    Ocr,
    Annotate,
    Join,
    Private,
    Reply,
    Transfer,
    Game,
    Displays,
    Battery,
    Rollback,
    Diagnostics,
    Weather,
    UnderBar,
    UndoMove,
    FileShelf,
    Explain,
    Rebind,
    TryFirst,
    Mixes,
    Vocabulary,
    Digest,
    Budgets,
    Peaks,
    Scenes,
    Collapse,
    LivePin,
    ThemeCard,
}
impl Feature {
    pub const ALL: [Self; 44] = [
        Self::Refraction,
        Self::Resize,
        Self::Light,
        Self::Album,
        Self::Style,
        Self::Themes,
        Self::Move,
        Self::Groups,
        Self::Pages,
        Self::Downloads,
        Self::Rules,
        Self::Spaces,
        Self::Codex,
        Self::Forecast,
        Self::Sensors,
        Self::Discord,
        Self::Output,
        Self::Ocr,
        Self::Annotate,
        Self::Join,
        Self::Private,
        Self::Reply,
        Self::Transfer,
        Self::Game,
        Self::Displays,
        Self::Battery,
        Self::Rollback,
        Self::Diagnostics,
        Self::Weather,
        Self::UnderBar,
        Self::UndoMove,
        Self::FileShelf,
        Self::Explain,
        Self::Rebind,
        Self::TryFirst,
        Self::Mixes,
        Self::Vocabulary,
        Self::Digest,
        Self::Budgets,
        Self::Peaks,
        Self::Scenes,
        Self::Collapse,
        Self::LivePin,
        Self::ThemeCard,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shape {
    pub radius: u8,
    pub height: u8,
    pub gap: u8,
    pub shade: u8,
    pub border: u8,
    pub blur: u8,
    pub opacity: u8,
    pub lens: u8,
}
impl Default for Shape {
    fn default() -> Self {
        Self { radius: 24, height: 100, gap: 8, shade: 32, border: 25, blur: 12, opacity: 80, lens: 35 }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    Radius,
    Height,
    Gap,
    Shade,
    Border,
    Blur,
    Opacity,
    Lens,
}
impl Param {
    pub fn range(self) -> (u8, u8) {
        match self {
            Self::Radius => (0, 32),
            Self::Height => (75, 130),
            Self::Gap => (0, 24),
            Self::Blur => (0, 48),
            _ => (0, 100),
        }
    }
    pub fn get(self, s: &mut Shape) -> &mut u8 {
        match self {
            Self::Radius => &mut s.radius,
            Self::Height => &mut s.height,
            Self::Gap => &mut s.gap,
            Self::Shade => &mut s.shade,
            Self::Border => &mut s.border,
            Self::Blur => &mut s.blur,
            Self::Opacity => &mut s.opacity,
            Self::Lens => &mut s.lens,
        }
    }
    pub fn assign(self, s: &mut Shape, frac: f32) {
        let (a, b) = self.range();
        *self.get(s) = a + (frac.clamp(0., 1.) * (b - a) as f32).round() as u8;
    }
}
impl Shape {
    pub fn repair(&mut self) {
        use Param::*;
        for p in [Radius, Height, Gap, Shade, Border, Blur, Opacity, Lens] {
            let (a, b) = p.range();
            let v = p.get(self);
            *v = (*v).clamp(a, b);
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThemeFile {
    pub name: String,
    pub look: Look,
    pub shape: Shape,
    pub backgrounds: [Strip; 7],
    pub continuous: bool,
    pub obsidian: bool,
    pub icon_size: f32,
    pub spacing: AppSpacing,
    pub style: bool,
    pub light: bool,
    pub refraction: bool,
    pub album: bool,
    pub size: Size,
}
impl ThemeFile {
    pub fn capture(cfg: &Config, name: String) -> Self {
        let b = &cfg.bar;
        Self {
            name,
            look: cfg.look.clone(),
            shape: cfg.tools.shape,
            backgrounds: b.backgrounds,
            continuous: b.continuous,
            obsidian: b.obsidian,
            icon_size: b.icon_size,
            spacing: b.app_spacing,
            style: cfg.on(Feature::Style),
            light: cfg.on(Feature::Light),
            refraction: cfg.on(Feature::Refraction),
            album: cfg.on(Feature::Album),
            size: cfg.general.size,
        }
    }
    pub fn apply(&self, cfg: &mut Config) {
        cfg.look = self.look.clone();
        cfg.general.size = self.size;
        cfg.tools.shape = self.shape;
        cfg.bar.backgrounds = self.backgrounds;
        cfg.bar.continuous = self.continuous;
        cfg.bar.obsidian = self.obsidian;
        cfg.bar.icon_size = self.icon_size;
        cfg.bar.app_spacing = self.spacing;
        for (f, v) in [(Feature::Style, self.style), (Feature::Light, self.light), (Feature::Refraction, self.refraction), (Feature::Album, self.album)] {
            cfg.tools.enable(f, v);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub tint: Option<[u8; 3]>,
    pub opacity: Option<u8>,
    pub hidden: Vec<Island>,
}
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    pub size: Option<Size>,
    pub hidden: Vec<Island>,
    pub opacity: Option<u8>,
}
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub members: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayoutEntry {
    pub app: String,
    pub device: String,
    pub bounds: [i32; 4],
    pub maximized: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub name: String,
    pub windows: Vec<LayoutEntry>,
}

/// User selection for one local export/import. Clipboard must be opted into
/// again on every new app session. Never send a packet to the update service.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parts {
    pub settings: bool,
    pub clipboard: bool,
    pub folders: bool,
    pub pins: bool,
    pub themes: bool,
}
impl Default for Parts {
    fn default() -> Self {
        Self { settings: true, clipboard: false, folders: true, pins: true, themes: true }
    }
}
impl Parts {
    pub fn any(self) -> bool {
        self.settings || self.clipboard || self.folders || self.pins || self.themes
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tools {
    pub enabled: BTreeSet<Feature>,
    pub shape: Shape,
    pub themes: Vec<ThemeFile>,
    pub rules: BTreeMap<String, Rule>,
    pub displays: BTreeMap<String, Display>,
    pub groups: Vec<Group>,
    pub spaces: Vec<Workspace>,
    pub battery_size: Size,
    pub battery_period: u8,
    pub battery_effects: bool,
    pub auto_private: bool,
    pub hide_private: bool,
    pub on_battery_hide: Vec<Island>,
    pub sensors_http: bool,
    pub fps_file: String,
    pub weather_level: u8,
    pub altsnap: bool,
    pub speech_button: bool,
    /// Stable control ids or "pin:<tray id>". Never persist a transient tray index.
    pub icon_order: Vec<String>,
    /// Individual controls detached from the system area, by stable ID.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub icon_anchors: BTreeMap<String, Island>,
    pub system_slots: BTreeMap<String, u16>,
    pub progress_hidden: BTreeSet<String>,
    pub speech_language: crate::config::SpeechLanguage,
    #[serde(skip_serializing_if = "crate::extras::Preferences::empty")]
    pub extras: crate::extras::Preferences,
}
impl Default for Tools {
    fn default() -> Self {
        Self {
            enabled: BTreeSet::from([Feature::Resize, Feature::Rollback, Feature::Weather, Feature::TryFirst]),
            extras: Default::default(),
            shape: Shape::default(),
            themes: vec![],
            rules: BTreeMap::new(),
            displays: BTreeMap::new(),
            groups: vec![],
            spaces: vec![],
            battery_size: Size::Small,
            battery_period: 4,
            battery_effects: false,
            auto_private: false,
            hide_private: false,
            on_battery_hide: vec![],
            sensors_http: false,
            fps_file: String::new(),
            weather_level: 2,
            altsnap: false,
            speech_button: true,
            icon_order: vec![],
            icon_anchors: BTreeMap::new(),
            system_slots: BTreeMap::new(),
            progress_hidden: BTreeSet::new(),
            speech_language: crate::config::SpeechLanguage::Ukrainian,
        }
    }
}

impl Config {
    pub fn on(&self, feature: Feature) -> bool {
        self.tools.enabled.contains(&feature)
    }
}
fn valid(s: &str) -> bool {
    !s.trim().is_empty() && s.len() < 2048 && !s.chars().any(char::is_control)
}
pub fn distinct(items: &mut Vec<Island>) {
    let mut seen = BTreeSet::new();
    items.retain(|i| *i != Island::Apps && seen.insert(*i));
}
impl Tools {
    pub fn enable(&mut self, f: Feature, on: bool) {
        if on {
            self.enabled.insert(f);
        } else {
            self.enabled.remove(&f);
        }
    }
    pub fn move_into(&mut self, from: &str, to: &str, name: String) {
        if from == to || !valid(from) || !valid(to) {
            return;
        }
        for g in &mut self.groups {
            g.members.retain(|m| m != from);
        }
        if let Some(target) = self.groups.iter_mut().find(|g| g.members.iter().any(|m| m == to)) {
            target.members.push(from.into());
        } else {
            self.groups.push(Group { name, members: vec![to.into(), from.into()] });
        }
        self.repair();
    }
    pub fn repair(&mut self) {
        self.weather_level = self.weather_level.clamp(1, 3);
        self.extras.repair();
        self.shape.repair();
        let mut seen_icons=BTreeSet::new();
        self.icon_order.truncate(256);
        // Expand layouts saved by the grouped tray build. Keep individual
        // positions (including hidden controls) when the profile has them.
        if let Some(at) = self.icon_order.iter().position(|k| k == "quick:status") {
            let anchor = self.icon_anchors.remove("quick:status");
            self.icon_order.retain(|k| k != "quick:status");
            for id in ["battery", "sound", "network"] {
                if !self.icon_order.iter().any(|k| k == id) {
                    self.icon_order.insert(at, id.to_owned());
                    if let Some(a) = anchor {
                        self.icon_anchors.entry(id.to_owned()).or_insert(a);
                    }
                }
            }
            self.icon_order.truncate(256);
        }
        self.icon_order.retain(|id|valid(id)&&seen_icons.insert(id.clone()));
        self.icon_anchors.retain(|key, anchor| seen_icons.contains(key) && Island::ALL.contains(anchor));
        // Keep the minimized Settings button's position across a product rename.
        if let Some(&slot) = self.system_slots.iter().find_map(|(k, v)| k.ends_with(":settings").then_some(v)) {
            self.system_slots.entry("lunet:settings".into()).or_insert(slot);
        }
        self.system_slots.retain(|k,v|matches!(k.as_str(),"start:"|"lunet:settings"|"apps:overflow")&&*v<512);
        self.progress_hidden=std::mem::take(&mut self.progress_hidden).into_iter().filter(|k|valid(k)).take(512).collect();
        self.battery_period = self.battery_period.clamp(1, 20);
        self.groups.truncate(48);
        let mut seen = BTreeSet::new();
        self.groups.retain_mut(|g| {
            g.members.truncate(32);
            let mut local = BTreeSet::new();
            g.members.retain(|m| valid(m) && !seen.contains(m) && local.insert(m.clone()));
            if !valid(&g.name) || local.len() < 2 {
                return false;
            }
            seen.extend(local);
            true
        });
        self.spaces.truncate(24);
        self.spaces.retain_mut(|s| {
            s.windows.truncate(48);
            s.windows.retain(|w| valid(&w.app) && w.device.len() <= 512 && w.bounds.iter().all(|i| (-20_000..=30_000).contains(i)) && w.bounds[2] > 0 && w.bounds[3] > 0);
            valid(&s.name) && !s.windows.is_empty()
        });
        self.themes.truncate(32);
        self.themes.retain_mut(|t| {
            t.shape.repair();
            valid(&t.name) && t.icon_size.is_finite() && t.look.tint.is_finite() && t.look.font.len() <= 256
        });
        self.rules.retain(|k, v| {
            distinct(&mut v.hidden);
            v.opacity = v.opacity.map(|v| v.min(100));
            valid(k)
        });
        self.displays.retain(|k, v| {
            distinct(&mut v.hidden);
            v.opacity = v.opacity.map(|v| v.min(100));
            valid(k)
        });
        distinct(&mut self.on_battery_hide);
    }
}

impl Tools {
    pub fn group(&self, id: &str) -> Option<usize> {
        self.groups.iter().position(|g| g.members.iter().any(|m| m == id))
    }
    /// Keep the first real app as the drag key. A folder is never passed
    /// to the shell as a path or written over the original pin list.
    pub fn grouped(&self, list: Vec<crate::tasks::Task>) -> Vec<crate::tasks::Task> {
        let mut slots = vec![None; self.groups.len()];
        let mut result: Vec<crate::tasks::Task> = Vec::with_capacity(list.len());
        for t in list {
            if let Some(i) = self.group(&t.id) {
                if let Some(p) = slots[i] {
                    let row: &mut crate::tasks::Task = &mut result[p];
                    row.windows.extend(t.windows);
                    row.pinned |= t.pinned;
                    continue;
                }
                slots[i] = Some(result.len());
            }
            result.push(t)
        }
        result
    }
}
/// Even on a partially filled last row, do not show duplicate buttons.
pub fn page_range(count: usize, capacity: usize, row: usize) -> std::ops::Range<usize> {
    if capacity == 0 {
        return 0..0;
    }
    if count <= capacity {
        return 0..count;
    }
    // Balance the rows so the bar never collapses to a single button on the last row.
    let pages = count.div_ceil(capacity);
    let row = row % pages;
    let (each, extra) = (count / pages, count % pages);
    let start = each * row + row.min(extra);
    start..start + each + usize::from(row < extra)
}
pub fn page<T>(items: &mut [T], capacity: usize, row: usize) {
    let range = page_range(items.len(), capacity, row);
    items.rotate_left(range.start);
}
#[cfg(test)]
mod grouping_tests {
    use super::*;
    #[test]
    fn folders_keep_window_owners_and_order() {
        let mut t = Tools::default();
        t.move_into("b", "a", "A".into());
        let tasks = vec![("a", 1), ("c", 2), ("b", 3)].into_iter().map(|(id, h)| crate::tasks::Task { id: id.into(), windows: vec![h], pinned: h == 3 }).collect();
        let out = t.grouped(tasks);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].id, "a");
        assert_eq!(out[0].windows, [1, 3]);
        assert!(out[0].pinned);
        assert_eq!(out[1].id, "c");
    }
    #[test]
    fn last_app_is_reachable_at_every_capacity() {
        for n in 1..=100usize {
            for k in 1..=n {
                let mut seen = BTreeSet::new();
                for row in 0..n.div_ceil(k) {
                    let mut a = (0..n).collect::<Vec<_>>();
                    page(&mut a, k, row);
                    let count = page_range(n, k, row).len();
                    assert!((1..=k).contains(&count));
                    for &id in &a[..count] {
                        assert!(seen.insert(id), "duplicate on row {row} of {n}/{k}");
                    }
                    assert_eq!(a.into_iter().collect::<BTreeSet<_>>().len(), n);
                }
                assert_eq!(seen.len(), n);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_status_group_splits_once_without_moving_other_icons() {
        let mut t = Tools::default();
        t.icon_order = ["pin:x", "quick:status", "bell", "clock"].map(String::from).into();
        t.icon_anchors.insert("quick:status".into(), Island::Pill);
        t.icon_anchors.insert("clock".into(), Island::ShowDesktop);
        t.repair();
        assert_eq!(t.icon_order, ["pin:x", "network", "sound", "battery", "bell", "clock"]);
        assert_eq!(t.icon_anchors.len(), 4);
        for id in ["network", "sound", "battery"] {
            assert_eq!(t.icon_anchors[id], Island::Pill);
        }
        t.icon_order.swap(2, 4);
        t.icon_anchors.insert("sound".into(), Island::Apps);
        t.repair();
        assert_eq!(t.icon_order, ["pin:x", "network", "bell", "battery", "sound", "clock"]);
        assert_eq!(t.icon_anchors["sound"], Island::Apps);
        assert_eq!(t.icon_anchors["network"], Island::Pill);
        assert_eq!(t.icon_anchors["battery"], Island::Pill);
        assert_eq!(t.icon_anchors["clock"], Island::ShowDesktop);
    }
    #[test]
    fn icon_anchors_survive_relaunch_and_stale_keys_are_pruned() {
        let mut c = Config::default();
        c.tools.system_slots.insert("legacy:settings".into(), 3);
        c.tools.icon_order = ["language", "discord", "clock"].map(str::to_string).into();
        c.tools.icon_anchors.insert("discord".into(), Island::Apps);
        c.tools.icon_anchors.insert("language".into(), Island::Pill);
        c.tools.icon_anchors.insert("missing".into(), Island::Apps);
        let copy = Config::parse(&toml::to_string(&c).unwrap());
        assert_eq!(copy.tools.icon_order, c.tools.icon_order);
        assert_eq!(copy.tools.icon_anchors.len(), 2);
        assert_eq!(copy.tools.icon_anchors["discord"], Island::Apps);
        assert_eq!(copy.tools.icon_anchors["language"], Island::Pill);
        assert_eq!(copy.tools.system_slots["lunet:settings"], 3);
    }

    #[test]
    fn every_switch_is_independent_and_round_trips() {
        let mut c = Config::default();
        let defaults = c.tools.enabled.clone();
        assert_eq!(Feature::ALL.into_iter().collect::<BTreeSet<_>>().len(), 44);
        for f in Feature::ALL {
            let initial = c.on(f);
            c.tools.enable(f, !initial);
            assert_eq!(c.tools.enabled.symmetric_difference(&defaults).collect::<Vec<_>>(), vec![&f]);
            c.tools.enable(f, initial);
        }
        for value in [true, false] {
            for f in Feature::ALL {
                c.tools.enable(f, value);
            }
            let copy = Config::parse(&toml::to_string(&c).unwrap());
            assert!(Feature::ALL.iter().all(|&f| copy.on(f) == value));
        }
    }
    #[test]
    fn group_transfer_never_duplicates_a_member() {
        let mut f = Tools::default();
        f.move_into("a", "b", "first".into());
        f.move_into("c", "d", "second".into());
        f.move_into("a", "c", "ignored".into());
        assert_eq!(f.groups, [Group { name: "second".into(), members: vec!["d".into(), "c".into(), "a".into()] }]);
    }
    #[test]
    fn theme_does_not_replace_accounts_or_startup_or_other_tools() {
        let mut c = Config::default();
        let t = ThemeFile::capture(&c, "1".into());
        c.general.name = "local".into();
        c.tools.enable(Feature::Private, true);
        c.tools.shape.height = 80;
        t.apply(&mut c);
        assert!(c.on(Feature::Private));
        assert_eq!(c.general.name, "local");
        assert_eq!(c.tools.shape.height, 100);
        c.tools.themes.push(t);
        assert_eq!(Config::parse(&toml::to_string(&c).unwrap()), c);
    }
}
