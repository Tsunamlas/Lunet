use crate::{
    acts::At,
    app::{App, Tick},
    jobs::Msg,
    state::*,
    tools::{action, Action as A, ResultMsg},
    ui::*,
    views::{deck::Deck, topic},
};
use lunet_core::i18n::tr;
use lunet_core::tools::Feature as F;
use lunet_platform::{
    discord::{self, Button, Press, Voice},
    tray, util, wins,
};
use std::{
    collections::VecDeque,
    sync::mpsc::{self, Sender},
    time::{Duration, Instant},
};

type Request = (isize, u32, Option<Press>);
pub struct Click {
    started: Instant,
    at: At,
    // Only a task button has an activation to defer. The voice widget
    // can open immediately because it never raises the Discord window.
    task: Option<String>,
    pid: u32,
    foreground: isize,
}

impl Click {
    fn matches(&self, at: At, task: Option<&str>, pid: u32) -> bool {
        self.pid == pid && self.task.as_deref() == task && self.at.slot == at.slot
            && self.at.monitor == at.monitor && (self.at.x-at.x).hypot(self.at.y-at.y) < 7.
            && self.started.elapsed() <= tray::double_click_time()
    }
}
#[derive(Default)]
pub struct Connection {
    tx: Option<Sender<Request>>,
    pid: u32,
    pending: bool,
    pub keep_until: Option<Instant>,
    pub foreground: Option<discord::KeepForeground>,
    pub minimized: Option<(isize,u32)>,
    absent: Option<Instant>,
    sent: Option<Press>,
    next: VecDeque<Press>,
    // One outstanding absolute target per control. A Toggle() return is
    // not an acknowledgement from Discord's renderer.
    confirming: Vec<(Button, bool, Instant)>,
    pub state: Option<Voice>,
    pub since: Option<Instant>,
}
impl Connection {
    fn preview(voice: &mut Voice, (button, enabled): (Button, bool)) {
        match button {
            Button::Mic => voice.muted = enabled,
            Button::Deafen => voice.deaf = enabled,
        }
    }
    fn queue(&mut self, mut command: Press) {
        // A relative shortcut cannot be reduced to an absolute target from
        // a stale tray snapshot. Combine only commands not yet sent.
        if let Some(i) = self.next.iter().position(|p| p.button() == command.button()) {
            let prior = self.next.remove(i).unwrap();
            if command == Press::ToggleMic {
                command = match prior {
                    Press::ToggleMic => return,
                    Press::Set(button, value) => Press::Set(button, !value),
                };
            }
        }
        self.next.push_back(command);
    }

    fn waiting_for(&self, button: Button) -> bool {
        self.confirming.iter().any(|&(b, _, _)| b == button)
    }
    fn next_ready(&mut self) -> Option<Press> {
        let i = self.next.iter().position(|p| !self.waiting_for(p.button()))?;
        self.next.remove(i)
    }
    fn reconcile(&mut self, data: &mut Option<Voice>, user: bool, now: Instant) {
        // Use the worker's result, not the provisional value computed
        // from a potentially stale or absent tray snapshot.
        if let Some(sent) = self.sent.take() {
            if let Some(reply) = data.as_ref() {
                let desired = match sent.button() {
                    Button::Mic => reply.muted,
                    Button::Deafen => reply.deaf,
                };
                self.confirming.push((sent.button(), desired, now + Duration::from_millis(1200)));
            }
        }
        // A user response contains the requested value, even if Chromium
        // has not changed its UI yet. Confirm only against a fresh read.
        self.confirming.retain(|&(button, desired, until)| {
            if now >= until { return false; }
            user || data.as_ref().is_none_or(|v| match button {
                Button::Mic => v.muted != desired,
                Button::Deafen => v.deaf != desired,
            })
        });
        if let Some(live) = data {
            for &(b, value, _) in &self.confirming {
                Self::preview(live, (b, value));
            }
            // A second click can reverse a pending action. Show it at
            // once, but issue it only after the first transition settles.
            for &command in &self.next {
                let target = command.target(live);
                Self::preview(live, target);
            }
        }
    }

    // True means that an incomplete accessibility snapshot should retain
    // the last known channel while mute and deafen can still change.
    fn keep_call_clock(&mut self, connected:bool, now:Instant)->bool {
        if connected {
            self.absent=None;
            self.since.get_or_insert(now);
        } else if self.since.is_some() && now.duration_since(*self.absent.get_or_insert(now)).as_secs()<12 {
            return true;
        } else {
            self.since=None;
        }
        false
    }
}
#[test]
fn call_clock_survives_redraw_and_resets_after_disconnect() {
    let mut v=Connection::default();
    let start=Instant::now();
    let at=|s|start+std::time::Duration::from_secs(s);
    assert!(!v.keep_call_clock(true,start));
    assert!(v.keep_call_clock(false,at(3)));
    assert!(!v.keep_call_clock(true,at(9)));
    assert_eq!(v.since,Some(start));
    assert!(v.keep_call_clock(false,at(20)));
    assert!(!v.keep_call_clock(false,at(33)));
    assert!(v.since.is_none());
}
impl State {
    pub fn discord_window(&self) -> Option<&lunet_platform::wins::Win> {
        self.wins.iter().find(|w| discord::client(&w.exe))
    }
}
impl App {
    pub(crate) fn voice_button(&mut self, action: &Act, unit: Option<&str>, at: At) -> bool {
        let prior = self.voice_click.take();
        self.cancel(Tick::VoiceClick);
        if !self.st.on(F::Discord) || self.st.slow_mode() { return false; }
        let Some(win) = self.st.discord_window() else { return false; };
        let task = match action {
            Act::App(id) if self.st.owner.get(&win.hwnd) == Some(id) => Some(id.clone()),
            _ if unit == Some("discord") => None,
            _ => return false,
        };
        if prior.is_some_and(|p| p.matches(at, task.as_deref(), win.pid)) {
            self.request_control(Some(Press::ToggleMic), false);
            return true;
        }
        let defer = task.is_some();
        self.voice_click = Some(Click { started: Instant::now(), at, task, pid: win.pid, foreground: wins::foreground() });
        self.after(Tick::VoiceClick, tray::double_click_time().as_millis() as u64);
        defer
    }

    pub(crate) fn finish_voice_click(&mut self) {
        let Some(Click { at, task: Some(id), pid, foreground, .. }) = self.voice_click.take() else { return; };
        // Don't resurrect Discord if the user changed apps or closed the
        // client between clicks. Never launch a replacement process.
        if wins::foreground() == foreground && self.shown.menu.is_none() && matches!(self.grab, crate::input::Grab::None)
            && self.st.discord_window().is_some_and(|w| w.pid == pid
                && self.st.owner.get(&w.hwnd) == Some(&id)
                && wins::pid(util::hwnd(w.hwnd)) == pid)
        {
            self.act(Act::App(id), at);
        }
    }

    pub fn voice_demand(&mut self) {
        let pid = self.st.discord_window().map(|w| w.pid);
        let track = self.st.on(F::Discord) && pid.is_some();
        let changed = self.st.extra.voice.pid != 0 && pid != Some(self.st.extra.voice.pid);
        if (!track || changed) && self.st.extra.voice.pid != 0 {
            self.st.extra.voice = Connection::default();
            self.dirty |= topic::VOICE;
            self.cancel(Tick::Discord);
        }
        if !track || self.st.slow_mode() || !self.visible {
            // Keep the observed channel timestamp over a game or a hidden bar.
            self.st.extra.voice.next.clear();
            self.st.extra.voice.confirming.clear();
            if self.waiting(Tick::Discord) {
                self.cancel(Tick::Discord);
            }
            return;
        }
        if !self.st.extra.voice.pending && !self.waiting(Tick::Discord) {
            self.after(
                Tick::Discord,
                if self.st.extra.voice.tx.is_none() {
                    50
                } else if self.panel() == Some(&What::Deck(Deck::Discord)) {
                    210
                } else if self.st.extra.voice.since.is_some() {
                    2000.max(self.st.sample_interval())
                } else {
                    6500.max(self.st.sample_interval())
                },
            );
        }
    }
    pub fn request_voice(&mut self, press: Option<(Button, bool)>) {
        self.request_control(press.map(|(button, desired)| Press::Set(button, desired)), false);
    }
    fn request_control(&mut self, press: Option<Press>, already_previewed: bool) {
        if !self.st.on(F::Discord) || self.st.slow_mode() {
            return;
        }
        let Some(w) = self.st.discord_window() else { return };
        let (h, pid) = (w.hwnd, w.pid);
        if let Some(command) = press {
            let v = &mut self.st.extra.voice;
            if let Some(voice) = v.state.as_mut().filter(|_| !already_previewed) {
                let target = command.target(voice);
                Connection::preview(voice, target);
                self.dirty |= topic::VOICE;
            }
            if v.pid == pid && (v.pending || v.waiting_for(command.button())) {
                v.queue(command);
                return;
            }
        }
        if press.is_some() && !self.run.hands_off {
            let voice = &mut self.st.extra.voice;
            voice.keep_until = Some(Instant::now() + std::time::Duration::from_millis(450));
            voice.minimized = wins::minimized(h).then_some((h,pid));
            if !voice.pending {
                // Never tie the foreground lock lifetime to a COM call.
                voice.foreground = None;
                voice.foreground = discord::keep_foreground();
                self.later(Tick::VoiceUnlock, 180);
            }
        }
        let v = &mut self.st.extra.voice;
        if v.pending {
            return;
        }
        v.pid = pid;
        let link = self.link.clone();
        let tx = v.tx.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<Request>();
            util::thread("Discord voice controls", move || {
                let mut reader = discord::Reader::default();
                while let Ok((h, pid, b)) = rx.recv() {
                    let result = reader.poll(h, pid, b);
                    link.send(Msg::Tool(ResultMsg::Voice(pid, result, b.is_some())));
                }
            });
            tx
        });
        v.pending = tx.send((h, pid, press)).is_ok();
        if v.pending {
            v.sent = press;
        } else {
            v.tx = None;
            self.after(Tick::Discord, 6000);
        }
    }
    pub fn voice_result(&mut self, pid: u32, data: Option<Voice>, user: bool) {
        let v = &mut self.st.extra.voice;
        if v.pid != pid || !v.pending {
            return;
        }
        v.pending = false;
        v.foreground = None;
        let channel = data.as_ref().and_then(|d| d.channel.as_deref());
        // Accessibility elements can briefly disappear or change names while
        // Discord redraws. Only a sustained loss ends the observed call.
        let keep = v.keep_call_clock(channel.is_some(), Instant::now());
        let failed = user && data.is_none();
        let mut data = data;
        if let Some(live) = &mut data {
            if keep {
                live.channel=v.state.as_ref().and_then(|old|old.channel.clone());
            }
        }
        v.reconcile(&mut data, user, Instant::now());
        let confirming = !v.confirming.is_empty();
        if ((!keep && !confirming) || data.is_some()) && (v.state != data || user) {
            v.state = data;
            self.dirty |= topic::VOICE;
        }
        let next = v.next_ready();
        if failed {
            self.say("Discord", tr("Voice controls unavailable"))
        }
        if next.is_some() {
            // reconcile() already previewed this target, including relative toggles.
            self.request_control(next, true)
        } else if confirming || failed {
            // Unchanged reads don't trigger a repaint. Explicitly arm a
            // bounded retry, without repeating the toggle itself.
            self.later(Tick::Discord, 85);
        } else {
            self.voice_demand();
        }
    }
}

#[test]
fn voice_commands_keep_latest_of_each_control_and_preview_immediately() {
    let mut c = Connection::default();
    c.queue(Press::Set(Button::Mic, true));
    c.queue(Press::Set(Button::Deafen, true));
    c.queue(Press::Set(Button::Mic, false));
    assert_eq!(c.next.len(), 2);
    let mut voice = Voice { muted: true, ..Voice::default() };
    for &command in &c.next {
        let target = command.target(&voice);
        Connection::preview(&mut voice, target);
    }
    assert!(!voice.muted && voice.deaf);
    assert_eq!(c.next.pop_front(), Some(Press::Set(Button::Deafen, true)));
    assert_eq!(c.next.pop_front(), Some(Press::Set(Button::Mic, false)));
}

#[test]
fn voice_mic_shortcut_confirms_the_worker_target_even_without_a_snapshot() {
    for muted in [true, false] {
        for cached in [None, Some(Voice { muted, ..Voice::default() })] {
            let mut c = Connection { state: cached, sent: Some(Press::ToggleMic), ..Connection::default() };
            let now = Instant::now();
            let mut reply = Some(Voice { muted, ..Voice::default() });
            c.reconcile(&mut reply, true, now);
            assert_eq!(reply.as_ref().unwrap().muted, muted);
            let mut stale = Some(Voice { muted: !muted, ..Voice::default() });
            c.reconcile(&mut stale, false, now);
            assert_eq!(stale.unwrap().muted, muted);
            assert!(c.waiting_for(Button::Mic));
            c.reconcile(&mut reply, false, now);
            assert!(!c.waiting_for(Button::Mic));
        }
    }
}

#[test]
fn voice_shortcut_waits_for_ack_and_unsent_pairs_cancel() {
    let now = Instant::now();
    let mut c = Connection { sent: Some(Press::ToggleMic), ..Connection::default() };
    c.queue(Press::ToggleMic);
    let mut first = Some(Voice { muted: true, ..Voice::default() });
    c.reconcile(&mut first, true, now);
    assert!(!first.unwrap().muted);
    assert_eq!(c.next_ready(), None);
    let mut confirmed = Some(Voice { muted: true, ..Voice::default() });
    c.reconcile(&mut confirmed, false, now);
    assert!(!confirmed.unwrap().muted);
    assert_eq!(c.next_ready(), Some(Press::ToggleMic));
    c.queue(Press::ToggleMic);
    c.queue(Press::ToggleMic);
    assert_eq!(c.next_ready(), None);
    c.queue(Press::Set(Button::Mic, true));
    c.queue(Press::ToggleMic);
    assert_eq!(c.next_ready(), Some(Press::Set(Button::Mic, false)));
}

#[test]
fn voice_stale_reads_do_not_flash_the_previous_state() {
    let mut c = Connection::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    c.confirming.push((Button::Mic, true, at(1200)));
    let mut synthetic = Some(Voice { muted: true, ..Voice::default() });
    c.reconcile(&mut synthetic, true, at(20));
    assert!(c.waiting_for(Button::Mic));
    for ms in [115, 170, 350, 500] {
        let mut sample = Some(Voice::default());
        c.reconcile(&mut sample, false, at(ms));
        assert!(sample.unwrap().muted && c.waiting_for(Button::Mic));
    }
    c.reconcile(&mut synthetic, false, at(600));
    assert!(!c.waiting_for(Button::Mic));
    let mut external = Some(Voice::default());
    c.reconcile(&mut external, false, at(620));
    assert!(!external.unwrap().muted);
}

#[test]
fn voice_reverse_click_waits_for_mic_without_blocking_sound() {
    let mut c = Connection::default();
    let now = Instant::now();
    c.confirming.push((Button::Mic, true, now + Duration::from_secs(1)));
    c.queue(Press::Set(Button::Mic, false));
    c.queue(Press::Set(Button::Deafen, true));
    assert_eq!(c.next_ready(), Some(Press::Set(Button::Deafen, true)));
    assert_eq!(c.next_ready(), None);
    let mut missing = None;
    c.reconcile(&mut missing, false, now);
    assert!(c.waiting_for(Button::Mic));
    let mut mic = Some(Voice { muted: true, ..Voice::default() });
    c.reconcile(&mut mic, false, now);
    assert!(!mic.unwrap().muted);
    assert_eq!(c.next_ready(), Some(Press::Set(Button::Mic, false)));
    assert_eq!(c.next_ready(), None);
}

#[test]
fn voice_unconfirmed_toggle_returns_to_actual_state_after_deadline() {
    let mut c = Connection::default();
    let now = Instant::now();
    c.confirming.push((Button::Deafen, false, now + Duration::from_secs(1)));
    for ms in [100, 1200] {
        let mut sample = Some(Voice { muted: true, deaf: true, channel: None });
        c.reconcile(&mut sample, false, now + Duration::from_millis(ms));
        let live = sample.unwrap();
        assert!(live.muted);
        assert_eq!(live.deaf, ms == 1200);
    }
    assert!(c.confirming.is_empty() && c.next_ready().is_none());
}

#[test]
fn voice_double_click_does_not_cross_buttons_or_sessions() {
    use crate::overlay::Slot;
    let at = At { monitor: 1, slot: Slot::Bar(lunet_core::config::Island::Apps), from: lunet_core::rect(0.,0.,32.,32.), x:16., y:16. };
    let p = Click { started: Instant::now(), at, task: Some("discord".into()), pid: 55, foreground: 0 };
    assert!(p.matches(at, Some("discord"), 55));
    assert!(!p.matches(at, None, 55));
    assert!(!p.matches(at, Some("discord"), 56));
    assert!(!p.matches(At { monitor: 2, ..at }, Some("discord"), 55));
    assert!(!p.matches(At { x: 48., ..at }, Some("discord"), 55));
}
fn discord_button(ui:&mut Ui,r:lunet_core::Rect,h:isize){
    let icon=ui.st.owner.get(&h).and_then(|key|ui.st.icon(key));
    if let Some(img)=icon {
        ui.p.image(&img,r.center(20.,20.),0.,1.);
    }else{
        ui.p.icon(g::HEADPHONES,r,16.,ui.c.accent);
    }
    let tip=format!("{} · Discord",tr("Open app"));
    ui.spot(r,&tip,9.,Act::Window(h)).tip=Some(tip.clone());
}
pub fn voice(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(3., 0.);
    let status = &st.extra.voice;
    if let Some(v) = &status.state {
        let name = if st.private_mode() { tr("Streamer mode") } else { v.channel.as_deref().unwrap_or(tr("No voice channel")) };
        let mut row = a.cut_top(28.);
        if let Some(start) = status.since {
            let secs=start.elapsed().as_secs();
            let time=format!("{:02}:{:02}:{:02}",secs/3600,secs/60%60,secs%60);
            let width = (ui.p.measure(&time, 13., 600) + 6.).clamp(80., 124.);
            ui.right(&time, row.cut_right(width), 13., 600, c.accent);
        }
        ui.text(name, row, 13., 600, c.text);
        let mut buttons = a.cut_top(44.).inset(0., 4.);
        if let Some(w)=st.discord_window(){discord_button(ui,buttons.cut_right(34.),w.hwnd);}
        let w = 34.;
        let mic = buttons.cut_left(w);
        buttons.cut_left(6.); let buttons=buttons.cut_left(w);
        for (b, disabled, label, hint, icon, r) in [
            (Button::Mic, v.muted, tr("Microphone"), if v.muted { tr("Unmute") } else { tr("Mute") }, g::MIC, mic),
            (Button::Deafen, v.deaf, tr("Sound"), if v.deaf { tr("Undeafen") } else { tr("Deafen") }, g::HEADPHONES, buttons),
        ] {
            let tint=if disabled {c.bad}else{c.accent};
            ui.p.fill(r.center(32.,32.),9.,tint.alpha(0.15));
            ui.p.icon(icon,r,15.,tint);
            let s=ui.spot(r,label,9.,action(A::Discord(b,!disabled)));
            s.role = Role::Toggle(!disabled);
            s.tip = Some(format!("{label} · {hint}"));
        }
    } else {
        ui.center(tr("Voice controls unavailable"), a.cut_top(72.), 13., 500, c.dim);
    }
    if let Some(s) = st.sound.sessions.iter().find(|s| discord::client(&s.exe)) {
        let mut row = a.cut_top(39.);
        ui.icon_button(row.cut_left(34.), if s.muted { g::MUTE } else { g::SPEAKER }, tr("Sound"), Act::MuteApp(s.exe.clone(), !s.muted));
        ui.right(&super::views::bar::percent(s.volume), row.cut_right(52.), 12., 500, c.text);
        ui.slider(row.inset(4., 2.), s.volume, None, "Discord", Slide::App(s.exe.clone()));
    }
    if let Some(w) = st.discord_window() {
        if status.state.is_none(){ discord_button(ui,a.cut_top(34.).cut_left(34.),w.hwnd); }
    }
}
