//! Work done away from the interface: files, network, pictures. Each job sends its result back.
use lunet_core::agents::Agent;
use lunet_core::color::Color;
use lunet_core::date::{self, Date};
use lunet_core::feeds::{self, Town, Weather};
use lunet_core::i18n::tr;
use lunet_core::ics::{self, Event};
use lunet_core::removal::Remove;
use lunet_core::stash::{is_shot, Picture, StashKind};
use lunet_core::usage::{self, Plan};
use lunet_platform as os;
use lunet_platform::image::Pixels;
use lunet_platform::util::{data_dir, hwnd, thread, to_local};
use lunet_platform::Post;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Everything that arrives from other threads.
pub enum Msg {
    Tool(crate::tools::ResultMsg),
    Startup(u64, crate::install::startup::Startup, Option<String>),
    Lifetime(Provider, Option<Spend>),
    Dollar(Option<ExchangeRates>),
    Key(os::keys::Key),
    Track(Option<os::media::Track>),
    Players(Vec<os::media::Player>),
    Levels([f32; os::audio::BANDS]),
    RecentFiles(Vec<(String,String)>),
    LinkedPhone(Option<LinkedPhone>),
    Background(Result<Box<crate::translucent::Profile>, String>),
    SettingsFile(crate::profiles::Outcome),
    Sound(os::audio::Sound),
    SessionLevel((String,Option<u8>)),
    Net(os::net::Net),
    Screens((Vec<os::power::Screen>, Option<os::power::Armoury>)),
    Schemes(os::power::Schemes),
    InUse(os::privacy::InUse),
    Notes(os::notify::Event),
    Tray(os::tray::Event),
    Windows(os::wins::Change),
    Stats(os::stats::Stats, Option<(bool,Vec<os::stats::Process>)>),
    BarTint(isize, Instant, Color, Color),
    NoteResult(Box<os::notify::Note>, bool),
    Copied(Copied),
    /// Includes coalesced reads and our own copies, even when nothing was added.
    ClipsDone(usize),
    /// The pointer moves with something dragged out of the stash.
    Dragged,
    /// It has been let go; `true` when somebody took it.
    Taken(bool),
    Icon(String, Option<Pixels>),
    /// The id and the name of an app that is gone, or what went wrong.
    Uninstalled(String, String, Result<(), String>),
    Apps(Vec<os::apps::App>),
    /// Installed apps changed on this computer.
    AppsChanged,
    /// What is pinned to the Windows taskbar.
    Pins(Vec<lunet_core::tasks::Shortcut>),
    Name(String, String),
    Files(String, Vec<os::files::Hit>),
    Weather(Town, Option<Weather>),
    Towns(Vec<Town>),
    Events(Vec<Event>),
    Github(Vec<(Date, u8, u32)>),
    Limits(limits::Update),
    Release(crate::update::Answer),
    /// How much of the new version is here, 0–1.
    Fetched(f32),
    /// Verified and ready for a profile checkpoint, or what went wrong.
    Updated(Result<crate::update::Staged, String>),
    /// The threads of T3 Code, if they could be read.
    Agents(Option<Vec<Agent>>),
    /// A small picture of the desktop, its colour, and blurred ones for glass, by screen.
    Wallpaper(u64, bool, Pixels, Option<Color>, Vec<(isize, u64, Pixels)>),
    Wallpapers(Vec<String>),
    ChosenIcon(String, String),
    SpaceApp(String),
    PickedFiles(Vec<String>),
    /// Colour under the pointer while picking; `true` when it was clicked.
    Picked(Option<(Color, i32, i32, bool)>),
}

/// A way back to the interface's thread, which it wakes up.
#[derive(Clone)]
pub struct Link {
    tx: Sender<Msg>,
    host: isize,
    woken: Arc<AtomicBool>,
}
impl Link {
    pub fn new(host: isize) -> (Link, Receiver<Msg>) {
        let (tx, rx) = channel();
        (Link { tx, host, woken: Default::default() }, rx)
    }
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        // One wake-up is enough for any number of messages.
        if !self.woken.swap(true, SeqCst) {
            unsafe {
                let _ = PostMessageW(Some(hwnd(self.host)), crate::win::WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
    /// Call before reading the messages.
    pub fn awake(&self) {
        self.woken.store(false, SeqCst);
    }
    pub fn post<T: 'static>(&self, wrap: fn(T) -> Msg) -> Post<T> {
        let me = Mutex::new(self.clone());
        Arc::new(move |v| me.lock().unwrap().send(wrap(v)))
    }
}

/// Loads pictures. Windows takes some 35 ms for one icon of a store app, hence several threads.
pub struct Loader(Sender<(String, Option<isize>)>);
impl Loader {
    pub fn new(link: &Link) -> Loader {
        let (tx, rx) = channel::<(String, Option<isize>)>();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..4 {
            let (rx, link) = (rx.clone(), link.clone());
            thread("pictures", move || loop {
                let Ok((key, window)) = rx.lock().unwrap().recv() else { return };
                let p = crate::icons::load(&key, window);
                link.send(Msg::Icon(key, p));
            });
        }
        Loader(tx)
    }
    pub fn load(&self, key: String, window: Option<isize>) {
        let _ = self.0.send((key, window));
    }
}

pub struct Copied {
    pub kind: StashKind,
    pub picture: Option<Picture>,
    /// A small version of a screenshot, to show at once.
    pub small: Option<Pixels>,
}

/// Reads what was copied, when told that something was. Programs may take their time to hand it over,
/// and a big picture takes a while to save.
pub fn clips(link: &Link) -> Sender<()> {
    let (tx, rx) = channel::<()>();
    let link = link.clone();
    thread("clipboard", move || {
        let mut sequence = 0;
        while rx.recv().is_ok() {
            // Of several in a row only the last is still there.
            let done = 1 + rx.try_iter().count();
            // What we copied ourselves is already where it belongs.
            if os::clipboard::owner() == link.host {
                link.send(Msg::ClipsDone(done));
                continue;
            }
            // Asked first: the program may be gone once its picture has been read.
            let from = os::clipboard::owner_program().unwrap_or_default();
            let plain = |kind| Some(Copied { kind, picture: None, small: None });
            let c = os::clipboard::read_changed(0, &mut sequence).and_then(|c| match c {
                os::clipboard::Clip::Text(t) => plain(StashKind::Text(t)),
                os::clipboard::Clip::Files(f) => plain(StashKind::Files(f)),
                os::clipboard::Clip::Image(p) => keep_picture(&p, None, &from),
                os::clipboard::Clip::Png(b) => keep_picture(&os::image::decode(&b, 0).ok()?, Some(&b), &from),
            });
            if let Some(c) = c {
                link.send(Msg::Copied(c));
            }
            link.send(Msg::ClipsDone(done));
        }
    });
    tx
}
/// The longer side of a picture that is looked at closely.
pub const BIG: u32 = 720;
/// Save a picture that was copied. It gets a name that says something wherever it is dragged to, in a
/// folder of its own.
pub(crate) fn keep_picture(p: &Pixels, png: Option<&[u8]>, from: &str) -> Option<Copied> {
    let shot = is_shot(from, os::keys::since_snip());
    let dir = data_dir().join("stash");
    // The same picture gets the same name, so copying it twice keeps it once.
    let sum = p.bgra.as_chunks::<8>().0.iter().fold(p.w as u64 * 31 + p.h as u64, |h, c| (h.rotate_left(5) ^ u64::from_le_bytes(*c)).wrapping_mul(0x517c_c1b7_2722_0a95));
    let own = dir.join(format!("{sum:016x}"));
    // Versions before 0.4 had no folders.
    let old = own.with_extension("png");
    let there = || std::fs::read_dir(&own).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "png"));
    let path = match Some(old).filter(|o| o.exists()).or_else(there) {
        Some(p) => p,
        None => {
            std::fs::create_dir_all(&own).ok()?;
            let what = if shot { tr("Screenshot") } else { tr("Picture") };
            let path = own.join(format!("{what} {}.png", date::stamp(os::util::local_now())));
            match png {
                Some(b) => lunet_core::store::write_atomic(&path, b).ok()?,
                None => os::image::save_png(&path, p).ok()?,
            }
            path
        }
    };
    let k = (BIG as f32 / p.w.max(p.h) as f32).min(1.0);
    Some(Copied {
        picture: Some(Picture { w: p.w, h: p.h, bytes: path.metadata().map_or(0, |m| m.len()), shot }),
        small: shot.then(|| p.shrink((p.w as f32 * k) as u32, (p.h as f32 * k) as u32)),
        kind: StashKind::Image(path.to_string_lossy().into_owned()),
    })
}

/// One row of pixels outside the reserved area. Never sample the bar itself,
/// even on a short display or with a large DPI. Keep no image after sampling.
pub struct TintRow {
    pub id: isize,
    pub at: Instant,
    pub x: i32,
    pub y: i32,
    pub width: i32,
}

fn edge_samples(row: &TintRow) -> Vec<Color> {
    use windows::Win32::Graphics::Gdi::*;
    let mut colors = Vec::with_capacity(25);
    unsafe {
        let dc = GetDC(None);
        if dc.0.is_null() { return colors; }
        // One display readback instead of synchronizing the GPU per pixel.
        let mem = CreateCompatibleDC(Some(dc));
        let line = CreateCompatibleBitmap(dc, row.width, 1);
        if !mem.0.is_null() && !line.0.is_null() {
            let old = SelectObject(mem, line.into());
            if !old.0.is_null() && BitBlt(mem, 0, 0, row.width, 1, Some(dc), row.x, row.y, SRCCOPY).is_ok() {
                for i in 0..25 {
                    let c = GetPixel(mem, (2*i+1) * row.width / 50, 0).0;
                    if c != u32::MAX {
                        colors.push(lunet_core::color::rgb((c & 255) << 16 | (c & 0xff00) | ((c >> 16) & 255)));
                    }
                }
            }
            if !old.0.is_null() { SelectObject(mem, old); }
        }
        if !line.0.is_null() { let _ = DeleteObject(line.into()); }
        if !mem.0.is_null() { let _ = DeleteDC(mem); }
        ReleaseDC(None, dc);
    }
    colors
}

pub fn tints(link: &Link) -> Sender<Vec<TintRow>> {
    let (tx, rx) = channel::<Vec<TintRow>>();
    let link = link.clone();
    thread("bar colours", move || {
        while let Ok(areas) = rx.recv() {
            for row in areas {
                if row.at.elapsed() > Duration::from_secs(2) { continue; }
                let colors = edge_samples(&row);
                if let Some(edge) = edge_color(&colors) {
                    // The median keeps isolated text, badges and blinking carets
                    // from pulling a dark taskbar towards bright colours.
                    link.send(Msg::BarTint(row.id, row.at, bar_tint(&colors).mix(bar_tint(&[edge]), 0.72), edge));
                }
            }
        }
    });
    tx
}

fn edge_color(samples: &[Color]) -> Option<Color> {
    if samples.is_empty() { return None; }
    let median = |channel: fn(&Color) -> f32| {
        let mut values: Vec<_> = samples.iter().map(channel).collect();
        let mid = values.len()/2;
        *values.select_nth_unstable_by(mid, f32::total_cmp).1
    };
    Some(Color { r: median(|c| c.r), g: median(|c| c.g), b: median(|c| c.b), a: 1.0 })
}

#[test]
fn sparse_text_does_not_flash_the_reserved_gutter() {
    let bg = lunet_core::color::rgb(0x272830);
    assert_eq!(edge_color(&[Color::WHITE, bg, bg, Color::BLACK, bg]), Some(bg));
    assert_eq!(edge_color(&[]), None);
}

fn bar_tint(samples: &[Color]) -> Color {
    let mut avg = Color::BLACK;
    let mut sum = 0.0;
    for &s in samples {
        let chroma = s.r.max(s.g).max(s.b) - s.r.min(s.g).min(s.b);
        let weight = 1.0 + 2.0 * chroma;
        sum += weight;
        avg = avg.mix(s, weight / sum);
    }
    // Retain the hue while keeping even white windows dark enough for the indicators.
    let min = avg.r.min(avg.g).min(avg.b);
    let channel = |v: f32| (0.02 + min * 0.18 + (v - min) * 0.49).min(0.32);
    Color { r: channel(avg.r), g: channel(avg.g), b: channel(avg.b), a: 1.0 }
}

#[test]
fn bar_colours_keep_text_and_quota_legible() {
    use lunet_core::color::rgb;
    for hex in [0, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffcc00, 0x222222] {
        let c = bar_tint(&[rgb(hex); 7]);
        assert!(c.contrast(Color::WHITE) > 7.0);
        assert!(c.contrast(rgb(0xff8528)) > 3.0);
    }
    let blue = bar_tint(&[rgb(0x2060ff); 7]);
    assert!(blue.b > blue.g && blue.g > blue.r);
}

#[derive(Clone, Copy)]
pub struct StatsAsk {
    pub disks: bool,
    pub disk_activity: bool,
    pub top: Option<bool>,
}

/// Measures the computer when asked: `Some(true)` also lists what takes the most memory, `Some(false)` processor.
pub fn stats(link: &Link) -> Sender<StatsAsk> {
    let (tx, rx) = channel::<StatsAsk>();
    let link = link.clone();
    thread("stats", move || {
        let mut s = os::stats::Sampler::default();
        while let Ok(mut ask) = rx.recv() {
            while let Ok(next) = rx.try_recv() {
                ask = next;
            }
            let now = s.sample(ask.disks, ask.disk_activity);
            let list = match ask.top {
                Some(m) => Some((m,s.top(6, m))),
                None => {
                    s.clear_top();
                    None
                }
            };
            link.send(Msg::Stats(now, list));
        }
    });
    tx
}

static APPS: AtomicU64 = AtomicU64::new(0);
pub fn library_apps() -> Vec<os::apps::App> {
    let mut apps=os::apps::installed();
    for game in os::apps::steam().into_iter().chain(os::apps::epic()) {
        let same = |a:&os::apps::App| {
            a.id==game.id || (!a.target.is_empty() && a.target.eq_ignore_ascii_case(&game.target))
                || (!a.id.starts_with("steam:") && !a.id.starts_with(os::apps::EPIC)
                    && a.name.trim().eq_ignore_ascii_case(game.name.trim()))
        };
        if let Some(app)=apps.iter_mut().find(|a|same(a)) {
            app.library_game |= game.library_game;
            if app.place.is_empty() {app.place=game.place;}
        } else {
            apps.push(game);
        }
    }
    apps
}
pub fn apps(link: &Link) {
    let link = link.clone();
    let turn = APPS.fetch_add(1, SeqCst) + 1;
    thread("apps", move || {
        // Quick to read, so the bar does not wait for the list of apps to have its pins.
        link.send(Msg::Pins(os::apps::taskbar_pins()));
        let mut v = library_apps();
        v.sort_by_key(|a| a.name.chars().flat_map(|c| lunet_core::search::fold(c).to_lowercase()).collect::<String>());
        // A newer scan has started in the meantime.
        if APPS.load(SeqCst) == turn {
            link.send(Msg::Apps(v));
        }
    });
}
/// Remove an app, and tell when it is gone. An uninstaller asks questions and starts others to do the
/// work, so what counts is the list of Windows. After ten minutes nobody waits any more.
pub fn uninstall(link: &Link, a: os::apps::App) {
    let link = link.clone();
    thread("uninstall", move || {
        let there = || match &a.remove {
            Remove::Entry(e) => os::apps::listed(e),
            Remove::Steam(_) => os::apps::steam().iter().any(|g| g.id == a.id),
            _ => false,
        };
        let done = match os::apps::uninstall(&a.remove) {
            Ok(false) => return,
            Ok(true) => {
                let mut turns = 0;
                while there() {
                    turns += 1;
                    if turns > 300 {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
                Ok(())
            }
            Err(e) => Err(e),
        };
        link.send(Msg::Uninstalled(a.id, a.name, done));
    });
}
pub fn describe(link: &Link, exe: String) {
    let link = link.clone();
    thread("name", move || {
        let name = os::wins::describe(&exe);
        link.send(Msg::Name(exe, name));
    });
}
// Phone Link stores both Windows peers and mobile devices. A link can persist
// while the phone is offline, so it must not be presented as a live connection.
fn phone_name(bytes: &[u8]) -> Option<String> {
    let root: serde_json::Value = serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes)).ok()?;
    let mut newest = None;
    for group in root.get("DeviceMetadatas")?.as_object()?.values() {
        let Some(records) = group.as_array() else { continue };
        for record in records {
            let device = &record["Metadata"];
            let fields = &device["Metadata"];
            let os = fields["OsName"].as_str().unwrap_or_default();
            if record["IsLinked"] != true || fields["IsEnabled"] == false
                || !["Android", "iOS", "iPhone OS"].iter().any(|mobile| os.eq_ignore_ascii_case(mobile)) {
                continue;
            }
            let name = ["DisplayName", "ModelName"].iter()
                .filter_map(|k| fields[*k].as_str().map(str::trim))
                .find(|s| !s.is_empty()).unwrap_or(os);
            let seen = device["LastSeenTime"].as_str().unwrap_or_default();
            if newest.is_none_or(|(last, _)| seen > last) {
                newest = Some((seen, name));
            }
        }
    }
    newest.map(|(_, name)| name.chars().filter(|c| !c.is_control()).take(96).collect())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkedPhone {
    pub name: String,
    pub battery: Option<u8>,
    pub connected: Option<bool>,
    pub bluetooth: Option<bool>,
    pub charging: Option<bool>,
    pub apps: Vec<(String, String)>,
}

fn phone_app_url(url: &str) -> Option<&str> {
    let query = url.strip_prefix("ms-phone:remoting?")?;
    if query.len() > 1024 || !query.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-.&=".contains(&c)) { return None; }
    let mut package = None;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=')?;
        if key.eq_ignore_ascii_case("packagename") {
            if package.is_some() || value.is_empty() || value == "yourphone.phonescreen" ||
                !value.bytes().all(|c| c.is_ascii_alphanumeric() || b"._".contains(&c)) { return None; }
            package = Some(value);
        }
    }
    package
}

fn recent_phone_apps(node: &serde_json::Value, out: &mut Vec<(String, String)>) {
    if out.len() >= 4 { return; }
    // Only inspect the app's outer tooltip and launch action. Notification
    // previews, individual senders, action titles and images stay in Phone Link.
    if let Some(url) = node["selectAction"]["url"].as_str() {
        if let Some(package) = phone_app_url(url) {
            let tip = node["tooltip"].as_str().unwrap_or_default();
            let label = ["сповіщення від ", "сповіщень від ", "notification from ", "notifications from "].iter()
                .find_map(|sep| tip.split_once(*sep).map(|(_, name)| name.trim()))
                .filter(|name| !name.is_empty() && name.len() <= 96 && !name.chars().any(char::is_control))
                .unwrap_or(package);
            if !out.iter().any(|(_, u)| phone_app_url(u) == Some(package)) {
                out.push((label.into(), url.into()));
            }
        }
        return;
    }
    for key in ["items", "columns"] {
        if let Some(items) = node[key].as_array() {
            for item in items { recent_phone_apps(item, out); }
        }
    }
}

fn phone_card(phone: &mut LinkedPhone, bytes: &[u8]) {
    let Ok(root) = serde_json::from_slice::<serde_json::Value>(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes)) else { return };
    let Some(body) = root["body"].as_array() else { return };
    // A cached card may refer to a phone that was subsequently unlinked.
    let Some(pos) = body.iter().position(|item| item["type"] == "TextBlock"
        && item["text"].as_str().is_some_and(|n| n.trim() == phone.name)) else { return };
    let Some(row) = body[pos+1..].iter().find(|item| item["type"] == "ColumnSet") else { return };
    let Some(columns) = row["columns"].as_array() else { return };
    for item in columns.iter().flat_map(|c| c["items"].as_array().into_iter().flatten()) {
        for label in ["altText", "tooltip"].iter().filter_map(|k| item[*k].as_str()) {
            let text = label.to_lowercase();
            if text.contains("bluetooth") {
                if ["вимкн", "turned off", "is off", "disabled"].iter().any(|k| text.contains(*k)) { phone.bluetooth = Some(false); }
                else if ["увімкн", "ввімкн", "turned on", "is on", "enabled"].iter().any(|k| text.contains(*k)) { phone.bluetooth = Some(true); }
            } else if text.contains("акумулятор") || text.contains("battery") || text.contains('%') {
                if let Some((before, _)) = text.split_once('%') {
                    phone.battery = before.trim_end().rsplit(|c: char| !c.is_ascii_digit()).next()
                        .and_then(|n| n.parse::<u8>().ok()).filter(|&n| n <= 100).or(phone.battery);
                }
                if text.contains("не заряджається") || text.contains("not charging") { phone.charging = Some(false); }
                else if text.contains("заряджається") || text.contains("charging") { phone.charging = Some(true); }
            } else if text.contains("не підключено") || text.contains("відключено") || text.contains("disconnected") || text.contains("not connected") {
                phone.connected = Some(false);
            } else if text.starts_with("підключено до") || text.starts_with("connected to") {
                phone.connected = Some(true);
            }
        }
    }
    for item in &body[pos+1..] { recent_phone_apps(item, &mut phone.apps); }
}

pub fn current_phone() -> Option<LinkedPhone> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).and_then(|p| {
            let root = p.join(r"Packages\Microsoft.YourPhone_8wekyb3d8bbwe");
            let load = |key: &str, fresh: bool| {
                let file = root.join(key);
                let info = file.metadata().ok()?;
                if info.len() > 2 * 1024 * 1024 || (fresh && info.modified().ok()?.elapsed().ok()? > Duration::from_secs(900)) { return None; }
                std::fs::read(file).ok()
            };
            let name = phone_name(&load(r"LocalCache\DeviceMetadataStorage.json", false)?)?;
            let mut info = LinkedPhone { name, ..Default::default() };
            if let Some(bytes) = load(r"LocalState\StartMenu\StartMenuCompanion.json", true) { phone_card(&mut info, &bytes); }
            Some(info)
        })
}
pub fn linked_phone(link: &Link) {
    let link = link.clone();
    thread("phone-link", move || {
        link.send(Msg::LinkedPhone(current_phone()));
    });
}

#[test]
fn phone_card_checks_identity_and_launch_protocol() {
    let body = serde_json::json!({"body":[
        {"type":"TextBlock","text":"Example"},
        {"type":"ColumnSet","columns":[{"items":[{"altText":"Підключено до ПК"},{"tooltip":"Bluetooth вимкнено"},{"tooltip":"Залишилося 56% заряду акумулятора"}]}]},
        {"items":[{"tooltip":"1 нове сповіщення від App","selectAction":{"url":"ms-phone:remoting?packagename=com.example"}},
            {"selectAction":{"url":"file:///example"}}]}
    ]});
    let mut phone = LinkedPhone::default();
    phone_card(&mut phone, body.to_string().as_bytes());
    assert_eq!(phone.battery, None);
    phone.name = "Example".into();
    phone_card(&mut phone, body.to_string().as_bytes());
    assert_eq!((phone.battery, phone.connected, phone.bluetooth), (Some(56), Some(true), Some(false)));
    assert_eq!(phone.apps, vec![("App".to_string(), "ms-phone:remoting?packagename=com.example".to_string())]);
    assert!(phone_app_url("ms-phone:remoting?packagename=foo&cmd=foo:bar").is_none());
}

#[test]
fn phone_link_prefers_last_seen_linked_mobile() {
    let data = serde_json::json!({"DeviceMetadatas": {"account": [
        {"IsLinked": true, "Metadata": {"LastSeenTime": "2025", "Metadata": {"OsName":"Android", "DisplayName":"old"}}},
        {"IsLinked": true, "Metadata": {"LastSeenTime": "2026", "Metadata": {"OsName":"iOS", "ModelName":"mobile"}}},
        {"IsLinked": true, "Metadata": {"LastSeenTime": "2027", "Metadata": {"OsName":"Windows"}}},
        {"IsLinked": false, "Metadata": {"LastSeenTime": "2027", "Metadata": {"OsName":"Android"}}},
        {"IsLinked": true, "Metadata": {"LastSeenTime": "2027", "Metadata": {"OsName":"iOS", "IsEnabled":false}}}
    ]}});
    assert_eq!(phone_name(data.to_string().as_bytes()).as_deref(), Some("mobile"));
    assert!(phone_name(b"{}").is_none());
    assert!(phone_name(b"invalid").is_none());
}

pub fn recent_files(link:&Link) {
    let link = link.clone();
    thread("recent",move || link.send(Msg::RecentFiles(os::apps::recent(12))));
}
pub fn wallpapers(link: &Link) {
    let link = link.clone();
    thread("wallpapers", move || link.send(Msg::Wallpapers(os::wallpaper::choices(60))));
}

static QUERY: AtomicU64 = AtomicU64::new(0);
pub fn files(link: &Link, query: String) {
    let link = link.clone();
    let turn = QUERY.fetch_add(1, SeqCst) + 1;
    thread("files", move || {
        const MAX: usize = 8;
        // Something else may be typed in the meantime.
        let current = || QUERY.load(SeqCst) == turn;
        let mut hits = os::files::search(&query, MAX).unwrap_or_default();
        if current() {
            link.send(Msg::Files(query.clone(), hits.clone()));
        }
        if hits.len() < MAX && current() {
            let more = os::files::elsewhere(&query, MAX - hits.len());
            if !more.is_empty() && current() {
                hits.extend(more);
                link.send(Msg::Files(query, hits));
            }
        }
    });
}

pub fn weather(link: &Link, t: &Town) {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.3}&longitude={:.3}&current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code,is_day&hourly=temperature_2m,weather_code,precipitation_probability&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=7",
        t.lat, t.lon
    );
    let link = link.clone();
    let town = t.clone();
    thread("weather", move || link.send(Msg::Weather(town, os::web::get(&url).ok().and_then(|j| feeds::weather(&j)))));
}
pub fn towns(link: &Link, name: &str) {
    // It knows `zh`, but not `zh-tw`.
    let lang = lunet_core::i18n::language_code().split('-').next().unwrap_or("en");
    let url = format!("https://geocoding-api.open-meteo.com/v1/search?count=6&language={lang}&name={}", lunet_core::search::encode(name));
    let link = link.clone();
    thread("towns", move || link.send(Msg::Towns(os::web::get(&url).map(|j| feeds::towns(&j)).unwrap_or_default())));
}
/// Calendars from last year to next year; a calendar that cannot be fetched keeps its last copy.
pub fn calendars(link: &Link, urls: Vec<String>) {
    let link = link.clone();
    thread("calendars", move || {
        let today = Date::of(os::util::local_now());
        let dir = data_dir().join("calendars");
        let _ = std::fs::create_dir_all(&dir);
        let mut all = vec![];
        for u in &urls {
            let copy = dir.join(format!("{:016x}.ics", hash(u)));
            let text = match os::web::get(u) {
                Ok(t) if t.contains("BEGIN:VCALENDAR") => {
                    let _ = lunet_core::store::write_atomic(&copy, t.as_bytes());
                    t
                }
                _ => std::fs::read_to_string(&copy).unwrap_or_default(),
            };
            all.extend(ics::events(&text, today.add(-60), today.add(370), &to_local));
        }
        all.sort_by_key(|e| e.start);
        link.send(Msg::Events(all));
    });
}
fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}
pub fn github(link: &Link, user: &str) {
    if user.is_empty() || !user.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return;
    }
    let url = format!("https://github.com/users/{user}/contributions");
    let link = link.clone();
    thread("github", move || {
        if let Ok(t) = os::web::get(&url) {
            link.send(Msg::Github(feeds::contributions(&t)));
        }
    });
}

/// Where the status line command leaves what Claude Code told it.
pub fn claude_file() -> PathBuf {
    data_dir().join("claude.json")
}
fn age(p: &std::path::Path) -> Option<i64> {
    Some(p.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
}
/// What the search for limits came upon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// A change to local sign-in state can mean a different account.
    pub codex_since: Option<i64>,
    /// Accounts T3 Code knows; `None` when it is not on this PC.
    pub t3: Option<usize>,
    /// The Claude app writes its limits down here.
    pub claude: bool,
    pub claude_sessions: bool,
    /// Accounts in each source of one's own.
    pub own: Vec<usize>,
}

/// Where T3 Code keeps the state of its providers, one file for each.
fn t3_files() -> Option<Vec<PathBuf>> {
    let dir = std::fs::read_dir(os::agents::root()?.join("caches")).ok()?;
    let mut v: Vec<_> = dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    v.sort();
    Some(v)
}
pub fn agents(link: &Link) {
    let link = link.clone();
    thread("agents", move || {
        let rows = os::agents::root().and_then(|r| os::agents::read(&r));
        link.send(Msg::Agents(rows.map(|r| lunet_core::agents::agents(&r))));
    });
}
// A CodeBurn report is scoped to exactly one provider. A missing quota
// window (for example, no Claude status line) does not erase local usage.
fn has_claude_projects() -> bool {
    let dirs = std::env::var_os("CLAUDE_CONFIG_DIRS").filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()));
    match dirs {
        Some(v) => std::env::split_paths(&v).any(|p| p.is_absolute() && p.join("projects").is_dir()),
        None => std::env::var_os("USERPROFILE").is_some_and(|p| PathBuf::from(p).join(".claude/projects").is_dir()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider { Codex, Claude }

impl Provider {
    pub fn id(self) -> &'static str {
        match self { Self::Codex => "codex", Self::Claude => "claude" }
    }

    pub fn for_id(id: &str) -> Option<Self> {
        match id { "codex" => Some(Self::Codex), "claude" => Some(Self::Claude), _ => None }
    }
}

#[derive(Default)]
pub struct SpendCache {
    pub budget_pending: bool,
    pub measured:Option<i64>,
    pub totals: Option<(u64, f64)>,
    pub recent: Option<(Date, f64, f64)>,
    detail: bool,
    pub loading: bool,
    pub failed: bool,
    checked: Option<Instant>,
}

impl SpendCache {
    const COOLDOWN: Duration = Duration::from_secs(90);
    pub fn budget_wait(&self) -> Duration {
        self.checked.filter(|_| self.detail).map_or(Duration::ZERO, |t| Self::COOLDOWN.saturating_sub(t.elapsed()))
    }
    fn begin(&mut self, detail: bool, force: bool) -> bool {
        if self.loading || (!force && (!detail || self.detail)
            && self.checked.is_some_and(|t| t.elapsed() < Self::COOLDOWN)) { return false; }
        self.detail = detail;
        if detail { self.budget_pending = false; }
        self.loading = true;
        true
    }

    pub fn finish(&mut self, value: Option<Spend>) {
        self.loading = false;
        self.checked = Some(Instant::now());
        self.failed = value.is_none();
        if let Some(v) = value {
            self.measured=Some(lunet_platform::util::now());
            self.totals = Some(v.total);
            self.recent = v.recent;
        }
    }
}

#[derive(Default)]
pub struct Lifetime {
    #[cfg(feature = "portable")]
    codeburn: Arc<std::sync::OnceLock<codeburn_bundle::Bundle>>,
    pub codex: SpendCache,
    pub claude: SpendCache,
    pub rate: Option<ExchangeRates>,
    pub rate_loading: bool,
    pub rate_checked: Option<Instant>,
}

impl Lifetime {
    pub fn data(&self, p: Provider) -> &SpendCache {
        match p { Provider::Claude => &self.claude, Provider::Codex => &self.codex }
    }

    pub fn cache(&mut self, p: Provider) -> &mut SpendCache {
        match p { Provider::Claude => &mut self.claude, Provider::Codex => &mut self.codex }
    }

    pub fn refresh(&mut self, link: &Link, providers: &[(Provider, bool)], currency: &str, force: bool) {
        if providers.is_empty() { return; }
        let mut pending = Vec::new();
        for &(provider, detail) in providers {
            if self.cache(provider).begin(detail, force) { pending.push((provider, detail)); }
        }
        if !pending.is_empty() {
            let sender = link.clone();
            #[cfg(feature = "portable")]
            let cache = self.codeburn.clone();
            thread("CodeBurn totals", move || {
                // Do not run two full lifetime scans at once.
                for (provider, detail) in pending {
                    #[cfg(feature = "portable")]
                    let v = get_spend(provider, detail, &cache);
                    #[cfg(not(feature = "portable"))]
                    let v = get_spend(provider, detail);
                    sender.send(Msg::Lifetime(provider, v));
                }
            });
        }
        if currency != "USD" && !self.rate_loading && self.rate_checked.is_none_or(|t| t.elapsed() >= Duration::from_secs(3600)) {
            self.rate_loading = true;
            let sender = link.clone();
            thread("NBU exchange rates", move || sender.send(Msg::Dollar(dollar())));
        }
    }
}

#[derive(Clone, Debug)]
pub struct Spend {
    pub total: (u64, f64),
    pub recent: Option<(Date, f64, f64)>,
}
fn parse_spend(provider: Provider,raw:&[u8],extended:bool,today:Date)->Option<Spend> {
    if !extended{return provider_totals(provider, raw).map(|total|Spend{total,recent:None})}
    if raw.len()>16<<20{return None}
    let report:serde_json::Value=serde_json::from_slice(raw).ok()?;
    // CodeBurn honours the user's display currency. A different currency
    // must never silently acquire a dollar sign.
    if report["currency"]!="USD"{return None}
    let all=&report["overview"];
    let tokens=["input","output","cacheRead","cacheWrite"].iter()
        .try_fold(0u64,|n,k|n.checked_add(all["tokens"][k].as_u64()?))?;
    let cost=all["cost"].as_f64().filter(|n|n.is_finite()&&*n>=0.)?;
    let iso=|d:Date|format!("{:04}-{:02}-{:02}",d.y,d.m,d.d);
    let date=iso(today);
    let earliest=iso(Date::from_days(today.days()-6));
    let(mut day,mut week)=(0.,0.);
    for r in report["daily"].as_array()?{
        let at=r["date"].as_str()?;
        if at<earliest.as_str() || at>date.as_str(){continue}
        let n=r["cost"].as_f64().filter(|n|n.is_finite()&&*n>=0.)?;
        if at==date{day+=n}
        week+=n;
    }
    if !week.is_finite() || (tokens == 0 && cost == 0. && report["daily"].as_array()?.is_empty()) {return None}
    Some(Spend{total:(tokens,cost),recent:Some((today,day,week))})
}
#[test]
fn a_burst_during_a_scan_gets_one_last_cost_read() {
    let mut c = SpendCache::default();
    assert!(c.begin(true, false));
    c.budget_pending = true;
    assert!(!c.begin(true, true));
    c.finish(None);
    assert!(c.budget_pending && !c.budget_wait().is_zero());
    assert!(!c.begin(true, false));
    c.checked = Some(Instant::now() - SpendCache::COOLDOWN);
    assert!(c.budget_wait().is_zero() && c.begin(true, false));
    assert!(!c.budget_pending);
}

#[test]
fn codeburn_tracks_providers_and_failures_independently() {
    let mut data = Lifetime::default();
    let now = Date::new(2026,12,31);
    assert!(data.codex.begin(true, false));
    assert!(data.claude.begin(true, false));
    assert!(!data.claude.begin(true, true));
    assert_eq!(spend_args(Provider::Claude,"report")[2], "claude");
    assert_eq!(spend_args(Provider::Codex,"models")[2], "codex");
    data.cache(Provider::Claude).finish(Some(Spend { total: (12,1.25), recent:Some((now,1.,1.25)) }));
    data.cache(Provider::Codex).finish(None);
    assert!(data.codex.failed && !data.claude.failed);
    assert!(data.codex.totals.is_none());
    assert_eq!(data.claude.totals, Some((12,1.25)));
    assert!(!data.claude.begin(true, false));
    assert!(data.claude.begin(true, true));
    data.claude.finish(None);
    assert_eq!(data.claude.recent, Some((now,1.,1.25)));
}

#[test]
fn daily_rows_only_use_the_last_seven_local_days() {
    let raw=br#"{"currency":"USD","overview":{"tokens":{"input":1,"output":2,"cacheRead":3,"cacheWrite":4},"cost":50},"daily":[{"date":"2026-12-26","cost":22},{"date":"2026-12-27","cost":6},{"date":"2027-01-02","cost":11},{"date":"2027-01-03","cost":1}]}"#;
    let now = Date::new(2027, 1, 2);
    let spend = parse_spend(Provider::Codex,raw, true, now).unwrap();
    assert_eq!(parse_spend(Provider::Claude,raw,true,now).unwrap().recent, spend.recent);
    assert_eq!(spend.total, (10, 50.));
    assert_eq!(spend.recent, Some((now, 11., 17.)));
    assert!(parse_spend(Provider::Claude,&String::from_utf8_lossy(raw).replace("USD", "EUR").into_bytes(), true, now).is_none());
}
pub fn codeburn(provider: Provider) -> Option<Spend> {
    #[cfg(feature = "portable")]
    let spend = get_spend(provider, true, &Default::default());
    #[cfg(not(feature = "portable"))]
    let spend = get_spend(provider, true);
    spend
}

fn spend_args<'a>(provider: Provider, op: &'a str) -> [&'a str; 7] {
    [op, "--provider", provider.id(), "--period", "lifetime", "--format", "json"]
}

fn provider_totals(provider: Provider, data: &[u8]) -> Option<(u64, f64)> {
    let rows: Vec<serde_json::Value> = serde_json::from_slice(data).ok()?;
    let mut tokens = 0u64;
    let mut usd = 0.0;
    let mut found = false;
    for row in rows.iter().filter(|row| row["provider"] == provider.id()) {
        tokens = tokens.checked_add(row["totalTokens"].as_u64()?)?;
        usd += row["costUSD"].as_f64().filter(|c| *c >= 0.)?;
        found = true;
    }
    (found && usd.is_finite() && usd >= 0.0).then_some((tokens, usd))
}

#[cfg(feature = "portable")]
mod codeburn_bundle;

#[cfg(feature = "portable")]
fn get_spend(provider: Provider, extended: bool, cache: &std::sync::OnceLock<codeburn_bundle::Bundle>) -> Option<Spend> {
    let bundle = codeburn_bundle::Bundle::cached(cache)?;
    let query = |detail| {
        let output = bundle.query(provider, if detail { "report" } else { "models" })?;
        parse_spend(provider, &output, detail, Date::of(to_local(os::util::now())))
    };
    query(extended).or_else(|| if extended { query(false) } else { None })
}

#[cfg(not(feature="portable"))]
fn get_spend(provider: Provider, extended: bool) -> Option<Spend> {
    desktop_spend(provider, extended).or_else(|| if extended { desktop_spend(provider, false) } else { None })
}

#[cfg(not(feature="portable"))]
fn desktop_spend(provider: Provider, extended:bool) -> Option<Spend> {
    let op=if extended{"report"}else{"models"};
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;
    let npm = PathBuf::from(std::env::var_os("APPDATA")?).join("npm");
    let cli = npm.join("codeburn.cmd");
    if !cli.is_file() {
        return None;
    }
    let result =
        std::process::Command::new(cli).current_dir(npm).args(spend_args(provider, op)).creation_flags(CREATE_NO_WINDOW.0).output().ok()?;
    if !result.status.success() {
        return None;
    }
    parse_spend(provider, &result.stdout,extended,Date::of(to_local(os::util::now())))
}

/// One NBU snapshot for all destinations. The selected code stays local.
#[derive(Debug)]
pub struct ExchangeRates {
    date: String,
    per_dollar: std::collections::BTreeMap<String, f64>,
}

impl ExchangeRates {
    fn parse(body: &str) -> Option<Self> {
        let data: serde_json::Value = serde_json::from_str(body).ok()?;
        let rows = data.as_array()?;
        let usd = rows.iter().find(|row| row["cc"] == "USD")?;
        let date = usd["exchangedate"].as_str()?;
        let positive = |v: &serde_json::Value| v["rate"].as_f64().filter(|r| r.is_finite() && *r > 0.);
        let base = positive(usd)?;
        if date.len() != 10 { return None; }
        let mut per_dollar = std::collections::BTreeMap::from([("UAH".to_owned(), base)]);
        for row in rows {
            let Some(code) = row["cc"].as_str() else { continue };
            if matches!(code, "USD" | "UAH") || !lunet_core::config::CURRENCIES.contains(&code) || row["exchangedate"] != date { continue; }
            let Some(quote) = positive(row) else { continue };
            let cross = base / quote;
            if cross.is_finite() && cross > 0. { per_dollar.insert(code.into(), cross); }
        }
        Some(Self { date: date.into(), per_dollar })
    }

    pub fn quote(&self, code: &str) -> Option<(f64, &str)> {
        Some((*self.per_dollar.get(code)?, &self.date))
    }
}

pub fn dollar() -> Option<ExchangeRates> {
    let body = os::web::get("https://bank.gov.ua/NBUStatService/v1/statdirectory/exchange?json").ok()?;
    ExchangeRates::parse(&body)
}

#[test]
fn convert_with_one_date_and_no_usd_duplication() {
    let body = r#"[
        {"cc":"USD","rate":40,"exchangedate":"31.12.2026"},
        {"cc":"EUR","rate":50,"exchangedate":"31.12.2026"},
        {"cc":"JPY","rate":0.25,"exchangedate":"31.12.2026"},
        {"cc":"CZK","rate":2,"exchangedate":"30.12.2026"},
        {"cc":"PLN","rate":0,"exchangedate":"31.12.2026"}
    ]"#;
    let table = ExchangeRates::parse(body).unwrap();
    assert_eq!(table.quote("UAH").unwrap().0, 40.);
    assert_eq!(table.quote("EUR"), Some((0.8, "31.12.2026")));
    assert_eq!(table.quote("JPY").unwrap().0, 160.);
    for bad in ["USD", "PLN", "CZK", "XYZ"] { assert!(table.quote(bad).is_none()); }
    assert!(ExchangeRates::parse("[]").is_none());
}

#[test]
fn lifetime_keeps_providers_separate_and_uses_totals_once() {
    let data = br#"[{"provider":"codex","totalTokens":3200000000,"cacheReadTokens":999,"costUSD":1.234},{"provider":"other","totalTokens":9999,"costUSD":900},{"provider":"claude","totalTokens":900,"costUSD":0.9},{"provider":"codex","totalTokens":2100000000,"costUSD":2}]"#;
    assert_eq!(provider_totals(Provider::Claude, data), Some((900, 0.9)));
    assert_eq!(provider_totals(Provider::Codex, data), Some((5300000000, 3.234)));
    assert_eq!(provider_totals(Provider::Codex, b"[]"), None);
    assert_eq!(provider_totals(Provider::Codex, br#"[{"provider":"codex","totalTokens":12}]"#), None);
}

pub mod limits;

/// Custom sources and the other tools keep their normal refresh intervals.
fn other_limits(link: &Link, cfg: &lunet_core::config::Ai, request: u64) {
    let (link, cfg) = (link.clone(), cfg.clone());
    thread("limits", move || {
        let f = claude_file();
        let app = claude_app_file();
        let claude = app.is_some();
        let mut all = vec![];
        if cfg.claude {
            all.extend(std::fs::read_to_string(&f).ok().and_then(|t| usage::claude(&t, age(&f)?)));
            all.extend(app.and_then(claude_app));
        }
        let files = t3_files();
        let mut t3: Vec<Plan> = files.iter().flatten().filter_map(|f| usage::t3(&std::fs::read_to_string(f).ok()?)).collect();
        // It reads all accounts together, so one that stayed behind was removed there.
        let newest = t3.iter().map(|p| p.seen).max().unwrap_or(0);
        t3.retain(|p| p.seen > newest - 86400);
        let mut found = Found { codex_since: None, t3: files.map(|_| t3.len()), claude, claude_sessions: has_claude_projects(), own: vec![] };
        if cfg.t3 {
            all.extend(t3);
        }
        for s in &cfg.sources {
            let own = match s.starts_with("https://") {
                true => usage::own(&fetched(s), s, os::util::now()),
                false => std::fs::read_to_string(s).map(|t| usage::own(&t, s, age(s.as_ref()).unwrap_or(0))).unwrap_or_default(),
            };
            found.own.push(own.len());
            all.extend(own);
        }
        link.send(Msg::Limits(limits::Update::Sources(request, all, found)));
    });
}
/// A page, asked for at most every five minutes.
fn fetched(url: &str) -> String {
    static KEPT: Mutex<Vec<(String, Instant, String)>> = Mutex::new(vec![]);
    let mut kept = KEPT.lock().unwrap();
    if let Some(k) = kept.iter().find(|k| k.0 == url && k.1.elapsed().as_secs() < 290) {
        return k.2.clone();
    }
    let text = os::web::get(url).unwrap_or_default();
    kept.retain(|k| k.0 != url);
    kept.push((url.into(), Instant::now(), text.clone()));
    text
}
type Dated = (std::time::SystemTime, PathBuf);
/// In the folder of the Claude app: there is one for each edition of it.
fn claude_app_file() -> Option<Dated> {
    const NAME: &str = "plan-usage-history.json";
    let dir = |v: &str| std::env::var_os(v).map(PathBuf::from);
    let editions = std::fs::read_dir(dir("LOCALAPPDATA")?.join("Claude-Data")).into_iter().flatten().flatten().map(|e| e.path());
    let files = editions.chain(dir("APPDATA").map(|d| d.join("Claude"))).map(|d| d.join(NAME));
    files.filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f))).max_by_key(|f| f.0)
}
fn claude_app(f: Dated) -> Option<Plan> {
    // It is written a few times an hour and looked at more often.
    static KEPT: Mutex<Option<(Dated, String)>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap();
    if kept.as_ref().is_none_or(|k| k.0 != f) {
        let text = std::fs::read_to_string(&f.1).ok()?;
        *kept = Some((f, text));
    }
    usage::claude_app(&kept.as_ref()?.1, os::util::now())
}
fn codex_home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME").filter(|p| !p.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".codex")))
}
/// `screens`: the ones that need a blurred picture, as id, x, y, width, height.
pub fn wallpaper(link: &Link, epoch: u64, preblurred: bool, main: (i32, i32), screens: Vec<(isize, i32, i32, i32, i32)>) {
    let link = link.clone();
    thread("wallpaper", move || {
        let small = os::wallpaper::pixels(&os::wallpaper::current(main.0, main.1), 320, 180);
        let accent = lunet_core::color::accent(&small.rgba());
        // Wallpaper mode uses one inexpensive pre-blurred background for all
        // panels. The stable taskbar frame is blurred once, on the GPU, using
        // the radius of the current scene. Preserve enough detail for low radii.
        // Avoid upscaling a 1/3-size texture under a low-radius blur. Bound
        // texture memory on 4K/8K, and keep the pre-blur footprint in pixels.
        let frames = screens
            .into_iter()
            .map(|(id, x, y, w, h)| {
                let cap = if preblurred { 960. } else { 2560. };
                let factor = (cap / w.max(h).max(1) as f32).min(if preblurred { 0.25 } else { 1. });
                let size = |px: i32| (px as f32 * factor).round().max(1.) as u32;
                let mut p = os::wallpaper::pixels(&os::wallpaper::current(x + w / 2, y + h / 2), size(w), size(h));
                if preblurred { p.blur((72. * factor).round().max(1.) as usize); }
                use std::hash::{DefaultHasher, Hash, Hasher};
                // Compare on the worker so a display refresh never scans MB on the UI thread.
                let mut fingerprint = DefaultHasher::new();
                (p.w, p.h, &p.bgra).hash(&mut fingerprint);
                (id, fingerprint.finish(), p)
            })
            .collect();
        link.send(Msg::Wallpaper(epoch, preblurred, small, accent, frames));
    });
}

/// Let the user choose a picture for an app.
pub fn choose_icon(link: &Link, id: String) {
    let link = link.clone();
    os::util::picker_thread("icon", move || {
        if let Some(p) = crate::pick::file() {
            link.send(Msg::ChosenIcon(id, p));
        }
    });
}
