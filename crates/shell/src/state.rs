//! Everything the interface can show, and everything it can ask for.
use lunet_compose::Bitmap;
use lunet_core::agents::{Agent, Phase};
use lunet_core::color::{Color, Palette};
use lunet_core::config::{Agents, AppsOn, Config, Island};
use lunet_core::date::{minutes, Date};
use lunet_core::edit::TextBox;
use lunet_core::feeds::{Town, Weather};
use lunet_core::ics::Event;
use lunet_core::release::{Release, Version};
use lunet_core::stash::{Sort, Stash};
use lunet_core::store::{OwnEvent, ScreenTime, Todo};
use lunet_core::tasks::Task;
use lunet_core::usage::Plan;
use lunet_platform as os;
use lunet_platform::image::Pixels;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Something that can be shown in a piece of glass.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Deck(crate::views::deck::Deck),
    Player,
    Island(Island),
    Home,
    Start,
    Code,
    /// What was copied, to choose from.
    Clips,
    /// The screenshot that was just taken.
    Shot,
    /// A new version, and what is new in it.
    Update,
    Switcher,
    Quick(Quick),
    Widget(Island),
    Weather,
    /// The windows of one app.
    Windows(String),
    /// One of them, taken from there by the pointer.
    Carried(isize),
    Menu(Menu),
    Tip(String),
    Settings(Page),
    Welcome(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    Main,
    Brightness,
    Tray,
    Wifi,
    Bluetooth,
    Sound,
    Power,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Menu {
    Shelf(Option<String>),
    Codex,
    App(String),
    StartApp(String),
    FolderTile(usize),
    FavoriteTile(usize),
    /// Asks first: many uninstallers do not.
    Uninstall(String),
    File(String),
    Bar,
    /// Scene picker opened from Settings, without the taskbar context menu.
    SettingsBackdrop(usize),
    Widgets,
    Modes,
    Power,
    /// The languages to choose from.
    Language,
    Currency,
    NoticeSounds,
    Stash(u64),
    /// A program that may have nothing but its icon in the notification area.
    Tray(Option<u32>, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    Look,
    Background,
    Bar,
    Apps,
    Tray,
    Player,
    Home,
    Search,
    Alerts,
    Keys,
    Ai,
    Feeds,
    Privacy,
    About,
}
impl Page {
    pub const ALL: [Page; 15] = [
        Page::General, Page::Look, Page::Background, Page::Bar, Page::Apps, Page::Tray, Page::Search, Page::Player,
        Page::Home, Page::Alerts, Page::Keys, Page::Ai, Page::Feeds, Page::Privacy, Page::About,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Stash,
    Todo,
    Notes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    MixName, WordFrom, WordTo, Daily(usize),
    ToolName, Reply, Workspace, Group(usize),
    Search,
    SettingsQuery,
    FolderName,
    Todo,
    Agenda,
    Timer,
    WifiPassword,
    Town,
    Github,
    Calendar,
    /// A file or address with limits.
    Limits,
    Name,
    CodexColor,
    Font,
    Filter,
    /// The search in what was copied.
    Clips,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Slide {
    Width,
    Shape(lunet_core::tools::Param),
    Volume,
    Brightness(isize),
    Preset(isize, usize, bool),
    App(String),
    Seek,
    Tint,
    StripChannel(usize, usize),
    StripRadius(usize),
    IconSize,
    PreviewSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
}

/// A change to the settings.
pub type Change = Rc<dyn Fn(&mut Config)>;

/// Which programs of Claude tell its limits. Claude Code has to be connected; the app is read as well then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Claude {
    Off,
    App,
    Code,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhoneSection { Messages, Calls, Photos, Files, Apps }

/// What happens when something is clicked.
#[derive(Clone)]
pub enum Act {
    Tool(crate::tools::Action),
    FindSetting(Page, f32, String),
    ClearSettingsQuery,
    TransferSettings(crate::profiles::Task),
    ImportBackground,
    ExportBackground,
    PreviewBackground,
    UndoBackground,
    StartAll(bool),
    StartFolder(usize),
    OpenFavorite(usize),
    FavoriteSlot(usize),
    UnfavoriteDrop,
    FavoriteFolder(usize),
    ToggleRecent,
    FolderPage(usize),
    MoveTile(usize,usize),
    RemoveTile(usize),
    RestoreTile,
    StartSystem(Option<Island>, usize),
    EditFolder(usize),
    CancelFolder,
    None,
    Open(What),
    Toggle(What),
    Close,
    CloseSettings,
    CloseMenu,
    App(String),
    Windows(String),
    Launch(String),
    Phone(PhoneSection),
    Admin(String),
    NewWindow(String),
    Pin(String),
    Unpin(String),
    StartPin(String, bool),
    Uninstall(String),
    HideApp(String),
    ChooseIcon(String),
    ChooseSpaceApp,
    CodexColor(String),
    ResetIcon(String),
    CloseApp(String),
    EndTask(String),
    EndProcess(u32),
    Window(isize),
    ShowDesktop,
    CloseWindow(isize),
    SwitchPage(usize),
    Media(os::media::Cmd),
    Timer(i64),
    Focus,
    TimerPause,
    TimerStop,
    Tab(Tab),
    /// Copy it and put it where the user was writing.
    Paste(u64),
    AddFiles,
    ShotStack(u64),
    ToggleShots(u64),
    StashCopy(u64),
    StashPin(u64),
    StashDelete(u64),
    StashClear,
    Sort(Sort),
    /// Draw on a picture.
    Edit(String),
    TodoDone(usize),
    TodoDelete(usize),
    NoteOpen(u32, i64),
    /// Show a thread of T3 Code.
    Agent(String),
    NoteDismiss(u32),
    NotesClear,
    NoticeSound(lunet_core::config::NoticeSound),
    ToggleWindowsBanners,
    CopyCode,
    Day(Date),
    Month,
    EventDelete(usize),
    Field(Field),
    Submit(Field),
    Slide(Slide),
    Result(usize),
    Session(Session),
    Wifi(bool),
    RefreshWifi,
    WifiAuto(String,bool),
    Bluetooth(bool),
    Connect(String, bool),
    Disconnect,
    Output(String),
    Mixer,
    BrightnessPreset(isize, usize, bool),
    Mute,
    MuteApp(String, bool),
    Mode(os::power::Mode),
    Plan(u128),
    Saver(u128, os::power::Saving),
    ToggleSaver(u128),
    TrayGroup(String),
    Tray(usize),
    TrayMenu(usize),
    Wallpaper(String),
    ScreenDay(i64),
    RefreshLimits,
    LimitDetails(String),
    SwitchLayout,
    NightLight,
    Url(String),
    Reveal(String),
    Copy(String),
    Town(Town),
    Set(Change),
    Autostart(crate::install::startup::Startup),
    Claude(Claude),
    /// Ask for a new version now.
    LookForUpdate,
    Update,
    ColorPicker,
    Quit,
    RestartExplorer,
}

#[derive(Clone, Debug, PartialEq)]
pub enum IconRef {
    Glyph(char),
    App(String),
    File(String),
}

#[derive(Clone)]
pub struct Hit {
    pub title: String,
    pub sub: String,
    pub icon: IconRef,
    pub act: Act,
    pub kind: &'static str,
    /// Further things to do: glyph, name, action.
    pub more: Vec<(char, &'static str, Act)>,
    pub score: i32,
}

#[derive(Clone, Debug)]
pub struct Timer {
    pub total: i64,
    pub ends: Instant,
    pub paused: Option<Duration>,
    pub focus: bool,
}
impl Timer {
    pub fn left(&self) -> Duration {
        self.paused.unwrap_or_else(|| self.ends.saturating_duration_since(Instant::now()))
    }
}

/// A temporary notice to the right of the clock.
#[derive(Clone, Debug)]
pub struct Toast {
    pub note: os::notify::Note,
    pub until: Instant,
    /// Where a click leads.
    pub to: To,
}
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    /// Whoever sent it.
    Sender,
    /// A thread of T3 Code.
    Thread(String),
    Digest,
    Update,
}

/// What is known about new versions.
#[derive(Clone, Debug, Default)]
pub struct Update {
    /// The newest one, which may be the one that is running.
    pub release: Option<Release>,
    pub stage: Stage,
    /// When GitHub answered last, in local time.
    pub looked: Option<i64>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Stage {
    #[default]
    Rest,
    Looking,
    Fetching(f32),
    /// In place; this copy is about to end.
    Ready,
    Failed(String),
}
impl Update {
    /// A version newer than this one.
    pub fn newer(&self) -> Option<&Release> {
        self.release.as_ref().filter(|r| r.version > Version::own())
    }
    pub fn busy(&self) -> bool {
        matches!(self.stage, Stage::Fetching(_) | Stage::Ready)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub digits: String,
    pub from: String,
    pub copied: bool,
    pub until: Instant,
}

/// A screenshot the pill has on offer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub id: u64,
    pub until: Instant,
    /// Its picture is still on the way there.
    pub away: bool,
}

/// What the pill is showing while closed; the first that applies.
#[derive(Clone, Debug, PartialEq)]
pub enum Pill {
    /// Agents that wait or work, when there is nothing else to tell.
    Agents,
    Volume,
    Shot,
    Timer,
    Media,
    /// When it starts, and its title.
    Next(i64, String),
    Idle,
}

pub struct State {
    pub extra:crate::tools::Runtime,
    pub cfg: Config,
    pub look: os::util::SystemLook,
    pub pal: Palette,
    /// Taken from the wallpaper.
    pub accent: Color,
    /// Local time in seconds.
    pub now: i64,
    pub user: String,

    pub apps: Vec<os::apps::App>,
    pub wins: Vec<os::wins::Win>,
    /// Window → app id.
    pub owner: HashMap<isize, String>,
    pub names: HashMap<String, String>,
    pub active: isize,
    pub attention: HashSet<isize>,
    /// Native progress is scoped to a window and its owning process; Windows
    /// can recycle a handle while the program is closing.
    pub transfers: HashMap<isize, (u32, os::tray::Progress)>,
    pub tasks: Vec<Task>,
    pub order: Vec<String>,
    pub taskbar_pins: Vec<String>,
    /// The same pins as Windows keeps them.
    pub shortcuts: Vec<lunet_core::tasks::Shortcut>,
    // D2D bitmaps own device resources. Release them while the UI apartment
    // is still alive, along with State, never in a TLS destructor.
    logos: [std::cell::OnceCell<Rc<Bitmap>>; 2],
    own_links: Vec<String>,
    pub icons: RefCell<HashMap<String, Option<Rc<Bitmap>>>>,
    pub wanted: RefCell<HashSet<String>>,

    pub track: Option<os::media::Track>,
    pub players: Vec<os::media::Player>,
    pub cover: Option<(Arc<Pixels>, Rc<Bitmap>, Option<Color>)>,
    pub levels: [f32; os::audio::BANDS],
    pub sound: os::audio::Sound,
    pub mixer: bool,
    pub net: os::net::Net,
    pub battery: Option<os::power::Battery>,
    pub screens: Vec<os::power::Screen>,
    pub armoury: Option<os::power::Armoury>,
    pub mode: Option<os::power::Mode>,
    pub saver: Option<os::power::Saver>,
    pub plans: Vec<os::power::Plan>,
    pub in_use: os::privacy::InUse,

    pub stats: os::stats::Stats,
    pub cpu: VecDeque<f32>,
    pub ram_history: VecDeque<f32>,
    pub traffic: VecDeque<(f32, f32)>,
    pub top: Vec<os::stats::Process>,

    pub notes: Vec<os::notify::Note>,
    pub notes_denied: bool,
    /// A per-Windows-account choice, never imported from another PC.
    pub windows_banners_hidden: bool,
    pub toast: Option<Toast>,
    pub toast_pause: Option<Duration>,
    /// The threads of T3 Code, once they are known.
    pub agents: Option<Vec<Agent>>,
    pub code: Option<Code>,
    pub shot: Option<Shot>,
    pub volume_until: Option<Instant>,
    pub tray: Vec<os::tray::Icon>,

    pub weather: Option<Weather>,
    pub towns: Vec<Town>,
    pub events: Vec<Event>,
    pub own: Vec<OwnEvent>,
    pub todos: Vec<Todo>,
    pub marked: Vec<u64>,
    pub mark_anchor: Option<u64>,
    pub stash: Stash,
    pub screen: ScreenTime,
    pub accounts: Vec<Plan>,
    pub codex_done: Option<i64>,
    pub input_code:String,
    pub night_light:Option<bool>,
    pub limit_samples:Vec<(i64,i64,i64,f32)>,
    pub codex_today:i64,
    pub codex_desktop: bool,
    pub codex_jobs: usize,
    pub expanded_limit: Option<String>,
    pub lifetime: crate::jobs::Lifetime,
    pub found: crate::jobs::Found,
    pub github: Vec<(Date, u8, u32)>,
    pub update: Update,
    pub wallpaper: Option<Rc<Bitmap>>,
    pub wallpapers: Vec<String>,
    pub submenu_left: bool,
    pub start_all: bool,
    pub start_system: Option<Island>,
    pub preview_background: Option<crate::translucent::Profile>,
    pub previous_background: Option<crate::translucent::Profile>,
    pub transfer: crate::profiles::Transfer,
    pub linked_phone: Option<crate::jobs::LinkedPhone>,
    pub disk_page: usize,
    pub recent_files: Vec<(String,String)>,
    pub recent_expanded: bool,
    pub from_favorites: bool,
    pub folder_page: usize,
    pub drag_at: (f32,f32),
    pub start_folder: Option<usize>,
    pub editing_folder: Option<usize>,
    pub minimized_settings: Option<(Page,f32)>,
    pub settings_scroll: f32,
    /// Monitor and top-left of the sheet in monitor-local Windows DIPs.
    pub settings_origin: Option<(isize, f32, f32)>,
    pub setting_hit: Option<(f32, String)>,
    pub tray_group: Option<String>,
    pub quick_drag: Option<(String,f32,f32)>,
    pub drag_favorite: bool,
    pub favorite_target: Option<usize>,
    pub tile_target: Option<usize>,
    pub moving_tile: Option<usize>,
    pub moving_app: Option<String>,
    pub timer: Option<Timer>,

    // The interface itself.
    pub tab: Tab,
    pub day: Date,
    pub month: bool,
    pub drafts: BTreeMap<Field, TextBox>,
    pub field: Option<Field>,
    pub results: Vec<Hit>,
    /// What the list of copied things shows, and which part of them.
    pub clips: Vec<u64>,
    pub open_shots: HashSet<u64>,
    pub shot_children: HashMap<u64,(u64,bool)>,
    pub shot_roots: HashSet<u64>,
    pub sort: Sort,
    /// Which of them, in search, in that list and in the switcher.
    pub selected: usize,
    pub screen_day: i64,
    pub wifi_ask: Option<String>,
    pub switch: Vec<isize>,
    pub monitor: isize,
    /// The main one of the screens with a bar.
    pub main: isize,
    pub claude_ready: bool,
    pub autostart: crate::install::startup::Startup,
}

impl State {
    pub fn obsidian(&self) -> bool {
        self.cfg.bar.obsidian && self.pal.dark
    }

    pub fn strip_tint(&self, b: lunet_core::config::Strip, sample: Option<Color>) -> Color {
        use lunet_core::config::StripStyle::*;
        let p = self.glass_palette(true);
        let bg = p.solid;
        b.resolve(match b.style {
            Adaptive if self.obsidian() => sample.unwrap_or(bg),
            Adaptive => p.tint.0.mix(p.tint.1, 0.5),
            Clear => bg.alpha(0.0),
            Opaque => bg,
            Blur => bg.alpha(0.19),
            Acrylic => bg.mix(self.pal.accent, 0.09).alpha(0.69),
            Accent => bg.mix(self.pal.accent, 0.64),
        })
    }

    pub fn strip_rgba(&self, n: usize) -> [u8; 4] {
        let b = self.cfg.bar.backgrounds[n];
        b.color.unwrap_or_else(|| {
            let t = self.strip_tint(b, None);
            [t.r, t.g, t.b, t.a].map(|v| (v * 255.0).round() as u8)
        })
    }

    pub fn surface_palette(&self, what: &What) -> Palette {
        if matches!(what, What::Settings(_)) { self.pal } else { self.glass_palette(false) }
    }

    /// Use an opaque strip and a separate, slightly brighter shade for popovers.
    /// App artwork, hover colours and the standard light theme are independent.
    pub fn glass_palette(&self, strip: bool) -> Palette {
        let mut p = self.pal;
        if self.obsidian() {
            let bg = lunet_core::color::rgb(if strip { 0x050505 } else { 0x141414 });
            p.solid = bg;
            p.tint = if strip { (bg, bg) } else { (bg.alpha(0.96), bg.alpha(0.98)) };
            p.rim = Color::WHITE.alpha(if strip { 0.17 } else { 0.20 });
        }
        p
    }

    pub fn new(cfg: Config, look: os::util::SystemLook) -> State {
        let accent = lunet_core::color::rgb(0x7aa2f7);
        let now = os::util::local_now();
        State {
            extra:Default::default(),
            pal: Palette::new(true, accent, cfg.look.tint),
            cfg,
            look,
            accent,
            now,
            user: String::new(),
            apps: vec![],
            wins: vec![],
            owner: Default::default(),
            names: Default::default(),
            active: 0,
            attention: Default::default(),
            transfers: Default::default(),
            agents: None,
            tasks: vec![],
            order: vec![],
            taskbar_pins: vec![],
            shortcuts: vec![],
            logos: Default::default(),
            own_links: Vec::new(),
            icons: Default::default(),
            wanted: Default::default(),
            track: None,
            players: vec![],
            cover: None,
            levels: Default::default(),
            sound: Default::default(),
            mixer: false,
            net: Default::default(),
            battery: None,
            screens: vec![],
            armoury: None,
            mode: None,
            saver: None,
            plans: vec![],
            in_use: Default::default(),
            stats: Default::default(),
            cpu: Default::default(),
            ram_history: Default::default(),
            traffic: Default::default(),
            top: vec![],
            notes: vec![],
            notes_denied: false,
            windows_banners_hidden: false,
            toast: None,
            toast_pause: None,
            code: None,
            shot: None,
            volume_until: None,
            tray: vec![],
            weather: None,
            towns: vec![],
            events: vec![],
            own: vec![],
            todos: vec![],
            stash: Default::default(),
            screen: Default::default(),
            accounts: vec![],
            codex_done: None,
            input_code:String::new(), night_light:None,
            limit_samples:Vec::new(),
            codex_today:0,
            codex_desktop: false,
            codex_jobs: 0,
            expanded_limit: None,
            lifetime: Default::default(),
            found: Default::default(),
            github: vec![],
            update: Update::default(),
            wallpaper: None,
            wallpapers: vec![],
            submenu_left: false,
            start_all: false,
            marked: vec![],
            mark_anchor: None,
            start_system: None,
            preview_background: None,
            previous_background: None,
            transfer: Default::default(),
            linked_phone: None,
            disk_page: 0,
            recent_files: vec![],
            recent_expanded: false,
            from_favorites: false,
            folder_page: 0,
            drag_at: (0.0,0.0),
            start_folder: None,
            editing_folder: None,
            minimized_settings: None,
            settings_scroll: 0.,
            settings_origin: None,
            setting_hit: None,
            tray_group: None,
            quick_drag: None,
            drag_favorite: false,
            favorite_target: None,
            tile_target: None,
            moving_tile: None,
            moving_app: None,
            timer: None,
            tab: Tab::Stash,
            day: Date::of(now),
            month: false,
            drafts: Default::default(),
            field: None,
            results: vec![],
            clips: vec![],
            open_shots: HashSet::new(),
            shot_children: HashMap::new(),
            shot_roots: HashSet::new(),
            sort: Sort::All,
            selected: 0,
            screen_day: 0,
            wifi_ask: None,
            switch: vec![],
            monitor: 0,
            main: 0,
            claude_ready: false,
            autostart: Default::default(),
        }
    }
    pub fn today(&self) -> Date {
        Date::of(self.now)
    }
    pub fn h24(&self) -> bool {
        use lunet_core::config::Clock;
        match self.cfg.general.clock {
            Clock::Auto => self.look.h24,
            Clock::H24 => true,
            Clock::H12 => false,
        }
    }
    pub fn clock(&self, minutes: i64) -> String {
        lunet_core::date::clock(minutes, self.h24())
    }
    pub fn draft(&self, f: Field) -> &str {
        self.drafts.get(&f).map_or("", |t| t.text.as_str())
    }
    /// Which of the listed clips to begin with: the one copied last. Those kept for good stand above
    /// it. In a search the best is always the first.
    pub fn newest(&self) -> usize {
        let kept = |id: &u64| self.stash.get(*id).is_some_and(|i| i.pinned);
        self.clips.iter().position(|id| !kept(id)).filter(|_| self.draft(Field::Clips).trim().is_empty()).unwrap_or(0)
    }
    /// Identify only links pointing at this binary. Other installations,
    /// user-selected replacement icons and unrelated apps keep their artwork.
    pub fn index_own_links(&mut self) {
        self.own_links.clear();
        let Ok(path) = std::env::current_exe() else { return };
        let path = path.to_string_lossy();
        let target = path.trim_start_matches(r"\\?\");
        for app in &self.apps {
            if !app.id.is_empty() && app.target.trim_start_matches(r"\\?\").eq_ignore_ascii_case(target) {
                self.own_links.push(app.id.clone());
            }
        }
        self.own_links.push(target.to_owned());
    }

    pub fn mark(&self, dark: bool) -> Rc<Bitmap> {
        self.logos[usize::from(dark)].get_or_init(|| crate::ui::lunet_mark(dark)).clone()
    }
    /// The picture for an app or file, or nothing yet; a missing one is asked for.
    pub fn icon(&self, key: &str) -> Option<Rc<Bitmap>> {
        if self.own_links.iter().any(|s| s == key) { return Some(self.mark(self.pal.dark)); }
        let icons = self.icons.borrow();
        match icons.get(key) {
            Some(i) => {
                if let Some(bitmap) = i { bitmap.last_used.set(std::time::Instant::now()); }
                i.clone()
            },
            None => {
                self.wanted.borrow_mut().insert(key.to_string());
                None
            }
        }
    }
    /// The app behind a notification. Some programs send theirs under a name of their own.
    pub fn sender(&self, n: &os::notify::Note) -> String {
        let (id, name) = (&n.aumid, &n.app);
        let under = |a: &str| id.strip_prefix(a).is_some_and(|r| r.starts_with('.'));
        let app = self.apps.iter().find(|a| a.id.eq_ignore_ascii_case(id)).or_else(|| self.apps.iter().filter(|a| under(&a.id)).max_by_key(|a| a.id.len()));
        app.or_else(|| self.apps.iter().find(|a| !name.is_empty() && a.name == *name)).map_or(id, |a| &a.id).clone()
    }
    // Do not key an app by its window title or a temporary process ID.
    // Packaged programs often share an executable and have versioned paths.
    pub fn space_key<'a>(&self, w: &'a os::wins::Win) -> Option<&'a str> {
        if w.pid == std::process::id() { return None; }
        let exe = w.exe.strip_prefix(r"\\?\").unwrap_or(&w.exe);
        let pinned_path = !exe.is_empty() && self.cfg.bar.fill_apps.list().iter().any(|k| k.eq_ignore_ascii_case(exe));
        let key = if w.aumid.contains('!') && !pinned_path { w.aumid.as_str() } else { exe };
        (!key.is_empty()).then_some(key)
    }

    pub fn space_name(&self, w: &os::wins::Win, key: &str) -> String {
        // The Codex Store package currently ships an executable named ChatGPT.exe.
        if crate::views::bar::codex_window(self, w) { return "Codex".to_string(); }
        let name = self.owner.get(&w.hwnd).map(|id| self.app_name(id)).unwrap_or_default();
        if !name.trim().is_empty() { name } else { os::util::file_stem(key) }
    }

    pub fn space_target(&self, monitor: isize, app: Option<&str>) -> Option<(String, String)> {
        if self.cfg.bar.continuous { return None; }
        let windows = || self.wins.iter().filter(|w| self.space_key(w).is_some());
        let w = if let Some(id) = app {
            windows().find(|w| self.owner.get(&w.hwnd).is_some_and(|k| k == id))?
        } else {
            let mut local = windows().filter(|w| w.monitor == monitor && !w.minimized);
            local.clone().find(|w| w.hwnd == self.active).or_else(|| local.next())?
        };
        let key = self.space_key(w)?;
        Some((key.into(), self.space_name(w, key)))
    }

    pub fn space_choices(&self) -> Vec<(String, String)> {
        let mut choices: Vec<(String, String)> = vec![];
        for w in &self.wins {
            let Some(key) = self.space_key(w) else { continue };
            if !choices.iter().any(|(k, _)| k.eq_ignore_ascii_case(key)) {
                choices.push((key.into(), self.space_name(w, key)));
            }
        }
        for key in self.cfg.bar.fill_apps.list() {
            if !choices.iter().any(|(k, _)| k.eq_ignore_ascii_case(key)) {
                let name = self.app(key).map(|a| a.name.clone()).unwrap_or_else(|| {
                    if let Some((package, _)) = key.split_once('!').filter(|_| !key.contains('\\')) {
                        package.split('_').next().unwrap_or(package).rsplit('.').next().unwrap_or(package).to_string()
                    } else { os::util::file_stem(key) }
                });
                let name = if crate::views::bar::codex_package(key) { "Codex".into() } else { name };
                choices.push((key.clone(), name));
            }
        }
        choices.sort_by_cached_key(|(k, name)| (name.to_lowercase(), k.to_lowercase()));
        choices
    }

    pub fn app_name(&self, id: &str) -> String {
        if let Some(a) = self.app(id) {
            return a.name.clone();
        }
        self.names.get(id).cloned().unwrap_or_else(|| os::util::file_stem(id))
    }
    pub fn app(&self, id: &str) -> Option<&os::apps::App> {
        self.apps.iter().find(|a| a.id == id)
    }
    pub fn pins(&self) -> &[String] {
        self.cfg.bar.pins.as_deref().unwrap_or(&self.taskbar_pins)
    }
    /// Whether the bar of a screen leaves out what is on the others.
    fn own_only(&self, monitor: isize) -> bool {
        let b = &self.cfg.bar;
        b.all_screens && (b.apps_on == AppsOn::Own || b.apps_on == AppsOn::MainAndOwn && monitor != self.main)
    }
    pub fn playback_progress(&self, owner:&str) -> bool {
        let lower=owner.to_ascii_lowercase();
        if ["spotify","streamtube","stream tube","spotifast"].iter().any(|s|lower.contains(s)){return true}
        self.track.as_ref().is_some_and(|t| lunet_core::tasks::media_owner(&t.app,self.wins.iter().filter_map(|w|Some((self.owner.get(&w.hwnd)?.as_str(),w.aumid.as_str(),w.exe.as_str()))))==Some(owner))
    }
    pub fn transfer(&self, task: &Task) -> Option<os::tray::Progress> {
        if !self.cfg.bar.task_progress || self.transfers.is_empty() || self.cfg.tools.progress_hidden.contains(&task.id) { return None; }
        task.windows.iter().filter_map(|h| {
            if self.owner.get(h).is_some_and(|id|self.cfg.tools.progress_hidden.contains(id)) { return None; }
            let &(pid, p) = self.transfers.get(h)?; if self.playback_progress(&task.id){return None}
            self.wins.iter().any(|w| w.hwnd == *h && w.pid == pid).then_some(p)
        }).max_by_key(|p| p.priority())
    }

    /// The app buttons of one screen.
    pub fn tasks_on(&self, monitor: isize, codex_shortcut: bool) -> Vec<Task> {
        let mut tasks = if self.own_only(monitor) {
            lunet_core::tasks::only(&self.tasks, monitor == self.main, |h| self.wins.iter().any(|w| w.hwnd == h && w.monitor == monitor))
        } else {
            self.tasks.clone()
        };
        // Suppress only the duplicate button, never the underlying app or pin.
        if codex_shortcut {
            tasks.retain(|t| !crate::views::bar::codex_button(self, t));
        }
        if self.on(lunet_core::tools::Feature::Groups) && !self.cfg.tools.groups.is_empty() {
            self.cfg.tools.grouped(tasks)
        } else {
            tasks
        }
    }
    pub fn shown_apps(&self, ctx: crate::ui::Ctx, count: usize) -> usize {
        if self.on(lunet_core::tools::Feature::Pages) && ctx.apps > 0 {
            let row = self.page_index(ctx.monitor, count.div_ceil(ctx.apps));
            lunet_core::tools::page_range(count, ctx.apps, row).len()
        } else {
            count.min(ctx.apps)
        }
    }
    /// Reserve the last visible slot for a focused app from the overflow.
    /// This only changes the display order, never the saved pins.
    pub fn bar_tasks(&self, ctx: crate::ui::Ctx) -> Vec<Task> {
        let visible = ctx.apps;
        let mut list = self.tasks_on(ctx.monitor, ctx.codex_shortcut);
        if self.on(lunet_core::tools::Feature::Pages) && visible > 0 && visible < list.len() {
            let row = self.page_index(ctx.monitor, list.len().div_ceil(visible));
            lunet_core::tools::page(&mut list, visible, row);
        } else if visible > 0 && visible < list.len() && self.active != 0 {
            if let Some(i) = list[visible..].iter().position(|t| t.windows.contains(&self.active)) {
                list[visible - 1..=visible + i].rotate_right(1);
            }
        }
        list
    }
    /// The windows an app button of that screen stands for, front to back. If they are all elsewhere, those.
    pub fn windows_on(&self, id: &str, monitor: isize) -> Vec<&os::wins::Win> {
        let all: Vec<_> = self.wins.iter().filter(|w| self.owner.get(&w.hwnd).is_some_and(|o| o == id)).collect();
        let own: Vec<_> = all.iter().copied().filter(|w| w.monitor == monitor).collect();
        if own.is_empty() || !self.own_only(monitor) {
            all
        } else {
            own
        }
    }
    pub fn status_toast(&self) -> Option<&Toast> {
        if self.private_mode(){return None}
        self.toast.as_ref().filter(|t| self.toast_pause.is_some() || t.until > Instant::now())
    }
    pub fn status_code(&self) -> Option<&Code> {
        if self.private_mode(){return None}
        self.code.as_ref().filter(|c| c.until > Instant::now() && self.status_toast().is_none())
    }
    pub fn pill(&self) -> Pill {
        let now = Instant::now();
        if self.volume_until.is_some_and(|t| t > now) {
            Pill::Volume
        } else if !self.private_mode()&&self.shot.is_some_and(|s| s.until > now) {
            Pill::Shot
        } else if self.timer.is_some() {
            Pill::Timer
        } else if self.track.as_ref().is_some_and(|t| t.playing) {
            Pill::Media
        } else if let Some((start, title)) = self.next_event().filter(|_|!self.private_mode()) {
            Pill::Next(start, title.into())
        } else if !self.private_mode()&&!self.busy_agents().is_empty() {
            Pill::Agents
        } else if self.track.is_some() {
            Pill::Media
        } else {
            Pill::Idle
        }
    }
    /// T3 Code, if it is installed.
    pub fn t3(&self) -> Option<&os::apps::App> {
        self.apps.iter().find(|a| a.name.starts_with("T3 Code"))
    }
    /// The agents that wait for the user, or else those at work, if that is of interest.
    pub fn busy_agents(&self) -> Vec<&Agent> {
        let all = || self.agents.iter().flatten();
        let waiting: Vec<_> = all().filter(|a| a.phase.waits()).collect();
        if waiting.is_empty() && self.cfg.alerts.agents == Agents::All {
            all().filter(|a| a.phase == Phase::Working).collect()
        } else {
            waiting
        }
    }
    /// Does a program want the user?
    pub fn alert(&self, t: &Task) -> bool {
        t.windows.iter().any(|w| self.attention.contains(w)) || !t.windows.is_empty() && self.t3().is_some_and(|a| a.id == t.id) && self.agents.iter().flatten().any(|a| a.phase.waits())
    }
    /// The first event starting within the hour, own ones included.
    fn next_event(&self) -> Option<(i64, &str)> {
        let events = self.events.iter().filter(|e| !e.all_day).map(|e| (e.start, e.title.as_str()));
        // Without a time they are kept at midnight.
        let own = self.own.iter().filter(|e| minutes(e.start) != 0).map(|e| (e.start, e.title.as_str()));
        events.chain(own).filter(|e| (self.now - 300..=self.now + 3600).contains(&e.0)).min_by_key(|e| e.0)
    }
    /// Events of one day, own ones included, in order: start, end, title, place, index of an own event.
    pub fn agenda(&self, day: Date) -> Vec<(i64, i64, String, String, Option<usize>)> {
        if self.private_mode() {return Vec::new()}
        let (a, b) = (day.at(0), day.add(1).at(0));
        let mut v: Vec<_> = self
            .events
            .iter()
            .filter(|e| e.start < b && e.end.max(e.start + 1) > a)
            .map(|e| (if e.all_day { a } else { e.start }, if e.all_day { b } else { e.end }, e.title.clone(), e.place.clone(), None))
            .collect();
        v.extend(self.own.iter().enumerate().filter(|(_, e)| e.start >= a && e.start < b).map(|(i, e)| (e.start, e.start, e.title.clone(), String::new(), Some(i))));
        v.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.cmp(&b.2)));
        v
    }
    /// Resolve once per sender, never per window. A folder inherits each member's
    /// notices once. Titles and message bodies must not participate in matching.
    pub fn badge_counts(&self, tasks: &[Task]) -> Vec<usize> {
        let mut counts = vec![0; tasks.len()];
        if self.private_mode() || self.notes_denied || !self.cfg.reads_notifications()
            || self.cfg.alerts.badges == lunet_core::config::AppBadges::Off || tasks.is_empty() {
            return counts;
        }
        let mut cached = std::collections::HashMap::new();
        for note in &self.notes {
            if self.cfg.alerts.muted.iter().any(|id| id.eq_ignore_ascii_case(&note.aumid)) { continue; }
            let index = cached.entry((note.aumid.as_str(), note.app.as_str())).or_insert_with(|| {
                let sender = self.sender(note);
                let known = |s: &str| !s.is_empty() && (s.eq_ignore_ascii_case(&sender) || s.eq_ignore_ascii_case(&note.aumid));
                let direct = |t: &Task| known(&t.id) || self.group(&t.id).is_some_and(|i|
                    self.cfg.tools.groups[i].members.iter().any(|m| known(m)));
                if let Some(i) = tasks.iter().position(direct) { return Some(i); }
                let owner = self.wins.iter().find(|w| known(&w.aumid) || known(&w.exe));
                if let Some(w) = owner {
                    if let Some(i) = tasks.iter().position(|t| t.windows.contains(&w.hwnd)) { return Some(i); }
                }
                if note.app.is_empty() { return None; }
                let named = |id: &str| self.app_name(id).eq_ignore_ascii_case(&note.app);
                let mut matches = tasks.iter().enumerate().filter(|(_, t)|
                    named(&t.id) || self.group(&t.id).is_some_and(|i| self.cfg.tools.groups[i].members.iter().any(|m| named(m))));
                let (i, _) = matches.next()?;
                matches.next().is_none().then_some(i)
            });
            if let Some(i) = *index { counts[i] += 1; }
        }
        counts
    }
    pub fn unread(&self) -> usize {
        self.notes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grouped_badges_attribute_each_note_once_and_respect_privacy() {
        use lunet_core::config::AppBadges;
        use lunet_core::tools::{Feature, Group};
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.cfg.home.notifications = true;
        st.notes_denied = false;
        st.cfg.alerts.badges = AppBadges::Count;
        st.cfg.tools.enable(Feature::Groups, true);
        st.cfg.tools.groups.push(Group { name: "Chat".into(), members: vec!["Alpha".into(), "Beta".into()] });
        let task = |id:&str| Task { id: id.into(), windows: vec![], pinned: true };
        let tasks = [task("Alpha"),task("Game")];
        for (id, app) in ["Alpha", "beta", "beta", "Game", "Other"].into_iter().enumerate() {
            st.notes.push(os::notify::Note { fraction: 0, id: id as u32+1, aumid: app.into(), app: app.into(), at: 42,
                title: "Game".into(), body: "Alpha".into(), reply: None, face: None, link: None });
        }
        assert_eq!(st.badge_counts(&tasks), [3,1]);
        st.cfg.alerts.muted.push("Beta".into());
        st.cfg.alerts.badges = AppBadges::Dot;
        assert_eq!(st.badge_counts(&tasks), [1,1]);
        st.cfg.alerts.badges = AppBadges::Off;
        assert_eq!(st.badge_counts(&tasks), [0,0]);
        st.cfg.alerts.badges = AppBadges::Count;
        st.notes_denied = true;
        assert_eq!(st.badge_counts(&tasks), [0,0]);
        st.notes_denied = false;
        st.cfg.tools.auto_private = false;
        st.cfg.tools.enable(Feature::Private, true);
        assert_eq!(st.badge_counts(&tasks), [0,0]);
    }
    #[test]
    fn a_second_screen_shows_what_is_on_it() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.main = 1;
        for (hwnd, id, monitor) in [(10, "a", 1), (11, "a", 2), (12, "b", 1)] {
            st.wins.push(os::wins::Win { hwnd, title: "x".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized: false, monitor });
            st.owner.insert(hwnd, id.into());
        }
        let task = |id: &str, windows: &[isize], pinned| Task { id: id.into(), windows: windows.to_vec(), pinned };
        st.tasks = vec![task("pin", &[], true), task("a", &[10, 11], false), task("b", &[12], false)];
        let shown = |st: &State, m| st.tasks_on(m, false).iter().map(|t| format!("{}{}", t.id, t.windows.len())).collect::<Vec<_>>().join(" ");
        let windows = |st: &State, id, m| st.windows_on(id, m).iter().map(|w| w.hwnd).collect::<Vec<_>>();
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "pin0 a2 b1".into()));
        st.cfg.bar.apps_on = AppsOn::MainAndOwn;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "a1".into()));
        assert_eq!((windows(&st, "a", 1), windows(&st, "a", 2)), (vec![10, 11], vec![11]));
        assert_eq!(windows(&st, "b", 2), [12], "better the one elsewhere than a second one");
        st.cfg.bar.apps_on = AppsOn::Own;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a1 b1".into(), "a1".into()));
        // With a single bar nothing may go missing.
        st.cfg.bar.all_screens = false;
        assert_eq!(shown(&st, 1), "pin0 a2 b1");
    }
    #[test]
    fn own_shortcut_follows_the_live_theme() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "uk", accent: None });
        st.apps.push(os::apps::App { id: "lunet-shortcut".into(), target: std::env::current_exe().unwrap().to_string_lossy().into_owned(), ..Default::default() });
        st.apps.push(os::apps::App { id: "other".into(), name: "Lunet".into(), target: r"C:\Other\app.exe".into(), ..Default::default() });
        st.index_own_links();
        for dark in [true, false, true] {
            st.pal.dark = dark;
            assert!(Rc::ptr_eq(&st.icon("lunet-shortcut").unwrap(), &st.mark(dark)));
        }
        assert!(st.wanted.borrow().is_empty());
        assert!(st.icon("other").is_none());
    }
    #[test]
    fn a_holiday_lasts_all_day() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let d = Date::new(2026, 12, 24);
        st.events = vec![Event { title: "Holiday".into(), place: String::new(), start: d.at(0), end: d.add(2).at(0), all_day: true }];
        for day in [d, d.add(1)] {
            let v = st.agenda(day);
            assert_eq!((v.len(), v[0].0, v[0].1), (1, day.at(0), day.add(1).at(0)));
        }
        assert!(st.agenda(d.add(2)).is_empty());
    }
    #[test]
    fn the_pill_shows_events_of_your_own() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let d = Date::new(2026, 12, 24);
        let own = |title: &str, start| OwnEvent { title: title.into(), start };
        st.now = d.at(14 * 60 + 30);
        st.own = vec![own("Later", d.at(16 * 60)), own("Dentist", d.at(15 * 60))];
        assert_eq!(st.pill(), Pill::Next(d.at(15 * 60), "Dentist".into()));
        st.events = vec![Event { title: "Call".into(), place: String::new(), start: d.at(14 * 60 + 45), end: d.at(15 * 60), all_day: false }];
        assert_eq!(st.pill(), Pill::Next(d.at(14 * 60 + 45), "Call".into()));
        // One without a time is kept at midnight, and does not start then.
        st.now = d.at(23 * 60 + 30);
        st.own = vec![own("Birthday", d.add(1).at(0))];
        assert_eq!(st.next_event(), None);
    }
}
