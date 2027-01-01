//! The program: one thread that waits, hears what happened, changes the state and repaints
//! what the change touched. Between events it sleeps.
use crate::icons::FACE;
use crate::jobs::{self, Link, Loader, Msg, StatsAsk};
use crate::overlay::{in_the_middle, Overlay, Panel, Scene, Shown, Side, Slot, Wall};
use crate::state::*;
use crate::surface::{Place, Poke, LEAP};
use crate::update::Answer;
use crate::views::topic;
use crate::win::{self, Call, Ev};
use lunet_compose::{Bitmap, Gfx};
use lunet_core::agents::{Agent, Phase};
use lunet_core::color::{Color, Palette};
use lunet_core::config::{Agents, Config, DiskShows, Edge, Glass, Hide, Island, MotionSpeed, MotionStyle, Seat, Theme};
use lunet_core::edit::TextBox;
use lunet_core::i18n::tr;
use lunet_core::release::{Memory, News, Version};
use lunet_core::stash::StashKind;
use lunet_core::store::{self, KeptTimer};
use lunet_core::tray_menu::{self, Foreground, MenuFocus};
use lunet_core::usage::{self, Turn};
use lunet_core::{rect, Rect};
use lunet_motion::{Motion, Speed, Style};
use lunet_platform as os;
use lunet_platform::{audio, keys, media, net, notify, power, taskbar, tray, util, wins};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Things that happen at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    Pinned,
    Digest,
    Budget,
    UnderBar,
    Workspaces, Metrics, Discord, IconSlide, VoiceFocus, VoiceClick, VoiceUnlock,
    KeyboardLanguage, LayoutSettled,
    Minute,
    Second,
    Stats,
    BarTint,
    DesktopLayers,
    /// Something the pill shows has run out.
    Pill,
    ToastPointer,
    Windows,
    /// Is anything covering a screen?
    Look,
    FullscreenSettled,
    VerifyStrip,
    RestoreDesktop,
    GraphicsRetry,
    Transfer,
    Cover,
    ExplorerReady,
    Tip,
    WidgetClick,
    SessionTip,
    /// The pointer left a preview.
    Unhover,
    DragRestore,
    /// Nothing has come of what was started.
    Passing,
    /// Put what was chosen where the user was writing.
    Paste,
    /// The picture of a screenshot reaches the pill.
    Land,
    /// What is being dragged hangs straight again.
    Level,
    Reveal,
    /// Is the window on the pointer still wanted there?
    Haul,
    /// Icons of what is being started hop again.
    Hop,
    Switcher,
    SwitchPointer,
    ShelfMotion,
    ShelfSave,
    Apps,
    Files,
    Towns,
    Rescan,
    Weather,
    Calendars,
    Github,
    Limits,
    Agents,
    /// Is there a new version?
    Update,
    UpdateNotice,
    /// What an update has left behind can go.
    Clean,
    Save,
    Restyle,
    Display,
    Trim,
    /// The second click of a double click on a tray icon did not come.
    TrayClick,
    /// Give a tray app time to take focus or finish exiting.
    TrayMenu,
}

struct TrayMenu {
    window: isize,
    pid: u32,
    input: isize,
    focus: MenuFocus,
}

/// After this many failures the taskbar comes back while we keep trying.
const GIVE_BACK: u32 = 3;
/// How long a login code is offered.
const CODE: Duration = Duration::from_secs(45);
/// How often to look for a new version, in milliseconds.
const LOOK: u64 = 60 * 60_000;

/// What must be written to disk.
#[derive(Default)]
pub struct Unsaved {
    pub config: bool,
    pub todos: bool,
    pub own: bool,
    pub stash: bool,
    pub screen: bool,
}

/// Something is being started. Until its window comes, the keyboard stays where it was, and that may be
/// with us. Windows lets the new window have it only sometimes: not after the next key, and that is
/// already the release of Enter; and not if a program hands the work to a copy that is running, as browsers do.
struct Passing {
    /// Who had the keyboard at the start, and who gets it back if nothing comes.
    holder: isize,
    pub(crate) before: isize,
    /// The windows that were open then.
    known: Vec<isize>,
}

pub struct Services {
    pub audio: Sender<audio::Cmd>,
    pub media: Sender<media::Cmd>,
    pub net: Sender<net::Cmd>,
    /// While something needs them.
    pub notes: Option<Sender<notify::Cmd>>,
    pub light: Sender<power::Cmd>,
    pub power: Sender<power::Pick>,
    pub stats: Sender<StatsAsk>,
    pub tints: Sender<Vec<jobs::TintRow>>,
    pub clips: Sender<()>,
    pub loader: Loader,
}
impl Services {
    pub fn notes(&self, c: notify::Cmd) {
        if let Some(to) = &self.notes {
            let _ = to.send(c);
        }
    }
}

/// How it was started.
#[derive(Clone, Copy, Default)]
pub struct Run {
    /// Beside the Windows taskbar: no keys taken, nothing hidden.
    pub trial: bool,
    pub at_sign_in: bool,
    /// Never take the keyboard; for automatic checks.
    pub hands_off: bool,
    /// Only on these screens: the first is bit 0. None of them means whatever the settings say.
    pub screens: u32,
}

pub struct App {
    pub gfx: Rc<Gfx>,
    pub st: State,
    pub motion: Motion,
    pub run: Run,
    pub link: Link,
    rx: Receiver<Msg>,
    host: isize,
    pub to: Services,
    pub screens: Vec<Overlay>,
    pub shown: Shown,
    pub dirty: u32,
    timers: Vec<(Tick, Instant)>,
    pub unsaved: Unsaved,
    pending_clips: usize,
    pending_update: Option<crate::update::Staged>,
    lister: wins::Lister,
    walls: HashMap<isize, Rc<Wall>>,
    wall_epoch: u64,
    walls_preblurred: bool,
    live_desktops: Vec<isize>,
    /// How full each limit was at the last look: account, limit, length.
    used_up: HashMap<(String, String, i64), f32>,
    pub(crate) limit_reader: jobs::limits::Reader,
    /// When T3 Code last wrote something.
    agents_at: Option<(u64, std::time::SystemTime)>,
    // The pointer and the keyboard.
    pub hover: Option<(isize, Slot, Option<Place>)>,
    /// Where it is, on which input window.
    pub pointer: Option<(isize, f32, f32)>,
    /// Where the last event had it, on the desktop.
    pub drag_restore: Option<isize>,
    pub last: (i32, i32),
    /// Cursor position when the switcher opened; hover selection waits until it moves.
    pub switch_pointer: Option<win::SwitchPointer>,
    pub switch_cursor: Option<(i32, i32)>,
    /// Parts of a wheel step not used yet.
    pub turned: i32,
    pub folder_wheel: i32,
    pub calendar_wheel: i32,
    pub brightness_wheel: i32,
    pub session_wheel: (String,i32),
    pub grab: crate::input::Grab,
    pub focus_tray: bool,
    pub focus: Option<(isize, Slot, Place)>,
    /// What the place with the focus is called.
    pub focus_name: String,
    /// The last key pressed what has the focus, so the letter it makes is not for the field.
    pub key_used: bool,
    /// The panel was opened by pointing, so it leaves with the pointer and never takes the keyboard.
    pub soft: bool,
    /// Whose keyboard it was before a panel took it.
    pub before: isize,
    active: bool,
    tray_menu: Option<TrayMenu>,
    passing: Option<Passing>,
    // The world outside.
    /// Screens covered by something that is full screen, and those where a window reaches the bar.
    pub covered: Vec<isize>,
    reached: Vec<isize>,
    /// The screen where the pointer called the bar back.
    pub revealed: Option<isize>,
    pub game: bool,
    game_probe: Option<wins::GameProbe>,
    pub(crate) visible: bool,
    /// The player whose sound moves the bars.
    listening: Option<String>,
    used: (String, i64),
    /// The last notification shown, and when.
    said: (String, Instant),
    last_chime: Option<Instant>,
    pub(crate) waiting_toasts: std::collections::VecDeque<Toast>,
    /// How many times in a row the screens could not be set up.
    failed: u32,
    paint_failures: u8,
    pub tray_click: Option<crate::acts::TrayClick>,
    pub voice_click: Option<crate::voice::Click>,
    pub codex_click: Option<(Instant, crate::acts::At)>,
    pub widget_click: Option<(crate::acts::At, What, isize)>,
    pub track_click: Option<(Instant, crate::acts::At, String, String)>,
    /// Apps being started, how many windows each had before, and how many hops are left.
    starting: Vec<(String, usize, u32)>,
    pub switch_all: Vec<isize>,
    // What was copied; see `clips`.
    pub pasting: Option<crate::clips::Pasting>,
    pub flight: Option<crate::clips::Flight>,
    pub shots: lunet_core::stash::ShotOffers,
    /// What Windows shows the volume in, and whether the pill does it instead.
    bubble: (isize, lunet_core::bubble::Bubble),
    /// The last version of a screenshot that is being drawn on.
    pub sketch: Option<u64>,
    /// What is being dragged into another program.
    pub taking: Option<crate::clips::Taking>,
    /// Bring what is selected into view after the next painting.
    pub reveal: bool,
    apps_at: Option<Instant>,
    /// How long to wait before each further look at them, the next one last.
    apps_again: Vec<u64>,
    /// About updates, from one run to the next.
    memory: Memory,
    /// The pins the order of the apps was made for.
    pins_were: Vec<String>,
    waiting_for_explorer: Option<Instant>,
    startup_generation: u64,
    changing_startup: bool,
    quit: bool,
}

pub fn file(name: &str) -> PathBuf {
    util::data_dir().join(name)
}

fn power_source_changed(before: Option<power::Battery>, after: Option<power::Battery>) -> bool {
    before.map(|b| (b.plugged, b.saver)) != after.map(|b| (b.plugged, b.saver))
}

impl App {
    pub fn new(run: Run) -> Result<App> {
        let _ = std::fs::create_dir_all(util::data_dir());
        let mut cfg = Config::load(&file("config.toml"));
        crate::update::rollback::recover(&mut cfg);
        let fast = run.at_sign_in && !run.trial && cfg.general.replace_taskbar;
        win::instant_login(fast);
        if fast { taskbar::hide(); }
        let look = util::system_look();
        win::register()?;
        let host = win::host()?;
        let (link, rx) = Link::new(host);
        wins::watch(link.post(Msg::Windows));
        let gfx = Gfx::new()?;
        gfx.shared.set_family(&cfg.look.font);
        let mut st = State::new(cfg, look);
        st.extra.more.trial=run.trial;
        st.extra.more.guarded=!run.trial;
        st.user = util::user_name();
        st.todos = store::load(&file("todos.json"));
        st.own = store::load(&file("events.json"));
        st.stash = store::load(&file("stash.json"));
        st.screen = store::load(&file("screen.json"));
        st.battery = power::battery();
        st.transfer.can_restore = crate::profiles::has_backup();
        st.claude_ready = crate::install::claude_ready();
        let to = Services {
            audio: audio::start_with_feedback(link.post(Msg::Sound),link.post(Msg::SessionLevel)),
            media: media::start(link.post(Msg::Track), link.post(Msg::Players)),
            net: net::start(link.post(Msg::Net)),
            notes: st.cfg.reads_notifications().then(|| notify::start(link.post(Msg::Notes))),
            light: power::brightness(link.post(Msg::Screens)),
            power: power::schemes(link.post(Msg::Schemes)),
            stats: jobs::stats(&link),
            tints: jobs::tints(&link),
            clips: jobs::clips(&link),
            loader: Loader::new(&link),
        };
        let mut a = App {
            gfx,
            st,
            motion: Motion::default(),
            run,
            link,
            rx,
            host,
            to,
            screens: vec![],
            shown: Shown::default(),
            dirty: topic::ALL,
            timers: vec![],
            unsaved: Unsaved::default(),
            pending_clips: 0,
            pending_update: None,
            lister: wins::Lister::default(),
            walls: HashMap::new(),
            wall_epoch: 0,
            walls_preblurred: false,
            live_desktops: Vec::new(),
            used_up: HashMap::new(),
            limit_reader: Default::default(),
            agents_at: None,
            hover: None,
            pointer: None,
            drag_restore: None,
            last: (0, 0),
            switch_cursor: None,
            switch_pointer: None,
            key_used: false,
            turned: 0,
            folder_wheel: 0,
            calendar_wheel: 0,
            brightness_wheel: 0,
            session_wheel: (String::new(),0),
            grab: crate::input::Grab::None,
            focus_tray: false,
            focus: None,
            focus_name: String::new(),
            soft: false,
            before: 0,
            passing: None,
            active: false,
            tray_menu: None,
            covered: vec![],
            reached: vec![],
            revealed: None,
            game: false,
            game_probe: None,
            visible: true,
            listening: None,
            used: (String::new(), util::now()),
            said: (String::new(), Instant::now()),
            last_chime: None,
            waiting_toasts: Default::default(),
            failed: 0,
            paint_failures: 0,
            tray_click: None,
            voice_click:None,
            codex_click: None,
            widget_click: None,
            track_click: None,
            starting: vec![],
            switch_all: vec![],
            pasting: None,
            flight: None,
            shots: Default::default(),
            bubble: Default::default(),
            sketch: None,
            taking: None,
            reveal: false,
            apps_at: None,
            apps_again: vec![],
            memory: store::load(&crate::update::memory_file()),
            pins_were: vec![],
            waiting_for_explorer: None,
            startup_generation: 0,
            changing_startup: false,
            quit: false,
        };
        a.tidy();
        if a.st.stash.forget_codes() {
            a.unsaved.stash = true;
            a.after(Tick::Save, 1000);
        }
        a.look();
        a.windows();
        a.build()?;
        // take_over reserves space after asking Explorer to hide its bar. Reserving it
        // in build would queue a strip helper per screen ahead of that request.
        a.take_over();
        if !run.trial && a.st.cfg.tools.altsnap {a.sync_alt_snap();}
        a.st.windows_banners_hidden = notify::banners_suppressed();
        // Everything else arrives while the bar is already there.
        os::privacy::watch(a.link.post(Msg::InUse));
        os::apps::watch(a.link.post(|()| Msg::AppsChanged));
        a.refresh_apps();
        a.wallpaper();
        a.power();
        if a.st.cfg.bar.brightness_sync {
            let _ = a.to.light.send(power::Cmd::Sync(Some(a.st.cfg.bar.brightness_levels)));
        }
        let now = Instant::now();
        for t in [Tick::KeyboardLanguage, Tick::Minute, Tick::Weather, Tick::Calendars, Tick::Github, Tick::Limits, Tick::Agents, Tick::Look] {
            a.at(t, now);
        }
        a.after(Tick::BarTint, 250);
        // The first sign-in pass can run before Explorer and per-monitor
        // scaling are ready. Recheck without blocking the first frame.
        a.after(Tick::Windows, 220);
        a.after(Tick::Display, 420);
        if run.at_sign_in { a.after(Tick::RestoreDesktop, 1200); }
        // Also reclaim the startup burst on a machine that never opens a flyout.
        a.after(Tick::Trim, 7000);
        a.arrived();
        if !a.st.cfg.general.welcomed && !run.hands_off {
            a.open(What::Welcome(if run.trial {3}else{0}), None, None);
        }
        Ok(a)
    }

    // Time.

    /// Do this at `when`; an earlier appointment is kept.
    pub fn at(&mut self, t: Tick, when: Instant) {
        match self.timers.iter_mut().find(|x| x.0 == t) {
            Some(x) => x.1 = x.1.min(when),
            None => self.timers.push((t, when)),
        }
    }
    pub fn after(&mut self, t: Tick, ms: u64) {
        self.at(t, Instant::now() + Duration::from_millis(ms));
    }
    /// Do this `ms` from now, however often it was asked for before.
    pub fn later(&mut self, t: Tick, ms: u64) {
        self.cancel(t);
        self.after(t, ms);
    }
    pub fn cancel(&mut self, t: Tick) {
        self.timers.retain(|x| x.0 != t);
    }
    pub fn waiting(&self, t: Tick) -> bool {
        self.timers.iter().any(|x| x.0 == t)
    }

    pub fn main_loop(&mut self) {
        let mut pending = false;
        // A busy renderer can keep producing messages faster than we drain
        // them. Always give composition, timers and user input another turn.
        const BATCH: u64 = 192;
        while !self.quit {
            use crate::diagnostics::activity::{self, Task};
            let profiling = self.st.profiling();
            let start=profiling.then(Instant::now);
            let next = self.settle();
            if let Some(t)=start {
                self.st.extra.history.duration(t,true);
                let work = &mut self.st.extra.history.work;
                work.passes += 1;
                work.end(Task::Class("settle"),t);
            }
            let dispatch;
            // The compositor sends what was changed from inside `GetMessageW`. Waiting in any
            // other way, however similar, leaves its changes lying around until something else happens.
            unsafe {
                let mut m = MSG::default();
                let due = pending || next.is_some_and(|t| t <= Instant::now());
                pending = false;
                if !due {
                    let ms = next.map_or(60_000, |t| t.saturating_duration_since(Instant::now()).as_millis().min(60_000) as u32 + 1);
                    SetTimer(Some(util::hwnd(self.host)), 1, ms, None);
                    if !GetMessageW(&mut m, None, 0, 0).as_bool() {
                        self.quit = true;
                    }
                    // Exclude the idle wait from interactive latency measurements.
                    dispatch=start.map(|_|Instant::now());
                    // Without this the key that wakes us up types nothing.
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                } else {dispatch=start.map(|_|Instant::now());}
                let mut messages = u64::from(!due);
                while messages < BATCH && PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    messages += 1;
                    if m.message == WM_QUIT {
                        self.quit = true;
                    }
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                pending |= messages == BATCH;
                if let Some(t) = dispatch {
                    let work = &mut self.st.extra.history.work;
                    work.no_wait += u64::from(due);
                    work.messages += messages;
                    work.end(Task::Class("win32"),t);
                }
            }
            for n in 1..=BATCH {
                let Some(e) = win::next() else { break; };
                pending |= n == BATCH;
                let timing=profiling.then(|| (activity::event(&e),Instant::now()));
                self.event(e);
                if let Some((kind,t))=timing {self.st.extra.history.work.end(kind,t);}
            }
            self.link.awake();
            for n in 1..=BATCH {
                let Ok(m) = self.rx.try_recv() else { break; };
                pending |= n == BATCH;
                let timing=profiling.then(|| (activity::message(&m),Instant::now()));
                self.message(m);
                if let Some((kind,t))=timing {self.st.extra.history.work.end(kind,t);}
            }
            let now = Instant::now();
            let due: Vec<_> = self.timers.iter().copied().filter(|t| t.1 <= now).collect();
            for (t, deadline) in due {
                // An earlier callback may have cancelled or deferred it.
                let Some(index) = self.timers.iter().position(|v| *v == (t, deadline)) else { continue; };
                self.timers.remove(index);
                let begin = profiling.then(Instant::now);
                self.tick(t);
                if let Some(begin)=begin {
                    let work=&mut self.st.extra.history.work;
                    work.late_us=work.late_us.max(begin.saturating_duration_since(deadline).as_micros() as u64);
                    work.end(Task::Timer(t),begin);
                }
            }
            if let Some(t)=dispatch{self.st.extra.history.duration(t,false);}
            if self.pending_clips == 0 && !self.quit {
                if let Some(staged) = self.pending_update.take() {
                    self.finish_update(staged);
                }
            }
        }
        self.leave();
    }

    /// Repaint what changed and find out when something happens next.
    pub fn can_shake(&self) -> bool {
        !self.run.hands_off && !self.run.trial && !self.game && self.shown.shelf.is_none()
            && self.st.can_shelve() && !self.st.cfg.tools.extras.disable_shake
    }
    fn settle(&mut self) -> Option<Instant> {
        if !self.st.can_shelve(){self.hide_shelf();}
        if self.panel()!=Some(&What::Settings(Page::Home)) || !self.st.can_shelve() || self.st.cfg.tools.extras.disable_shelf_key {
            self.st.extra.more.recording_shelf=false;
        }
        if self.switch_pointer.is_some() && self.panel() != Some(&What::Switcher) {
            self.switch_pointer = None;
            self.cancel(Tick::SwitchPointer);
        }
        self.shelf_layout();
        crate::drop::ACCEPT_IMAGES.set(self.shown.shelf.is_some() && self.st.shelf_on(crate::extras::shelf::BROWSER));
        crate::gap::listen_shake(if self.can_shake() { self.host } else { 0 });
        self.sync_pass(self.host);
        self.sync_privacy();
        self.sync_digest();
        self.sync_pin();
        self.follow_toast();
        if self.dirty != 0 {
            self.aside();
            let dirty = std::mem::take(&mut self.dirty);
            self.refresh(dirty);
        }
        let now = Instant::now();
        let mut next = None::<Instant>;
        for s in &mut self.screens {
            if let Some(t) = s.tick(now) {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        }
        self.timers.iter().map(|t| t.1).chain(next).min()
    }

    fn refresh(&mut self, dirty: u32) {
        let mut failed = false;
        let meter=self.st.measure(None);
        for s in &mut self.screens {
            failed |= s.refresh(&self.st, self.motion, &self.shown, dirty).is_err();
        }
        drop(meter);
        // The graphics device can be taken away at any time: a driver update, a crash, sleep.
        if failed && self.gfx.recover() {
            for s in &mut self.screens {
                s.recover_thumbs();
            }
            self.restyle();
            failed = false;
            for s in &mut self.screens {
                failed |= s.refresh(&self.st, self.motion, &self.shown, topic::ALL).is_err();
            }
        }
        if failed {
            // A transient DWM failure during a mode switch can leave the
            // device valid but a composition surface unusable. Retry with
            // backoff rather than waiting indefinitely for unrelated input.
            self.paint_failures = self.paint_failures.saturating_add(1);
            if let Some(ms) = [48, 180, 650].get(self.paint_failures as usize - 1) {
                self.after(Tick::GraphicsRetry, *ms);
            }
        } else if self.paint_failures != 0 {
            self.paint_failures = 0;
            self.cancel(Tick::GraphicsRetry);
        }
        self.shown.relocating_settings = false;
        let mut tray_places = Vec::new();
        for screen in &self.screens {
            let controls = screen.bar.iter().filter_map(|(i, _)| {
                matches!(i, Island::Status | Island::Tray | Island::Controls(_)).then_some(Slot::Bar(*i))
            });
            for slot in std::iter::once(Slot::Pop).chain(controls) {
                if matches!(slot,Slot::Bar(i) if !screen.side.shows(i)) { continue; }
                let Some(s) = screen.surface(slot) else {continue};
                if !matches!(s.what, What::Island(_) | What::Quick(Quick::Main)) {continue}
                for spot in &s.page.out.spots {
                    let Act::Tray(i) = spot.act else {continue};
                    let Some(icon) = self.st.tray.get(i) else {continue};
                    let r = spot.r.offset(s.rect.x, s.rect.y);
                    let x = |a:f32| screen.m.x + (a * screen.scale).round() as i32;
                    let y = |a:f32| screen.m.y + (a * screen.scale).round() as i32;
                    tray_places.push((icon, windows::Win32::Foundation::RECT {
                        left:x(r.x), top:y(r.y), right:x(r.right()), bottom:y(r.bottom()),
                    }));
                }
            }
        }
        tray::publish_places(tray_places);
        let wanted: Vec<String> = self.st.wanted.borrow_mut().drain().collect();
        self.take_off();
        if std::mem::take(&mut self.reveal) {
            if let Some((n, slot)) = self.front() {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
                    let what = s.what.clone();
                    s.page.reveal(cx, &what)
                });
            }
        }
        if !wanted.is_empty() {
            self.thin_out();
        }
        for k in wanted {
            // Remember that it is on its way, or it would be asked for with every repaint.
            if self.st.icons.borrow_mut().insert(k.clone(), None).is_none() {
                let window = self.st.tasks.iter().find(|t| t.id == k).and_then(|t| t.windows.first().copied());
                self.to.loader.load(k, window);
            }
        }
        self.check_focus();
        self.demand();
        crate::uia::publish(self);
    }

    /// Start and stop whatever costs something, depending on what is on show.
    fn demand(&mut self) {
        self.performance_demand();self.voice_demand();
        let bar = self.visible && !self.game && self.screens.iter().any(|s| s.side == Side::Here);
        let widget = match self.shown.panel.as_ref().map(|p| &p.what) {
            Some(What::Start) => self.st.start_system,
            Some(What::Widget(i)) => Some(*i),
            _ => None,
        };
        let measured = |i: &Island| matches!(i, Island::Memory | Island::Cpu | Island::Disk | Island::Network);
        let stats = !self.st.slow_mode()
            && (self.panel() == Some(&What::Start)
                || self.panel() == Some(&What::Deck(crate::views::deck::Deck::Hardware))
                || widget.is_some_and(|i| measured(&i))
                || bar && (self.st.on(lunet_core::tools::Feature::Sensors) || self.st.cfg.bar.order.iter().any(measured)));
        if stats && !self.waiting(Tick::Stats) {
            // Real numbers as soon as possible: the processor's load needs two looks.
            self.after(
                Tick::Stats,
                if self.st.cpu.len() < 2 {
                    250
                } else if widget.is_some() {
                    1000
                } else {
                    2000
                }.max(self.st.sample_interval()),
            );
        } else if !stats {
            self.cancel(Tick::Stats);
        }
        // The second hand: a running timer, or a song that is being looked at.
        let home = self.shown.panel.as_ref().is_some_and(|p| matches!(p.what, What::Player | What::Home));
        let playing = self.st.track.as_ref().is_some_and(|t| t.playing);
        let running = self.st.timer.as_ref().filter(|t| t.paused.is_none()).map(|t| t.left());
        if let Some(left) = running {
            let ms = left.subsec_millis() as u64 + 2;
            self.after(Tick::Second, if ms > 990 || left.is_zero() { 1 } else { ms });
        } else if home && playing
            || (self.st.extra.voice.since.is_some() && self.panel() == Some(&What::Deck(crate::views::deck::Deck::Discord)))
            || (self.st.on(lunet_core::tools::Feature::Codex) && self.st.codex_jobs > 0 && self.panel() == Some(&What::Widget(Island::Ai)))
        {
            self.after(Tick::Second, 1000);
        }
        // When does what the pill shows run out?
        let now = Instant::now();
        let ends = [self.st.volume_until, self.st.toast.as_ref().filter(|_| self.st.toast_pause.is_none()).map(|t| t.until), self.st.code.as_ref().map(|c| c.until), self.st.shot.map(|s| s.until)];
        if let Some(t) = ends.into_iter().flatten().filter(|t| *t > now).min() {
            self.cancel(Tick::Pill);
            self.at(Tick::Pill, t);
        }
        let dance = self.visible && !self.game && !self.st.reduced() && playing && !self.motion.reduced && self.screens.iter().any(|s| s.has_wave());
        let player = self.st.track.as_ref().filter(|_| dance).map(|t| t.app.clone());
        if player != self.listening {
            self.listening = player.clone();
            if let Some(app) = player {
                audio::listen(app, self.link.post(Msg::Levels));
            } else {
                audio::stop_listening();
                self.st.levels = [0.0; os::audio::BANDS];
                let time = if self.motion.reduced { Duration::from_millis(1) } else { Duration::from_millis(250) };
                for s in &self.screens {
                    s.levels(&[0.0; 5], time);
                }
            }
        }
    }

    pub(crate) fn layout_hint(&mut self) {
        // The foreground thread applies a layout asynchronously. Check once
        // on the next frame and once more if the system flyout took longer.
        self.after(Tick::KeyboardLanguage, 16);
        self.later(Tick::LayoutSettled, 85);
    }

    fn tick(&mut self, t: Tick) {
        match t {
            Tick::KeyboardLanguage | Tick::LayoutSettled => {
                if self.visible {
                    let code=util::keyboard_language();
                    if !code.is_empty() && code!=self.st.input_code {
                        self.st.input_code=code;
                        self.dirty|=topic::CLOCK;
                    }
                }
                self.after(Tick::KeyboardLanguage, if self.visible { 350 } else { 1500 });
            }
            Tick::Minute => {
                if self.panel() == Some(&What::Start) { jobs::linked_phone(&self.link); }
                // New senders only become known to Windows after their first registration.
                // Never opt in from a portable profile, or make changes from a trial run.
                if self.st.windows_banners_hidden && !self.run.trial {
                    if notify::banners_suppressed() {
                        let _ = notify::suppress_banners();
                    } else {
                        self.st.windows_banners_hidden = false;
                        self.dirty |= topic::VIEW;
                    }
                }
                self.st.now = util::local_now();
                self.dirty |= topic::CLOCK | topic::AGENDA;
                let local = self.st.now;
                if self.st.weather.as_mut().is_some_and(|w| w.advance(util::now(), local)) {
                    self.dirty |= topic::WEATHER;
                }
                self.power();
                self.screen_time();
                self.after(Tick::Minute, (60 - self.st.now.rem_euclid(60)) as u64 * 1000 + 20);
            }
            Tick::Second => {
                if self.panel() == Some(&What::Deck(crate::views::deck::Deck::Discord)) {
                    self.dirty |= topic::VOICE;
                    if self.st.extra.voice.since.is_some(){self.after(Tick::Second,1000);}
                }
                if self.st.on(lunet_core::tools::Feature::Codex) && self.panel() == Some(&What::Widget(Island::Ai)) {
                    self.dirty |= topic::LIMITS;
                }
                if self.st.timer.as_ref().is_some_and(|t| t.paused.is_none() && t.left().is_zero()) {
                    self.timer_done();
                }
                self.dirty |= topic::TIMER | if self.shown.panel.as_ref().is_some_and(|p| matches!(p.what, What::Player | What::Home)) { topic::MEDIA } else { 0 };
            }
            Tick::DesktopLayers => {
                if self.check_desktop_layers() {
                    self.restyle();
                    self.wallpaper();
                }
            }
            Tick::BarTint => {
                use crate::overlay::TintClock;
                if self.st.slow_mode(){self.after(Tick::BarTint,3000);return}
                let now = Instant::now();
                let mut next = now + TintClock::IDLE;
                if self.visible && !self.game && (self.st.obsidian() || self.st.cfg.bar.island_fill) {
                    let bottom = self.st.cfg.bar.edge == lunet_core::config::Edge::Bottom;
                    let mut areas = Vec::new();
                    for s in &mut self.screens {
                        if !s.wants_tint(&self.shown) {
                            s.tint_clock = TintClock::default();
                            next = next.min(now + TintClock::NORMAL);
                            continue;
                        }
                        if let Err(due) = s.tint_clock.request(now) {
                            next = next.min(due);
                            continue;
                        }
                        let m = &s.m;
                        let inset = (crate::layout::strip_px(&self.st, s.scale) + (7. * s.scale).ceil() as i32).min(m.h - 1);
                        areas.push(jobs::TintRow { id: m.id, at: now, x: m.x, width: m.w,
                            y: if bottom { m.y + m.h - 1 - inset } else { m.y + inset } });
                    }
                    if !areas.is_empty() {
                        let _ = self.to.tints.send(areas);
                    }
                } else {
                    next = now + TintClock::NORMAL;
                }
                self.at(Tick::BarTint, next.max(now+Duration::from_millis(self.st.sample_interval())));
            }
            Tick::Stats => {
                if self.st.slow_mode(){return}
                let widget = match self.shown.panel.as_ref().map(|p| &p.what) {
                    Some(What::Start) => self.st.start_system,
                    Some(What::Widget(i)) => Some(*i),
                    _ => None,
                };
                let bar = self.visible && !self.game && self.screens.iter().any(|s| s.side == Side::Here);
                let disk_bar = self.panel() == Some(&What::Start) || bar && self.st.cfg.bar.order.contains(&Island::Disk);
                let ask = StatsAsk {
                    disks: widget == Some(Island::Disk) || disk_bar,
                    disk_activity: widget == Some(Island::Disk) || disk_bar && self.st.cfg.bar.disk == DiskShows::Activity,
                    top: match widget {
                        Some(Island::Memory) => Some(true),
                        Some(Island::Cpu) => Some(false),
                        _ => None,
                    },
                };
                let _ = self.to.stats.send(ask);
            }
            Tick::ToastPointer => {} // settle rechecks the pointer, including a missed mouse leave
            Tick::Pill => {
                let now = Instant::now();
                if self.st.toast_pause.is_none() && self.st.toast.as_ref().is_some_and(|t| t.until <= now) {
                    self.st.toast = None;
                }
                if self.st.code.as_ref().is_some_and(|c| c.until <= now) {
                    self.st.code = None;
                    if self.soft && self.panel() == Some(&What::Code) {
                        self.close(false);
                    }
                }
                self.shot_expires();
                self.dirty |= topic::PILL | topic::NOTES;
            }
            Tick::Paste => self.go_on_pasting(),
            Tick::Land => self.land(),
            Tick::Level => self.level(),
            Tick::Windows => {
                self.windows();
                self.look_around();
                if self.visible {
                    for s in &mut self.screens {
                        let covered = self.covered.contains(&s.m.id);
                        s.reconcile_visibility(self.game && covered);
                        if !covered && self.waiting_for_explorer.is_none() { s.check_strip(&self.st); }
                    }
                }
                // A shell hook can miss events during sleep or a desktop
                // switch. Reconcile the list at idle, never on every frame.
                self.after(Tick::Windows, if self.visible && !self.game { 8000 } else { 20000 });
            }
            Tick::Passing => {
                if let Some(p) = self.passing.take() {
                    let ours = self.screens.iter().any(|s| s.input == p.holder);
                    if ours && wins::foreground() == p.holder && self.shown.panel.is_none() && wins::exists(p.before) {
                        wins::activate(p.before);
                    }
                }
            }
            Tick::Haul => self.haul(),
            Tick::Look => {
                self.look_around();
                self.after(Tick::Look, coverage_interval(self.visible, !self.covered.is_empty()));
            }
            Tick::Transfer => self.dirty |= topic::TRANSFER,
            Tick::FullscreenSettled => {
                // Alt+Tab and browser animations may report intermediate
                // geometry. Recheck after the last resize, not on every frame.
                self.windows();
                self.look_around();
                for s in &mut self.screens {
                    if !self.covered.contains(&s.m.id) { s.check_strip(&self.st); }
                }
            }
            Tick::VerifyStrip => {
                // ABN_POSCHANGED may arrive before the AppBar
                // cooldown expires. Reconcile once more after leaving fullscreen.
                for s in &mut self.screens {
                    if !self.covered.contains(&s.m.id) { s.check_strip(&self.st); }
                }
            }
            Tick::RestoreDesktop => {
                let look = util::system_look();
                if self.st.look != look {
                    self.st.look = look;
                    self.look();
                }
                self.rebuild();
                for s in &mut self.screens { s.renew_backdrop(); }
                self.restyle();
                self.wallpaper();
                self.after(Tick::Windows, 0);
                self.after(Tick::BarTint, 16);
                self.later(Tick::VerifyStrip, 650);
            }
            Tick::GraphicsRetry => {
                if self.paint_failures >= 3 { self.start_over(); }
                else { self.dirty |= topic::ALL; }
            }
            Tick::ExplorerReady => {
                if self.waiting_for_explorer.is_some() { self.attach_taskbar(); }
            }
            Tick::Cover => if !self.run.trial { taskbar::cover_again() },
            Tick::VoiceUnlock => self.st.extra.voice.foreground = None,
            Tick::VoiceFocus => {
                if self.panel() == Some(&What::Deck(crate::views::deck::Deck::Discord)) && !self.run.hands_off {
                    if let Some(w) = self.st.discord_window().filter(|w| w.hwnd == wins::foreground()) {
                        if self.st.extra.voice.minimized == Some((w.hwnd,w.pid)) && !wins::minimized(w.hwnd) {
                            wins::minimize(w.hwnd);
                        }
                        if let Some(s) = self.screen(self.st.monitor) { win::focus(s.input); }
                    }
                }
            }
            Tick::IconSlide=>self.icon_frame(),
            Tick::Tip => self.show_tip(),
            Tick::WidgetClick => {
                if let Some((at, what, front)) = self.widget_click.take() {
                    if front == wins::foreground() && self.screens.iter().any(|s| s.m.id == at.monitor && s.surface(at.slot).is_some()) {
                        self.act(Act::Toggle(what), at);
                    }
                }
            }
            Tick::SessionTip => { self.shown.tip = None; self.dirty |= topic::VIEW; }
            Tick::DragRestore => {
                if let Some(h)=self.drag_restore.filter(|h| self.st.wins.iter().any(|w|w.hwnd==*h)) {
                    if self.panel().is_some(){self.close(false);}
                    wins::activate(h);
                }
            }
            Tick::Unhover => {
                if self.soft {
                    self.close(false);
                }
            }
            Tick::Reveal => {
                if let Some(s) = self.screens.iter().find(|s| s.side != Side::Here && !self.covered.contains(&s.m.id) && self.at_edge(s)) {
                    self.revealed = Some(s.m.id);
                    self.look_around();
                }
            }
            Tick::Hop => self.hop(),
            Tick::Switcher => self.open_switcher(),
            Tick::ShelfSave=>self.save_contents(),
            Tick::ShelfMotion=>{
                if self.shown.shelf.is_some(){
                    self.dirty|=topic::VIEW;
                    if self.st.extra.more.shelf.anim()<1. {self.after(Tick::ShelfMotion,16);}
                }
            }
            Tick::SwitchPointer => {
                if self.panel() != Some(&What::Switcher) { return; }
                let Some(mut guard) = self.switch_pointer.take() else { return };
                let front = wins::foreground();
                if front == guard.source && guard.retries < 2 && front != guard.owner {
                    win::focus(guard.owner);
                }
                if wins::foreground() == guard.owner {
                    if guard.retries == 0 || win::cursor_confined() || win::cursor_hidden() {
                        guard.reveal();
                    }
                } else if guard.retries >= 2 || front != guard.source { return; }
                guard.retries = guard.retries.saturating_add(1);
                let delay = match guard.retries { 1 => 40, 2 => 90, _ => 240 };
                self.switch_pointer = Some(guard);
                self.after(Tick::SwitchPointer, delay);
            }
            Tick::Apps => {
                self.apps_at = None;
                self.refresh_apps();
                if let Some(ms) = self.apps_again.pop() {
                    self.after(Tick::Apps, ms);
                }
            }
            Tick::Files => {
                let q = self.st.draft(Field::Search).trim().to_string();
                if !self.st.private_mode() && self.st.cfg.search.files && q.chars().count() >= 2 {
                    jobs::files(&self.link, q);
                }
            }
            Tick::Towns => {
                let q = self.st.draft(Field::Town).trim().to_string();
                if q.chars().count() >= 2 {
                    jobs::towns(&self.link, &q);
                }
            }
            Tick::Rescan => {
                let cmd = match self.panel() {
                    Some(What::Quick(Quick::Wifi)) => net::Cmd::Scan,
                    Some(What::Quick(Quick::Bluetooth)) => net::Cmd::Devices,
                    _ => return,
                };
                let _ = self.to.net.send(cmd);
                self.after(Tick::Rescan, 10_000);
            }
            Tick::Weather => {
                if let Some(t) = &self.st.cfg.weather.town {
                    jobs::weather(&self.link, t);
                    // Fetch on quarter hours, including every hour change.
                    // Keep a minute between requests when starting just before one.
                    let next = 900 - util::now().rem_euclid(900);
                    self.after(Tick::Weather, next.max(60) as u64 * 1000 + 1000);
                }
            }
            Tick::Calendars => {
                let urls = self.st.cfg.feeds.calendars.clone();
                if !urls.is_empty() {
                    jobs::calendars(&self.link, urls);
                    self.after(Tick::Calendars, 30 * 60_000);
                }
            }
            Tick::Github => {
                if !self.st.cfg.feeds.github.is_empty() {
                    jobs::github(&self.link, &self.st.cfg.feeds.github);
                    self.after(Tick::Github, 60 * 60_000);
                }
            }
            Tick::Limits => {
                let panel = self.panel() == Some(&What::Widget(Island::Ai));
                let bar = self.st.cfg.bar.order.contains(&Island::Ai);
                if self.st.slow_mode()&&!panel{
                    self.limit_reader.pause();self.after(Tick::Limits,30000);return
                }
                self.limit_reader.refresh(&self.link, &self.st.cfg.ai, panel || bar);
                self.after(Tick::Limits, if panel { 10_000 } else if bar { 30_000 } else { 600_000 });
            }
            Tick::Agents if self.st.slow_mode()=>self.after(Tick::Agents,15000),
            Tick::Agents if self.st.cfg.alerts.agents != Agents::Off => {
                let now = lunet_platform::agents::root().and_then(|r| lunet_platform::agents::stamp(&r));
                if now != self.agents_at {
                    self.agents_at = now;
                    jobs::agents(&self.link);
                }
                self.after(Tick::Agents, 2000.max(self.st.sample_interval()));
            }
            Tick::Agents => {
                (self.agents_at, self.st.agents) = (None, None);
                self.dirty |= topic::APPS | topic::PILL;
            }
            Tick::Update => {
                if self.st.cfg.general.updates && !self.run.trial {
                    if !self.st.update.busy(){crate::update::look(&self.link);}
                    self.after(Tick::Update, LOOK);
                }
            }
            Tick::UpdateNotice => self.notify_release(false),
            Tick::Clean if self.st.update.busy() => {}
            Tick::Clean => crate::update::clean(),
            Tick::Save => self.save(),
            Tick::Restyle => self.restyle(),
            Tick::Display => self.rebuild(),
            Tick::Trim => {
                if self.shown.panel.is_none() {
                    self.thin_out();
                    crate::icons::compact(&self.st, true);
                    self.gfx.trim();
                    util::give_back();
                }
            }
            Tick::Discord => self.request_voice(None),
            Tick::VoiceClick => self.finish_voice_click(),
            Tick::UnderBar=>self.check_pass(),
            Tick::Digest=>self.finish_digest(),
            Tick::Budget => self.pending_budgets(),
            Tick::Pinned=>self.check_pin(),
            Tick::Metrics => self.sample_performance(),
            Tick::Workspaces => self.arrange_workspace(),
            Tick::TrayClick => {
                self.finish_tray_click();
                let ours = self.screens.iter().any(|s| s.input == wins::foreground());
                if !ours && !self.soft && self.tray_menu.is_none() && self.panel().is_some_and(|p| matches!(p, What::Quick(_))) {
                    self.close(false);
                }
            }
            Tick::TrayMenu => self.tray_foreground(true),
        }
    }

    // What the system says.

    fn event(&mut self, e: Ev) {
        match e {
            Ev::Pinned(h,open)=>self.pin_event(h,open),
            Ev::Active(h, on) => {
                if !self.screens.iter().any(|s| s.input == h) {
                    return;
                }
                self.active = on;
                if self.tray_menu.is_some() {
                    self.tray_foreground(false);
                    return;
                }
                // The first click on an icon may bring its program forward; the second one still needs the icon.
                if !on && self.panel()==Some(&What::Deck(crate::views::deck::Deck::Discord))
                    && self.st.extra.voice.keep_until.is_some_and(|end|Instant::now()<end)
                    && self.st.discord_window().is_some_and(|w|w.hwnd==wins::foreground() || wins::foreground()==0) {
                    self.after(Tick::VoiceFocus, 8);
                    return;
                }
                if !on && self.tray_click.is_some() {
                    return;
                }
                // Clicking anywhere else closes what is open. If it is on another screen, the keyboard has only gone there.
                let here = |p: &Option<Panel>| p.as_ref().is_some_and(|p| self.screen(p.monitor).is_none_or(|s| s.input == h));
                // What is in the middle of the screen is a window of its own, and stays next to the others.
                if !on && !self.soft && here(&self.shown.panel) && !self.panel().is_some_and(in_the_middle) {
                    self.close(false);
                } else if !on {
                    if here(&self.shown.menu) {
                        self.close_menu();
                    }
                    if matches!(self.panel(), Some(What::Settings(_) | What::Welcome(_))) {
                        // What is typed now goes elsewhere.
                        self.set_field(None);
                    }
                }
            }
            Ev::Shell(code, h) => self.shell(code, h),
            Ev::Clipboard => {
                if self.st.cfg.feeds.clipboard && self.to.clips.send(()).is_ok() {
                    self.pending_clips += 1;
                }
            }
            Ev::Settings(what) => {
                // SPI_SETDESKWALLPAPER
                if what == 0x14 {
                    self.wallpaper();
                }
                let look = util::system_look();
                if look != self.st.look {
                    self.st.look = look;
                    self.look();
                    self.restyle();
                    self.wallpaper();
                }
                self.after(Tick::Display, 400);
            }
            Ev::UnderBar=>self.start_pass(self.here()),
            Ev::FileShelf => {
                if self.st.can_shelve() && !self.st.cfg.tools.extras.disable_shelf_key && !self.run.trial && !self.run.hands_off {
                    if self.st.extra.more.recording_shelf {self.st.extra.more.recording_shelf=false;self.dirty|=topic::VIEW;}
                    else if self.shown.shelf.is_some(){self.hide_shelf();}
                    else{
                        let monitor=self.here();
                        self.close(false);
                        self.show_shelf(monitor,None);
                        if let Some(h)=self.shown.shelf.as_ref().and_then(|p|self.screen(p.monitor)).map(|s|s.input){
                            if wins::foreground()!=h{self.before=wins::foreground();win::focus(h);}
                        }
                    }
                }
            }
            Ev::Composition => self.after(Tick::RestoreDesktop, 120),
            Ev::Display => {
                self.after(Tick::Display, 75);
                self.after(Tick::Windows, 12);
                self.later(Tick::VerifyStrip, 650);
            }
            Ev::Dpi => self.after(Tick::Display, 16),
            Ev::Resumed => {
                self.after(Tick::Windows, 0);
                self.after(Tick::RestoreDesktop, 240);
                self.after(Tick::Minute, 0);
                for t in [Tick::Weather, Tick::Calendars, Tick::Github] {
                    self.later(t, 8000);
                }
                let _ = self.to.net.send(net::Cmd::Refresh);
                self.power();
                self.refresh_power();
            }
            Ev::Visible(on) => {
                self.screen_time();
                if on && !self.visible {
                    self.after(Tick::Windows, 0);
                    self.after(Tick::RestoreDesktop, 140);
                    self.after(Tick::KeyboardLanguage, 0);
                }
                self.visible = on;
                self.dirty |= topic::CLOCK;
            }
            Ev::Power => {
                if self.power() {
                    self.refresh_power();
                }
            }
            Ev::Explorer => {
                self.after(Tick::RestoreDesktop, 520);
                if self.waiting_for_explorer.is_some() {
                    self.attach_taskbar();
                    return;
                }
                // A new taskbar knows nothing about the old one, nor about our strips.
                if !self.run.trial {
                    taskbar::cover_again();
                }
                for s in &mut self.screens {
                    s.forget_strip();
                }
                self.reserve();
                self.after(Tick::Cover, 1500);
            }
            Ev::Strip => self.after(Tick::FullscreenSettled, 100),
            Ev::Ending => {
                self.screen_time();
                self.save();
            }
            Ev::Call(Call::Quit) => self.quit(),
            Ev::Call(Call::Show) => self.open(What::Settings(Page::General), None, None),
            Ev::Drop(h, files, text,x,y,pic) => self.dropped(h, files, text,x,y,pic),
            Ev::ShelfResult(failed)=>{
                if failed{self.say(tr("File shelf"),tr("Error"));}
                self.st.extra.more.shelf.check();
                self.dirty|=topic::VIEW;
            }
            Ev::Drag(h, at,files) => self.dragged(h, at,files),
            Ev::Ask(h, n, a) => self.asked(h, n, a),
            e => self.input(e),
        }
    }

    fn shell(&mut self, code: u32, h: isize) {
        const ACTIVATED: [u32; 2] = [4, 0x8004];
        const FLASH: u32 = 0x8006;
        if code == FLASH && self.pass_to(h) {
            return;
        }
        if code == FLASH {
            if h != self.st.active && self.st.attention.insert(h) {
                self.dirty |= topic::APPS;
                if let Some(id) = self.st.owner.get(&h).cloned() {
                    self.poke(&id, Poke::Hop(LEAP));
                }
            }
            return;
        }
        if ACTIVATED.contains(&code) {
            self.activated();
            for s in &self.screens {
                // A tray app's own popup must be free to appear over Quick settings.
                if !self.tray_menu.as_ref().is_some_and(|menu| menu.input == s.input) {
                    s.raise();
                }
            }
        }
        self.after(Tick::Windows, if ACTIVATED.contains(&code) { 8 } else { 22 });
    }
    /// Something is about to be started: its window is to have the keyboard.
    pub fn expect(&mut self) {
        let known = self.st.wins.iter().filter(|w| !w.minimized).map(|w| w.hwnd).collect();
        let holder = wins::foreground();
        self.passing = Some(Passing { holder, before: self.before, known });
        // Started from the bar, the keyboard is with another program, where somebody may go on typing.
        let ours = self.screens.iter().any(|s| s.input == holder);
        self.later(Tick::Passing, if ours { 15_000 } else { 5000 });
        wins::let_forward();
    }
    /// This is the window that was started, or one that wants to come forward and may not.
    fn pass_to(&mut self, h: isize) -> bool {
        let Some(p) = self.passing.take() else { return false };
        self.cancel(Tick::Passing);
        // Somebody else has the keyboard by now, most likely the right one.
        let still = wins::foreground() == p.holder && h != p.holder;
        if still {
            wins::activate(h);
        }
        still
    }
    /// Let the icon of an app feel something, wherever it can be seen.
    pub fn poke(&mut self, id: &str, p: Poke) {
        for s in self.screens.iter_mut().filter(|s| s.side == Side::Here) {
            let _ = s.with(&self.st, self.motion, Slot::Bar(Island::Apps), |cx, s| s.page.poke(cx, id, p));
        }
    }
    /// The icon hops until the app has a new window, or it takes too long.
    pub fn starts(&mut self, id: &str) {
        let had = self.open_windows(id);
        self.starting.retain(|s| s.0 != id);
        // An app that is open already may only come to the front.
        self.starting.push((id.into(), had, if had > 0 { 2 } else { 8 }));
        self.later(Tick::Hop, 0);
    }
    fn open_windows(&self, id: &str) -> usize {
        self.st.tasks.iter().find(|t| t.id == id).map_or(0, |t| t.windows.len())
    }
    fn hop(&mut self) {
        let mut list = std::mem::take(&mut self.starting);
        list.retain_mut(|(id, had, left)| {
            let on = *left > 0 && self.open_windows(id) <= *had;
            if on {
                *left -= 1;
                self.poke(id, Poke::Hop(LEAP));
            }
            on
        });
        self.starting = list;
        let time = self.motion.hop();
        if !self.starting.is_empty() && !time.is_zero() {
            self.after(Tick::Hop, time.as_millis() as u64 + 40);
        }
    }
    /// Another window came to the front.
    fn activated(&mut self) {
        let h = wins::root_owner(wins::foreground());
        if self.screens.iter().any(|s| s.input == h) || h == 0 {
            return;
        }
        if self.st.active != h {
            self.screen_time();
            self.st.active = h;
            self.st.attention.remove(&h);
            self.dirty |= topic::APPS;
        }
        if self.st.codex_done.is_some() && crate::views::bar::codex_active(&self.st) {
            self.st.codex_done = None;
            self.dirty |= topic::LIMITS;
        }
        self.used.0 = self.st.owner.get(&h).cloned().unwrap_or_default();
    }

    pub fn message(&mut self, m: Msg) {
        let st = &mut self.st;
        match m {
            Msg::Tool(value)=>self.tool_result(value),
            Msg::Startup(generation, mode, error) => {
                if generation == self.startup_generation {
                    self.changing_startup = false;
                    st.autostart = mode;
                    win::instant_login(!self.run.trial && mode == crate::install::startup::Startup::Immediate);
                    self.dirty |= topic::VIEW;
                    if let Some(error) = error { self.say(tr("Lunet startup"), &error); }
                }
            }
            Msg::Key(k) => self.key(k),
            Msg::Players(players) => {
                st.players = players;
                self.dirty |= topic::PLAYERS;
            }
            Msg::Track(mut t) => {
                if matches!(&self.grab,crate::input::Grab::Slide(Slide::Seek,..)) {
                    if let (Some(old),Some(new)) = (&st.track,&mut t) {
                        if old.app == new.app && old.title == new.title {
                            (new.position,new.at) = (old.position,old.at);
                        }
                    }
                }
                let new = t.as_ref().and_then(|t| t.cover.clone());
                match new {
                    Some(p) => {
                        if !st.cover.as_ref().is_some_and(|c| std::sync::Arc::ptr_eq(&c.0, &p)) {
                            let tint = lunet_core::color::accent(&p.rgba());
                            st.cover = Some((p.clone(), Bitmap::new(p.w, p.h, p.bgra.clone()), tint));
                        }
                    }
                    None => st.cover = None,
                }
                st.track = t;
                self.dirty |= topic::MEDIA;
                if st.track.is_none() && self.panel() == Some(&What::Player) {
                    self.close(false);
                }
            }
            Msg::Levels(v) => {
                let playing = st.track.as_ref().is_some_and(|t| t.playing);
                let Some(v) = active_levels(self.listening.is_some(), playing, v) else { return };
                st.levels = v;
                let flat = v == [0.0; os::audio::BANDS];
                for s in self.screens.iter().filter(|s| flat || s.has_wave()) {
                    s.levels(&v, Duration::from_millis(60));
                }
            }
            Msg::SessionLevel((id,value)) => self.session_feedback(id,value),
            Msg::Sound(s) => {
                // While a slider is being dragged it knows better.
                let mine = matches!(&self.grab, crate::input::Grab::Slide(Slide::Volume | Slide::App(_), ..));
                if !mine && st.sound != s {
                    let turned = st.sound.device == s.device && (st.sound.volume, st.sound.muted) != (s.volume, s.muted);
                    if st.on(lunet_core::tools::Feature::Mixes) && matches!(self.shown.panel.as_ref().map(|p|&p.what),Some(What::Settings(Page::Tray))){
                        self.dirty|=topic::VIEW;
                    }
                    st.sound = s;
                    self.refresh_speaker_tip();
                    self.dirty |= topic::SOUND;
                    if turned && self.bubble.1.volume(Instant::now()) {
                        self.instead_of_bubble();
                    }
                }
            }
            Msg::Net(n) => {
                if st.net != n {
                    st.net = n;
                    self.dirty |= topic::NET;
                }
            }
            Msg::Screens((v, profile)) => {
                if !matches!(&self.grab, crate::input::Grab::Slide(Slide::Brightness(_) | Slide::Preset(..), ..)) {
                    st.screens = v;
                    st.armoury = profile;
                    self.dirty |= topic::SOUND;
                    if let Some(a) = profile.filter(|_| st.cfg.bar.brightness_sync) {
                        if let Some(s) = st.screens.iter().find(|s| s.monitor == a.monitor) {
                            let level = (s.level * 100.0).round() as u8;
                            if st.cfg.bar.brightness_levels[a.selected] != level {
                                self.set(|c| c.bar.brightness_levels[a.selected] = level);
                            }
                        }
                    }
                }
            }
            Msg::Schemes(power::Schemes { mode, plans, saver, failed }) => {
                // Only the standard Balanced plan is known to support the mode slider.
                let balanced = plans.iter().any(|p| p.active && p.id == 0x381b4222_f694_41f0_9685_ff5bb260df2e);
                let mode = mode.filter(|_| balanced);
                if (st.mode, &st.plans, st.saver) != (mode, &plans, saver) {
                    (st.mode, st.plans, st.saver) = (mode, plans, saver);
                    self.dirty |= topic::POWER;
                }
                if failed { self.say(tr("Energy saver"), tr("Windows did not apply the change. Check the active power plan.")); }
            }
            Msg::InUse(v) => {
                st.in_use = v;
                self.dirty |= topic::PRIVACY;
            }
            Msg::Notes(e) => self.notes(e),
            Msg::NoteResult(note, sent) => {
                if sent {
                    if st.notes.iter().any(|n| n == note.as_ref()) { self.dismiss(note.id); }
                } else {
                    // Leave the original in the notification centre when the
                    // sender offers no usable deep link or rejects activation.
                    let id = st.sender(&note);
                    if !id.is_empty() && (st.app(&id).is_some() || st.owner.values().any(|o| o == &id) ||
                        !id.contains(['\\', '/', ':', '\0'])) {
                        self.show(&id);
                    }
                }
            }
            Msg::Tray(e) => self.tray(e),
            Msg::Windows(wins::Change::List) => self.after(Tick::Windows, 16),
            Msg::Windows(wins::Change::Foreground) => {
                self.after(Tick::KeyboardLanguage, 0);
                self.tray_foreground(false);
                if self.visible && !self.game && !self.st.slow_mode() && (self.st.obsidian() || self.st.cfg.bar.island_fill) {
                    let now = Instant::now();
                    let next = self.screens.iter_mut().filter(|s| s.wants_tint(&self.shown))
                        .map(|s| s.tint_clock.foreground(now)).min();
                    if let Some(at) = next { self.at(Tick::BarTint, at); }
                }
                // Shell activations can arrive before the new Z order is
                // visible or be absent when returning from a game.
                self.after(Tick::Windows, 8);
                self.later(Tick::FullscreenSettled, 135);
            }
            Msg::Windows(wins::Change::Moved) => {
                self.after(Tick::Look, 8);
                self.later(Tick::FullscreenSettled, 110);
            }
            Msg::Windows(wins::Change::Bubble(h)) => {
                self.bubble.0 = h;
                if self.bubble.1.window(Instant::now()) {
                    self.instead_of_bubble();
                }
            }
            Msg::Windows(wins::Change::Taskbar) => {
                if self.waiting_for_explorer.is_some() {
                    self.attach_taskbar();
                } else if !self.run.trial {
                    taskbar::cover();
                    self.after(Tick::Cover, 300);
                }
            }
            Msg::BarTint(id, requested, color, edge) => {
                // A delayed sample must not be applied to a different desktop,
                // foreground app or monitor after a layout change.
                if self.visible && !self.game && !st.slow_mode() {
                    if let Some(s) = self.screens.iter_mut().find(|s| s.m.id == id && s.tint_clock.current(requested) && s.wants_tint(&self.shown)) {
                        let before = s.bar_color;
                        let gutter_changed = s.tint_gutter(st, edge);
                        if st.obsidian() { s.tint_bar(st, color); }
                        let at = s.tint_clock.sampled(gutter_changed || before != s.bar_color);
                        let floor = Instant::now() + Duration::from_millis(st.sample_interval());
                        self.at(Tick::BarTint, at.max(floor));
                    }
                }
            }
            Msg::Stats(s, top) => {
                st.cpu.push_back(s.cpu);
                st.ram_history.push_back(s.mem_used as f32 / s.mem_total.max(1) as f32);
                if st.ram_history.len() > 60 { st.ram_history.pop_front(); }
                st.traffic.push_back((s.down as f32, s.up as f32));
                while st.cpu.len() > 60 {
                    st.cpu.pop_front();
                }
                while st.traffic.len() > 60 {
                    st.traffic.pop_front();
                }
                st.stats = s;
                if let Some((memory,t)) = top {
                    let expected = if memory { Island::Memory } else { Island::Cpu };
                    if st.start_system == Some(expected) && matches!(self.shown.panel.as_ref().map(|p| &p.what), Some(What::Start))
                        || matches!(self.shown.panel.as_ref().map(|p| &p.what),Some(What::Widget(i)) if *i==expected) {
                        st.top = t;
                    }
                }
                self.dirty |= topic::STATS;
            }
            Msg::Copied(c) => self.copied(c),
            Msg::ClipsDone(count) => self.pending_clips = self.pending_clips.saturating_sub(count),
            Msg::Dragged => self.drag_on(),
            Msg::Taken(yes) => self.taken(yes),
            Msg::Icon(k, p) => {
                let full_preview = k.starts_with(crate::icons::BIG);
                let mut cache = st.icons.borrow_mut();
                // The owner may have been closed, cleared or rescoped while the
                // image was decoding. Do not revive an evicted request.
                if !cache.contains_key(&k) { return; }
                cache.insert(k, p.map(|p| Bitmap::new(p.w, p.h, p.bgra)));
                drop(cache);
                crate::icons::compact(st, false);
                if full_preview { self.thin_out(); }
                self.dirty |= topic::ICONS;
            }
            Msg::Background(result) => self.apply_background(result),
            Msg::SettingsFile(result) => self.finish_transfer(result),
            Msg::LinkedPhone(name) => {
                if st.linked_phone != name {
                    st.linked_phone = name;
                    self.dirty |= topic::VIEW;
                }
            }
            Msg::RecentFiles(files) => {
                if st.cfg.search.show_recent_files {st.recent_files = files;}
                self.dirty |= topic::VIEW;
            }
            Msg::Apps(v) => {
                if st.apps == v {
                    return;
                }
                let gone: Vec<String> = st.apps.iter().map(|a| a.id.clone()).filter(|id| !v.iter().any(|a| a.id == *id)).collect();
                if !gone.is_empty() {
                    let mut icons = st.icons.borrow_mut();
                    for id in &gone {
                        icons.remove(id);
                    }
                    self.dirty |= topic::ICONS;
                }
                st.apps = v;
                st.index_own_links();
                self.mend_pins();
                self.windows();
                self.refresh_search();
                self.dirty |= topic::APPS | topic::SEARCH;
            }
            Msg::AppsChanged => {
                self.apps_changed(1200);
            }
            Msg::Uninstalled(_, name, Err(e)) => self.say(&format!("{}: {name}", tr("That did not work")), &e),
            Msg::Uninstalled(id, name, Ok(())) => {
                st.apps.retain(|a| a.id != id);
                st.icons.borrow_mut().remove(&id);
                let start = st.cfg.bar.start_pins.clone().filter(|v| v.contains(&id));
                let bar = Some(st.pins().to_vec()).filter(|v| v.contains(&id));
                if start.is_some() || bar.is_some() {
                    let without = |v: Vec<String>| v.into_iter().filter(|p| *p != id).collect::<Vec<_>>();
                    let (start, bar) = (start.map(without), bar.map(without));
                    self.set(|c| {
                        c.bar.start_pins = start.or(c.bar.start_pins.take());
                        c.bar.pins = bar.or(c.bar.pins.take());
                    });
                }
                self.windows();
                self.refresh_search();
                self.dirty |= topic::APPS | topic::SEARCH | topic::ICONS;
                // Its shortcut may go a moment later, so rescan once it has settled.
                self.apps_changed(2000);
                self.say(&tr("{} is uninstalled").replace("{}", &name), "");
            }
            Msg::Pins(v) => {
                st.taskbar_pins = v.iter().map(|p| p.id.clone()).collect();
                st.shortcuts = v;
                self.mend_pins();
                self.windows();
            }
            Msg::Name(exe, name) => {
                st.names.insert(exe, name);
                self.dirty |= topic::APPS | topic::STATS;
            }
            Msg::Files(q, v) => {
                if !st.private_mode() && st.draft(Field::Search).trim() == q {
                    st.results.retain(|h| !matches!(h.icon, IconRef::File(_)));
                    st.results.extend(v.iter().map(crate::search::file_hit));
                    crate::search::sort(&mut st.results);
                    self.dirty |= topic::SEARCH;
                }
            }
            Msg::Weather(town, weather) => {
                // A slow response for a previously selected town must not replace the new one.
                if st.cfg.weather.town.as_ref() == Some(&town) {
                    if let Some(mut w) = weather {
                        let utc = util::now();
                        w.advance(utc, util::to_local(utc));
                        st.weather = Some(w);
                        self.dirty |= topic::WEATHER;
                    } else {
                        self.after(Tick::Weather, 60_000);
                    }
                }
            }
            Msg::Towns(v) => {
                st.towns = v;
                self.dirty |= topic::VIEW;
            }
            Msg::Events(v) => {
                st.events = v;
                self.dirty |= topic::AGENDA;
            }
            Msg::Github(v) => {
                st.github = v;
                self.dirty |= topic::GITHUB;
            }
            Msg::Lifetime(provider, value) => {
                st.lifetime.cache(provider).finish(value);
                if st.lifetime.data(provider).budget_pending { self.after(Tick::Budget, 0); }
                self.budget_notice(provider);
                self.dirty |= topic::LIMITS;
            }
            Msg::Dollar(value) => {
                st.lifetime.rate_loading = false;
                if let Some(v) = value {
                    st.lifetime.rate = Some(v);
                    st.lifetime.rate_checked = Some(Instant::now());
                }
                self.dirty |= topic::LIMITS;
            }
            Msg::Limits(update) => {
                let Some((accounts, found)) = self.limit_reader.accept(update, st.cfg.ai.codex) else { return };
                let work=&self.limit_reader.active;
                if st.codex_desktop != work.desktop_running {
                    st.codex_desktop = work.desktop_running;
                    self.dirty |= topic::LIMITS;
                }
                if st.codex_today!=work.today {st.codex_today=work.today;self.dirty|=topic::LIMITS;}
                if st.codex_jobs!=work.count||st.extra.codex_wait!=work.waiting||st.extra.codex_since!=work.since {
                    st.extra.codex_since=work.since;
                    st.extra.codex_wait=work.waiting;
                    st.codex_jobs=work.count;
                    if work.count>0{st.extra.codex_finished=None;}
                    if st.codex_jobs > 0 { st.codex_done = None; }
                    self.dirty |= topic::LIMITS;
                }
                let mut budget_event=self.limit_reader.completed.is_some();
                if let Some(at) = self.limit_reader.completed.take() {
                    st.extra.codex_finished = Some(at);
                    self.dirty |= topic::LIMITS;
                    let reading = self.shown.panel.as_ref().is_some_and(|p| p.what == What::Widget(Island::Ai));
                    if !reading && !crate::views::bar::codex_active(st) && crate::views::bar::codex_shortcut(st) &&
                        !st.cfg.alerts.muted.iter().any(|id| crate::views::bar::codex_package(id)) {
                        st.codex_done = Some(at);
                        self.dirty |= topic::LIMITS;
                    }
                }
                if st.found.codex_since != found.codex_since {
                    st.limit_samples.clear();
                    st.codex_done = None;
                    st.extra.codex_finished=None;
                    // A new account's lower usage is not a reset of the previous plan.
                    self.used_up.retain(|(id, _, _), _| id != "codex");
                }
                if st.accounts != accounts || st.found != found {
                    budget_event=true;
                    if let Some(p)=accounts.iter().find(|p|p.id=="codex"){
                        crate::views::widgets::observe_limits(&mut st.limit_samples,p);
                    }
                    let added = found.claude_sessions != st.found.claude_sessions
                        || !accounts.iter().map(|p| &p.id).eq(st.accounts.iter().map(|p| &p.id));
                    (st.accounts, st.found) = (accounts, found);
                    self.dirty |= topic::LIMITS;
                    if added && self.shown.panel.as_ref().is_some_and(|p| p.what == What::Widget(Island::Ai)) {
                        self.refresh_spend(false);
                    }
                }
                if budget_event { self.refresh_budgets(false); }
                self.limits();
            }
            Msg::Release(a) => self.newest(a),
            Msg::Fetched(v) => {
                if st.update.busy() {
                    st.update.stage = Stage::Fetching(v);
                    self.dirty |= topic::UPDATE;
                }
            }
            Msg::Updated(Ok(staged)) => self.pending_update = Some(staged),
            Msg::Updated(Err(e)) => {
                if self.panel() != Some(&What::Update) {
                    self.say(tr("That did not work"), &e);
                }
                self.st.update.stage = Stage::Failed(e);
                self.dirty |= topic::UPDATE;
            }
            Msg::Agents(now) => {
                if now != st.agents {
                    self.agents(now);
                }
            }
            Msg::Wallpaper(epoch, preblurred, small, accent, frames) => {
                // A slow decode from an older theme, resolution or wallpaper
                // must not overwrite the current monitor's material.
                if epoch != self.wall_epoch { return; }
                st.wallpaper = Some(Bitmap::new(small.w, small.h, small.bgra));
                let mut changed = self.walls_preblurred != preblurred || frames.len() != self.walls.len();
                self.walls_preblurred = preblurred;
                self.walls = frames.into_iter().filter_map(|(id, stamp, p)| {
                    if let Some(wall) = self.walls.get(&id).filter(|w| w.stamp == stamp && !w.layer.stale()) {
                        return Some((id, wall.clone()));
                    }
                    changed = true;
                    Wall::upload(&self.gfx, stamp, Bitmap::new(p.w, p.h, p.bgra)).ok().map(|w| (id, w))
                }).collect();
                let accent = accent.unwrap_or(lunet_core::color::rgb(0x7aa2f7));
                if accent != st.accent || changed {
                    st.accent = accent;
                    self.look();
                    self.restyle();
                }
                self.dirty |= topic::WALL;
            }
            Msg::Wallpapers(v) => {
                st.wallpapers = v;
                self.dirty |= topic::WALL;
            }
            Msg::PickedFiles(files) => {
                if !files.is_empty() { self.add_files(files); }
            }
            Msg::SpaceApp(path) => {
                let exe = path.strip_prefix(r"\\?\").unwrap_or(&path);
                let key = self.st.wins.iter().find(|w| w.exe.eq_ignore_ascii_case(exe))
                    .and_then(|w| self.st.space_key(w)).unwrap_or(exe).to_owned();
                self.set(move |c| c.bar.set_app_space(&key, true));
            }
            Msg::ChosenIcon(id, path) => self.set(move |c| {
                c.bar.icons.insert(id.clone(), path.clone());
            }),
            Msg::Picked(p) => self.picked(p),
        }
    }

    // The desktop around.

    /// Everything about how it looks: language, colours, motion.
    pub fn look(&mut self) {
        let (cfg, sys) = (&self.st.cfg, self.st.look);
        lunet_core::i18n::set_language(lunet_core::i18n::resolve(&cfg.general.language, sys.language));
        lunet_core::i18n::set_typed(&util::typed_languages());
        self.gfx.shared.set_locale(lunet_core::i18n::tag());
        let dark = match cfg.look.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::Auto => sys.dark,
        };
        let accent = match cfg.look.accent.as_str() {
            "windows" => sys.accent.map(|c| lunet_core::color::readable(lunet_core::color::rgb(c))),
            c => Color::parse(c),
        };
        let accent = accent.unwrap_or(self.st.accent);
        self.motion = Motion {
            style: if cfg.look.style == MotionStyle::Calm { Style::Calm } else { Style::Springy },
            speed: match cfg.look.speed {
                MotionSpeed::Relaxed => Speed::Relaxed,
                MotionSpeed::Normal => Speed::Normal,
                MotionSpeed::Snappy => Speed::Snappy,
            },
            reduced: !sys.animations,
        };
        self.st.pal = Palette::new(dark, accent, cfg.look.tint);
    }
    /// Without transparency in Windows there is nothing to blur.
    fn solid(&self) -> bool {
        !self.st.look.transparency || self.st.cfg.look.glass == Glass::Solid
    }
    fn wallpaper_glass(&self) -> bool {
        self.st.cfg.look.glass == Glass::Wallpaper || (self.st.cfg.look.glass == Glass::Live && !util::win11())
    }
    // The Windows wallpaper file can be a completely different picture from
    // the one composited by a live wallpaper. Never freeze that stale file
    // under the strip. Recheck the host hierarchy, without reading any pixels.
    fn check_desktop_layers(&mut self) -> bool {
        let mut live = Vec::new();
        if self.st.cfg.bar.stable_blur && self.st.cfg.look.glass == Glass::Live && util::win11() && !self.solid() {
            let layers = wins::desktop_layers();
            for s in &self.screens {
                let m = &s.m;
                if wins::has_live_desktop(&layers, rect(m.x as f32, m.y as f32, m.w as f32, m.h as f32)) {
                    live.push(m.id);
                }
            }
            self.after(Tick::DesktopLayers, 3000);
        }
        if live == self.live_desktops { return false; }
        self.live_desktops = live;
        true
    }
    pub fn restyle(&mut self) {
        if self.walls.values().any(|w| w.layer.stale()) {
            self.walls.clear();
            self.wallpaper();
        }
        let solid = self.solid();
        let use_wall = self.wallpaper_glass();
        for s in &mut self.screens {
            let wall = self.walls.get(&s.m.id).filter(|_| self.walls_preblurred == use_wall
                && (use_wall || self.st.cfg.bar.stable_blur && !solid && !self.live_desktops.contains(&s.m.id)));
            let _ = s.restyle(&self.st, self.motion, solid, wall);
        }
        self.dirty = topic::ALL;
    }
    pub fn wallpaper(&mut self) {
        if self.check_desktop_layers() { self.restyle(); }
        self.wall_epoch = self.wall_epoch.wrapping_add(1);
        let preblurred = self.wallpaper_glass();
        let v = if !self.solid() && (preblurred || self.st.cfg.bar.stable_blur) {
            self.screens.iter()
                .filter(|s| preblurred || !self.live_desktops.contains(&s.m.id))
                .map(|s| (s.m.id, s.m.x, s.m.y, s.m.w, s.m.h)).collect()
        } else { vec![] };
        let main = self.screens.first().map_or((0, 0), |s| (s.m.x + s.m.w / 2, s.m.y + s.m.h / 2));
        jobs::wallpaper(&self.link, self.wall_epoch, preblurred, main, v);
    }

    fn monitors(&self) -> Vec<util::Monitor> {
        let mut all = util::monitors();
        if self.run.trial && !self.run.hands_off {
            for m in &mut all{
                if let Some(bounds)=taskbar::work_area(m.id){crate::extras::trial_bounds(m,bounds);}
            }
        }
        match self.run.screens {
            0 if self.st.cfg.bar.all_screens => all,
            0 => all.into_iter().take(1).collect(),
            bits => all.into_iter().enumerate().filter(|(n, _)| bits >> n & 1 == 1).map(|m| m.1).collect(),
        }
    }
    fn refresh_icon_scale(&self) {
        let px = if self.screens.iter().any(|s| s.scale > 1.55) { 96 } else { 64 };
        if crate::icons::SIZE.swap(px, Relaxed) != px {
            self.st.icons.borrow_mut().retain(|k, _| k.starts_with("tray:"));
        }
    }
    fn build(&mut self) -> Result<()> {
        self.screens.clear();
        self.st.extra.monitors=util::monitors();
        for m in self.monitors() {
            self.screens.push(Overlay::new(&self.gfx, &self.st, &m)?);
        }
        for s in &self.screens {
            crate::drop::accept(s.input);
        }
        self.st.monitor = self.screens.first().map_or(0, |s| s.m.id);
        self.st.main = self.st.monitor;
        self.refresh_icon_scale();
        self.restyle();
        // Both take a while to answer, and the panel that shows them should open complete.
        let _ = self.to.light.send(power::Cmd::Refresh);
        let _ = self.to.power.send(power::Pick::Refresh);
        Ok(())
    }
    /// Screens came, went or changed size.
    fn rebuild(&mut self) {
        let same = {
            let now = self.monitors();
            // Exclusive display changes can return zero monitors for one
            // pass. Keep the old hosts until Windows supplies valid bounds.
            if now.is_empty() {
                self.after(Tick::Display, 500);
                return;
            }
            now.len() == self.screens.len() && now.iter().zip(&self.screens).all(|(a, b)| *a == b.m)
        };
        if same {
            if self.gfx.recover() {
                for s in &mut self.screens {
                    s.recover_thumbs();
                }
                self.restyle();
            } else {
                for s in &mut self.screens {
                    s.check_thumbs();
                }
            }
            for s in &mut self.screens {
                if !self.covered.contains(&s.m.id) { s.check_strip(&self.st); }
            }
            return;
        }
        // A screen scale change replaces all composition surfaces. Keep the
        // current settings page and text fields, but never reuse the old pixels.
        let sheet = self.shown.panel.clone().filter(|p| matches!(p.what, What::Settings(_)))
            .and_then(|p| {
                let screen = self.screen(p.monitor)?;
                let scroll = screen.surface(Slot::Sheet)?.page.scroll_position();
                Some((p, screen.m.name.clone(), scroll, wins::foreground() == screen.input))
            });
        self.start_over();
        if let Some((mut p, name, scroll, active)) = sheet {
            let Some(dest) = self.screens.iter().find(|s| s.m.name == name).or_else(|| self.screens.first()) else { return };
            let (id, input) = (dest.m.id, dest.input);
            self.st.settings_origin = self.st.settings_origin
                .filter(|(old,_,_)| *old == p.monitor && dest.m.name == name)
                .map(|(_, x, y)| (id, x, y));
            self.st.settings_scroll = scroll;
            p.monitor = id;
            self.st.monitor = id;
            self.shown.panel = Some(p);
            self.shown.relocating_settings = true;
            self.dirty |= topic::VIEW;
            if active && !self.run.hands_off { win::focus(input); }
        }
    }
    pub fn start_over(&mut self) {
        let shelf=self.shown.shelf.take().map(|p|p.monitor);
        (self.shown, self.hover, self.pointer, self.focus, self.switch_cursor) = (Shown::default(), None, None, None, None);
        self.grab = crate::input::Grab::None;
        self.gfx.recover();
        if self.build().is_ok() {
            if self.failed >= GIVE_BACK {
                self.take_over();
            } else {
                self.reserve();
            }
            self.failed = 0;
        } else {
            self.after(Tick::Display, 2000);
            self.failed += 1;
            if self.failed == GIVE_BACK && !self.run.trial {
                // Nothing to show, so nobody should have to do without the real one.
                keys::stop();
                tray::stop();
                taskbar::give_back(Duration::ZERO);
            }
        }
        if let Some(m)=shelf {self.show_shelf(m,None);}
        self.wallpaper();
        self.look_around();
    }

    /// Something other than the keys has changed the volume, and Windows is about to say so.
    fn instead_of_bubble(&mut self) {
        // Whoever leaves the volume keys to Windows wants its bubble, and in a game nothing of ours is in the way.
        if keys::VOLUME.load(Relaxed) && !self.game {
            wins::hide_bubble(self.bubble.0);
            self.volume_shown();
        }
    }
    fn take_keys(&self) {
        let g = &self.st.cfg.general;
        let on = !self.run.trial && !self.game;
        let win_only = !self.run.trial && self.game && g.win_key;
        keys::WIN_ONLY.store(win_only, Relaxed);
        keys::WIN.store(on && g.win_key, Relaxed);
        let alt_tab = !self.run.trial && g.alt_tab;
        keys::ALT_TAB.store(alt_tab, Relaxed);
        keys::VOLUME.store(on && g.media_keys, Relaxed);
        // The list of Windows does the job when ours has nothing to show.
        let clips = g.clips_key && self.st.cfg.feeds.clipboard;
        keys::CLIPS.store(on && clips, Relaxed);
        keys::NOTES.store(on && self.st.cfg.home.notifications, Relaxed);
        if win_only || alt_tab || on && (g.win_key || g.media_keys || clips) {
            keys::start(self.link.post(Msg::Key));
        } else {
            keys::stop();
        }
    }
    // Keep scheduler COM calls off the render thread and out of the startup path.
    pub fn startup_mode(&mut self, change: Option<crate::install::startup::Startup>) {
        if self.changing_startup || (self.run.trial && change.is_some()) { return; }
        self.startup_generation = self.startup_generation.wrapping_add(1);
        self.changing_startup = change.is_some();
        let generation = self.startup_generation;
        let link = self.link.clone();
        util::thread("sign-in", move || {
            let error = change.and_then(|mode| crate::install::startup::change(mode).err()).map(|e| e.message());
            link.send(Msg::Startup(generation, crate::install::startup::current(), error));
        });
    }

    /// Hide the taskbar, take the keys: whatever the settings say.
    pub fn take_over(&mut self) {
        self.take_keys();
        self.attach_taskbar();
    }
    fn attach_taskbar(&mut self) {
        let on = !self.run.trial;
        let replace = on && self.st.cfg.general.replace_taskbar;
        self.cancel(Tick::ExplorerReady);
        // Explorer may start after the sign-in trigger. Let Lunet draw, but
        // never save a guessed taskbar state or impersonate the tray first.
        if replace { taskbar::hide(); }
        if replace && !taskbar::ready() {
            let elapsed = self.waiting_for_explorer.get_or_insert_with(Instant::now).elapsed();
            self.after(Tick::ExplorerReady, explorer_delay(elapsed));
            return;
        }
        if self.waiting_for_explorer.take().is_some() && replace {
            self.after(Tick::RestoreDesktop, 550);
        }
        if replace {
            taskbar::cover();
            self.after(Tick::Cover, 500);
            tray::track_progress(self.st.cfg.bar.task_progress||self.st.on(lunet_core::tools::Feature::Downloads));
            tray::start(self.link.post(Msg::Tray));
        } else if on {
            tray::stop();
            self.st.transfers.clear();
            taskbar::give_back(Duration::ZERO);
            self.st.tray.clear();
        }
        self.reserve();
    }
    /// Keep maximised windows off the bar, or keep an eye on whether they reach it.
    fn reserve(&mut self) {
        let c = &self.st.cfg;
        let on = c.general.replace_taskbar && !self.run.trial && self.waiting_for_explorer.is_none();
        for s in &mut self.screens {
            s.reserve(&self.st, on);
        }
        if on && self.st.cfg.bar.reserves_space() {
            self.later(Tick::VerifyStrip, 760);
        }
    }

    pub fn refresh_apps(&mut self) {
        if self.apps_at.is_none_or(|t| t.elapsed().as_secs() > 600) {
            self.apps_at = Some(Instant::now());
            jobs::apps(&self.link);
        }
    }
    /// Look at the apps again in `ms`, and twice more: Windows takes some seconds to put a new shortcut into its own
    /// list, or to drop one, and does not say when it has.
    fn apps_changed(&mut self, ms: u64) {
        self.apps_at = None;
        self.apps_again = vec![10_000, 4000];
        self.later(Tick::Apps, ms);
    }
    fn refresh_search(&mut self) {
        if self.panel() != Some(&What::Start) {
            return;
        }
        let q = self.st.draft(Field::Search).to_string();
        if q.trim().is_empty() {
            return;
        }
        self.st.results = crate::search::refresh(&self.st, &q, &self.st.results);
        self.st.selected = self.st.selected.min(self.st.results.len().saturating_sub(1));
    }

    /// Exchange pins that cannot be started for the apps they stand for.
    fn mend_pins(&mut self) {
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mend = |v: &[String]| lunet_core::tasks::mend(v, &st.shortcuts, &apps);
        let (bar, start) = (st.cfg.bar.pins.as_deref().map(mend), st.cfg.bar.start_pins.as_deref().map(mend));
        st.taskbar_pins = mend(&st.taskbar_pins);
        self.set(|c| (c.bar.pins, c.bar.start_pins) = (bar, start));
    }

    /// Read the list of windows and match them with apps.
    pub fn windows(&mut self) {
        let list = self.lister.list();
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mut owner = HashMap::new();
        for w in &list {
            let own = lunet_core::tasks::own_shortcut(&w.aumid, &st.shortcuts, &apps).map(str::to_string);
            let app = || lunet_core::tasks::match_app(&w.aumid, &w.exe, &apps).map(|i| st.apps[i].id.clone());
            let id = own.or_else(app).unwrap_or_else(|| {
                // A pinned program that is not in the app list goes by its path.
                if !w.exe.is_empty() {
                    w.exe.clone()
                } else {
                    w.aumid.clone()
                }
            });
            owner.insert(w.hwnd, id);
        }
        let pairs: Vec<(isize, String)> = list.iter().map(|w| (w.hwnd, owner[&w.hwnd].clone())).collect();
        let pins = st.pins().to_vec();
        if st.cfg.bar.pins.is_none() && self.pins_were != pins {
            // The taskbar's pins arrive after the first look at the windows, and again with better ids. An arrangement
            // of one's own is in the settings.
            lunet_core::tasks::pins_first(&mut st.order, &pins);
            self.pins_were.clone_from(&pins);
        }
        let tasks = lunet_core::tasks::arrange(&mut st.order, &pins, &pairs, &st.cfg.bar.hidden_apps);
        for id in owner.values() {
            if id.contains(":\\") && !st.apps.iter().any(|a| a.id == *id) && !st.names.contains_key(id) {
                st.names.insert(id.clone(), util::file_stem(id));
                jobs::describe(&self.link, id.clone());
            }
        }
        for t in lunet_core::tasks::opened(&st.tasks, &tasks).filter(|t| t.id.contains(":\\") && st.icons.borrow().contains_key(&t.id)) {
            // Its picture was looked for while there was no window to ask.
            self.to.loader.load(t.id.clone(), t.windows.first().copied());
        }
        if tasks != st.tasks || list != st.wins {
            self.dirty |= topic::APPS;
        }
        st.attention.retain(|h| owner.contains_key(h));
        st.transfers.retain(|h, (pid, _)| wins::pid(util::hwnd(*h)) == *pid);
        st.extra.streaming = list.iter().any(|w| {
            let name = std::path::Path::new(&w.exe).file_name().and_then(|s| s.to_str()).unwrap_or("");
            ["obs64.exe", "obs32.exe", "Streamlabs Desktop.exe", "Streamlabs OBS.exe"].iter().any(|p| p.eq_ignore_ascii_case(name))
        });
        (st.wins, st.owner, st.tasks) = (list, owner, tasks);
        self.sync_switcher();
        self.activated();
        // The last window of the app that is being looked at is gone, so there is nothing to look at.
        if matches!(self.panel(), Some(What::Windows(id)) if !self.st.owner.values().any(|o| o == id)) {
            self.close(!self.soft);
        }
        if let Some(p) = &self.passing {
            if let Some(h) = self.st.wins.iter().find(|w| !w.minimized && !p.known.contains(&w.hwnd)).map(|w| w.hwnd) {
                self.pass_to(h);
            }
        }
    }

    /// Step aside on screens where something covers everything; respect the Start and switcher preferences in games.
    pub fn look_around(&mut self) {
        let foreground = wins::foreground();
        // Start takes focus from the game. Keep checking the window it will return to.
        let front = if self.game && self.panel().is_some() && self.before != 0 && self.screens.iter().any(|s| s.input == foreground) { self.before } else { foreground };
        let surface = wins::full_surface(front);
        let front_full = surface.as_ref().filter(|v| !v.viewer).map(|v| v.monitor);
        let front_screen = surface.map(|v| v.monitor).or_else(|| wins::foreground_monitor(front));
        let mut covered: Vec<isize> = vec![];
        self.reached.clear();
        for s in &self.screens {
            let reaches = |w: &wins::Win| !w.minimized && wins::reaches(w.hwnd, s.m.id, s.area(&self.st)) && !wins::capture_surface(w);
            if self.st.cfg.bar.hide == Hide::Covered && self.st.wins.iter().any(reaches) {
                self.reached.push(s.m.id);
            }
            // What is in front on that screen decides, not only what has the keyboard.
            let top = self.st.wins.iter().find(|w| w.monitor == s.m.id && !w.minimized).map(|w| w.hwnd);
            if screen_covered(s.m.id, front_full, front_screen, || {
                top.is_some_and(|h| h != front && wins::fullscreen(h) == Some(s.m.id))
            }) {
                covered.push(s.m.id);
            }
        }
        let front_is_game = front_full.is_some_and(|m| covered.contains(&m)) && {
            let exe = self.st.wins.iter().find(|w| w.hwnd == front).map(|w| w.exe.to_lowercase()).unwrap_or_default();
            exe.contains("\\steamapps\\common\\") || self.st.cfg.games.exes.iter().any(|e| exe.ends_with(&e.to_lowercase()))
                || self.game_probe.get_or_insert_with(Default::default).check(front, &exe)
        };
        let front_is_shell_overlay = self.game && !front_is_game && wins::shell_overlay(front);
        let game = step_aside_game(self.st.cfg.games.step_aside, self.game, !covered.is_empty(), front_is_game, front_is_shell_overlay);
        let entering = step_aside_game(true, self.st.extra.fullscreen, !covered.is_empty(), front_is_game, front_is_shell_overlay);
        if entering != self.st.extra.fullscreen {
            self.st.extra.fullscreen = entering;
            if self.st.on(lunet_core::tools::Feature::Game) {
                self.later(Tick::Limits, 1);
                self.later(Tick::Agents, if entering { 15000 } else { 150 });
                self.later(Tick::BarTint, if entering { 3000 } else { 100 });
                for screen in &mut self.screens {
                    screen.invalidate_style();
                    screen.light(None, None, false);
                }
                self.dirty |= topic::ALL;
            }
        }
        if game != self.game {
            self.game = game;
            if game { self.close(false); }
            // Entering a game only releases keys. The tray, AppBar and work
            // area never left; re-registering them on Alt+Tab resized apps twice.
            self.take_keys();
            if !game && !self.run.trial && self.st.cfg.general.replace_taskbar {
                taskbar::cover();
            }
            for s in &self.screens {
                s.vanish(game && covered.contains(&s.m.id));
            }
            self.dirty |= topic::CLOCK;
        }
        if let Some(m) = self.revealed {
            // Shown by the pointer at the edge; hidden again once the pointer is elsewhere.
            let near = !covered.contains(&m) && self.screens.iter().any(|s| s.m.id == m && self.near(s));
            let busy = self.shown.panel.is_some() || self.shown.menu.is_some() || !matches!(self.grab, crate::input::Grab::None) || self.in_tray_menu();
            if !near && !busy {
                self.revealed = None;
            } else {
                self.after(Tick::Look, 400);
            }
        }
        if covered != self.covered {
            if self.revealed.is_some_and(|id| covered.contains(&id)) { self.revealed = None; }
            if self.soft && self.shown.panel.as_ref().is_some_and(|p| covered.contains(&p.monitor)) {
                self.close(false);
            }
            for s in &mut self.screens {
                let id = s.m.id;
                if self.game { s.vanish(covered.contains(&id)); }
                if self.covered.contains(&id) && !covered.contains(&id) {
                    s.tint_clock = Default::default();
                    s.vanish(false);
                }
            }
            if self.covered.iter().any(|id| !covered.contains(id)) {
                self.later(Tick::VerifyStrip, 1250);
            }
            self.later(Tick::FullscreenSettled, 130);
            self.after(Tick::Look, coverage_interval(self.visible, !covered.is_empty()));
            self.after(Tick::BarTint, 25);
        }
        self.covered = covered;
        // A maximize/restore transition changes IsZoomed without changing
        // the window list or focus. Invalidate only the changed scene.
        if self.dirty == 0 && self.screens.iter().any(|s| !self.covered.contains(&s.m.id)
            && s.scene_changed(&self.st, &self.shown)) {
            self.dirty |= topic::WALL;
        }
        let mut refresh = false;
        for s in &mut self.screens {
            if !self.covered.contains(&s.m.id) {
                refresh |= s.update_gutter(&self.st).unwrap_or(false);
            }
        }
        if refresh {
            self.dirty |= topic::VIEW;
            self.after(Tick::BarTint, 25);
        }
        // The menu, not the resized window, may currently have focus. In
        // that case its location event is not delivered to the foreground hook.
        if self.screens.iter().any(|s| s.space_pending()) {
            self.after(Tick::Look, 24);
        }
        // The settings stay open next to other windows, but not on top of a video.
        if self.shown.panel.as_ref().is_some_and(|p| matches!(p.what, What::Settings(_)) && front_full == Some(p.monitor)) {
            self.close(false);
        }
        self.aside();
    }
    /// Show as much of the bar on each screen as is wanted there.
    pub fn aside(&mut self) {
        for n in 0..self.screens.len() {
            let id = self.screens[n].m.id;
            let full = self.covered.contains(&id) || self.game && self.covered.is_empty();
            let pass=self.st.passing(id);
            self.screens[n].keep_off(&self.st, full||pass);
            let s = &self.screens[n];
            let away = full || self.st.cfg.bar.hide == Hide::Always || self.reached.contains(&id);
            // It does not leave from under the pointer, except for something that is full screen.
            if away && !full && s.side == Side::Here && self.revealed.is_none() && self.near(s) {
                self.revealed = Some(id);
                self.after(Tick::Look, 400);
            }
            let s = &self.screens[n];
            let panel = self.shown.panel.as_ref().filter(|p| p.monitor == id).map(|p| in_the_middle(&p.what));
            let cargo = self.shown.cargo.as_ref().is_some_and(|c| s.concerns(c)) || self.taking.as_ref().is_some_and(|t| s.touches(t.size, t.at));
            let menu = self.shown.menu.as_ref().is_some_and(|p| p.monitor == id);
            // A screenshot preview can float above the pill while the other islands stay hidden.
            let shot = panel.is_some() && self.panel() == Some(&What::Shot);
            // Nor does the pill, while it is pointed at.
            let pointed = s.side == Side::Pill && matches!(self.hover, Some((w, Slot::Bar(Island::Pill), _)) if w == s.input);
            let side = Side::of(Scene {
                away,
                revealed: self.revealed == Some(id),
                used: panel == Some(false) && !shot || panel.is_none() && menu || (!full && self.status_news()),
                middle: panel == Some(true) || cargo || self.shown.picker.as_ref().is_some_and(|p| p.monitor == id) || self.shown.shelf.as_ref().is_some_and(|p|p.monitor==id),
                news: pointed || shot || self.news(full),
            });
            let side=if pass{Side::Gone}else{side};
            if s.side != side {
                let from = self.along(&self.screens[n]);
                self.screens[n].step_aside(&self.st, self.motion, side, from);
                self.dirty |= topic::CLOCK;
            }
            if pointed {
                self.after(Tick::Look, 400);
            }
        }
    }
    // Reveal the clock with its neighbours on auto-hidden strips. Codes can
    // remain available longer than the time the bar should stay on screen.
    fn status_news(&self) -> bool {
        let now = Instant::now();
        let secs = Duration::from_secs(self.st.cfg.alerts.seconds as u64);
        self.st.status_toast().is_some() || self.st.status_code().is_some_and(|c| c.copied || c.until.saturating_duration_since(now) + secs > CODE)
    }
    fn news(&self, full: bool) -> bool {
        let now = Instant::now();
        self.st.volume_until.is_some_and(|t| t > now) || !full && self.st.shot.is_some_and(|s| s.until > now)
    }
    /// Where the pointer is on the desktop. Automatic checks only pretend to have one.
    pub fn pointer(&self) -> (i32, i32) {
        if self.run.hands_off {
            self.last
        } else {
            util::cursor()
        }
    }
    /// How far the pointer is from the edge the bar is at, if it is on that screen.
    pub fn depth(&self, s: &Overlay) -> Option<i32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then_some(if self.st.cfg.bar.edge == Edge::Bottom { s.m.y + s.m.h - y } else { y - s.m.y })
    }
    /// Where along the bar the pointer is, if it is on that screen.
    fn along(&self, s: &Overlay) -> Option<f32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then(|| s.point(x - s.m.x, 0).0)
    }
    pub fn at_edge(&self, s: &Overlay) -> bool {
        self.depth(s).is_some_and(|d| (d as f32) <= (6.0 * s.scale).max(4.0))
    }
    fn near(&self, s: &Overlay) -> bool {
        self.depth(s).is_some_and(|d| (d as f32) < 80.0 * s.scale)
    }

    pub(crate) fn power(&mut self) -> bool {
        let before = self.st.battery;
        let b = power::battery();
        if b != before {
            let was=self.st.battery_layout();
            self.st.battery = b;
            if was != self.st.battery_layout() {
                for screen in &mut self.screens {
                    screen.invalidate_style();
                    let _ = screen.rescale_bar(&self.st);
                }
                self.reserve();
                self.dirty = topic::ALL;
            }
            self.dirty |= topic::POWER;
        }
        power_source_changed(before, b)
    }
    pub(crate) fn refresh_power(&mut self) {
        let _ = self.to.power.send(power::Pick::Refresh);
        let _ = self.to.light.send(power::Cmd::Refresh);
    }
    /// Give the time since the last look to the app that was in front, unless nobody was there.
    fn screen_time(&mut self) {
        let now = util::now();
        let secs = now - self.used.1;
        self.used.1 = now;
        if self.visible && (1..=300).contains(&secs) && util::idle_seconds() < 180 && !self.used.0.is_empty() {
            let id = self.used.0.clone();
            self.st.screen.add(self.st.today(), &id, secs);
            self.unsaved.screen = true;
            self.after(Tick::Save, 60_000);
            self.dirty |= topic::SCREEN;
        }
    }

    // Panels.

    pub fn panel(&self) -> Option<&What> {
        self.shown.panel.as_ref().map(|p| &p.what)
    }
    /// The screen to open something on when nobody said which.
    pub fn here(&self) -> isize {
        let (x, y) = util::cursor();
        let m = util::monitor_at(x, y);
        if self.screens.iter().any(|s| s.m.id == m) {
            m
        } else {
            self.st.monitor
        }
    }
    pub fn screen(&self, id: isize) -> Option<&Overlay> {
        self.screens.iter().find(|s| s.m.id == id)
    }

    /// Open a panel. `from`: what it belongs to; found out when not given.
    fn park_settings(&mut self) {
        if let Some(Panel{what:What::Settings(page),monitor,..})=&self.shown.panel {
            let pos=self.screen(*monitor).and_then(|s|s.surface(Slot::Sheet)).map_or(0.,|s|s.page.scroll_position());
            self.st.minimized_settings=Some((*page,pos));
            self.dirty|=topic::APPS;
        }
    }
    pub fn open(&mut self, mut what: What, monitor: Option<isize>, from: Option<Rect>) {
        if self.st.private_mode() && State::private_item(&what) {
            what = What::Settings(Page::Privacy);
        }
        if what != What::Deck(crate::views::deck::Deck::Speech) { self.st.extra.speech.leave(); }
        if !matches!(what,What::Settings(Page::Look)){self.st.extra.more.comparison=None;}
        if what != What::Deck(crate::views::deck::Deck::Picture) {
            self.st.extra.pictures.editor = None;
        }
        if what != What::Deck(crate::views::deck::Deck::Reply) {
            self.st.extra.target = None;
            self.st.drafts.remove(&Field::Reply);
        }
        if matches!(what, What::Quick(Quick::Power | Quick::Main)) && self.power() {
            self.refresh_power();
        }
        if let What::Settings(requested)=what {
            if self.st.minimized_settings.is_none_or(|(page,_)| requested!=Page::General && requested!=page) {
                self.st.drafts.remove(&Field::SettingsQuery);
                self.st.setting_hit = None;
            }
            self.st.settings_scroll=0.;
            if let Some((page,pos))=self.st.minimized_settings.take() {
                if requested==Page::General || page==requested {
                    what=What::Settings(page);
                    self.st.settings_scroll=pos;
                }
                self.dirty|=topic::APPS;
            }
        } else {
            self.park_settings();
        }
        self.clear_tray_menu();
        self.close_menu();
        self.cancel(Tick::Unhover);
        // A screen that has just lost its bar cannot show anything.
        let monitor = monitor.filter(|m| self.screen(*m).is_some()).unwrap_or_else(|| match &self.shown.panel {
            Some(p) => p.monitor,
            None => self.here(),
        });
        let island = match &what {
            What::Widget(i) => *i,
            What::Weather | What::Quick(_) | What::Update | What::Code => Island::Status,
            What::Start if self.st.cfg.bar.floating_panels => Island::Apps,
            What::Windows(_) => Island::Apps,
            _ => Island::Pill,
        };
        let from = from.or_else(|| {
            let s = self.screen(monitor)?;
            if !self.st.cfg.bar.floating_panels || crate::overlay::panel_owner(&what).is_none() {
                return s.island(island).or_else(|| s.island(Island::Pill)).or_else(|| s.island(Island::Status));
            }
            // Keyboard shortcuts and deeper Quick settings pages use the same button as a click.
            let target = if matches!(what, What::Quick(_)) { &What::Quick(Quick::Main) } else { &what };
            let bar = s.surface(Slot::Bar(island)).or_else(|| s.surface(Slot::Bar(Island::Pill)))
                .or_else(|| s.surface(Slot::Bar(Island::Status)))?;
            let button = bar.page.out.spots.iter().find(|b| matches!(&b.act, Act::Toggle(w) if w == target));
            Some(button.map_or(bar.rect, |b| b.r.offset(bar.rect.x, bar.rect.y)))
        });
        if self.game && matches!(what, What::Start | What::Switcher) {
            if let Some(screen) = self.screen(monitor) {
                screen.vanish(false);
            }
        }
        let fresh = self.panel() != Some(&what);
        let was = std::mem::take(&mut self.soft);
        self.shown.panel = Some(Panel { what: what.clone(), monitor, from: from.unwrap_or(rect(0.0, 0.0, 0.0, 0.0)) });
        self.passing = None;
        self.shown.tip = None;
        self.st.monitor = monitor;
        self.focus = None;
        self.set_field(None);
        if fresh {
            self.switch_cursor = matches!(what, What::Switcher).then(|| self.pointer());
        }
        if fresh || was {
            self.prepare(&what);
        }
        self.dirty |= topic::VIEW;
        // A game can keep recentering the pointer until it loses foreground focus.
        let switcher = what == What::Switcher;
        if !self.run.hands_off && (!switcher || self.game || wins::fullscreen(wins::foreground()).is_some() || win::cursor_confined() || win::cursor_hidden()) {
            if let Some(h) = self.screen(monitor).map(|s| s.input) {
                let front = wins::foreground();
                if front != h {
                    if !self.screens.iter().any(|s| s.input == front) {
                        self.before = front;
                    }
                    win::focus(h);
                }
                if switcher {
                    win::shelf_cursor(None);
                    let mut guard = win::SwitchPointer::new(h, front);
                    if wins::foreground() == h { guard.reveal(); }
                    self.switch_pointer = Some(guard);
                    self.after(Tick::SwitchPointer, 16);
                    self.switch_cursor = Some(self.pointer());
                }
            }
        }
    }
    /// Open by pointing: no keyboard, and it leaves with the pointer.
    pub fn open_soft(&mut self, what: What, monitor: isize, from: Rect) {
        self.shown.panel = Some(Panel { what, monitor, from });
        self.shown.tip = None;
        self.soft = true;
        self.dirty |= topic::VIEW;
    }
    /// Have ready what a panel is going to show.
    fn prepare(&mut self, w: &What) {
        if matches!(w,What::Deck(crate::views::deck::Deck::Digest)){
            self.hide_digest_toast();self.st.extra.more.digest.group=None;
        }
        if matches!(w,What::Deck(crate::views::deck::Deck::Shelf)){self.st.extra.more.shelf.check();}
        if matches!(w, What::Welcome(_)) { self.startup_mode(None); }
        self.st.mixer = false;
        if matches!(w, What::Deck(crate::views::deck::Deck::Speech)) { self.st.extra.speech.check(self.st.cfg.tools.speech_language); }
        let watch = matches!(w, What::Quick(Quick::Sound) | What::Deck(crate::views::deck::Deck::Discord))
            || matches!(w,What::Settings(Page::Tray))&&self.st.on(lunet_core::tools::Feature::Mixes);
        if matches!(w, What::Deck(crate::views::deck::Deck::Discord)) {
            self.later(Tick::Discord, 0);
        }
        let _ = self.to.audio.send(audio::Cmd::Watch(watch));
        match w {
            What::Start => {
                self.later(Tick::Stats, 0);
                self.st.recent_expanded = false;
                self.st.from_favorites = false;
                jobs::linked_phone(&self.link);
                if self.st.cfg.search.show_recent_files { jobs::recent_files(&self.link); }
                else { self.st.recent_files.clear(); }
                self.st.start_system = None;
                self.st.start_all = false;
                self.st.start_folder = None;
                self.st.editing_folder = None;
                self.st.moving_app = None;
                self.st.moving_tile = None;
                self.st.tile_target = None;
                self.st.drag_favorite = false;
                self.st.favorite_target = None;
                self.st.drafts.insert(Field::Search, TextBox::default());
                (self.st.results, self.st.selected) = (vec![], 0);
                self.set_field(Some(Field::Search));
                self.refresh_apps();
            }
            What::Clips => self.open_clips(),
            What::Home => {
                self.to.notes(notify::Cmd::Look);
                self.st.marked.clear();
                self.st.mark_anchor = None;
                self.calendar_wheel = 0;
                self.st.day = self.st.today();
                self.st.now = util::local_now();
            }
            What::Quick(q) => {
                self.st.tray_group=None;
                self.st.night_light=power::night_light();
                let _ = self.to.power.send(power::Pick::Refresh);
                let _ = self.to.light.send(power::Cmd::Refresh);
                match q {
                    Quick::Wifi | Quick::Bluetooth => {
                        self.forget_password();
                        self.after(Tick::Rescan, 0);
                    }
                    Quick::Main => {
                        let _ = self.to.net.send(net::Cmd::Refresh);
                    }
                    _ => {}
                }
            }
            What::Update if self.st.update.release.is_none() => self.look_for_update(),
            What::Widget(Island::Wallpaper) => jobs::wallpapers(&self.link),
            What::Widget(Island::Ai) => {
                if self.st.codex_done.take().is_some() {
                    self.dirty |= topic::LIMITS;
                }
                self.st.expanded_limit = None;
                self.limit_reader.check_now();
                self.refresh_spend(false);
                self.after(Tick::Limits, 0);
            }
            What::Widget(Island::ScreenTime) => {
                self.st.screen_day = 0;
                self.screen_time();
            }
            What::Widget(Island::Memory | Island::Cpu | Island::Disk | Island::Network) => {
                self.st.top.clear();
                self.later(Tick::Stats, 0);
            }
            What::Settings(_) => {
                let c = &self.st.cfg;
                for (f, t) in [(Field::CodexColor, &c.ai.codex_color), (Field::Name, &c.general.name), (Field::Font, &c.look.font), (Field::Github, &c.feeds.github)] {
                    self.st.drafts.insert(f, TextBox::new(t));
                }
                self.startup_mode(None);
                self.st.claude_ready = crate::install::claude_ready();
            }
            _ => {}
        }
    }
    /// Close what is open. `back`: return the keyboard to whoever had it.
    pub fn close(&mut self, back: bool) {
        self.st.extra.more.comparison=None;
        self.widget_click = None;
        self.cancel(Tick::WidgetClick);
        self.clear_tray_menu();
        self.close_menu();
        self.shown.tip = None;
        self.park_settings();
        let Some(p) = self.shown.panel.take() else { return };
        if matches!(p.what, What::Deck(crate::views::deck::Deck::Speech)) { self.st.extra.speech.leave(); }
        if matches!(p.what, What::Deck(crate::views::deck::Deck::Reply)) {
            self.st.extra.target = None;
            self.st.drafts.remove(&Field::Reply);
        }
        if matches!(p.what, What::Deck(crate::views::deck::Deck::Picture)) {
            self.st.extra.pictures.editor = None;
        }
        if p.what == What::Switcher {
            self.clear_switch();
        }
        self.commit_field();
        self.set_field(None);
        self.forget_password();
        if matches!(p.what, What::Welcome(_)) && !self.st.cfg.general.welcomed && !self.run.trial {
            self.set(|c| c.general.welcomed = true);
        }
        let _ = self.to.audio.send(audio::Cmd::Watch(false));
        self.focus = None;
        self.soft = false;
        self.switch_cursor = None;
        self.dirty |= topic::VIEW;
        self.later(Tick::Trim, 2400);
        let mine = wins::foreground();
        if back && self.before != 0 && self.screens.iter().any(|s| s.input == mine) {
            // The window that was in front may be the one that was just closed.
            let next = Some(self.before).filter(|w| wins::exists(*w)).or_else(|| self.st.wins.iter().find(|w| !w.minimized && wins::exists(w.hwnd)).map(|w| w.hwnd));
            if let Some(w) = next {
                wins::activate(w);
            }
        }
        self.before = 0;
        if self.game {
            if let Some(screen) = self.screen(p.monitor) {
                screen.vanish(true);
            }
        }
    }
    pub fn forget_password(&mut self) {
        self.st.wifi_ask = None;
        self.st.drafts.remove(&Field::WifiPassword);
    }
    pub fn close_menu(&mut self) {
        if self.shown.menu.take().is_some() {
            self.focus = None;
            self.dirty |= topic::VIEW;
        }
    }
    pub fn open_menu(&mut self, what: What, monitor: isize, x: f32, y: f32) {
        self.clear_tray_menu();
        self.shown.tip = None;
        self.cancel(Tick::Tip);
        self.focus = None;
        self.shown.menu = Some(Panel { what, monitor, from: rect(x, y, 0.0, 0.0) });
        self.dirty |= topic::VIEW;
        if !self.run.hands_off {
            if let Some(h) = self.screen(monitor).map(|s| s.input) {
                if wins::foreground() != h {
                    self.before = wins::foreground();
                    win::focus(h);
                }
            }
        }
    }
    /// Whether this is already open, in any of its variants.
    pub fn is_open(&self, w: &What, monitor: isize) -> bool {
        self.shown.panel.as_ref().is_some_and(|p| p.monitor == monitor && (p.what == *w || matches!((&p.what, w), (What::Quick(_), What::Quick(_)))))
    }

    // Things that happen to the user.

    fn notes(&mut self, e: notify::Event) {
        if self.to.notes.is_none() {
            // Read before they were switched off.
            return;
        }
        match e {
            notify::Event::Denied => {
                self.st.notes_denied = true;
                self.st.notes.clear();
                self.waiting_toasts.retain(|t| t.note.id == 0);
                if self.st.toast.as_ref().is_some_and(|t| t.note.id != 0) {
                    self.st.toast = None;
                }
            }
            notify::Event::All(v, new) => {
                self.st.notes_denied = false;
                self.st.notes = v;
                self.prune_digest();
                if self.st.toast.as_ref().is_some_and(|t| t.note.id != 0 &&
                    !self.st.notes.iter().any(|n| n.arrival() == t.note.arrival() && n.aumid == t.note.aumid)) {
                    self.st.toast = None;
                    self.st.toast_pause = None;
                }
                // Pictures of people go when their messages do.
                let notes = &self.st.notes;
                self.st.icons.borrow_mut().retain(|k, _| k.strip_prefix(FACE).is_none_or(|p| notes.iter().any(|n| n.face.as_ref().is_some_and(|f| f.path == p))));
                let mut fresh: Vec<_> = self.st.notes.iter().filter(|n| new.contains(&n.id) && !self.st.cfg.alerts.muted.contains(&n.aumid)).cloned().collect();
                fresh.sort_by_key(notify::Note::arrival);
                for n in fresh {
                    if self.collecting(){self.record_digest(&n);}else{self.toast(n);}
                }
            }
        }
        self.dirty |= topic::NOTES;
    }
    pub fn quiet(&self) -> bool {
        self.st.cfg.alerts.do_not_disturb || self.st.timer.as_ref().is_some_and(|t| t.focus && t.paused.is_none())
    }
    fn chime(&mut self) {
        let opts = &self.st.cfg.alerts;
        if self.game || self.quiet() || !opts.in_pill || opts.sound == lunet_core::config::NoticeSound::Off {
            return;
        }
        if self.last_chime.is_some_and(|at| at.elapsed() < Duration::from_millis(1500)) {
            return;
        }
        self.last_chime = Some(Instant::now());
        audio::notice_sound(opts.sound);
    }
    fn queue_toast(&mut self, note: notify::Note) {
        if self.st.private_mode(){return}
        // History belongs to the calendar. Only the latest pending message should
        // reach the bar, and an item under the pointer keeps its original action.
        if note.external() {
            if !newest_notice(self.st.toast.as_ref().map(|t| &t.note), &note) { return; }
            if self.waiting_toasts.iter().any(|p| !newest_notice(Some(&p.note), &note)) {return;}
            self.waiting_toasts.retain(|t| !t.note.external());
            if self.st.toast_pause.is_none() && self.st.toast.as_ref().is_some_and(|t| t.note.external()) {
                self.st.toast=None;
            }
        }
        if self.waiting_toasts.len() >= 12 { self.waiting_toasts.pop_front(); }
        self.waiting_toasts.push_back(Toast { note, until: Instant::now(), to: To::Sender });
        self.dirty |= topic::NOTES;
    }
    fn follow_toast(&mut self) {
        let now = Instant::now();
        // An expanded Quick panel can occupy the only clock on screen.
        let occluded = self.screens.len() == 1 && !self.st.cfg.bar.floating_panels && matches!(self.panel(), Some(What::Quick(_)));
        if self.st.toast_pause.is_none() && self.st.toast.as_ref().is_some_and(|t| t.until <= now) {
            self.st.toast = None;
            self.dirty |= topic::NOTES;
        }
        if self.st.toast.is_none() {
            self.st.toast_pause = None;
            if occluded { return; }
            while let Some(mut next) = self.waiting_toasts.pop_front() {
                if next.note.id != 0 && (self.quiet() || !self.st.cfg.alerts.in_pill ||
                    self.st.cfg.alerts.muted.contains(&next.note.aumid) ||
                    !self.st.notes.iter().any(|n| n.arrival() == next.note.arrival() && n.aumid == next.note.aumid)) { continue; }
                // Only hand off a system notification when it reaches the front,
                // so a dismissed or overflowed queue entry stays in Windows.
                if next.note.id != 0 && !self.game && self.st.cfg.alerts.move_to_lunet &&
                    self.st.cfg.home.notifications && (next.note.link.is_some() || self.st.app(&self.st.sender(&next.note)).is_some()) {
                    self.to.notes(notify::Cmd::Transfer(next.note.arrival()));
                }
                next.until = now + Duration::from_secs(self.st.cfg.alerts.seconds as u64);
                self.st.toast = Some(next);
                self.dirty |= topic::NOTES;
                break;
            }
        }
        let Some(toast) = self.st.toast.as_ref() else { return };
        let hover = self.hover.and_then(|(window, slot, _)| {
            if self.shown.menu.is_some() || self.game || slot != Slot::Bar(Island::Status) { return None; }
            let screen = self.screens.iter().find(|s| s.input == window)?;
            let s = screen.surface(slot)?;
            let (x, y) = self.pointer();
            let (x, y) = screen.desktop_point(x, y);
            (s.what == What::Island(Island::Status) &&
                s.page.out.toast?.contains(x - s.rect.x, y - s.rect.y)).then_some(screen.m.id)
        });
        let hovered = hover.is_some() && toast.to != To::Update;
        let until = toast.until;
        let (deadline, held) = toast_deadline(now, until, self.st.toast_pause, hovered || occluded);
        if self.st.toast_pause != held {
            self.st.toast_pause = held;
            if let Some(t) = &mut self.st.toast { t.until = deadline; }
            self.dirty |= topic::NOTES;
        }
        if hovered { self.after(Tick::ToastPointer, 300); }
    }
    /// Queue a notification next to the clock.
    pub fn toast(&mut self, n: notify::Note) {
        if self.st.private_mode(){return}
        // The same thing said twice: by a program and by the phone, or as a balloon that Windows
        // turns into a notification.
        let text = format!("{}\n{}", n.title, n.body);
        let again = self.said.0 == text && self.said.1.elapsed() < Duration::from_secs(4);
        self.said = (text, Instant::now());
        if again || self.told_by_shot(&n.aumid) {
            return;
        }
        // The agents of T3 Code are told about by `agents`, which knows the thread.
        if self.st.cfg.alerts.agents != Agents::Off && self.st.t3().is_some_and(|a| a.id == self.st.sender(&n)) {
            return;
        }
        self.chime();
        if self.st.cfg.alerts.codes {
            if let Some(d) = lunet_core::codes::find(&format!("{}\n{}", n.title, n.body)) {
                let from = if n.title.is_empty() { n.app.clone() } else { n.title.clone() };
                self.keep(StashKind::Code { code: d.clone(), from: from.clone() });
                self.st.code = Some(Code { digits: d, from, copied: false, until: Instant::now() + CODE });
                self.dirty |= topic::PILL;
                return;
            }
        }
        if self.st.cfg.alerts.in_pill && !self.quiet() {
            self.queue_toast(n);
        }
    }
    /// A message of our own.
    pub fn say(&mut self, title: &str, body: &str) {
        let n = notify::Note { id: 0, fraction: 0, app: lunet_core::APP.into(), aumid: String::new(), title: title.into(), body: body.into(), at: util::now(), face: None, reply:None, link: None };
        self.queue_toast(n);
        crate::uia::announce(self, &format!("{title} {body}"));
        self.dirty |= topic::NOTES;
    }
    /// Whether the tray icons are shown in a panel, which has the keyboard. On the bar they leave it where it is.
    fn tray_in_panel(&self) -> bool {
        self.panel() == Some(&What::Quick(Quick::Main))
    }
    /// A tray app can only take focus for its menu if the foreground app grants it. Until the menu is gone the bar stays
    /// below it.
    pub fn begin_tray_menu(&mut self, input: isize, window: isize, pid: u32) {
        if pid == 0 || self.run.hands_off {
            return;
        }
        let panel = self.tray_in_panel();
        if panel && wins::foreground() != input {
            win::focus(input);
        }
        self.tray_menu = Some(TrayMenu { window, pid, input, focus: MenuFocus::Waiting });
        // On the bar nothing waits to be closed, so a slow program may take its time.
        self.later(Tick::TrayMenu, if panel { 500 } else { 3000 });
    }

    pub fn resume_tray_input(&mut self, input: isize) {
        if !self.run.hands_off && self.tray_in_panel() && self.tray_menu.as_ref().is_some_and(|menu| menu.input == input) && wins::foreground() != input {
            win::focus(input);
        }
    }

    /// Is the menu of a tray icon open, or about to be? The bar does not leave from under it.
    fn in_tray_menu(&self) -> bool {
        self.tray_menu.as_ref().is_some_and(|m| matches!(m.focus, MenuFocus::Waiting) || wins::menu_of(m.pid, |h| self.st.wins.iter().any(|w| w.hwnd == h)))
    }
    fn clear_tray_menu(&mut self) {
        self.tray_menu = None;
        self.cancel(Tick::TrayMenu);
    }

    fn tray_foreground(&mut self, settled: bool) {
        let Some(menu) = &mut self.tray_menu else { return };
        let front = wins::foreground();
        let foreground = if front == menu.input {
            Foreground::Panel
        } else if wins::pid(util::hwnd(front)) == menu.pid {
            Foreground::Owner
        } else {
            Foreground::Elsewhere
        };
        match menu.focus.change(foreground, settled, wins::exists(menu.window)) {
            tray_menu::Action::KeepWaiting => {}
            tray_menu::Action::TrackOwner => {
                menu.focus = MenuFocus::App;
                self.cancel(Tick::TrayMenu);
            }
            tray_menu::Action::WaitForExit => self.later(Tick::TrayMenu, 120),
            tray_menu::Action::Clear => self.clear_tray_menu(),
            tray_menu::Action::Close => self.close(false),
            tray_menu::Action::Restore => {
                let input = menu.input;
                self.clear_tray_menu();
                if self.tray_in_panel() {
                    win::focus(input);
                }
            }
        }
    }

    fn tray(&mut self, e: tray::Event) {
        match e {
            tray::Event::Progress { hwnd, pid, progress } => {
                if !self.st.cfg.bar.task_progress&&!self.st.on(lunet_core::tools::Feature::Downloads) { return; }
                if let Some(p) = progress {
                    self.st.transfers.insert(hwnd, (pid, p));
                } else {
                    self.st.transfers.remove(&hwnd);
                }
                self.after(Tick::Transfer, 48);
            }
            tray::Event::Icons(v) => {
                sync_tray_images(&mut self.st.icons.borrow_mut(), &self.st.tray, &v);
                self.st.tray = v;
                self.dirty |= topic::TRAY;
            }
            tray::Event::Balloon { hwnd, title, body } => {
                let exe = self.st.tray.iter().find(|i| i.hwnd == hwnd).and_then(|i| util::process_path(tray::owner_pid(i))).unwrap_or_default();
                let id = self.st.apps.iter().find(|a| a.target.eq_ignore_ascii_case(&exe)).map_or(exe, |a| a.id.clone());
                if !self.st.cfg.alerts.muted.contains(&id) {
                    let app = self.st.app_name(&id);
                    self.toast(notify::Note { id: 0, fraction: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().subsec_nanos() / 100, app, aumid: id, title, body, at: util::now(), face: None, reply:None, link: None });
                }
            }
        }
    }
    /// Say when a limit is nearly used up, and when it is back.
    pub(crate) fn refresh_spend(&mut self, force: bool) {
        let providers = crate::views::widgets::spend_providers(&self.st);
        self.st.lifetime.refresh(&self.link, &providers, &self.st.cfg.ai.currency, force);
        if force { self.dirty |= topic::LIMITS; }
    }

    fn limits(&mut self) {
        let now = util::now();
        let seats = usage::seats(&self.st.cfg.ai, &self.st.accounts);
        let mut news = vec![];
        for (p, seat) in self.st.accounts.iter().zip(seats) {
            for w in &p.windows {
                let is = w.current(now);
                let was = self.used_up.insert((p.id.clone(), w.label.clone(), w.length), is.used);
                if let Some(t) = was.and_then(|was| usage::turn(was, is.used)).filter(|_| seat != Seat::Hidden) {
                    news.push((p.name.clone(), t, is));
                }
            }
        }
        if self.st.cfg.ai.warn && !self.quiet() {
            for (name, t, w) in news {
                self.chime();
                let what = crate::views::widgets::window_name(&w);
                let limit = |used| crate::views::bar::limit(&self.st.cfg.ai, used);
                match t {
                    Turn::NearlyOut if w.resets_at > now => self.say(
                        &format!("{name}: {}", tr("limit nearly used up")),
                        &format!("{what}: {}, {}", limit(w.used), tr("resets in {}").replace("{}", &lunet_core::i18n::span(w.resets_at - now))),
                    ),
                    Turn::NearlyOut => self.say(&format!("{name}: {}", tr("limit nearly used up")), &format!("{what}: {}", limit(w.used))),
                    Turn::Fresh => self.say(&format!("{name}: {}", tr("limit is back")), &what),
                }
            }
        }
    }
    /// Agents have moved on. What matters most is told, unless the user is looking at T3 Code anyway.
    fn agents(&mut self, now: Option<Vec<Agent>>) {
        let was = std::mem::replace(&mut self.st.agents, now);
        self.dirty |= topic::APPS | topic::PILL;
        let (Some(was), Some(now)) = (was, &self.st.agents) else { return };
        let mut news = lunet_core::agents::news(&was, now);
        news.retain(|a| a.phase.wanted(self.st.cfg.alerts.agents));
        let Some(a) = news.into_iter().max_by_key(|a| (a.phase.waits(), a.phase == Phase::Failed)).cloned() else { return };
        let app = self.st.t3().map_or(String::new(), |a| a.id.clone());
        let looking = !app.is_empty() && self.st.owner.get(&self.st.active) == Some(&app);
        if looking || self.quiet() {
            return;
        }
        let body = [crate::views::bar::doing(a.phase), a.project.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
        self.chime();
        self.say(&a.title, &body);
        if let Some(t) = self.waiting_toasts.back_mut() {
            (t.note.app, t.note.aumid, t.to) = ("T3 Code".into(), app, To::Thread(a.id));
        }
    }
    // New versions.

    /// The first moments of this copy. If it is an update, or one that had to be taken back, that is worth a word.
    fn arrived(&mut self) {
        let kept = file("timer.json");
        if kept.exists() {
            let t: KeptTimer = store::load(&kept);
            let _ = std::fs::remove_file(kept);
            if let Some(ms) = t.now(util::now()) {
                let left = Duration::from_millis(ms as u64);
                self.st.timer = Some(Timer { total: t.total, ends: Instant::now() + left, paused: t.paused.then_some(left), focus: t.focus });
            }
        }
        let was = self.memory.clone();
        let own = Version::own();
        let news = self.memory.begin(own);
        if self.memory != was {
            crate::install::refresh();
            let _ = store::save(&crate::update::memory_file(), &self.memory);
        }
        // Whoever has just updated may ask at once what is new. Otherwise there is no hurry, and maybe no network yet.
        self.after(Tick::Update, if news == Some(News::Updated) { 1000 } else { 40_000 });
        // By then the old copy has seen that this one is well.
        self.after(Tick::Clean, 40_000);
        crate::update::rollback::refresh(&self.link,self.st.on(lunet_core::tools::Feature::Rollback));
        let own = own.to_string();
        match news {
            Some(News::Updated) => self.say_update(&tr("Lunet is now {}").replace("{}", &own), tr("Click to see what is new")),
            Some(News::Failed(v)) => self.say_update(&tr("Lunet {} did not start").replace("{}", &v), &tr("So this is {} again").replace("{}", &own)),
            None => {}
        }
    }
    /// A word about a version; a click on it shows more.
    fn say_update(&mut self, title: &str, body: &str) {
        self.chime();
        self.say(title, body);
        if let Some(t) = self.waiting_toasts.back_mut() {
            t.to = To::Update;
        }
    }
    pub fn look_for_update(&mut self) {
        if !self.st.update.busy() {
            self.st.update.stage = Stage::Looking;
            self.dirty |= topic::UPDATE;
            crate::update::look(&self.link);
        }
    }
    fn newest(&mut self, a: Answer) {
        let u = &mut self.st.update;
        if u.busy() {
            return;
        }
        let asked = u.stage == Stage::Looking;
        u.stage = Stage::Rest;
        match a {
            Answer::Newest(r) => (u.release, u.looked) = (Some(r), Some(util::local_now())),

            Answer::Silence => {
                if asked {
                    u.stage = Stage::Failed(tr("Could not verify the signed release").into());
                }
                self.later(Tick::Update, 30 * 60_000);
                self.dirty |= topic::UPDATE;
                return;
            }
        }
        self.dirty |= topic::UPDATE;
        self.notify_release(asked);
        if asked && self.st.update.newer().is_some() && matches!(self.panel(), Some(What::Settings(Page::About))) {
            self.open(What::Update, None, None);
        }
    }

    // Checking a manifest must never trigger a download or an unattended restart.
    // Leave the release in About even if the person dismisses the banner.
    fn notify_release(&mut self, asked: bool) {
        self.cancel(Tick::UpdateNotice);
        let Some(v) = self.st.update.newer().map(|r| r.version) else { return };
        if self.st.update.busy() || (!asked && (!self.st.cfg.general.updates || self.run.trial)) {
            return;
        }
        let looking = matches!(self.panel(), Some(What::Update | What::Settings(Page::About)));
        if !looking && (self.quiet() || self.game || self.st.toast_pause.is_some() || self.st.toast.as_ref().is_some_and(|t| t.until > Instant::now())) {
            self.later(Tick::UpdateNotice, 30_000);
            return;
        }
        if self.memory.tell(v) {
            let _ = store::save(&crate::update::memory_file(), &self.memory);
            if !looking {
                self.say_update(&tr("Lunet {} is available").replace("{}", &v.to_string()), tr("Click to install"));
            }
        }
    }
    /// Active clipboard jobs have now returned their results. Keep the profile
    /// in its original directory on both channels; only the executable moves.
    fn finish_update(&mut self, staged: crate::update::Staged) {
        let mut timer_saved = false;
        let down=staged.downgrade();
        let result = crate::update::activate(staged, || {
            if down{
                if !self.st.on(lunet_core::tools::Feature::Rollback){return Err(tr("Cancelled").into())}
                crate::update::rollback::checkpoint(&self.st.cfg)?;
            }
            self.screen_time();
            if !self.flush_profile() {
                return Err(tr("Lunet could not save your data. Check free space and try the update again.").into());
            }
            if let Some(t) = &self.st.timer {
                let t = KeptTimer { total: t.total, left: t.left().as_millis() as i64, at: util::now(), paused: t.paused.is_some(), focus: t.focus };
                store::save(&file("timer.json"), &t).map_err(|e| tr("Could not save the timer. {}").replace("{}", &e.to_string()))?;
                timer_saved = true;
            }
            Ok(())
        });
        if let Err(e) = result {
            if timer_saved { let _ = std::fs::remove_file(file("timer.json")); }
            self.message(Msg::Updated(Err(e)));
        } else {
            self.st.update.stage = Stage::Ready;
            self.dirty |= topic::UPDATE;
            self.quit();
        }
    }

    fn timer_done(&mut self) {
        let Some(t) = self.st.timer.take() else { return };
        unsafe {
            let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONASTERISK);
        }
        let len = lunet_core::i18n::exact(t.total);
        self.say(if t.focus { tr("Focus is over") } else { tr("Time is up") }, &len);
        self.dirty |= topic::TIMER;
    }

    // Settings and files.

    /// Change the settings and do whatever follows from the change.
    pub fn set(&mut self, f: impl FnOnce(&mut Config)) {
        let was = self.st.cfg.clone();
        f(&mut self.st.cfg);
        self.st.cfg.repair();
        let now = self.st.cfg.clone();
        if was == now {
            return;
        }
        self.extras_changed(&was,&now);
        self.unsaved.config = true;
        self.after(Tick::Save, 400);
        if was.tools.altsnap != now.tools.altsnap { self.sync_alt_snap(); }
        if was.look != now.look || was.general.language != now.general.language {
            if was.look.font != now.look.font {
                self.gfx.shared.set_family(&now.look.font);
            }
            self.look();
            if was.look.glass != now.look.glass {
                self.wallpaper();
            }
            // Changing motion, scrolling text, or album colour only needs a
            // normal repaint. Keep the existing compositor materials alive.
            let (a, b) = (&was.look, &now.look);
            if a.glass != b.glass || a.theme != b.theme || a.accent != b.accent
                || a.tint != b.tint || a.font != b.font || was.general.language != now.general.language
            {
                self.after(Tick::Restyle, 25);
            }
        }
        use lunet_core::tools::Feature as F;
        let toggled = |f| was.on(f) != now.on(f);
        let resize = was.general.size != now.general.size
            || was.bar.edge != now.bar.edge
            || toggled(F::Style)
            || was.tools.shape.height != now.tools.shape.height
            || toggled(F::Battery)
            || was.tools.battery_size != now.tools.battery_size
            || toggled(F::Displays)
            || was.tools.displays.iter().map(|(k, d)| (k, d.size)).ne(now.tools.displays.iter().map(|(k, d)| (k, d.size)));
        if was.tools.shape != now.tools.shape
            || [F::Style, F::Refraction, F::Battery, F::Game, F::Rules, F::Displays].into_iter().any(toggled)
            || was.tools.battery_effects != now.tools.battery_effects
        {
            for screen in &mut self.screens {
                screen.invalidate_style();
            }
        }
        if toggled(F::Game) {
            let pause = self.st.slow_mode();
            self.later(Tick::Limits, 1);
            self.later(Tick::Agents, if pause { 15_000 } else { 100 });
            self.later(Tick::BarTint, if pause { 3000 } else { 60 });
            if pause {
                for screen in &self.screens {
                    screen.light(None, None, false);
                }
            }
        }
        if toggled(F::Light) && !now.on(F::Light) {
            for screen in &self.screens {
                screen.light(None, None, false);
            }
        }
        let rebuild = was.bar.all_screens != now.bar.all_screens;
        let switch = was.bar.continuous != now.bar.continuous;
        let changed_room = was.bar.island_fill != now.bar.island_fill || was.bar.fill_apps != now.bar.fill_apps;
        let failed = !rebuild && if resize {
            self.screens.iter_mut().any(|s| s.rescale_bar(&self.st).is_err())
        } else {
            switch && self.screens.iter_mut().any(|s| s.switch_bar(&self.st).is_err())
        };
        if rebuild || failed {
            let open = self.shown.panel.clone();
            self.start_over();
            // Stay in the settings while trying things out.
            if let Some(p) = open {
                self.open(p.what, Some(p.monitor), None);
            }
        } else if switch || changed_room || resize {
            if resize {
                self.refresh_icon_scale();
                self.restyle();
            }
            self.reserve();
            self.later(Tick::FullscreenSettled, 260);
            self.look_around();
        }
        let track = |c: &Config| c.bar.task_progress || c.on(lunet_core::tools::Feature::Downloads);
        if track(&was) != track(&now) {
            tray::track_progress(track(&now));
            self.st.transfers.clear();
        }
        if was.bar.stable_blur != now.bar.stable_blur {
            if was.look.glass == now.look.glass && !self.wallpaper_glass() { self.wallpaper(); }
            self.after(Tick::Restyle, 0);
        }
        if switch || was.bar.backgrounds != now.bar.backgrounds || changed_room {
            for s in &mut self.screens { s.tint_clock = Default::default(); }
            self.after(Tick::BarTint, 90);
        }
        let g = |c: &Config| {
            let g = &c.general;
            (g.replace_taskbar, g.win_key, g.alt_tab, g.media_keys, g.clips_key && c.feeds.clipboard, c.home.notifications, c.bar.reserve_space, c.bar.hide)
        };
        if g(&was) != g(&now) {
            self.take_over();
            self.look_around();
        }
        if !now.alerts.shots || !now.feeds.clipboard {
            self.drop_shot();
        }
        if was.weather.town != now.weather.town {
            self.st.weather = None;
            self.st.towns.clear();
            self.later(Tick::Weather, 0);
        }
        if was.feeds.calendars != now.feeds.calendars {
            self.st.events.clear();
            self.later(Tick::Calendars, 0);
        }
        if now.reads_notifications() != self.to.notes.is_some() {
            self.to.notes = now.reads_notifications().then(|| notify::start(self.link.post(Msg::Notes)));
            self.st.notes.clear();
            self.st.notes_denied = false;
        }
        if was.alerts.agents != now.alerts.agents {
            self.after(Tick::Agents, 0);
        }
        if was.bar.brightness_sync != now.bar.brightness_sync || was.bar.brightness_levels != now.bar.brightness_levels {
            let _ = self.to.light.send(power::Cmd::Sync(now.bar.brightness_sync.then_some(now.bar.brightness_levels)));
        }
        if !now.ai.codex || !now.bar.order.contains(&Island::Ai) || now.alerts.muted.iter().any(|id| crate::views::bar::codex_package(id)) {
            self.st.codex_done = None;
        }
        if was.ai.open_on_hover != now.ai.open_on_hover {
            self.codex_click = None;
            if matches!(&self.widget_click, Some((_, What::Widget(Island::Ai), _))) {
                self.widget_click = None;
                self.cancel(Tick::WidgetClick);
            }
        }
        if was.ai != now.ai || was.bar.order.contains(&Island::Ai) != now.bar.order.contains(&Island::Ai) {
            self.after(Tick::Limits, 0);
        }
        let rollback = lunet_core::tools::Feature::Rollback;
        if now.on(rollback) != was.on(rollback) {
            self.st.extra.backup = None;
            crate::update::rollback::refresh(&self.link, now.on(rollback));
        }
        if now.general.updates && !was.general.updates {
            self.later(Tick::Update,1000);
        }
        if was.feeds.github != now.feeds.github {
            self.st.github.clear();
            self.later(Tick::Github, 0);
        }
        if was.bar.pins != now.bar.pins || was.bar.hidden_apps != now.bar.hidden_apps {
            self.windows();
        }
        if was.bar.pins != now.bar.pins || was.bar.start_pins != now.bar.start_pins {
            crate::search::pins_changed(&mut self.st);
        }
        if (was.bar.order != now.bar.order || was.bar.disk != now.bar.disk) && now.bar.order.contains(&Island::Disk) {
            self.later(Tick::Stats, 0);
        }
        if was.bar.icons != now.bar.icons || was.bar.magnify != now.bar.magnify || was.bar.icon_size != now.bar.icon_size || was.bar.obsidian != now.bar.obsidian {
            self.after(Tick::Restyle, 0);
        }
        self.dirty = topic::ALL;
    }

    pub fn save(&mut self) {
        self.flush_profile();
    }
    fn flush_profile(&mut self) -> bool {
        let u = std::mem::take(&mut self.unsaved);
        let st = &self.st;
        let mut ok = true;
        if u.config {
            if let Some(saved) = &st.preview_background {
                let mut cfg = st.cfg.clone();
                saved.apply(&mut cfg);
                ok &= cfg.save(&file("config.toml")).is_ok();
            } else {
                ok &= st.cfg.save(&file("config.toml")).is_ok();
            }
        }
        if u.todos {
            ok &= store::save(&file("todos.json"), &st.todos).is_ok();
        }
        if u.own {
            ok &= store::save(&file("events.json"), &st.own).is_ok();
        }
        if u.stash {
            ok &= store::save(&file("stash.json"), &st.stash).is_ok();
        }
        if u.screen {
            ok &= store::save(&file("screen.json"), &st.screen).is_ok();
        }
        if !ok {
            // The disk may be full or busy; what is not written yet is not forgotten.
            self.unsaved = u;
            self.later(Tick::Save, 30_000);
        }
        ok
    }

    pub fn quit(&mut self) {
        self.quit = true;
    }
    fn leave(&mut self) {
        if self.waiting(Tick::ShelfSave){self.save_contents();}
        self.clean_shelf_images();
        crate::gap::listen_shake(0);
        self.unpin();
        self.leave_mode();
        self.finish_mixes();
        self.st.extra.speech.clear();
        self.st.extra.alt=None;
        self.screen_time();
        self.save();
        audio::stop_listening();
        keys::stop();
        tray::stop();
        self.screens.clear();
        if !self.run.trial && !win::signing_out() {
            taskbar::give_back(Duration::from_secs(2));
        }
    }

    // For the parts of the program that live in other files.

    pub fn link_host(&self) -> isize {
        self.host
    }
    /// Whose keyboard it was before a panel took it, or 0.
    pub fn before(&self) -> isize {
        self.before
    }
}

// Keep the Direct2D bitmap already uploaded for unchanged icons, including
// updates that only modify a tooltip. Slot ownership can change on removal.
fn sync_tray_images(icons: &mut HashMap<String, Option<std::rc::Rc<Bitmap>>>, old: &[tray::Icon], new: &[tray::Icon]) {
    for i in new.len()..old.len() { icons.remove(&format!("tray:{i}")); }
    for (i, icon) in new.iter().enumerate() {
        let key = format!("tray:{i}");
        if old.get(i).is_some_and(|prev| match (&prev.image, &icon.image) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }) && icons.contains_key(&key) { continue; }
        icons.insert(key, icon.image.as_ref().map(|p| Bitmap::new(p.w, p.h, p.bgra.clone())));
    }
}

#[test]
fn tray_tooltip_updates_reuse_bitmaps_and_remove_stale_slots() {
    let mut icon = tray::Icon::default();
    icon.image = Some(std::sync::Arc::new(os::image::Pixels { w: 1, h: 1, bgra: vec![0, 10, 20, 255] }));
    let old = [icon.clone(),tray::Icon::default()];
    let mut cache = HashMap::new();
    sync_tray_images(&mut cache, &[], &old);
    let first = cache["tray:0"].clone().unwrap();
    icon.tip = "5%".to_owned();
    sync_tray_images(&mut cache, &old, &[icon.clone()]);
    assert!(std::rc::Rc::ptr_eq(cache["tray:0"].as_ref().unwrap(), &first));
    assert!(!cache.contains_key("tray:1"));
    sync_tray_images(&mut cache, &[icon], &[tray::Icon::default()]);
    assert!(cache["tray:0"].is_none());
}

/// Keep the exact remaining time while hovering. On exit allow enough time
/// to move back to the close button even if only a few frames were left.
fn newest_notice(active: Option<&notify::Note>, incoming: &notify::Note) -> bool {
    active.is_none_or(|old| !old.external() || old.arrival() <= incoming.arrival())
}

fn toast_deadline(now: Instant, until: Instant, held: Option<Duration>, hover: bool) -> (Instant, Option<Duration>) {
    match (held, hover) {
        (None, true) if until > now => (until, Some(until - now)),
        (Some(left), false) => (now + left, None),
        _ => (until, held),
    }
}

#[test]
fn toast_pauses_until_leave_and_resumes_only_once() {
    let now = Instant::now();
    let end = now + Duration::from_secs(6);
    let (_, held) = toast_deadline(now + Duration::from_secs(4), end, None, true);
    let later = now + Duration::from_secs(120);
    assert_eq!(toast_deadline(later, end, held, true), (end, Some(Duration::from_secs(2))));
    let (resume, hold) = toast_deadline(later, end, held, false);
    assert_eq!(resume, later + Duration::from_secs(2));
    assert_eq!(toast_deadline(later, resume, hold, false), (resume, None));
    assert_eq!(toast_deadline(later, end, Some(Duration::from_millis(2)), false), (later + Duration::from_millis(2), None));
}

/// Whether Lunet should step aside for a game.
/// While already stepped aside, keep hands off as long as a native Windows shell overlay (Start
/// menu, Search, Task View) holds foreground focus so a second `Win` press closes the native menu
/// instead of opening Lunet's bar and Start menu underneath it.
// A cached top window may still be the game after Alt+Tab. An ordinary
// foreground app on this monitor wins; other monitors keep independent state.
fn screen_covered(monitor: isize, full: Option<isize>, foreground: Option<isize>, other: impl FnOnce() -> bool) -> bool {
    full == Some(monitor) || foreground != Some(monitor) && other()
}

// The foreground hook normally reacts first. Keep a faster safety net only
// while a full-screen surface can leave the taskbar unreachable.
fn coverage_interval(visible: bool, covered: bool) -> u64 {
    if !visible { 5000 } else if covered { 300 } else { 2000 }
}

#[test]
fn fullscreen_fallback_stays_responsive_without_fast_idle_polling() {
    assert!(coverage_interval(true, true) <= 350);
    assert!(coverage_interval(true, false) >= 2000);
    assert!(coverage_interval(false, true) >= coverage_interval(true, false));
}

#[test]
fn fullscreen_exit_ignores_old_top_but_respects_other_displays() {
    assert!(screen_covered(1, Some(1), Some(1), || false));
    assert!(!screen_covered(1, None, Some(1), || true));
    assert!(screen_covered(2, None, Some(1), || true));
    assert!(!screen_covered(2, Some(1), Some(1), || false));
    assert!(screen_covered(2, None, None, || true));
}

fn step_aside_game(enabled: bool, was_game: bool, covered: bool, front_is_game: bool, front_is_shell_overlay: bool) -> bool {
    enabled && (covered && front_is_game || was_game && front_is_shell_overlay)
}

fn explorer_delay(waited: Duration) -> u64 {
    match waited.as_secs() {
        0 if waited < Duration::from_millis(250) => 12,
        0..=2 => 60,
        3..=10 => 300,
        _ => 2000,
    }
}

#[test]
fn early_start_waits_only_for_explorer_and_backs_off() {
    assert_eq!(explorer_delay(Duration::ZERO), 12);
    assert_eq!(explorer_delay(Duration::from_secs(1)), 60);
    assert_eq!(explorer_delay(Duration::from_secs(3)), 300);
    assert_eq!(explorer_delay(Duration::from_secs(60)), 2000);
}

/// Start the interface and stay in it until the end.
pub fn start(run: Run) -> Result<()> {
    let _cpu = os::metrics::workers::register("ui");
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    // Animations need it for as long as the thread runs.
    let _queue =
        unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })? };
    // For dragging things onto the bar.
    unsafe { windows::Win32::System::Ole::OleInitialize(None)? };
    App::new(run)?.main_loop();
    Ok(())
}

fn active_levels(listening: bool, playing: bool, incoming: [f32; os::audio::BANDS]) -> Option<[f32; os::audio::BANDS]> {
    (listening && playing).then_some(incoming)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_toasts_prefer_newest_even_with_a_lower_id() {
        let mut active = notify::Note { id: 40, app: String::new(), aumid: "test".into(),
            title: "one".into(), body: String::new(), at: 90, fraction: 400,
            face: None, reply: None, link: None };
        let incoming = notify::Note { id: 2, fraction: 410, ..active.clone() };
        assert!(newest_notice(Some(&active), &incoming));
        assert!(!newest_notice(Some(&incoming), &active));
        active.at += 1;
        active.id = 0; // A tray balloon from another app is also external.
        assert!(!newest_notice(Some(&active), &incoming));
        active.aumid.clear();
        assert!(newest_notice(Some(&active), &incoming));
    }

    #[test]
    fn step_aside_survives_native_start_menu_until_focus_leaves() {
        // Enter game mode when a fullscreen game covers a screen.
        assert!(step_aside_game(true, false, true, true, false));
        // Native Start opens over a borderless fullscreen game (still covered) -> stay stepped aside.
        assert!(step_aside_game(true, true, true, false, true));
        // Native Start opens after an exclusive fullscreen game minimizes (not covered) -> stay stepped aside.
        assert!(step_aside_game(true, true, false, false, true));
        // Focus leaves native Start for the desktop or a regular app -> exit game mode.
        assert!(!step_aside_game(true, true, false, false, false));
        assert!(!step_aside_game(true, true, true, false, false));
        // Native Start opened outside a game (or over a non-game fullscreen video) -> never enter game mode.
        assert!(!step_aside_game(true, false, false, false, true));
        assert!(!step_aside_game(true, false, true, false, true));
        // Disabling the setting exits game mode immediately even while native Start is open.
        assert!(!step_aside_game(false, true, true, true, false));
        assert!(!step_aside_game(false, true, true, false, true));
    }
    #[test]
    fn stale_levels_after_pause_are_ignored() {
        let live = [0.7, 0.5, 0.9, 0.4, 0.6];
        assert_eq!(active_levels(true, true, live), Some(live));
        assert_eq!(active_levels(false, false, live), None);
        assert_eq!(active_levels(true, false, live), None);
        assert_eq!(active_levels(false, true, live), None);
    }
    fn bat(percent: u8, charging: bool, plugged: bool, saver: bool, minutes: Option<u32>) -> power::Battery {
        power::Battery { percent, charging, plugged, saver, minutes }
    }

    #[test]
    fn power_source_changed_tracks_ac_saver_and_presence() {
        let dc = Some(bat(80, false, false, false, Some(240)));
        let ac = Some(bat(80, false, true, false, Some(240)));
        assert!(power_source_changed(dc, ac));
        assert!(power_source_changed(ac, dc));

        let dc_saver = Some(bat(80, false, false, true, Some(240)));
        assert!(power_source_changed(dc, dc_saver));
        assert!(power_source_changed(dc_saver, dc));

        assert!(power_source_changed(None, dc));
        assert!(power_source_changed(dc, None));
    }

    #[test]
    fn power_source_changed_ignores_level_charging_or_none() {
        let base = Some(bat(80, false, false, false, Some(240)));
        assert!(!power_source_changed(base, Some(bat(79, false, false, false, Some(240)))));
        assert!(!power_source_changed(base, Some(bat(80, false, false, false, Some(230)))));
        assert!(!power_source_changed(base, Some(bat(80, true, false, false, Some(240)))));
        assert!(!power_source_changed(base, Some(bat(81, true, false, false, None))));
        assert!(!power_source_changed(None, None));
    }
}
