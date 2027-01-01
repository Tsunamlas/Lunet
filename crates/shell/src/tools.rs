//! Settings shared by the bar and its Windows integrations.
use crate::acts::At;
use crate::app::App;
use crate::state::{Act, Field, Quick, State, What};
use crate::views::topic;
use lunet_core::config::{Island, Strip, StripStyle};
use lunet_core::i18n::tr;
use lunet_core::tools::{Feature as F, Parts, ThemeFile};
use lunet_platform::util::Monitor;
use std::time::Instant;

#[derive(Default)]
pub struct Runtime {
    pub more: crate::extras::Runtime,
    pub speech: crate::speech::Status,
    pub reordering: Option<crate::icon_order::Drag>,
    pub settling: Option<crate::icon_order::Slide>,
    pub history: crate::diagnostics::History,
    pub alt: Option<lunet_platform::alt_snap::Instance>,
    pub alt_status: lunet_platform::alt_snap::Status,
    alt_generation: u64,
    pub monitors: Vec<Monitor>,
    pub parts: Parts,
    pub backup: Option<String>,
    pub render_time: f32,
    pub render_scroll: Option<f32>,
    pub reply_pending: bool,
    pub target: Option<lunet_platform::notify::Note>,
    pub pictures: crate::picture_editor::Stage,
    pub app_edit: String,
    pub device_edit: String,
    pub theme_wait: bool,
    pub fullscreen: bool,
    pub perf: crate::telemetry::Performance,
    pub voice: crate::voice::Connection,
    pub streaming: bool,
    pub masked: bool,
    pub sound_step: i32,
    pub output: Option<(Instant, String)>,
    pub drop_target: Option<String>,
    pub row_delta: i32,
    pub codex_since: Option<i64>,
    pub codex_finished: Option<i64>,
    pub codex_wait: usize,
    pub pending: Option<crate::workspace::Pending>,
    pub page: std::collections::HashMap<isize, usize>,
}
#[derive(Clone)]
pub enum Action {
    Extra(crate::extras::Command),
    Diagnostics,
    Speech(crate::speech::Button),
    AltOptions,
    Picture(crate::picture_editor::Command),
    RollBack,
    Feature(F),
    SaveTheme,
    LoadTheme(usize),
    ExportTheme(usize),
    ImportTheme,
    EditApp(String),
    Display(String),
    Reply(u32, i64),
    SendReply,
    Discord(lunet_platform::discord::Button, bool),
    PickFrames,
    Part(u8),
    Audio,
    Capture,
    Restore(usize),
    DeleteWorkspace(usize),
    Ungroup(usize, Option<String>),
    Rename(usize),
}
pub enum ResultMsg {
    Diagnostics(Option<bool>),
    Speech(u64,crate::speech::Signal),
    AltStatus(u64, lunet_platform::alt_snap::Status),
    Backup(Option<String>),
    Frames(Option<String>),
    Voice(u32, Option<lunet_platform::discord::Voice>, bool),
    Metrics(u64, Box<lunet_platform::metrics::Vitals>),
    Replied(Box<lunet_platform::notify::Note>, bool),
    Picture(u64, crate::picture_editor::ImageResult),
    Theme(Result<Option<ThemeFile>, ()>, bool),
}
pub fn action(a: Action) -> Act {
    Act::Tool(a)
}

impl State {
    pub fn can_reply(&self, n: &lunet_platform::notify::Note) -> bool {
        self.on(F::Reply) && !self.private_mode() && n.id != 0 && n.reply.is_some()
    }
    pub fn private_mode(&self) -> bool {
        self.active_mode().is_some_and(|m|m.private) || self.on(F::Private) && (!self.cfg.tools.auto_private || self.extra.streaming)
    }
    pub fn window_caption(&self, w: &lunet_platform::wins::Win) -> String {
        if self.private_mode() {
            self.owner.get(&w.hwnd).map(|id| self.app_name(id)).unwrap_or_else(|| tr("Window").into())
        } else {
            w.title.clone()
        }
    }
    pub fn private_item(w: &What) -> bool {
        matches!(w, What::Clips | What::Code | What::Shot | What::Deck(crate::views::deck::Deck::Picture | crate::views::deck::Deck::Reply | crate::views::deck::Deck::Speech | crate::views::deck::Deck::Shelf | crate::views::deck::Deck::Digest) | What::Menu(crate::state::Menu::Stash(_)))
    }
    pub fn group(&self, id: &str) -> Option<usize> {
        if !self.on(F::Groups) {
            return None;
        }
        self.cfg.tools.group(id)
    }
    pub fn page_index(&self, m: isize, pages: usize) -> usize {
        self.extra.page.get(&m).copied().unwrap_or_default() % pages.max(1)
    }
    pub fn downloads(&self) -> impl Iterator<Item = (isize, &str, lunet_platform::tray::Progress)> + '_ {
        self.wins.iter().filter_map(move |w| {
            let &(pid, p) = self.transfers.get(&w.hwnd)?;
            if w.pid != pid {
                return None;
            }
            let owner=self.owner.get(&w.hwnd)?; if self.playback_progress(owner){return None}
            (!self.cfg.tools.progress_hidden.contains(owner)).then_some((w.hwnd,owner.as_str(),p))
        })
    }
    pub fn on(&self, f: F) -> bool {
        self.cfg.on(f)
    }
    pub fn battery_layout(&self) -> bool {
        self.on(F::Battery) && self.battery.is_some_and(|b| !b.plugged)
    }
    pub fn reduced(&self) -> bool {
        self.battery_layout() && !self.cfg.tools.battery_effects || self.on(F::Game) && self.extra.fullscreen
    }
    pub fn bar_factor(&self, m: &Monitor) -> f32 {
        let cfg = &self.cfg;
        let size = if self.battery_layout() {
            cfg.tools.battery_size
        } else if self.on(F::Displays) {
            cfg.tools.displays.get(&m.name).and_then(|d| d.size).unwrap_or(cfg.general.size)
        } else {
            cfg.general.size
        };
        let height = if self.on(F::Style) { cfg.tools.shape.height as f32 / 100. } else { 1. };
        (size.factor() * height).clamp(0.6, 1.62)
    }
    pub fn display_rule(&self, m: isize) -> Option<&lunet_core::tools::Display> {
        if !self.on(F::Displays) {
            return None;
        }
        self.extra.monitors.iter().find(|d| d.id == m).and_then(|d| self.cfg.tools.displays.get(&d.name))
    }
    fn active_rule(&self,m:isize)->Option<&lunet_core::tools::Rule>{
        self.active_rule_entry(m).map(|(_,r)|r)
    }
    pub fn active_rule_entry(&self, m: isize) -> Option<(&String,&lunet_core::tools::Rule)> {
        if !self.on(F::Rules) || self.cfg.tools.rules.is_empty() {
            return None;
        }
        let mut local = self.wins.iter().filter(|w| !w.minimized && w.monitor == m && self.space_key(w).is_some());
        let w = local.clone().find(|w| w.hwnd == self.active).or_else(|| local.next())?;
        let key = self.space_key(w)?;
        self.cfg.tools.rules.get_key_value(key).or_else(|| self.cfg.tools.rules.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)))
    }
    pub fn hidden_widgets(&self, m: isize) -> Vec<Island> {
        let mut hide = Vec::new();
        if let Some(mode)=self.active_mode(){hide.extend_from_slice(&mode.hidden);}
        if let Some(rule) = self.active_rule(m) {
            hide.extend_from_slice(&rule.hidden)
        }
        if let Some(rule) = self.display_rule(m) {
            hide.extend_from_slice(&rule.hidden)
        }
        if self.battery_layout() {
            hide.extend_from_slice(&self.cfg.tools.on_battery_hide)
        }
        hide
    }
    pub fn bar_scene(&self, m: isize, mut b: Strip) -> Strip {
        let app = self.active_rule(m);
        let display = self.display_rule(m);
        let shape = self.cfg.tools.shape;
        if self.on(F::Style) {
            b.blur_radius = shape.blur as f32;
            b.border = shape.border != 0 && b.border;
        }
        let rgb = app.and_then(|r| r.tint);
        let alpha = app.and_then(|r| r.opacity).or_else(|| display.and_then(|r| r.opacity));
        if rgb.is_some() || alpha.is_some() {
            let [r, g, bl, a] = b.color.unwrap_or_else(|| {
                let color = self.strip_tint(b, None);
                [color.r, color.g, color.b, color.a].map(|v| (v * 255.).round() as u8)
            });
            let [r, g, bl] = rgb.unwrap_or([r, g, bl]);
            let a = alpha.map(|v| (v as f32 * 2.55).round() as u8).unwrap_or(a.max(144));
            if b.style == StripStyle::Opaque && a < 255 {
                b.style = StripStyle::Acrylic;
            }
            if b.style == StripStyle::Clear {
                b.style = StripStyle::Adaptive;
            }
            b.color = Some([r, g, bl, a]);
        }
        b
    }
    pub fn styled_tint(&self, m: isize, b: Strip, c: lunet_core::color::Color) -> lunet_core::color::Color {
        if self.on(F::Style)
            && !matches!(b.style, StripStyle::Clear | StripStyle::Opaque)
            && self.active_rule(m).and_then(|r| r.opacity).is_none()
            && self.display_rule(m).and_then(|r| r.opacity).is_none()
        {
            c.alpha(self.cfg.tools.shape.opacity as f32 / 100.)
        } else {
            c
        }
    }
    pub fn bar_radius(&self, what: &What, h: f32) -> f32 {
        if self.on(F::Style) && matches!(what, What::Island(_)) {
            (self.cfg.tools.shape.radius as f32).min(h * 0.5)
        } else {
            crate::views::radius(what, h)
        }
    }
}

impl App {
    pub fn sync_alt_snap(&mut self) {
        use lunet_platform::alt_snap::{Instance, Status};
        let state = &mut self.st.extra;
        state.alt_generation = state.alt_generation.wrapping_add(1);
        let generation = state.alt_generation;
        state.alt = None;
        state.alt_status = Status::Off;
        if !self.st.cfg.tools.altsnap || self.run.hands_off || self.run.trial { return; }
        let report = self.link.post(crate::jobs::Msg::Tool);
        state.alt = Instance::start(lunet_core::i18n::language_code(),
            std::sync::Arc::new(move |v| report(ResultMsg::AltStatus(generation,v))));
        state.alt_status = if state.alt.is_some() {Status::Starting} else {Status::Error};
    }
    pub(crate) fn sync_privacy(&mut self) {
        let mask = self.st.private_mode();
        if self.st.extra.masked == mask {
            return;
        }
        self.st.extra.masked = mask;
        if mask {
            self.st.extra.speech.clear();
            self.waiting_toasts.clear();
            self.st.toast = None;
            self.st.toast_pause = None;
            self.st.extra.target = None;
            self.st.drafts.remove(&Field::Reply);
            self.st.drafts.remove(&Field::Search);
            self.st.drafts.remove(&Field::Filter);
            self.st.results.clear();
            self.st.selected = 0;
            self.st.extra.pictures.editor = None;
            self.st.code = None;
            self.drop_shot();
            self.st.marked.clear();
            if self.panel().is_some_and(State::private_item) {
                self.close(false);
            }
            self.close_menu();
            self.shown.tip = None;
        }
        self.dirty |= topic::ALL;
    }
    pub fn tool_action(&mut self, a: Action, at: At) {
        match a {
            Action::Extra(cmd) => self.extra_action(cmd, at),
            Action::Speech(cmd) => self.speech_action(cmd),
            Action::AltOptions => {
                use lunet_platform::alt_snap::Status;
                if self.st.cfg.tools.altsnap && !self.run.hands_off {
                    if matches!(self.st.extra.alt_status, Status::Running|Status::External) {
                        self.expect();
                        if !self.st.extra.alt.as_ref().is_some_and(|a| a.settings()) {
                            self.st.extra.alt_status = Status::Error;
                        }
                    } else if self.st.extra.alt_status != Status::Starting {
                        self.sync_alt_snap();
                    }
                }
            }
            Action::RollBack => {
                if self.st.on(F::Rollback) && self.st.extra.backup.is_some() && !self.st.update.busy() {
                    self.st.update.stage = crate::state::Stage::Fetching(0.);
                    self.dirty |= topic::UPDATE;
                    crate::update::rollback::restore(&self.link, self.run.trial);
                }
            }
            Action::Feature(f) => {
                let on = !self.st.on(f);
                self.set(|c| c.tools.enable(f, on));
                if f == F::Transfer {
                    self.st.extra.parts = Parts::default();
                }
            }
            Action::Reply(id, time) => {
                let Some(note) = self.st.notes.iter().chain(self.st.toast.iter().map(|t| &t.note)).find(|n| n.id == id && n.at == time && self.st.can_reply(n)).cloned() else { return };
                if self.st.extra.reply_pending {
                    return;
                }
                if self.st.toast.as_ref().is_some_and(|t| t.note == note) {
                    self.st.toast = None;
                    self.st.toast_pause = None;
                }
                self.st.drafts.remove(&Field::Reply);
                self.st.extra.target = Some(note);
                self.open(What::Deck(crate::views::deck::Deck::Reply), Some(at.monitor), Some(at.from));
                self.set_field(Some(Field::Reply));
                self.dirty |= topic::NOTES;
            }
            Action::SendReply => {
                let Some(note) = self.st.extra.target.clone() else { return };
                let text = self.st.draft(Field::Reply).trim().to_string();
                if text.is_empty() || self.st.extra.reply_pending || !self.st.can_reply(&note) {
                    return;
                }
                self.st.extra.reply_pending = true;
                let link = self.link.clone();
                lunet_platform::util::thread("notification reply", move || {
                    let ok = lunet_platform::notify::reply(&note, &text);
                    link.send(crate::jobs::Msg::Tool(ResultMsg::Replied(Box::new(note), ok)));
                });
            }
            Action::Picture(cmd) => self.picture_command(cmd),
            Action::Discord(b, v) => self.request_voice(Some((b, v))),
            Action::Diagnostics=>self.export_diagnostic(),
            Action::PickFrames => {
                let parent = self.settings_owner();
                let link = self.link.clone();
                lunet_platform::util::picker_thread("pick PresentMon csv", move || {
                    link.send(crate::jobs::Msg::Tool(ResultMsg::Frames(crate::pick::frames(parent))));
                });
            }
            Action::Part(i) => {
                if !self.st.transfer.busy {
                    let p = &mut self.st.extra.parts;
                    match i {
                        0 => p.settings ^= true,
                        1 => p.folders ^= true,
                        2 => p.pins ^= true,
                        3 => p.themes ^= true,
                        4 => p.clipboard ^= true,
                        _ => {}
                    }
                }
            }
            Action::Capture => self.capture_workspace(),
            Action::Restore(i) => self.open_workspace(i),
            Action::DeleteWorkspace(i) => self.set(|c| {
                if i < c.tools.spaces.len() {
                    let removed=c.tools.spaces.remove(i);
                    for mode in &mut c.tools.extras.modes{if mode.workspace==removed.name{mode.workspace.clear();}}
                }
            }),
            Action::Rename(i) => {
                let name: String = self.st.draft(Field::Group(i)).trim().chars().take(42).collect();
                if !name.is_empty() {
                    self.set(|c| {
                        if let Some(g) = c.tools.groups.get_mut(i) {
                            g.name = name;
                        }
                    });
                    self.st.drafts.remove(&Field::Group(i));
                }
                self.set_field(None);
            }
            Action::Ungroup(i, id) => {
                let Some(g) = self.st.cfg.tools.groups.get(i) else { return };
                let all = id.is_none() || g.members.len() <= 2;
                if all && matches!(self.panel(), Some(What::Deck(_))) {
                    self.close(false)
                }
                self.st.drafts.retain(|f, _| !matches!(f, Field::Group(_)));
                self.set(|c| {
                    if let Some(g) = c.tools.groups.get_mut(i) {
                        g.members.retain(|m| id.as_ref().is_some_and(|id| id != m))
                    }
                });
            }
            Action::Audio => self.act(Act::Toggle(What::Quick(Quick::Main)), at),
            Action::SaveTheme => {
                let name = self.st.draft(Field::ToolName).trim();
                let name = if name.is_empty() { format!("{} {}", tr("Theme"), self.st.cfg.tools.themes.len() + 1) } else { name.chars().take(42).collect() };
                let t = ThemeFile::capture(&self.st.cfg, name);
                self.set(|c| {
                    c.tools.themes.insert(0, t);
                });
                self.st.drafts.remove(&Field::ToolName);
            }
            Action::LoadTheme(i) => {
                if let Some(t) = self.st.cfg.tools.themes.get(i).cloned() {
                    if self.st.on(F::ThemeCard){self.preview_theme(t,false)}else{self.set(|c| t.apply(c));}
                }
            }
            Action::ExportTheme(_) | Action::ImportTheme => {
                if self.st.extra.theme_wait {
                    return;
                }
                let t = if let Action::ExportTheme(i) = a {
                    let Some(t) = self.st.cfg.tools.themes.get(i).cloned() else { return };
                    Some(t)
                } else {
                    None
                };
                let (parent, link) = (self.settings_owner(), self.link.clone());
                self.st.extra.theme_wait = true;
                if std::thread::Builder::new()
                    .name("Lunet theme file".into())
                    .spawn(move || {
                        let export = t.is_some();
                        let r = theme_file(t, parent);
                        link.send(crate::jobs::Msg::Tool(ResultMsg::Theme(r, export)));
                    })
                    .is_err()
                {
                    self.st.extra.theme_wait = false;
                    self.say(tr("Theme"), tr("That did not work"));
                }
            }
            Action::EditApp(key) => self.st.extra.app_edit = key,
            Action::Display(key) => self.st.extra.device_edit = key,
        }
        self.dirty |= topic::VIEW;
    }
    pub fn tool_result(&mut self, result: ResultMsg) {
        match result {
            ResultMsg::Speech(id,signal) => return self.speech_signal(id,signal),
            ResultMsg::AltStatus(generation,state) => {
                if self.st.extra.alt_generation == generation {
                    self.st.extra.alt_status=state;
                    self.dirty |= topic::VIEW;
                }
                return;
            }
            ResultMsg::Backup(v) => {
                self.st.extra.backup = v;
                self.dirty |= topic::UPDATE;
            }
            ResultMsg::Diagnostics(result)=>{
                self.st.extra.history.saving=false;
                self.dirty|=topic::VIEW;
                if let Some(ok)=result {self.say(tr("Diagnostics"),if ok{tr("Saved")}else{tr("That did not work")});}
            }
            ResultMsg::Metrics(epoch, sample) => {
                self.metrics_ready(epoch, *sample);
                return;
            }
            ResultMsg::Voice(pid, data, user) => {
                self.voice_result(pid, data, user);
                return;
            }
            ResultMsg::Frames(path) => {
                if let Some(p) = path {
                    self.set(|c| c.tools.fps_file = p);
                }
            }
            ResultMsg::Replied(note, ok) => {
                self.st.extra.reply_pending = false;
                if ok {
                    if self.st.extra.target.as_ref() == Some(&*note) && matches!(self.panel(), Some(What::Deck(crate::views::deck::Deck::Reply))) {
                        self.close(false);
                    }
                    self.st.drafts.remove(&Field::Reply);
                    self.st.extra.target = None;
                    self.say(tr("Quick reply"), tr("Passed to the app"));
                } else {
                    self.say(tr("Quick reply"), tr("Open the app to reply"));
                }
            }
            ResultMsg::Picture(id, r) => self.finish_picture(id, r),
            ResultMsg::Theme(r, export) => {
                self.st.extra.theme_wait = false;
                match r {
                    Ok(Some(t)) if !export && self.st.on(F::ThemeCard) => self.preview_theme(t,true),
                    Ok(Some(t)) if !export => self.set(|c| {
                        c.tools.themes.insert(0, t);
                    }),
                    Ok(Some(_)) => self.say(tr("Theme"), tr("Saved")),
                    Ok(None) => (),
                    Err(_) => self.say(tr("Theme"), tr("That did not work")),
                }
            }
        }
        self.dirty |= topic::VIEW;
    }
    pub fn cycle_output(&mut self, delta: i32) {
        self.st.extra.sound_step += delta;
        let steps = self.st.extra.sound_step / 120;
        self.st.extra.sound_step %= 120;
        let sound = &self.st.sound;
        if steps == 0 || sound.devices.is_empty() {
            return;
        }
        let id = self.st.extra.output.as_ref().filter(|p| p.0.elapsed().as_millis() < 600).map(|p| &p.1).unwrap_or(&sound.device);
        let n = sound.devices.iter().position(|d| d.id == *id).unwrap_or(0);
        let next = &sound.devices[(n as i32 - steps).rem_euclid(sound.devices.len() as i32) as usize];
        self.st.extra.output = Some((Instant::now(), next.id.clone()));
        let _ = self.to.audio.send(lunet_platform::audio::Cmd::Device(next.id.clone()));
        let name = next.name.clone();
        self.say(tr("Sound"), &name);
    }
}
fn theme_file(theme: Option<ThemeFile>, parent: isize) -> Result<Option<ThemeFile>, ()> {
    use std::io::{Read, Write};
    use windows::Win32::System::Com::*;
    let raw = unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map_err(|_| ())?;
        let pick = crate::profiles::dialog(theme.is_some(), parent, true);
        CoUninitialize();
        pick.map_err(|_| ())?
    };
    let Some(path) = raw else { return Ok(None) };
    if !path.extension().is_some_and(|k| k.eq_ignore_ascii_case("json")) {
        return Err(());
    }
    if let Some(theme) = theme {
        let parent = path.parent().ok_or(())?.canonicalize().map_err(|_| ())?;
        if parent.starts_with(lunet_platform::util::data_dir().canonicalize().map_err(|_| ())?) {
            return Err(());
        }
        let bytes = serde_json::to_vec_pretty(&serde_json::json!({"format":"Lunet.Theme.1","theme":theme})).map_err(|_| ())?;
        let tmp = path.with_file_name(format!(".lunet-theme-{}.tmp", std::process::id()));
        let mut out = std::fs::File::create_new(&tmp).map_err(|_| ())?;
        let r = out.write_all(&bytes).and_then(|_| out.sync_all());
        drop(out);
        if r.and_then(|_| std::fs::rename(&tmp, path)).is_err() {
            let _ = std::fs::remove_file(tmp);
            return Err(());
        }
        Ok(Some(theme))
    } else {
        let mut data = vec![];
        std::fs::File::open(path).map_err(|_| ())?.take(65537).read_to_end(&mut data).map_err(|_| ())?;
        if data.len() > 65536 {
            return Err(());
        }
        let json: serde_json::Value = serde_json::from_slice(&data).map_err(|_| ())?;
        if json["format"] != "Lunet.Theme.1" && json["format"] != "Smooth.Theme.1" {
            return Err(());
        }
        let t: ThemeFile = serde_json::from_value(json["theme"].clone()).map_err(|_| ())?;
        let mut cfg = lunet_core::config::Config::default();
        t.apply(&mut cfg);
        cfg.repair();
        if t.name.trim().is_empty() || t.name.len() > 160 || t.name.chars().any(char::is_control) || t.look.font.len() > 256 {
            return Err(());
        }
        Ok(Some(ThemeFile::capture(&cfg, t.name)))
    }
}
