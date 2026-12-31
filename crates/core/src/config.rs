//! Settings. One TOML file; anything missing or wrong falls back to its default.
use crate::i18n::tr;
use crate::color::Color;
use crate::feeds::Town;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

macro_rules! choice {
    ($(#[$m:meta])* $n:ident { $($v:ident),+ }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $n { #[default] $($v),+ }
        impl $n { pub const ALL: &'static [$n] = &[$($n::$v),+]; }
    };
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowRules {
    pub ignored: Vec<WindowKey>,
    pub overrides: Vec<WindowRule>,
    /// TranslucentTB-specific host settings retained for round trips.
    pub host: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowKey {
    pub kind: String,
    pub value: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowRule {
    pub key: WindowKey,
    pub maximized: bool,
    pub active: Strip,
    pub inactive: Option<Strip>,
}

choice!(Edge { Bottom, Top });
choice!(AppBadges { Count, Dot, Off });
choice!(SpeechLanguage { Ukrainian, English, Afrikaans, Albanian, Amharic, Arabic, Armenian, Assamese, Azerbaijani, Bashkir, Belarusian, Bengali, Bosnian, Bulgarian, Burmese, Cantonese, Chinese, Croatian, Czech, Danish, Dutch, Estonian, Finnish, French, Georgian, German, Greek, Gujarati, Hebrew, Hindi, Hungarian, Icelandic, Indonesian, Italian, Japanese, Kannada, Kazakh, Khmer, Korean, Kurdish, Kyrgyz, Lao, Latvian, Lithuanian, Macedonian, Malay, Malayalam, Marathi, Mongolian, Norwegian, Odia, Persian, Polish, Portuguese, Punjabi, Romanian, Serbian, Sinhala, Slovak, Slovenian, Spanish, Swedish, Tajik, Tamil, Tatar, Telugu, Thai, Turkish, Turkmen, Urdu, Uzbek, Vietnamese });
impl SpeechLanguage {
    pub fn code(self) -> &'static str {match self {
        Self::Ukrainian => "uk",
        Self::English => "en",
        Self::Afrikaans => "af",
        Self::Albanian => "sq",
        Self::Amharic => "am",
        Self::Arabic => "ar",
        Self::Armenian => "hy",
        Self::Assamese => "as",
        Self::Azerbaijani => "az",
        Self::Bashkir => "ba",
        Self::Belarusian => "be",
        Self::Bengali => "bn",
        Self::Bosnian => "bs",
        Self::Bulgarian => "bg",
        Self::Burmese => "my",
        Self::Cantonese => "yue",
        Self::Chinese => "zh",
        Self::Croatian => "hr",
        Self::Czech => "cs",
        Self::Danish => "da",
        Self::Dutch => "nl",
        Self::Estonian => "et",
        Self::Finnish => "fi",
        Self::French => "fr",
        Self::Georgian => "ka",
        Self::German => "de",
        Self::Greek => "el",
        Self::Gujarati => "gu",
        Self::Hebrew => "he",
        Self::Hindi => "hi",
        Self::Hungarian => "hu",
        Self::Icelandic => "is",
        Self::Indonesian => "id",
        Self::Italian => "it",
        Self::Japanese => "ja",
        Self::Kannada => "kn",
        Self::Kazakh => "kk",
        Self::Khmer => "km",
        Self::Korean => "ko",
        Self::Kurdish => "ku",
        Self::Kyrgyz => "ky",
        Self::Lao => "lo",
        Self::Latvian => "lv",
        Self::Lithuanian => "lt",
        Self::Macedonian => "mk",
        Self::Malay => "ms",
        Self::Malayalam => "ml",
        Self::Marathi => "mr",
        Self::Mongolian => "mn",
        Self::Norwegian => "no",
        Self::Odia => "or",
        Self::Persian => "fa",
        Self::Polish => "pl",
        Self::Portuguese => "pt",
        Self::Punjabi => "pa",
        Self::Romanian => "ro",
        Self::Serbian => "sr",
        Self::Sinhala => "si",
        Self::Slovak => "sk",
        Self::Slovenian => "sl",
        Self::Spanish => "es",
        Self::Swedish => "sv",
        Self::Tajik => "tg",
        Self::Tamil => "ta",
        Self::Tatar => "tt",
        Self::Telugu => "te",
        Self::Thai => "th",
        Self::Turkish => "tr",
        Self::Turkmen => "tk",
        Self::Urdu => "ur",
        Self::Uzbek => "uz",
        Self::Vietnamese => "vi",
    }}
}
choice!(MusicEffect { Off, Glow, Pulse, Flow });
choice!(MusicIntensity { Soft, Normal, Strong });
choice!(NoticeSound { Diode, DiodeShort, DiodeWarm, DiodeLight, DiodeEcho, Off, Glass, Soft, Drop, Halo, Dawn, Flow, Sky, Mist, Echo, Glow });
impl NoticeSound {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => tr("No sound"),
            Self::Diode => tr("Diode · Original"),
            Self::DiodeShort => tr("Diode · Short"),
            Self::DiodeWarm => tr("Diode · Warm"),
            Self::DiodeLight => tr("Diode · Light"),
            Self::DiodeEcho => tr("Diode · Echo"),
            Self::Glass => tr("Chime"),
            Self::Soft => tr("Velvet"),
            Self::Drop => tr("Duet"),
            Self::Halo => tr("Glow"),
            Self::Dawn => tr("Dawn"),
            Self::Flow => tr("Wave"),
            Self::Sky => tr("Sky"),
            Self::Mist => tr("Mist"),
            Self::Echo => tr("Echo"),
            Self::Glow => tr("Aurora"),
        }
    }
}
choice!(StripStyle { Adaptive, Opaque, Clear, Blur, Acrylic, Accent });

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Strip {
    pub style: StripStyle,
    pub border: bool,
    pub enabled: bool,
    pub peek: bool,
    /// Optional sRGB red, green, blue and opacity bytes.
    pub color: Option<[u8; 4]>,
    pub blur_radius: f32,
}
impl Default for Strip {
    fn default() -> Self {
        Self { style: StripStyle::Adaptive, border: true, enabled: true, peek: true, color: None, blur_radius: 9.0 }
    }
}
impl Strip {
    pub fn resolve(self, fallback: Color) -> Color {
        let tint = if let Some([r,g,b,a]) = self.color {
            Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: a as f32 / 255.0 }
        } else { fallback };
        if self.style == StripStyle::Opaque { tint.alpha(1.0) } else { tint }
    }
}

choice!(
    /// Auto keeps the standard spacing while the apps fit, then narrows it.
    AppSpacing { Auto, Roomy, Compact }
);
choice!(
    /// Which open apps the bar of a screen shows, when there is one on every screen. `MainAndOwn`: all of them on the
    /// main one, elsewhere those with a window there. `Own`: on each those with a window there; pins stay on the main one.
    AppsOn { Everywhere, MainAndOwn, Own }
);
choice!(
    /// When the bar leaves by itself.
    Hide { Never, Covered, Always }
);
choice!(
    /// Which limit of an account stands for all of them.
    Number { Fullest, Session, Week }
);
choice!(
    /// What the numbers and rings of the AI limits stand for.
    Count { Left, Used }
);
choice!(
    /// How much of the AI limits the bar shows: only rings, one inside the other, or also words.
    Detail { Rings, Numbers, Names }
);
choice!(
    /// Which news of the agents in T3 Code the pill tells: none, only when one cannot go on alone, or also when one is done.
    Agents { Off, Needed, All }
);
choice!(
    /// Where an AI account is shown.
    Seat { Bar, Panel, Hidden }
);
choice!(
    /// What the disk island tells: the space that is left, or how busy the drive is.
    DiskShows { Free, Activity }
);
choice!(Glass { Live, Wallpaper, Solid });
choice!(Theme { Dark, Light, Auto });
choice!(MotionStyle { Springy, Calm });
choice!(MotionSpeed { Normal, Relaxed, Snappy });
choice!(Clock { Auto, H24, H12 });
choice!(Units { Celsius, Fahrenheit });
choice!(Size { Normal, Tiny, Small, Large, Larger });
choice!(Engine { Google, DuckDuckGo, Bing, Brave });

impl Size {
    pub fn factor(self) -> f32 {
        match self {
            Size::Tiny => 0.75,
            Size::Small => 0.88,
            Size::Normal => 1.0,
            Size::Large => 1.14,
            Size::Larger => 1.3,
        }
    }
}

impl Engine {
    pub fn url(self, q: &str) -> String {
        let base = match self {
            Engine::Google => "https://www.google.com/search?q=",
            Engine::DuckDuckGo => "https://duckduckgo.com/?q=",
            Engine::Bing => "https://www.bing.com/search?q=",
            Engine::Brave => "https://search.brave.com/search?q=",
        };
        format!("{base}{}", crate::search::encode(q))
    }
    pub fn name(self) -> &'static str {
        match self {
            Engine::Google => "Google",
            Engine::DuckDuckGo => "DuckDuckGo",
            Engine::Bing => "Bing",
            Engine::Brave => "Brave",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Island {
    Status,
    Pill,
    Apps,
    Memory,
    Cpu,
    Disk,
    Network,
    Ai,
    Github,
    ScreenTime,
    Wallpaper,
    Tray,
    ShowDesktop,
    /// Transient group just before a regular island. Saved layouts store the
    /// anchor's name, never this process-local numeric index.
    #[serde(skip)]
    Controls(u8),
}

impl Island {
    pub const ALL: &'static [Island] = &[
        Island::Status,
        Island::Pill,
        Island::Apps,
        Island::Memory,
        Island::Cpu,
        Island::Disk,
        Island::Network,
        Island::Ai,
        Island::Github,
        Island::ScreenTime,
        Island::Wallpaper,
        Island::Tray,
        Island::ShowDesktop,
    ];
    /// The pill and the apps are the bar itself; the rest can be switched off.
    pub fn fixed(self) -> bool {
        matches!(self, Island::Pill | Island::Apps | Island::Status)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub look: Look,
    pub bar: Bar,
    pub home: Home,
    pub weather: WeatherCfg,
    pub search: SearchCfg,
    pub alerts: Alerts,
    pub games: Games,
    pub feeds: Feeds,
    pub ai: Ai,
    pub tools: crate::tools::Tools,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    /// `auto`, or the code of one of the languages in `i18n`.
    pub language: String,
    pub name: String,
    pub size: Size,
    pub replace_taskbar: bool,
    pub win_key: bool,
    pub alt_tab: bool,
    pub media_keys: bool,
    /// Win+V opens our list of copied things.
    pub clips_key: bool,
    pub clock: Clock,
    pub show_date: bool,
    pub week_starts_monday: bool,
    pub welcomed: bool,
    /// Ask GitHub for new versions.
    pub updates: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub theme: Theme,
    pub glass: Glass,
    /// 0.3 (clear) – 0.95 (nearly solid).
    pub tint: f32,
    /// `#rrggbb`; empty follows the wallpaper.
    pub accent: String,
    pub font: String,
    pub style: MotionStyle,
    pub speed: MotionSpeed,
    pub animate_windows: bool,
    pub marquee: bool,
    pub album_colour: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bar {
    pub edge: Edge,
    /// Single edge-to-edge glass strip, with the apps centred between two groups.
    pub continuous: bool,
    /// Matte black bar with an amber quota indicator.
    pub obsidian: bool,
    pub backgrounds: [Strip; 7],
    pub window_rules: WindowRules,
    pub app_spacing: AppSpacing,
    pub order: Vec<Island>,
    /// Distance from Apps, counted on the original side while a widget is hidden.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden_slots: Vec<(Island, bool, usize)>,
    pub all_screens: bool,
    /// Only with a bar on every screen.
    pub apps_on: AppsOn,
    /// Open panels beside the bar without moving its islands.
    pub floating_panels: bool,
    pub hide: Hide,
    /// Only while the bar never hides.
    pub reserve_space: bool,
    /// Reserve a colour-matched gutter only in the separate-islands layout.
    pub island_fill: bool,
    pub fill_apps: FillApps,
    /// On a reserved strip, blur a complete wallpaper frame, independent of
    /// the host backdrop's cursor-sized dirty regions during screen sharing.
    pub stable_blur: bool,
    /// App icon size in device-independent pixels.
    pub icon_size: f32,
    pub preview_percent: u16,
    pub task_progress: bool,
    /// Hide only the resting Home button, never media, timers or other live content.
    pub show_home: bool,
    pub equalizer: bool,
    pub music_effect: MusicEffect,
    pub music_intensity: MusicIntensity,
    pub show_mic: bool,
    pub show_camera: bool,
    pub show_network: bool,
    pub show_sound: bool,
    pub show_bluetooth: bool,
    pub show_battery: bool,
    /// Previous automatic DC thresholds for the quick switch, keyed by power plan.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub saver_restore: BTreeMap<String, u8>,
    pub show_charge: bool,
    pub show_bell: bool,
    pub magnify: bool,
    pub middle_click_closes: bool,
    pub labels: bool,
    pub disk: DiskShows,
    /// App ids. `None` until the first change: then the taskbar's own pins are used.
    pub pins: Option<Vec<String>>,
    pub hidden_apps: Vec<String>,
    pub icons: BTreeMap<String, String>,
    pub start_pins: Option<Vec<String>>,
    /// Persistent notification icon identities, in the order they were pinned.
    pub quick_order: Vec<usize>,
    pub tray_order: Vec<String>,
    pub brightness_step: u8,
    pub brightness_sync: bool,
    /// Windows, Silent, Performance, Turbo, Manual. 101 means not learned yet.
    pub brightness_levels: [u8; 5],
    pub brightness_presets: [u8; 3],
    pub tray_groups: Vec<Vec<String>>,
    pub tray_pins: Vec<String>,
}

impl Bar {
    // The player shares its slot with timers and screenshots. Keep one source of
    // truth for drag-and-drop, settings and imported profiles.
    pub fn player_left(&self) -> bool {
        self.order.iter().take_while(|&&i| i != Island::Apps).any(|&i| i == Island::Pill)
    }
    pub fn move_player(&mut self, left: bool) {
        self.order.retain(|&i| i != Island::Pill);
        let apps = self.order.iter().position(|&i| i == Island::Apps);
        let at = if left {
            if self.widget_left(Island::Ai) {
                self.order.retain(|&i| i != Island::Ai);
                self.order.insert(0, Island::Ai);
                1
            } else { 0 }
        } else { apps.map_or(self.order.len(), |i| i + 1) };
        self.order.insert(at, Island::Pill);
    }
    pub fn widget_left(&self, item: Island) -> bool {
        self.order.iter().take_while(|&&i| i != Island::Apps).any(|&i| i == item)
    }
    pub fn place_widget(&mut self, item: Island, left: bool, distance: usize) {
        if item.fixed() { return; }
        self.order.retain(|&i| i != item);
        self.hidden_slots.retain(|s| s.0 != item);
        let apps = self.order.iter().position(|&i| i == Island::Apps).unwrap_or(self.order.len());
        let at = if left && item == Island::Ai {
            0
        } else if left {
            let fixed = self.order.iter().take_while(|&&i| matches!(i, Island::Ai | Island::Pill)).count();
            apps.saturating_sub(distance).max(fixed)
        } else {
            (apps+1).saturating_add(distance).min(self.order.len())
        };
        self.order.insert(at, item);
    }
    pub fn toggle_widget(&mut self, item: Island) {
        if item.fixed() { return; }
        if let Some(i) = self.order.iter().position(|&x| x == item) {
            let apps = self.order.iter().position(|&x| x == Island::Apps).unwrap_or(self.order.len());
            self.hidden_slots.retain(|s| s.0 != item);
            self.hidden_slots.push((item, i < apps, i.abs_diff(apps).saturating_sub(1)));
            self.order.remove(i);
        } else {
            let (_, left, dist) = self.hidden_slots.iter().find(|s| s.0 == item).copied()
                .unwrap_or((item, item == Island::Ai, if item == Island::Ai { 0 } else { self.order.len() }));
            self.place_widget(item, left, dist);
        }
    }
    /// Each layout has its own preference. Floating islands reserve the
    /// background strip only when the experimental fill is enabled.
    pub fn reserves_space(&self) -> bool {
        self.hide == Hide::Never && if self.continuous { self.reserve_space } else { self.island_fill && !self.individual_space() }
    }
    pub fn toggle_tray_pin(&mut self, key: &str) {
        if self.tray_pins.iter().any(|k| k == key) {
            self.tray_pins.retain(|k| k != key);
        } else {
            self.tray_pins.push(key.to_owned());
            if !self.order.contains(&Island::Tray) {
                let at = self.order.iter().position(|i| *i == Island::Status).unwrap_or(0);
                self.order.insert(at, Island::Tray);
            }
        }
    }
}

impl Bar {
    pub const ICON_SIZE_MIN: f32 = 16.0;
    pub const ICON_SIZE_MAX: f32 = 32.0;
    pub const PREVIEW_MIN: u16 = 75;
    pub const PREVIEW_MAX: u16 = 225;

    pub fn preview_slider(&self) -> f32 {
        let percent = self.preview_percent.clamp(Self::PREVIEW_MIN, Self::PREVIEW_MAX);
        f32::from(percent - Self::PREVIEW_MIN) / f32::from(Self::PREVIEW_MAX - Self::PREVIEW_MIN)
    }

    pub fn set_preview_slider(&mut self, value: f32) {
        let span = f32::from(Self::PREVIEW_MAX - Self::PREVIEW_MIN);
        self.preview_percent = Self::PREVIEW_MIN + (span * value.clamp(0.0, 1.0)).round() as u16;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Home {
    pub clips_height: u16,
    pub list_height: u16,
    pub start_height: u16,
    pub media: bool,
    pub timer: bool,
    pub stash: bool,
    pub todo: bool,
    pub notifications: bool,
    pub calendar: bool,
    pub focus_minutes: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherCfg {
    pub town: Option<Town>,
    pub units: Units,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchCfg {
    pub engine: Engine,
    pub files: bool,
    pub folder_style: u8,
    pub favorite_folders: Vec<usize>,
    pub favorite_order: Vec<String>,
    pub show_recent_files: bool,
    pub folder_order: Vec<usize>,
    pub removed_folders: Vec<usize>,
    pub folder_names: Vec<String>,
    pub app_folders: BTreeMap<String, usize>,
    /// Every app below the pins in Start; without it the search still finds them.
    pub all_apps: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    pub badges: AppBadges,
    pub sound: NoticeSound,
    pub do_not_disturb: bool,
    pub in_pill: bool,
    /// Move new, actionable notices to Lunet while its notification list is in use.
    #[serde(alias = "move_to_smooth")]
    pub move_to_lunet: bool,
    pub codes: bool,
    pub seconds: u32,
    pub agents: Agents,
    /// Screenshots wait in the pill for a moment, to be dragged somewhere.
    pub shots: bool,
    pub muted: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Games {
    pub step_aside: bool,
    pub exes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feeds {
    pub github: String,
    pub calendars: Vec<String>,
    pub clipboard: bool,
}

/// ISO codes available to the NBU converter, including the USD base.
pub const CURRENCIES: &[&str] = &[
    "UAH", "USD", "EUR", "PLN", "GBP", "CZK", "CAD", "CHF", "JPY", "CNY",
    "AUD", "TRY", "SEK", "NOK", "DKK", "HUF", "RON", "MDL", "KRW", "INR",
    "ILS", "AED", "MXN", "NZD", "SGD", "HKD", "THB", "DZD", "BDT", "IDR",
    "KZT", "LBP", "MYR", "SAR", "VND", "ZAR", "TND", "EGP", "RSD", "AZN", "GEL",
];

// Old profiles and portable exports omitted UAH. Keep that wire format so
// their currency and the importer's exact field comparison remain intact.
fn legacy_currency() -> String { "UAH".into() }
fn omit_legacy_currency(code: &str) -> bool { code == "UAH" }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ai {
    #[serde(default = "legacy_currency", skip_serializing_if = "omit_legacy_currency")]
    pub currency: String,
    pub codex_color: String,
    /// Read what T3 Code knows.
    pub t3: bool,
    /// Read what the Claude app and Claude Code tell.
    pub claude: bool,
    pub codex: bool,
    pub codex_live: bool,
    pub open_on_hover: bool,
    pub codex_activity: bool,
    /// Files and https addresses with numbers of one's own.
    pub sources: Vec<String>,
    pub number: Number,
    pub count: Count,
    pub detail: Detail,
    pub warn: bool,
    /// By account. For the others see `usage::seats`.
    pub accounts: BTreeMap<String, Seat>,
}

impl Default for General {
    fn default() -> Self {
        Self {
            language: "en".into(),
            name: String::new(),
            size: Size::Normal,
            replace_taskbar: true,
            win_key: true,
            alt_tab: true,
            media_keys: true,
            clips_key: true,
            clock: Clock::Auto,
            show_date: true,
            week_starts_monday: true,
            welcomed: false,
            updates: true,
        }
    }
}
impl Default for Look {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            glass: Glass::Live,
            tint: 0.62,
            accent: String::new(),
            font: String::new(),
            style: MotionStyle::Springy,
            speed: MotionSpeed::Normal,
            animate_windows: true,
            marquee: true,
            album_colour: true,
        }
    }
}
/// Exe paths or AppUserModelIDs. The two lists are independent, so a
/// temporary switch to the global setting does not erase a personal list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FillApps {
    pub only: bool,
    pub selected: Vec<String>,
    pub exceptions: Vec<String>,
}

impl FillApps {
    pub fn list(&self) -> &[String] {
        if self.only { &self.selected } else { &self.exceptions }
    }
    pub fn includes(&self, key: &str) -> bool {
        !key.is_empty() && self.list().iter().any(|k| k.eq_ignore_ascii_case(key)) == self.only
    }
    fn set(&mut self, key: &str, include: bool) {
        let list = if self.only { &mut self.selected } else { &mut self.exceptions };
        list.retain(|k| !k.eq_ignore_ascii_case(key));
        if include == self.only { list.push(key.to_owned()); }
    }
}

impl Bar {
    pub fn set_app_space(&mut self, key: &str, enabled: bool) {
        if key.is_empty() { return; }
        if !self.island_fill {
            if !enabled { return; }
            // Opting in from Off must not activate every running window.
            self.island_fill = true;
            self.fill_apps.only = true;
            self.fill_apps.selected.clear();
        }
        self.fill_apps.set(key, enabled);
    }

    pub fn individual_space(&self) -> bool {
        self.island_fill && !self.continuous && self.hide == Hide::Never &&
            (self.fill_apps.only || !self.fill_apps.exceptions.is_empty())
    }
}

#[test]
fn floating_reservation_distinguishes_selected_apps_from_the_global_appbar() {
    let mut c = Config::parse("[bar]\ncontinuous = false\nisland_fill = true");
    assert!(c.bar.reserves_space());
    c.bar.island_fill = false;
    c.bar.set_app_space(r"D:\apps\A.exe", true);
    assert!(c.bar.individual_space() && !c.bar.reserves_space());
    c.bar.set_app_space(r"d:\apps\a.exe", true);
    c.bar.set_app_space("Package!Editor", true);
    assert_eq!(c.bar.fill_apps.selected.len(), 2);
    assert!(!c.bar.fill_apps.includes(r"C:\apps\A.exe"));
    c.bar.set_app_space("Package!Editor", false);
    assert!(c.bar.fill_apps.includes(r"D:\apps\A.exe"));
    assert!(!c.bar.fill_apps.includes("Package!Editor"));
    c.bar.fill_apps.only = false;
    c.bar.set_app_space("Package!Editor", false);
    assert!(!c.bar.reserves_space() && c.bar.individual_space());
    assert!(c.bar.fill_apps.includes("browser.exe"));
    assert!(!c.bar.fill_apps.includes("Package!Editor"));
    c.bar.set_app_space("Package!Editor", true);
    assert!(c.bar.reserves_space());
    c.bar.fill_apps.only = true;
    let saved = Config::parse(&toml::to_string(&c).unwrap());
    assert_eq!(saved.bar.fill_apps, c.bar.fill_apps);
    c.bar.continuous = true;
    assert!(c.bar.reserves_space() && !c.bar.individual_space());
    c.bar.continuous = false;
    c.bar.hide = Hide::Always;
    assert!(!c.bar.reserves_space() && !c.bar.individual_space());
}

impl Default for Bar {
    fn default() -> Self {
        use Island::*;
        Self {
            edge: Edge::Bottom,
            order: vec![Disk, Memory, Cpu, Status, Pill, Apps, Ai],
            hidden_slots: vec![],
            all_screens: true,
            apps_on: AppsOn::Everywhere,
            floating_panels: false,
            continuous: false,
            obsidian: false,
            backgrounds: std::array::from_fn(|i| Strip { enabled: i != 3, ..Strip::default() }),
            window_rules: WindowRules::default(),
            app_spacing: AppSpacing::Auto,
            hide: Hide::Never,
            reserve_space: true,
            island_fill: false,
            fill_apps: FillApps::default(),
            stable_blur: true,
            icon_size: 26.0,
            preview_percent: 100,
            task_progress: true,
            show_home: true,
            equalizer: true,
            music_effect: MusicEffect::Off,
            music_intensity: MusicIntensity::Normal,
            show_mic: true,
            show_camera: true,
            show_network: true,
            show_sound: true,
            show_bluetooth: false,
            show_battery: true,
            saver_restore: BTreeMap::new(),
            show_charge: true,
            show_bell: false,
            magnify: true,
            middle_click_closes: false,
            labels: true,
            disk: DiskShows::Free,
            pins: None,
            hidden_apps: vec![],
            icons: BTreeMap::new(),
            start_pins: None,
            quick_order: vec![],
            tray_order: vec![],
            brightness_step: 10,
            brightness_sync: false,
            brightness_levels: [101; 5],
            brightness_presets: [25, 60, 90],
            tray_groups: vec![],
            tray_pins: vec![],
        }
    }
}
impl Default for Home {
    fn default() -> Self {
        Self { clips_height: 440, list_height: 186, start_height: 0, media: true, timer: true, stash: true, todo: true, notifications: true, calendar: true, focus_minutes: 25 }
    }
}
impl Default for WeatherCfg {
    fn default() -> Self {
        Self { town: None, units: Units::Celsius }
    }
}
impl Default for SearchCfg {
    fn default() -> Self {
        Self { engine: Engine::Google, files: true, folder_style: 2, favorite_folders: vec![], favorite_order: vec![], show_recent_files: true, folder_order: vec![], removed_folders: vec![], folder_names: vec![], app_folders: BTreeMap::new(), all_apps: true }
    }
}
impl Default for Alerts {
    fn default() -> Self {
        Self { badges: AppBadges::Count, sound: NoticeSound::Diode, do_not_disturb: false, in_pill: true, move_to_lunet: true, codes: true, seconds: 6, agents: Agents::Off, shots: true, muted: vec![] }
    }
}
impl Default for Games {
    fn default() -> Self {
        Self { step_aside: true, exes: vec![] }
    }
}
impl Default for Feeds {
    fn default() -> Self {
        Self { github: String::new(), calendars: vec![], clipboard: true }
    }
}

impl Default for Ai {
    fn default() -> Self {
        Self { currency: "USD".into(), codex_color: "#ff8528".into(), t3: true, claude: true, codex: true, codex_live: true, open_on_hover: true, codex_activity: true, sources: vec![], number: Number::Fullest, count: Count::Left, detail: Detail::Rings, warn: true, accounts: BTreeMap::new() }
    }
}
impl Ai {
    /// What to show for a limit of which this share, 0–1, is used.
    pub fn shown(&self, used: f32) -> f32 {
        match self.count {
            Count::Left => 1.0 - used,
            Count::Used => used,
        }
    }
}
impl Config {
    /// One bad value must not throw away the whole file, so each section is read on its own.
    pub fn parse(text: &str) -> Config {
        let Ok(t) = text.parse::<toml::Table>() else { return Config::default() };
        fn section<T: for<'a> Deserialize<'a> + Default + Serialize>(t: &toml::Table, k: &str) -> T {
            let Some(v) = t.get(k) else { return T::default() };
            if let Ok(x) = v.clone().try_into() {
                return x;
            }
            // Drop the keys that do not parse, keep the rest.
            let mut good = toml::Table::new();
            for (key, val) in v.as_table().into_iter().flatten() {
                let mut one = toml::Table::new();
                one.insert(key.clone(), val.clone());
                if toml::Value::Table(one).try_into::<T>().is_ok() {
                    good.insert(key.clone(), val.clone());
                }
            }
            toml::Value::Table(good).try_into().unwrap_or_default()
        }
        let mut c = Config {
            general: section(&t, "general"),
            look: section(&t, "look"),
            bar: section(&t, "bar"),
            home: section(&t, "home"),
            weather: section(&t, "weather"),
            search: section(&t, "search"),
            alerts: section(&t, "alerts"),
            games: section(&t, "games"),
            feeds: section(&t, "feeds"),
            ai: section(&t, "ai"),
            tools: section(&t, "tools"),
        };
        c.repair();
        c
    }
    /// Does anything need the notifications of other programs? If not, nobody reads them.
    pub fn reads_notifications(&self) -> bool {
        self.home.notifications || self.alerts.in_pill || self.alerts.codes
    }
    pub fn repair(&mut self) {
        self.tools.repair();
        // A language this version does not have, from a newer one or a typo, follows the system.
        if crate::i18n::find(&self.general.language).is_none() {
            self.general.language = crate::i18n::AUTO.into();
        }
        let mut seen = std::collections::HashSet::new();
        self.bar.order.retain(|i| seen.insert(*i));
        for (must, at) in [(Island::Pill, self.bar.order.len() / 2), (Island::Status, 0), (Island::Apps, usize::MAX)] {
            if !self.bar.order.contains(&must) {
                self.bar.order.insert(at.min(self.bar.order.len()), must);
            }
        }
        if self.bar.order.contains(&Island::ShowDesktop) {
            self.bar.order.retain(|&i| i != Island::ShowDesktop);
            self.bar.order.push(Island::ShowDesktop);
        }
        self.bar.backgrounds[0].enabled = true;
        for bg in &mut self.bar.backgrounds {
            bg.blur_radius = if bg.blur_radius.is_finite() { bg.blur_radius.clamp(0., 750.) } else { 9. };
        }
        self.look.tint = if self.look.tint.is_finite() { self.look.tint.clamp(0.3, 0.95) } else { 0.62 };
        self.bar.icon_size = if self.bar.icon_size.is_finite() { self.bar.icon_size.clamp(Bar::ICON_SIZE_MIN, Bar::ICON_SIZE_MAX).round() } else { 26.0 };
        self.bar.preview_percent = self.bar.preview_percent.clamp(Bar::PREVIEW_MIN, Bar::PREVIEW_MAX);
        self.ai.currency.make_ascii_uppercase();
        if !CURRENCIES.contains(&self.ai.currency.as_str()) {
            self.ai.currency = "USD".into();
        }
        if Color::parse(&self.ai.codex_color).is_none() {
            self.ai.codex_color = "#ff8528".into();
        }
        if !matches!(self.look.accent.as_str(), "" | "windows") && Color::parse(&self.look.accent).is_none() {
            self.look.accent.clear();
        }
        self.alerts.seconds = self.alerts.seconds.clamp(2, 60);
        self.bar.brightness_step = self.bar.brightness_step.clamp(1, 25);
        self.bar.brightness_presets.iter_mut().for_each(|x| *x = (*x).min(100));
        self.bar.brightness_levels.iter_mut().for_each(|x| *x = (*x).min(101));
        self.home.focus_minutes = self.home.focus_minutes.clamp(1, 240);
    }
    pub fn load(path: &Path) -> Config {
        let Some(t) = crate::store::read(path) else { return Config::default() };
        if t.parse::<toml::Table>().is_err() {
            // A slip made by hand would otherwise be lost for good with the next change.
            let _ = std::fs::copy(path, path.with_extension("broken.toml"));
        }
        Config::parse(&t)
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::store::write_atomic(path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_profile_uses_english_and_usd_even_on_a_non_english_system() {
        let file = std::env::temp_dir().join(format!("lunet-first-run-{}.toml", std::process::id()));
        assert!(!file.exists());
        let c = Config::load(&file);
        assert_eq!(c.general.language, "en");
        assert_eq!(crate::i18n::resolve(&c.general.language, "uk"), "en");
        assert_eq!(c.ai.currency, "USD");
        c.save(&file).unwrap();
        assert_eq!(Config::load(&file), c);
        std::fs::remove_file(file).unwrap();
    }
    #[test]
    fn conversion_currency_preserves_legacy_exports_and_repairs_unknown_values() {
        let legacy = Config::parse("[ai]");
        assert_eq!(legacy.ai.currency, "UAH");
        assert!(!toml::to_string(&legacy.ai).unwrap().contains("currency"));
        assert_eq!(Config::parse("[ai]\ncurrency = 'xyz'").ai.currency, "USD");
        let cfg = Config::parse("[ai]\ncurrency = 'eur'");
        assert_eq!(cfg.ai.currency, "EUR");
        assert_eq!(Config::parse(&toml::to_string(&cfg).unwrap()).ai.currency, "EUR");
    }
    #[test]
    fn home_button_defaults_on_and_keeps_the_media_position_when_hidden() {
        let mut cfg = Config::parse("[bar]\nfloating_panels = false");
        assert!(cfg.bar.show_home);
        let order = cfg.bar.order.clone();
        cfg.bar.show_home = false;
        let saved = Config::parse(&toml::to_string_pretty(&cfg).unwrap());
        assert!(!saved.bar.show_home);
        assert_eq!(saved.bar.order, order);
        assert!(!saved.bar.floating_panels);
    }

    #[test]
    fn old_battery_style_keeps_the_number_beside_the_icon() {
        for show in [false, true] {
            let c = Config::parse(&format!("[bar]\nshow_charge = {show}\ncharge_inside = true\nmagnify = false"));
            assert_eq!(c.bar.show_charge, show);
            assert!(!c.bar.magnify);
            assert!(!toml::to_string_pretty(&c).unwrap().contains("charge_inside"));
        }
    }

    #[test]
    fn middle_click_keeps_the_old_default_and_remembers_the_choice() {
        let mut c = Config::parse("[bar]\nmagnify = false");
        assert!(!c.bar.middle_click_closes);
        c.bar.middle_click_closes = true;
        let saved = Config::parse(&toml::to_string_pretty(&c).unwrap());
        assert!(saved.bar.middle_click_closes);
        assert!(!saved.bar.magnify);
    }

    #[test]
    fn round_trip() {
        let mut c = Config::default();
        c.bar.icons.insert("app".into(), "C:\\x.png".into());
        c.weather.town = Some(Town { name: "Łódź".into(), region: "PL".into(), lat: 51.7, lon: 19.4 });
        c.bar.pins = Some(vec!["a".into()]);
        assert!(!Config::parse("[bar]\nall_screens = false").bar.floating_panels);
        c.bar.floating_panels = true;
        assert!(!c.bar.order.contains(&Island::ShowDesktop));
        c.bar.order.push(Island::ShowDesktop);
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }

    #[test]
    fn islands_overlay_windows_without_forgetting_reservation() {
        let mut bar = Bar { continuous: true, reserve_space: true, hide: Hide::Never, ..Default::default() };
        assert!(bar.reserves_space());
        bar.continuous = false;
        assert!(!bar.reserves_space());
        bar.island_fill = true;
        assert!(bar.reserves_space());
        bar.hide = Hide::Covered;
        assert!(!bar.reserves_space());
        bar.hide = Hide::Never;
        bar.island_fill = false;
        bar.continuous = true;
        assert!(bar.reserves_space());
        bar.reserve_space = false;
        bar.continuous = false;
        bar.continuous = true;
        assert!(!bar.reserves_space());
    }

    #[test]
    fn per_scene_tint_and_peek_roundtrip() {
        let mut c = Config::default();
        c.bar.backgrounds[0].enabled = false;
        c.bar.backgrounds[1] = Strip {
            style: StripStyle::Blur, border: false, enabled: false, peek: false,
            color: Some([11, 89, 201, 136]), blur_radius: 850.,
        };
        c.repair();
        assert!(c.bar.backgrounds[0].enabled);
        let mut bg = c.bar.backgrounds[1];
        assert_eq!(bg.blur_radius, 750.);
        assert_eq!(bg.resolve(Color::WHITE).a, 136.0 / 255.0);
        bg.style = StripStyle::Opaque;
        assert_eq!(bg.resolve(Color::BLACK).a, 1.);
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }

    #[test]
    fn player_side_and_desktop_corner_survive_repair() {
        use Island::*;
        let mut c = Config::default();
        c.bar.order = vec![Apps, ShowDesktop, Pill, Status, Cpu];
        c.general.size = Size::Tiny;
        c.repair();
        assert_eq!(c.bar.order, [Apps, Pill, Status, Cpu, ShowDesktop]);
        c.bar.move_player(true);
        assert_eq!(c.bar.order, [Pill, Apps, Status, Cpu, ShowDesktop]);
        assert!(c.bar.player_left());
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        c.bar.move_player(false);
        assert!(!c.bar.player_left());
        assert_eq!(c.bar.order, [Apps, Pill, Status, Cpu, ShowDesktop]);
    }

    #[test]
    fn widget_side_survives_hide_restart_and_player_move() {
        use Island::*;
        let mut c = Config::default();
        c.bar.order = vec![Ai,Pill,Cpu,Apps,Tray,Status,ShowDesktop];
        let old = c.bar.order.clone();
        c.bar.toggle_widget(Ai);
        let mut c = Config::parse(&toml::to_string(&c).unwrap());
        c.bar.toggle_widget(Ai);
        assert_eq!(c.bar.order, old);
        c.bar.place_widget(Ai,false,0);
        c.bar.toggle_widget(Ai);
        c.bar.toggle_widget(Ai);
        assert_eq!(c.bar.order, [Pill,Cpu,Apps,Ai,Tray,Status,ShowDesktop]);
        c.bar.place_widget(Ai,true,0);
        c.bar.toggle_widget(Ai);
        c.bar.move_player(false);
        c.bar.toggle_widget(Ai);
        c.bar.move_player(true);
        assert_eq!(c.bar.order, [Ai,Pill,Cpu,Apps,Tray,Status,ShowDesktop]);
        c.bar.order = vec![Pill, Apps, Status];
        c.bar.toggle_widget(Ai);
        assert_eq!(c.bar.order, [Ai,Pill,Apps,Status]);
    }
    #[test]
    fn tray_pins_keep_their_order_and_their_place_on_the_bar() {
        let mut c = Config::parse("[bar]\norder = [\"status\", \"pill\", \"apps\"]");
        assert!(c.bar.tray_pins.is_empty() && !c.bar.order.contains(&Island::Tray));
        c.bar.toggle_tray_pin("app:chat:1");
        c.bar.toggle_tray_pin("guid:2222");
        assert_eq!(c.bar.tray_pins, ["app:chat:1", "guid:2222"]);
        assert!(c.bar.order.windows(2).any(|pair| pair == [Island::Tray, Island::Status]));
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.tray_pins, ["guid:2222"]);
        c.bar.order.rotate_left(1);
        c.bar.toggle_tray_pin("guid:2222");
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.order.last(), Some(&Island::Tray));
        assert_eq!(c.bar.order.iter().filter(|i| **i == Island::Tray).count(), 1);
    }
    #[test]
    fn languages_round_trip() {
        for lang in ["auto", "en", "pl", "uk"] {
            let c = Config::parse(&format!("[general]\nlanguage = \"{lang}\"\n"));
            assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
            assert_eq!(c.general.language, lang);
        }
        assert_eq!(Config::parse("[general]\nlanguage = \"unknown\"\n").general.language, "auto");
    }
    #[test]
    fn one_bad_value_costs_one_value() {
        let c = Config::parse("[look]\ntint = \"lots\"\nglass = \"solid\"\n[general]\nname = \"Ola\"\nsize = \"gigantic\"\n[bar]\norder = [\"cpu\", \"cpu\"]\n");
        assert_eq!((c.look.glass, c.look.tint, c.general.name.as_str(), c.general.size), (Glass::Solid, 0.62, "Ola", Size::Normal));
        for must in [Island::Pill, Island::Apps, Island::Status] {
            assert_eq!(c.bar.order.iter().filter(|i| **i == must).count(), 1);
        }
        assert_eq!(Config::parse("not toml ["), Config::default());
    }
    #[test]
    fn limits_count_down_unless_told_otherwise() {
        let ai = |s: &str| Config::parse(s).ai;
        assert_eq!((ai("").shown(0.25), ai("[ai]\ncount = \"used\"\n").shown(0.25)), (0.75, 0.25));
    }
    #[test]
    fn a_broken_file_is_kept() {
        let p = std::env::temp_dir().join(format!("lunet-{}.toml", std::process::id()));
        std::fs::write(&p, "[look\ntint = 0.5").unwrap();
        assert_eq!(Config::load(&p), Config::default());
        let copy = p.with_extension("broken.toml");
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "[look\ntint = 0.5");
        let _ = (std::fs::remove_file(p), std::fs::remove_file(copy));
    }
    #[test]
    fn preview_scale_is_continuous_and_survives_import() {
        let mut bar = Bar::default();
        assert_eq!(bar.preview_percent, 100);
        for percent in Bar::PREVIEW_MIN..=Bar::PREVIEW_MAX {
            bar.preview_percent = percent;
            bar.set_preview_slider(bar.preview_slider());
            assert_eq!(bar.preview_percent, percent);
        }
        for (input, expected) in [(0, 75), (117, 117), (175, 175), (5000, 225)] {
            let cfg = Config::parse(&format!("[bar]\npreview_percent = {input}\n"));
            assert_eq!(cfg.bar.preview_percent, expected);
        }
    }

    #[test]
    fn values_are_clamped() {
        let c = Config::parse("[look]\ntint = 9.0\naccent = \"red\"\n[alerts]\nseconds = 0\n");
        assert_eq!((c.look.tint, c.look.accent.as_str(), c.alerts.seconds), (0.95, "", 2));
        assert_eq!(Config::parse("[look]\naccent = \"windows\"\n").look.accent, "windows");
    }
}
