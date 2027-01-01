//! Restore a session only while it still has the volume we set. A process
//! path can own several independent sessions with different starting levels.
use super::{controls, take, IMMDevice};
use lunet_core::extras::Mix;
use std::collections::BTreeMap;
#[derive(Default)]
pub(super) struct Snapshot {
    pub name: String,
    previous: BTreeMap<String, (f32, f32)>,
}
fn restore(level: f32, old: (f32, f32)) -> Option<f32> {
    ((level - old.1).abs() < 0.0001).then_some(old.0)
}
impl Snapshot {
    pub fn change(&mut self, d: &IMMDevice, m: Option<&Mix>) {
        let list = controls(d).unwrap_or_default();
        let was = std::mem::take(&mut self.previous);
        self.name.clear();
        for (session, vol, exe) in list {
            if exe.is_empty() {
                continue;
            }
            unsafe {
                let Ok(key) = session.GetSessionInstanceIdentifier().map(take) else { continue };
                if key.is_empty() {
                    continue;
                }
                let Ok(mut now) = vol.GetMasterVolume() else { continue };
                if let Some(old) = was.get(&key).and_then(|old| restore(now, *old)) {
                    if vol.SetMasterVolume(old, std::ptr::null()).is_ok() {
                        now = old;
                    }
                }
                let Some(m) = m else { continue };
                let Some(&v) = m.levels.get(&exe).or_else(|| m.levels.iter().find(|(k, _)| k.eq_ignore_ascii_case(&exe)).map(|x| x.1)) else { continue };
                let target = f32::from(v.min(100)) / 100.;
                if vol.SetMasterVolume(target, std::ptr::null()).is_ok() {
                    let applied = vol.GetMasterVolume().unwrap_or(target);
                    self.previous.insert(key, (now, applied));
                    self.name.clone_from(&m.name);
                }
            }
        }
    }
}
#[derive(Default)]
pub(super) struct Profiles {
    manual: Snapshot,
    temporary: Snapshot,
}
impl Profiles {
    pub fn active(&self) -> String {
        if self.temporary.name.is_empty() {
            self.manual.name.clone()
        } else {
            self.temporary.name.clone()
        }
    }
    pub fn apply(&mut self, d: &IMMDevice, m: Option<&Mix>, temporary: bool) {
        if temporary {
            self.temporary.change(d, m);
        } else {
            if !self.temporary.name.is_empty() {
                self.temporary.change(d, None)
            }
            self.manual.change(d, m);
        }
    }
}
#[test]
fn restores_only_unchanged_volume() {
    assert_eq!(restore(0.1, (0.9, 0.1)), Some(0.9));
    assert_eq!(restore(0.3, (0.9, 0.1)), None);
    assert_eq!(restore(0., (0.4, 0.)), Some(0.4));
}
