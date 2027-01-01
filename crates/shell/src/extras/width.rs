//! Small, copyable placement hints, shared by measurement, hit testing and
//! drawing. No changes to the user's widget order when the screen narrows.
use super::{State, F};
use crate::state::Pill;
use lunet_core::{config::Island, extras::Priorities};
pub const WIDGETS: [Island; 9] = [Island::Pill, Island::Ai, Island::Cpu, Island::Memory, Island::Disk, Island::Network, Island::ScreenTime, Island::Github, Island::Wallpaper];
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    compact: u16,
    overflow: u16,
}
fn bit(i: Island) -> u16 {
    WIDGETS.iter().position(|v| *v == i).map_or(0, |k| 1 << k)
}
impl Fit {
    pub fn compact(self, i: Island) -> bool {
        self.compact & bit(i) != 0
    }
    pub fn overflow(self, i: Island) -> bool {
        self.overflow & bit(i) != 0
    }
    pub fn shorten(&mut self, i: Island) {
        self.compact |= bit(i)
    }
    pub fn remove(&mut self, i: Island) {
        self.overflow |= bit(i);
        self.compact &= !bit(i);
    }
    pub fn margin(self, i: Island) -> f32 {
        if self.compact(i) || self.overflow(i) {
            24.
        } else {
            0.
        }
    }
}
impl State {
    pub fn priority(&self, monitor: isize) -> Option<&Priorities> {
        if !self.on(F::Collapse) {
            return None;
        }
        let prefs = &self.cfg.tools.extras.priorities;
        self.extra.monitors.iter().find(|m| m.id == monitor).and_then(|m| prefs.get(&m.name)).or_else(|| prefs.get(""))
    }
    pub fn size_candidate(&self, i: Island) -> bool {
        WIDGETS.contains(&i) && (i != Island::Pill || self.pill() == Pill::Media)
    }
}
#[test]
fn compression_is_local_to_a_display_and_releases_with_headroom() {
    let mut laptop = Fit::default();
    let external = laptop;
    laptop.shorten(Island::Pill);
    assert!(laptop.compact(Island::Pill) && !external.compact(Island::Pill));
    assert!(laptop.margin(Island::Pill) > 0.);
    laptop.remove(Island::Pill);
    assert!(laptop.overflow(Island::Pill) && !laptop.compact(Island::Pill));
    assert!(!laptop.overflow(Island::Apps));
}
