//! Opt-in 0.7.13 actions. Runtime objects are never exported with the profile.
use crate::{
    acts::At,
    app::App,
    state::{Act, State},
    views::topic,
};
use lunet_core::{config::Config, tools::Feature as F};

mod budget;
pub mod card;
pub mod digest;
pub(crate) mod mode;
mod moves;
mod pass;
mod pin;
pub mod shelf;
mod sound;
pub mod width;
pub use mode::modes;
pub use pass::HOTKEY;
pub const SHELF_KEY: i32 = 0x714;
pub const VERSION: &str = "0.7.13";
pub const NEW: [F; 15] =
    [F::UnderBar, F::UndoMove, F::FileShelf, F::Explain, F::Rebind, F::TryFirst, F::Mixes, F::Vocabulary, F::Digest, F::Budgets, F::Peaks, F::Scenes, F::Collapse, F::LivePin, F::ThemeCard];
/// Keep the native taskbar clickable on every display, including at negative
/// virtual-screen coordinates. A transient empty work area is not usable.
pub(crate) fn trial_bounds(m: &mut lunet_platform::util::Monitor, (l, t, r, b): (i32, i32, i32, i32)) {
    let (left, top) = (l.max(m.x), t.max(m.y));
    let (width, height) = (r.min(m.x + m.w).saturating_sub(left), b.min(m.y + m.h).saturating_sub(top));
    if width >= 320 && height >= 240 {
        (m.x, m.y, m.w, m.h) = (left, top, width, height);
    }
}
#[test]
fn trial_leaves_the_windows_taskbar_clickable() {
    let mut m = lunet_platform::util::Monitor { id: 2, name: "Secondary".into(), x: -1920, y: 0, w: 1920, h: 1080, scale: 1.25, primary: false };
    trial_bounds(&mut m, (-1920, 0, 0, 1020));
    assert_eq!((m.x, m.y, m.w, m.h), (-1920, 0, 1920, 1020));
    trial_bounds(&mut m, (-1860, 50, 0, 1020));
    assert_eq!((m.x, m.y, m.w, m.h), (-1860, 50, 1860, 970));
    let normal = m.clone();
    trial_bounds(&mut m, (0, 0, 0, 0));
    assert_eq!(normal, m);
}
#[derive(Default)]
pub struct Runtime {
    pub moves: moves::Moves,
    pub replace: Option<String>,
    pub trial: bool,
    pub guarded: bool,
    pub notice: Option<budget::Notice>,
    pub pass: Option<pass::Pass>,
    pub key: pass::Shortcut,
    pub shelf_key: pass::Shortcut,
    pub recording_shelf: bool,
    pub shelf_conflict: bool,
    pub mix: sound::Editor,
    pub shelf: shelf::Shelf,
    pub shelf_loaded: bool,
    pub captured: Vec<String>,
    pub digest: digest::Digest,
    pub test_width: Option<f32>,
    pub edit_display: Option<isize>,
    pub pin: Option<pin::Pin>,
    pub scene: mode::Session,
    pub comparison: Option<card::Comparison>,
}
#[derive(Clone)]
pub enum Command {
    ShowNew,
    Undo(bool),
    Replace(Option<String>),
    Bind(String),
    Trial(bool),
    Card(Option<usize>),
    Compare(card::Decision),
    SaveWord,
    ForgetWord(usize),
    Retest,
    Budget(usize),
    RefreshBudget,
    UnderBar,
    SelectShelf,
    HideShelf,
    ExpandShelf,
    ShelfDo(shelf::Op,Option<String>),
    ShelfMenu,
    NewStack,
    NextStack,
    RecordShelf,
    ResetShelf,
    ToShelf(u64),
    Carry(Option<String>),
    RemoveShelf(String),
    ClearShelf,
    DismissDigest,
    DigestGroup(Option<String>),
    Screen(isize),
    RealWidth,
    Pin(isize),
    EditMix,
    SaveMix,
    RemoveMix(usize),
    ApplyMix(Option<usize>),
    LinkMix,
    Exclude(String),
    Mode(Option<usize>),
    EditMode(usize),
    ModeList(bool),
    ModeLink(usize, bool, String),
}
pub fn act(cmd: Command) -> Act {
    crate::tools::action(crate::tools::Action::Extra(cmd))
}
impl State {
    pub fn profiling(&self) -> bool {
        self.on(F::Diagnostics) || self.on(F::Peaks)
    }
}
impl App {
    pub fn extra_action(&mut self, cmd: Command, at: At) {
        use Command::*;
        match cmd {
            ShelfMenu if self.st.can_shelve()=>{
                let key=self.st.extra.more.shelf.current().map(str::to_owned);
                self.open_menu(crate::state::What::Menu(crate::state::Menu::Shelf(key)),at.monitor,at.x,at.y);
            }
            ShelfDo(op,key) if self.st.can_shelve() => self.shelf_op(op,key),
            NewStack | NextStack if self.st.can_shelve() => {
                let multi=self.st.shelf_on(shelf::MULTI);
                let s=&mut self.st.extra.more.shelf;
                if matches!(cmd,NewStack){
                    let before=s.others.len();
                    s.new_stack();
                    if multi && s.others.len()>before {
                        if let Some((id,r))=s.frame {
                            if let Some(sc)=self.screens.iter().find(|sc|sc.m.id==id) {
                                let x=if r.right()+r.w+12.<=sc.ctx.w {r.right()+12.}else{r.x-r.w-12.};
                                s.frame=Some((id,shelf::fit(lunet_core::rect(x,r.y,r.w,r.h),sc.ctx.w,sc.ctx.h)));
                            }
                        }
                    }
                }else{s.next_stack();}
                if let (Some(p),Some((id,_)))=(&mut self.shown.shelf,s.frame){p.monitor=id;}
                self.shelf_changed(false);
            }
            ExpandShelf if self.st.can_shelve() => {
                let s=&mut self.st.extra.more.shelf;
                if s.preview.take().is_none(){s.expanded^=true;}
                self.shelf_changed(false);
            }
            HideShelf => self.hide_shelf(),
            RecordShelf => {
                self.st.extra.more.shelf_conflict = false;
                self.st.extra.more.recording_shelf ^= true;
                self.set_field(None);
            }
            ResetShelf => self.change_shelf_key(None),
            ShowNew => {
                use crate::state::Field;
                self.show_focus(None);
                self.set_field(Some(Field::SettingsQuery));
                let mut query = lunet_core::edit::TextBox::new(VERSION);
                query.select_all();
                self.st.drafts.insert(Field::SettingsQuery, query);
                self.edited(Field::SettingsQuery);
            }
            Card(index) if self.st.on(F::ThemeCard) => self.save_card(index),
            Compare(decision) => self.accept_theme(decision),
            Pin(h) => self.set_pin(h, at.monitor),
            Screen(id) => {
                self.st.extra.more.edit_display = Some(id);
                self.st.extra.more.test_width = None;
            }
            RealWidth => self.st.extra.more.test_width = None,
            DismissDigest => self.clear_digest(),
            DigestGroup(k) => self.st.extra.more.digest.group = k,
            SelectShelf if self.st.can_shelve() => self.st.extra.more.shelf.select(None),
            ToShelf(id) if self.st.can_shelve() => self.to_shelf(id, at.monitor),
            Carry(Some(path)) if self.st.can_shelve() => self.st.extra.more.shelf.select(Some(path)),
            ClearShelf => { self.st.extra.more.shelf.clear();self.shelf_changed(true); }
            RemoveShelf(path) => {self.st.extra.more.shelf.remove(&path);self.shelf_changed(true);}
            UnderBar => self.start_pass(at.monitor),
            Mode(i) => self.choose_mode(i),
            EditMode(i) if i < 3 => {
                self.st.extra.more.scene.editing = i;
                self.st.extra.more.scene.list = None;
            }
            ModeList(mix) => {
                let l = &mut self.st.extra.more.scene.list;
                *l = (*l != Some(mix)).then_some(mix);
            }
            ModeLink(i, mix, name) if i < 3 => {
                self.st.extra.more.scene.list = None;
                self.set(|c| {
                    let m = &mut c.tools.extras.modes[i];
                    if mix {
                        m.mix = name
                    } else {
                        m.workspace = name
                    }
                });
            }
            EditMix if self.st.on(F::Mixes) => self.edit_mix(at.monitor),
            SaveMix if self.st.on(F::Mixes) => self.store_mix(),
            LinkMix => self.st.extra.more.mix.linked ^= true,
            RemoveMix(i) if self.st.on(F::Mixes) => self.remove_mix(i),
            ApplyMix(i) if self.st.on(F::Mixes) => {
                self.use_mix(i, false);
            }
            Exclude(app) => {
                let set = &mut self.st.extra.more.mix.excluded;
                if !set.remove(&app) {
                    set.insert(app);
                }
            }
            Trial(try_now) => self.toggle_trial(try_now, at.monitor),
            Retest if self.st.on(F::Peaks) => self.st.extra.history.stop(),
            Budget(i) if self.st.on(F::Budgets) => self.save_budget(i),
            RefreshBudget => self.refresh_budgets(true),
            SaveWord if self.st.on(F::Vocabulary) => self.save_replacement(),
            ForgetWord(i) if self.st.on(F::Vocabulary) && i < self.st.cfg.tools.extras.words.len() => self.set(|c| {
                c.tools.extras.words.remove(i);
            }),
            Undo(redo) => self.undo_layout(redo),
            Replace(key) if self.st.on(F::Rebind) => self.st.extra.more.replace = key,
            Bind(key) if self.st.on(F::Rebind) => self.bind_tray(key),
            _ => return,
        }
        self.dirty |= topic::VIEW;
    }
    pub fn extras_changed(&mut self, was: &Config, now: &Config) {
        self.moves_changed(was, now);
        if was.tools.extras.shelf_options!=now.tools.extras.shelf_options {
            let on=|i|shelf::enabled(&now.tools.extras.shelf_options,i);
            if !on(shelf::STORE)&&shelf::enabled(&was.tools.extras.shelf_options,shelf::STORE)&&!self.run.trial&&!self.run.hands_off {
                shelf::Shelf::forget_saved();
            }
            if !on(shelf::PREVIEW){self.st.extra.more.shelf.preview=None;}
            if on(shelf::SORT){self.st.extra.more.shelf.sort();for s in &mut self.st.extra.more.shelf.others{s.sort();}}
            self.after(crate::app::Tick::ShelfSave,500);
            self.dirty|=topic::VIEW;
        }
        if was.on(F::Budgets) != now.on(F::Budgets) {
            if now.on(F::Budgets) {
                self.refresh_budgets(true)
            } else {
                self.cancel(crate::app::Tick::Budget);
                self.st.lifetime.codex.budget_pending = false;
                self.st.lifetime.claude.budget_pending = false;
            }
        }
        if was.alerts.muted != now.alerts.muted {
            self.prune_digest();
        }
        if was.on(F::FileShelf) != now.on(F::FileShelf) {
            self.shelf_enabled(now.on(F::FileShelf));
        }
        if !now.on(F::Scenes) {
            self.leave_mode();
        }
        if !now.on(F::ThemeCard) || !now.on(F::Themes) {
            self.st.extra.more.comparison = None;
        }
        if was.on(F::Vocabulary) && !now.on(F::Vocabulary) {
            self.st.extra.speech.disable_dictionary();
        }
        if !now.on(F::Rebind) {
            self.st.extra.more.replace = None;
        }
        if was.on(F::Mixes) != now.on(F::Mixes) {
            if !now.on(F::Mixes) {
                self.use_mix(None, false);
                self.st.extra.more.mix = Default::default();
            }
            if matches!(self.panel(), Some(crate::state::What::Settings(crate::state::Page::Tray))) {
                let _ = self.to.audio.send(lunet_platform::audio::Cmd::Watch(now.on(F::Mixes)));
            }
        }
    }
    fn toggle_trial(&mut self, try_now: bool, m: isize) {
        if self.run.hands_off {
            return;
        }
        self.close(false);
        if self.run.trial != try_now {
            self.run.trial = try_now;
            self.st.extra.more.trial = try_now;
            if try_now {
                lunet_platform::tray::stop();
                self.st.tray.clear();
                self.st.transfers.clear();
                lunet_platform::taskbar::give_back(std::time::Duration::ZERO);
            } else if !self.st.extra.more.guarded {
                crate::guard::start();
                self.st.extra.more.guarded = true;
            }
            self.take_over();
            self.start_over();
            self.after(crate::app::Tick::Display, 450);
            self.sync_alt_snap();
            self.look_around();
            self.dirty = topic::ALL;
        }
        if !try_now && !self.st.cfg.general.welcomed {
            self.open(crate::state::What::Welcome(0), Some(m), None)
        }
    }
}
