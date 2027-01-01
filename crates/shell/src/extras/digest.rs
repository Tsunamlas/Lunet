//! Keep arrival keys only. The notification centre remains the single source
//! of content. A deleted, muted or replaced message drops out of the digest.
use super::{act, App, Command, State, F};
use crate::{
    app::Tick,
    state::{Act, To, What},
    ui::*,
    views::{deck::Deck, topic},
};
use lunet_core::{i18n::tr, Rect};
use lunet_platform::notify::Note;
use std::collections::{BTreeMap, BTreeSet};

type Key = (i64, u32, u32);
#[derive(Default)]
pub struct Digest {
    pub collecting: bool,
    pending: BTreeSet<Key>,
    available: BTreeSet<Key>,
    pub group: Option<String>,
}
impl Digest {
    fn add(&mut self, n: &Note) {
        if n.id == 0 || n.aumid.is_empty() || lunet_core::codes::find(&format!("{}\n{}", n.title, n.body)).is_some() {
            return;
        }
        if self.pending.len() >= 512 {
            self.pending.pop_first();
        }
        self.pending.insert(n.arrival());
    }
    fn retain(&mut self, keep: impl Fn(&Key) -> bool) {
        self.pending.retain(&keep);
        self.available.retain(keep);
    }
    fn finish(&mut self) -> bool {
        self.collecting = false;
        if self.pending.is_empty() {
            return false;
        }
        self.available = std::mem::take(&mut self.pending);
        self.group = None;
        true
    }
    pub fn len(&self) -> usize {
        self.available.len()
    }
}
impl State {
    pub fn digest_enabled(&self) -> bool {
        self.on(F::Digest) && self.cfg.reads_notifications() && !self.notes_denied && !self.private_mode()
    }
    fn digest_groups(&self) -> Vec<(&Note, usize)> {
        if !self.digest_enabled() {
            return vec![];
        }
        let d = &self.extra.more.digest;
        let mut items = Vec::new();
        let mut counts = BTreeMap::<&str, usize>::new();
        let mut notes = self.notes.iter().filter(|n| d.available.contains(&n.arrival()) && !self.cfg.alerts.muted.contains(&n.aumid)).collect::<Vec<_>>();
        notes.sort_unstable_by_key(|n| std::cmp::Reverse(n.arrival()));
        for note in notes {
            if let Some(key) = &d.group {
                if key == &note.aumid {
                    items.push((note, 1))
                }
            } else {
                let index = *counts.entry(&note.aumid).or_insert(items.len());
                if index < items.len() {
                    items[index].1 += 1;
                } else {
                    items.push((note, 1));
                }
            }
        }
        items
    }
}
impl App {
    pub fn collecting(&self) -> bool {
        self.st.digest_enabled() && (self.st.extra.fullscreen || self.game || self.quiet())
    }
    pub fn sync_digest(&mut self) {
        if !self.st.digest_enabled() {
            if self.st.extra.more.digest.collecting || self.st.extra.more.digest.len() != 0 || !self.st.extra.more.digest.pending.is_empty() {
                self.clear_digest();
            }
        } else if self.collecting() {
            if self.waiting(Tick::Digest) {
                self.cancel(Tick::Digest);
            }
            if !self.st.extra.more.digest.collecting {
                self.hide_digest_toast();
            }
            self.st.extra.more.digest.collecting = true;
        } else if self.st.extra.more.digest.collecting && !self.waiting(Tick::Digest) {
            self.after(Tick::Digest, 1600);
        }
    }
    pub fn record_digest(&mut self, n: &Note) {
        self.st.extra.more.digest.collecting = true;
        self.st.extra.more.digest.add(n);
    }
    pub fn prune_digest(&mut self) {
        let st = &mut self.st;
        let d = &mut st.extra.more.digest;
        if d.pending.is_empty() && d.available.is_empty() {
            return;
        }
        let keys: BTreeSet<_> = st.notes.iter().filter(|n| !st.cfg.alerts.muted.contains(&n.aumid)).map(Note::arrival).collect();
        let before = d.len();
        d.retain(|k| keys.contains(k));
        if before != d.len() {
            if d.group.as_ref().is_some_and(|key| !st.notes.iter().any(|n| &n.aumid == key && d.available.contains(&n.arrival()))) {
                d.group = None;
            }
            self.dirty |= topic::NOTES | topic::VIEW;
            if d.len() == 0 {
                self.hide_digest_toast();
            } else {
                let body = format!("{} · {}", tr("Notifications"), d.len());
                for t in self.waiting_toasts.iter_mut().chain(self.st.toast.iter_mut()).filter(|t| t.to == To::Digest) {
                    t.note.body.clone_from(&body);
                }
            }
        }
    }
    pub fn finish_digest(&mut self) {
        if self.collecting() || !self.st.digest_enabled() {
            return;
        }
        self.prune_digest();
        if !self.st.extra.more.digest.finish() {
            return;
        }
        self.hide_digest_toast();
        if self.st.cfg.alerts.in_pill {
            self.say(tr("While you were away"), &format!("{} · {}", tr("Notifications"), self.st.extra.more.digest.len()));
            if let Some(t) = self.waiting_toasts.back_mut() {
                t.to = To::Digest;
            }
        }
        self.dirty |= topic::NOTES | topic::VIEW;
    }
    pub fn hide_digest_toast(&mut self) {
        self.waiting_toasts.retain(|t| t.to != To::Digest);
        if self.st.toast.as_ref().is_some_and(|t| t.to == To::Digest) {
            self.st.toast = None;
            self.st.toast_pause = None;
            self.dirty |= topic::NOTES;
        }
    }
    pub fn clear_digest(&mut self) {
        self.cancel(Tick::Digest);
        self.st.extra.more.digest = Digest::default();
        self.hide_digest_toast();
        if self.panel() == Some(&What::Deck(Deck::Digest)) {
            self.close(false);
        }
    }
}
pub fn height(st: &State) -> f32 {
    st.digest_groups().len() as f32 * 62.
}
pub fn header(ui: &mut Ui, a: &mut Rect) {
    let mut r = a.cut_top(40.).inset(0., 4.);
    if ui.st.extra.more.digest.group.is_some() {
        ui.icon_button(r.cut_left(34.), g::LEFT, tr("Back"), act(Command::DigestGroup(None)));
    }
    ui.button(r.cut_right((r.w * 0.48).min(155.)), None, tr("Dismiss"), Kind::Normal, act(Command::DismissDigest));
    ui.text(tr("Notifications"), r.inset(5., 0.), 12.5, 500, ui.c.dim);
}
pub fn rows(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    for (n, count) in st.digest_groups() {
        let mut r = a.cut_top(62.).inset(0., 2.);
        let enter = st.extra.more.digest.group.is_none() && count > 1;
        let open = if enter { act(Command::DigestGroup(Some(n.aumid.clone()))) } else { Act::NoteOpen(n.id, n.at) };
        let title = if count == 1 { n.app.clone() } else { format!("{} · {count}", n.app) };
        ui.spot(r, &title, 9., open).detail = n.title.clone();
        ui.sender(n, r.cut_left(44.).center(32., 32.));
        r.cut_right(6.);
        r = r.inset(0., 6.);
        let mut head = r.cut_top(23.);
        ui.right(&st.clock(lunet_core::date::minutes(lunet_platform::util::to_local(n.at))), head.cut_right(75.), 11.5, 400, ui.c.dim);
        ui.text(&title, head, 13., 600, ui.c.text);
        ui.text(if n.title.is_empty() { &n.body } else { &n.title }, r, 12., 400, ui.c.dim);
    }
}
#[test]
fn summary_prunes_removed_items_and_excludes_login_codes() {
    let mut digest = Digest::default();
    let mut n = Note { id: 1, app: "Messages".into(), aumid: "fake".into(), title: "Update".into(), body: "Text".into(), at: 60, fraction: 0, reply: None, face: None, link: None };
    for id in 1..=10 {
        n.id = id;
        digest.add(&n);
        digest.add(&n);
    }
    n.id = 11;
    n.title = "Your login code is 123456".into();
    digest.add(&n);
    digest.retain(|k| k.2 > 2);
    assert!(digest.finish());
    assert_eq!(digest.len(), 8);
    assert!(!digest.finish());
}
