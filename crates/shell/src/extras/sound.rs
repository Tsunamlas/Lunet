use super::{App, F};
use crate::state::{Field, Page, What};
use lunet_core::{extras::Mix, i18n::tr};
use lunet_platform::audio::Cmd;
#[derive(Default)]
pub struct Editor {
    pub excluded: std::collections::BTreeSet<String>,
    pub linked: bool,
}
impl App {
    pub(super) fn edit_mix(&mut self, m: isize) {
        self.open(What::Settings(Page::Tray), Some(m), None);
        self.st.settings_scroll = 100_000.;
    }
    pub(super) fn store_mix(&mut self) {
        if self.st.private_mode() {
            return;
        }
        let name = self.st.draft(Field::MixName).trim().to_owned();
        let profiles = &self.st.cfg.tools.extras.mixes;
        if name.is_empty() || name.len() > 192 || name.chars().any(char::is_control) || profiles.iter().any(|p| p.name.to_lowercase() == name.to_lowercase()) {
            self.say(tr("Audio profiles"), tr("Choose another name"));
            return;
        }
        if profiles.len() >= 24 {
            self.say(tr("Audio profiles"), tr("Could not save the profile"));
            return;
        }
        let edit = &self.st.extra.more.mix;
        let output = if edit.linked { self.st.sound.device.clone() } else { String::new() };
        let levels = self
            .st
            .sound
            .sessions
            .iter()
            .filter(|s| !s.exe.is_empty() && !edit.excluded.contains(&s.exe) && s.volume.is_finite())
            .map(|s| (s.exe.clone(), (s.volume.clamp(0., 1.) * 100.).round() as u8))
            .collect::<std::collections::BTreeMap<_, _>>();
        if levels.is_empty() || levels.len() > 128 || edit.linked && output.is_empty() {
            self.say(tr("Audio profiles"), tr("Choose at least one item"));
            return;
        }
        self.set(|c| c.tools.extras.mixes.push(Mix { name, output, levels }));
        self.st.drafts.remove(&Field::MixName);
        self.st.extra.more.mix = Editor::default();
    }
    pub(super) fn remove_mix(&mut self, i: usize) {
        let Some(profile) = self.st.cfg.tools.extras.mixes.get(i) else { return };
        if self.st.sound.active_mix == profile.name {
            self.use_mix(None, false);
        }
        self.set(|c| {
            let old = c.tools.extras.mixes.remove(i);
            for mode in &mut c.tools.extras.modes {
                if mode.mix == old.name {
                    mode.mix.clear()
                }
            }
        });
    }
    pub fn use_mix(&mut self, i: Option<usize>, temporary: bool) -> bool {
        let device = &self.st.sound.device;
        let profile = if let Some(i) = i {
            if !self.st.on(F::Mixes) {
                return false;
            }
            let Some(m) = self.st.cfg.tools.extras.mixes.get(i) else { return false };
            if device.is_empty() || !m.output.is_empty() && m.output != *device {
                self.say(tr("Audio profiles"), tr("Connect the saved audio device first."));
                return false;
            }
            if !temporary && !self.st.sound.sessions.iter().any(|s| m.levels.keys().any(|k| k.eq_ignore_ascii_case(&s.exe))) {
                self.say(tr("Audio profiles"), tr("No audio session"));
                return false;
            }
            Some(m.clone())
        } else {
            None
        };
        self.to.audio.send(Cmd::Mix(device.clone(), profile, temporary)).is_ok()
    }
    pub fn finish_mixes(&self) {
        if !self.st.on(F::Mixes) && self.st.sound.active_mix.is_empty() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        if self.to.audio.send(Cmd::RestoreProfiles(tx)).is_ok() {
            let _ = rx.recv_timeout(std::time::Duration::from_millis(200));
        }
    }
}
