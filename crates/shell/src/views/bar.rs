//! The bar: the islands and the pill at rest.
use crate::state::*;
use crate::ui::*;
use lunet_compose::painter::Shared;
use lunet_compose::Align;
use lunet_core::agents::Phase;
use lunet_core::color::{Color, Palette};
use lunet_core::config::{Ai, Count, Detail, DiskShows, Island};
use lunet_core::date::{countdown, minutes, Date};
use lunet_core::feeds::Sky;
use lunet_core::i18n::{plural, span, tr, weekday_short};
use lunet_core::{rect, Rect};

pub const H: f32 = 40.0;
pub const PILL_H: f32 = 46.0;
pub const SLOT: f32 = 42.0;
pub fn slot(ctx: Ctx) -> f32 {
    match ctx.density {
        Density::Regular => SLOT,
        Density::Close => 36.0,
        Density::Compact => 32.0,
        Density::Minimal => 30.0,
    }
}
pub const QUOTA_ORANGE: Color = lunet_core::color::rgb(0xff8528);
pub fn codex_color(st: &State) -> Color {
    Color::parse(&st.cfg.ai.codex_color).unwrap_or(QUOTA_ORANGE)
}
/// The sprite of the mark, among those of the apps.
use crate::icon_order::START;
/// The picture of a screenshot in the pill.
const SHOT_H: f32 = 34.0;
const SHOT_GAP: f32 = 6.0;
pub const SHOT_ROUND: f32 = 10.0;
pub const CODE_SIZE: (f32, f32) = (400.0, 196.0);

/// Lays things out from left to right. Without a painter it only measures.
struct Flow<'u, 'a, 'p> {
    ui: Option<&'u mut Ui<'a, 'p>>,
    sh: &'u Shared,
    c: Palette,
    x: f32,
    h: f32,
}
impl<'a, 'p> Flow<'_, 'a, 'p> {
    fn add(&mut self, w: f32, f: impl FnOnce(&mut Ui<'a, 'p>, Rect)) {
        let r = rect(self.x, 0.0, w, self.h);
        if let Some(ui) = &mut self.ui {
            f(ui, r);
        }
        self.x += w;
    }
    fn gap(&mut self, w: f32) {
        self.x += w;
    }
    fn text(&mut self, s: &str, size: f32, weight: u16, col: Color) {
        self.sized(s, s, size, weight, col);
    }
    /// Text in the space `like` would take, so that the island does not twitch with every digit.
    fn sized(&mut self, s: &str, like: &str, size: f32, weight: u16, col: Color) {
        let w = self.sh.measure(s, size, weight, None).0.max(self.sh.measure(like, size, weight, None).0).ceil() + 1.0;
        self.add(w, |ui, r| ui.text(s, r, size, weight, col));
    }
    fn icon(&mut self, glyph: char, size: f32, col: Color) {
        self.add(size + 2.0, |ui, r| ui.p.icon(glyph, r, size, col));
    }
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, i: Island) -> (f32, f32) {
    let h = if i == Island::Pill { PILL_H } else { H };
    let mut f = Flow { ui: None, sh, c: st.pal, x: 0.0, h };
    island(&mut f, st, ctx, i);
    (f.x.ceil(), h)
}
pub fn draw(ui: &mut Ui, i: Island) {
    let (st, ctx, c, h) = (ui.st, ui.ctx, ui.c, ui.p.area().h);
    let sh = ui.p.shared();
    if let Some(whole) = whole(st, i) {
        let a = ui.p.area();
        let mut hit=a;
        if i == Island::Pill && st.pill() == Pill::Idle && (st.cfg.bar.continuous || st.cfg.bar.obsidian) {
            let d = a.w.min(a.h);
            hit = a.center(d, d);
        }
        if i==Island::Ai && st.cfg.bar.continuous && st.obsidian() {hit.cut_right(10.);}
        let s = ui.spot(hit, &whole.0, hit.h / 2.0, whole.1);
        s.alt = Act::Open(What::Menu(Menu::Bar));
        s.detail = detail(st, i);
        s.take = st.shot.map(|s| s.id).filter(|_| i == Island::Pill && st.pill() == Pill::Shot);
        // Without words on it, it says them when pointed at.
        s.tip = match i {
            _ if ctx.fit.compact(i)=>Some(format!("{}  {}",s.label,s.detail)),
            Island::Pill if (st.obsidian() || ctx.density.compact()) && st.pill() == Pill::Media => Some(s.label.clone()),
            Island::Pill if (st.cfg.bar.continuous || st.cfg.bar.obsidian) && st.pill() == Pill::Idle => Some(s.label.clone()),
            Island::Ai if st.cfg.ai.open_on_hover => None,
            Island::Ai if st.codex_done.is_some() => Some(s.detail.clone()),
            Island::Ai if st.cfg.bar.continuous || st.cfg.bar.obsidian => Some(if s.detail.is_empty() { s.label.clone() } else { s.detail.clone() }),
            Island::Memory | Island::Disk | Island::Network if st.cfg.bar.continuous || st.cfg.bar.obsidian => Some(format!("{}  {}", s.label, s.detail)),
            Island::Ai if st.cfg.ai.detail == Detail::Rings => Some(s.detail.clone()),
            Island::ShowDesktop => Some(s.label.clone()),
            _ => None,
        };
    }
    island(&mut Flow { ui: Some(ui), sh, c, x: 0.0, h }, st, ctx, i);
}

/// What an island says, in words.
fn detail(st: &State, i: Island) -> String {
    let s = &st.stats;
    match i {
        Island::Memory if s.mem_total > 0 => format!("{}, {}", percent(s.mem_used as f32 / s.mem_total as f32), bytes(s.mem_used)),
        Island::Cpu => percent(s.cpu),
        Island::Disk => s.disks.first().map_or(String::new(), |d| match st.cfg.bar.disk {
            DiskShows::Free => format!("{}: {}", d.letter, tr("{} free").replace("{}", &bytes(d.free))),
            DiskShows::Activity => format!("{}: {}", d.letter, tr("{} active").replace("{}", &percent(d.busy))),
        }),
        Island::Network => format!("{} {}, {} {}", tr("Download"), speed(s.down), tr("Upload"), speed(s.up)),
        Island::Ai => {
            let all: Vec<_> = on_bar(st).map(|(p, w)| {
                let value = percent(st.cfg.ai.shown(w.used / 100.0));
                if p.id == "codex" && p.seen > 0 {
                    let time = st.clock(lunet_core::date::minutes(lunet_platform::util::to_local(p.seen)));
                    format!("{} {} · {} · {}", p.name, value, super::widgets::window_name(&w), time)
                } else { format!("{} {}", p.name, value) }
            }).collect();
            let what = if st.cfg.ai.count == Count::Left && !all.is_empty() { format!("{} ", tr("Left:")) } else { String::new() };
            let limits = what + &all.join(", ");
            if let Some(status) = codex_work(st) {
                format!("{status} · {limits}")
            } else if let Some(at) = st.codex_done.filter(|_| codex_shortcut(st)) {
                let time = st.clock(lunet_core::date::minutes(lunet_platform::util::to_local(at)));
                format!("{} · {time}  |  {limits}", tr("Codex finished the task"))
            } else {
                limits
            }
        }
        Island::ScreenTime => span(st.screen.total(Date::of(st.now))),
        _ => String::new(),
    }
}

/// Islands that are one big button: what they are called and what they open.
pub(super) fn whole(st: &State, i: Island) -> Option<(String, Act)> {
    let w = |s: &'static str| Some((tr(s).to_string(), Act::Toggle(What::Widget(i))));
    match i {
        Island::Pill => Some(match st.pill() {
            Pill::Agents => match st.busy_agents()[..] {
                [a] => (format!("{}: {}", a.title, doing(a.phase)), Act::Agent(a.id.clone())),
                _ => ("T3 Code".into(), st.t3().map_or(Act::Toggle(What::Home), |a| Act::App(a.id.clone()))),
            },
            Pill::Shot => (tr("Screenshot").into(), Act::Open(What::Shot)),
            Pill::Media => (st.track.as_ref().map(|t| format!("{} – {}", t.title, t.artist))?, Act::Toggle(What::Player)),
            _ => (tr("Home").to_string(), Act::Toggle(What::Home)),
        }),
        Island::Memory => w("Memory"),
        Island::Cpu => w("Processor"),
        Island::Disk => w("Disks"),
        Island::Network => w("Network"),
        Island::Ai => w("AI limits"),
        Island::Github => w("GitHub"),
        Island::ScreenTime => w("Screen time"),
        Island::Wallpaper => w("Wallpaper"),
        Island::ShowDesktop => Some((super::settings::island_name(i).into(), Act::ShowDesktop)),
        Island::Status | Island::Apps | Island::Tray | Island::Controls(_) => None,
    }
}

/// The AI accounts on the bar, each with the limit that stands for it.
fn on_bar(st: &State) -> impl Iterator<Item = (&lunet_core::usage::Plan, lunet_core::usage::Window)> {
    let seats = lunet_core::usage::seats(&st.cfg.ai, &st.accounts);
    st.accounts.iter().zip(seats).filter(|x| x.1 == lunet_core::config::Seat::Bar).filter_map(|(p, _)| Some((p, p.main(st.cfg.ai.number, utc(st))?)))
}

/// Follow the user's seat choices. Only prefer Codex among accounts already on the bar.
pub fn featured_plan(st: &State) -> Option<(&lunet_core::usage::Plan, lunet_core::usage::Window)> {
    on_bar(st).min_by_key(|(p, _)| (!p.id.eq_ignore_ascii_case("codex"), !p.maker.eq_ignore_ascii_case("codex")))
}

// The Windows package can use the display name ChatGPT. Identify its actual
// application ID, not the command-line process or the separate runtime.
pub fn codex_shortcut(st: &State) -> bool {
    st.cfg.bar.order.contains(&Island::Ai) && featured_plan(st)
        .is_some_and(|(p, _)| p.id.eq_ignore_ascii_case("codex") || p.maker.eq_ignore_ascii_case("codex"))
}

pub fn codex_package(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    id.starts_with("openai.codex_") && id.ends_with("!app")
}

pub(crate) fn codex_window(st: &State, w: &lunet_platform::wins::Win) -> bool {
    codex_package(&w.aumid) || st.owner.get(&w.hwnd).is_some_and(|id| codex_package(id))
        || w.exe.to_ascii_lowercase().contains(r"\windowsapps\openai.codex_")
}

// The window can disappear while Codex keeps running in the notification area.
// Keep this independent of foreground detection, which clears completion alerts.
fn codex_running(st: &State) -> bool {
    st.codex_desktop || st.wins.iter().any(|w| codex_window(st, w))
        || st.tray.iter().any(|i| {
            i.pin_key.starts_with("app:codex:") || i.tip.trim().eq_ignore_ascii_case("Codex")
        })
}

pub fn codex_active(st: &State) -> bool {
    st.wins.iter().any(|w| w.hwnd == st.active && codex_window(st, w))
}

pub fn codex_button(st: &State, t: &lunet_core::tasks::Task) -> bool {
    codex_package(&t.id) || t.id.to_ascii_lowercase().contains(r"\windowsapps\openai.codex_")
        || st.wins.iter().any(|w| t.windows.contains(&w.hwnd) && codex_window(st, w))
        || st.apps.iter().any(|a| a.id == t.id && a.name.eq_ignore_ascii_case("Codex")
            && a.target.to_ascii_lowercase().ends_with(r"\codex.exe"))
}

pub fn codex_target(st: &State) -> Act {
    const ID: &str = "OpenAI.Codex_2p2nqsd0c76g0!App";
    if let Some(w) = st.wins.iter().filter(|w| codex_window(st, w))
        .min_by_key(|w| (w.hwnd != st.active, w.minimized)) {
        return Act::Window(w.hwnd);
    }
    let app = st.apps.iter().find(|a| codex_package(&a.id))
        .or_else(|| st.apps.iter().find(|a| a.name.eq_ignore_ascii_case("Codex") && a.target.to_ascii_lowercase().ends_with(r"\codex.exe")));
    Act::Launch(app.map_or_else(|| ID.to_owned(), |a| a.id.clone()))
}

#[test]
fn codex_opens_the_desktop_package_even_if_minimized() {
    let mut st=State::new(Default::default(),lunet_platform::util::SystemLook{dark:true,transparency:true,animations:true,h24:true,language:"uk",accent:None});
    let Act::Launch(id)=codex_target(&st) else {panic!()};
    for (hwnd,aumid) in [(1,"OpenAI.CodexPrimaryRuntime_123!App".to_owned()),(2,id)] {
        st.wins.push(lunet_platform::wins::Win{hwnd,title:"ChatGPT".into(),aumid,exe:String::new(),pid:5,minimized:true,monitor:1});
    }
    assert!(matches!(codex_target(&st),Act::Window(2)));
    use lunet_core::{tasks::Task, usage::{Plan, Window}};
    st.cfg.bar.order = vec![Island::Ai, Island::Apps];
    st.tasks = st.wins.iter().map(|w| Task {id:w.aumid.clone(),windows:vec![w.hwnd],pinned:true}).collect();
    assert_eq!(st.tasks_on(1, codex_shortcut(&st)).len(), 2);
    let now = utc(&st);
    st.accounts.push(Plan {id:"codex".into(), name:"Codex".into(), maker:"Codex".into(), seen:now, spare:0,
        windows:vec![Window {label:String::new(),used:38.,resets_at:now+86400,length:604800}]});
    assert_eq!(st.tasks_on(1, codex_shortcut(&st)), st.tasks[..1]);
    let drag = |st: &State| crate::input::drag_target(
        st, 1, crate::overlay::Slot::Bar(Island::Ai), &Act::Toggle(What::Widget(Island::Ai)),
    );
    assert_eq!(drag(&st), Some(2));
    st.codex_done = Some(now);
    assert!(detail(&st, Island::Ai).contains(tr("Codex finished the task")));
    st.active = 1;
    assert!(!codex_active(&st));
    assert!(codex_running(&st));
    st.active = 2;
    assert!(codex_active(&st));
    st.active = 0;
    let windows = std::mem::take(&mut st.wins);
    assert!(!codex_running(&st));
    let mut icon = lunet_platform::tray::Icon::default();
    icon.pin_key = "app:codex:2".into();
    st.tray.push(icon);
    assert!(codex_running(&st));
    assert!(!codex_active(&st));
    st.tray.clear();
    assert!(!codex_running(&st));
    st.codex_desktop = true;
    assert!(codex_running(&st));
    st.codex_desktop = false;
    assert_eq!(drag(&st), None);
    st.wins = windows;
    assert_eq!(st.tasks_on(1, false), st.tasks);
    st.cfg.ai.accounts.insert("codex".into(), lunet_core::config::Seat::Panel);
    assert_eq!(drag(&st), None);
    assert_eq!(st.tasks_on(1, codex_shortcut(&st)).len(), 2);
    st.cfg.ai.accounts.clear();
    st.cfg.bar.order.remove(0);
    assert_eq!(st.tasks_on(1, codex_shortcut(&st)).len(), 2);
}

fn launch_icon(ui: &mut Ui, r: Rect, draw: Drawn) {
    ui.out.sprites.push(Sprite { key: LAUNCH_ICON.into(), r, draw, magnify: false });
}

fn album(ui: &mut Ui, st: &State, app: &str, r: Rect, radius: f32) {
    let draw = match &st.cover {
        Some(k) => Drawn::Cover(k.1.clone(), radius),
        None => st.icon(app).map(|b| Drawn::Icon(b, 1.0))
            .unwrap_or_else(|| Drawn::Letter(st.app_name(app))),
    };
    launch_icon(ui, r, draw);
}

pub fn codex_work(st: &State) -> Option<String> {
    (st.cfg.ai.codex && st.cfg.ai.codex_activity && st.codex_jobs > 0 && codex_shortcut(st)).then(||
        if st.codex_jobs == 1 { tr("Codex is working").into() } else { tr("Active Codex tasks · {}").replace("{}", &st.codex_jobs.to_string()) })
}

pub(super) fn busy_bar(ui: &mut Ui, key: &str, track: Rect, color: Color) {
    let draw = if ui.st.look.animations { Drawn::Sweep(color) } else { Drawn::Dot(color) };
    ui.out.sprites.push(Sprite { key: key.into(), r: track.center(track.w / 3., track.h), draw, magnify: false });
    ui.out.sprites.push(Sprite { key: format!("track:{key}"), r: track, draw: Drawn::Dot(color.alpha(0.23)), magnify: false });
}

fn quota_icon(ui: &mut Ui, r: Rect, rings: Drawn) {
    let open = codex_shortcut(ui.st) && codex_running(ui.st);
    launch_icon(ui,r,if open {Drawn::WithCenter(Box::new(rings),ui.c.text)}else{rings});
    if ui.st.codex_done.is_some() && codex_work(ui.st).is_none() && codex_shortcut(ui.st) {
        let (x, y) = (r.right() - 0.5, r.y + 0.5);
        ui.p.circle(x, y, 5.2, ui.c.solid);
        ui.p.circle(x, y, 4.3, ui.c.accent);
        ui.p.icon(g::CHECK, rect(x - 3.5, y - 3.5, 7., 7.), 6.5, ui.c.on_accent);
    }
}

fn quota(f: &mut Flow, st: &State, ctx: Ctx) {
    let c = f.c;
    let cfg = &st.cfg.ai;
    let small = ctx.density.compact();
    f.gap(if small { 4.0 } else { 10.0 });
    let left = f.x;
    if let Some((plan, window)) = featured_plan(st) {
        let accent = if plan.id == "codex" { codex_color(st) } else { QUOTA_ORANGE };
        let fraction = cfg.shown(window.used / 100.0).clamp(0.0, 1.0);
        f.add(20.0, |ui, r| quota_icon(ui, r.center(20., 20.),
            Drawn::Gauges(vec![(8.5, 2.2, fraction, accent, accent.alpha(0.24))])));
        if cfg.detail == Detail::Names && ctx.w >= 930.0 && !small {
            f.gap(8.0);
            let name = if plan.maker.is_empty() { &plan.name } else { &plan.maker };
            let width = (f.sh.measure(name, 13.0, 500, None).0.ceil() + 1.0).min(85.0);
            f.add(width, |ui, r| ui.text(name, r, 13.0, 500, c.text));
        }
        if cfg.detail != Detail::Rings {
            f.gap(6.0);
            f.sized(&percent(fraction), "100%", 13.0, 500, accent);
        }
    } else {
        f.icon(g::BOLT, 15.0, codex_color(st));
        if !small {
            f.gap(7.0);
            f.text(tr("AI limits"), 12.5, 500, c.text);
        }
    }
    if codex_work(st).is_some() {
        let track = rect(left, f.h - 5.5, (f.x - left).max(18.), 2.4);
        if let Some(ui) = &mut f.ui { busy_bar(ui, "codex:work", track, codex_color(st)); }
    }
    f.gap(14.0);
    if st.cfg.bar.continuous {
        f.add(1.0, |ui, r| ui.p.fill(r.center(1.0, 25.0), 0.0, Color::WHITE.alpha(0.18)));
        f.gap(4.0);
    }
}

pub fn percent(v: f32) -> String {
    lunet_core::i18n::percent((v.clamp(0.0, 1.0) * 100.0).round() as u32)
}
pub fn load_color(c: &Palette, v: f32) -> Color {
    if v > 0.92 {
        c.bad
    } else if v > 0.8 {
        c.warn
    } else {
        c.accent
    }
}
/// The empty part next to it. That is all there is to see of a limit with nothing left, so it has to say so.
pub fn load_track(c: &Palette, v: f32) -> Color {
    if v > 0.8 {
        load_color(c, v).alpha(0.3)
    } else {
        c.track
    }
}
/// How far a limit is used, in words.
pub fn limit(ai: &Ai, used: f32) -> String {
    let p = percent(ai.shown(used / 100.0));
    match ai.count {
        Count::Left => tr("{} left").replace("{}", &p),
        Count::Used => p,
    }
}
pub fn speed(v: f64) -> String {
    format!("{}{}", bytes(v as u64), tr("/s"))
}

fn gauge(f: &mut Flow, v: f32, glyph: char) {
    let c = f.c;
    f.add(24.0, |ui, r| {
        ui.p.ring(r.cx(), r.cy(), 11.0, 2.4, v, load_color(&c, v), c.track);
        ui.p.icon(glyph, r, 10.0, c.dim);
    });
}

/// The same vector artwork at every size, including on machines without emoji fonts.
pub fn sky_icon(ui: &Ui, r: Rect, sky: Sky, day: bool, size: f32) {
    use lunet_core::color::rgb;
    let (x, y, k) = (r.cx(), r.cy(), size.min(r.w).min(r.h) / 20.0);
    let dark = ui.c.text.r > 0.5;
    let cloud = rgb(if dark { 0xd6e5fa } else { 0x57769b });
    let sun = rgb(if dark { 0xffc655 } else { 0xd47600 });
    let rain = rgb(if dark { 0x6ab7ff } else { 0x1668c9 });
    let moon = rgb(if dark { 0xffdd8b } else { 0x6353ac });
    let dot = |a, b, radius, color| ui.p.circle(x + a * k, y + b * k, radius * k, color);
    let line = |a, b, c, d, width, color| ui.p.line([x + a * k, y + b * k], [x + c * k, y + d * k], width * k, color);
    if sky == Sky::Clear {
        if day {
            dot(0., 0., 5.5, sun);
            for i in 0..8 {
                let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                line(s * 7., c * 7., s * 9.6, c * 9.6, 1.65, sun);
            }
        } else {
            ui.p.crescent(x, y, 8.7 * k, moon);
            dot(4.7, -4.5, 1.35, moon);
        }
        return;
    }
    if sky == Sky::Partly {
        if day {
            dot(4.5, -4.6, 4.9, sun);
        } else {
            ui.p.crescent(x + 5. * k, y - 4.8 * k, 4.8 * k, moon);
        }
    }
    let cy = match sky {
        Sky::Partly => 2.,
        Sky::Cloudy => 0.,
        _ => -3.,
    };
    dot(-1., cy - 0.6, 5.6, cloud);
    ui.p.fill(rect(x - 9.5 * k, y + (cy - 2.6) * k, 19. * k, 8. * k), 4. * k, cloud);
    dot(4.3, cy + 0.3, 4.1, cloud);
    match sky {
        Sky::Fog => {
            ui.p.fill(rect(x - 7.5 * k, y + 4. * k, 15. * k, 1.8 * k), 0.9 * k, cloud);
            ui.p.fill(rect(x - 5. * k, y + 7.5 * k, 10. * k, 1.8 * k), 0.9 * k, cloud);
        }
        Sky::Storm => {
            line(1., 1., -1.5, 5.3, 2.2, sun);
            line(-2.5, 5.3, 2.5, 5.3, 1.8, sun);
            line(1.5, 5.3, -1., 9.4, 2.2, sun);
        }
        Sky::Rain => {
            for dx in [-5., 0., 5.] {
                line(dx + 1., 4.4, dx - 1., 8.6, 1.8, rain);
            }
        }
        Sky::Snow => {
            for (dx, dy) in [(-5., 5.9), (0., 7.9), (5., 5.9)] {
                dot(dx, dy, 1.45, cloud);
            }
        }
        Sky::Clear | Sky::Cloudy | Sky::Partly => {}
    }
}
#[test]
fn media_progress_is_not_a_download(){
    let st=State::new(Default::default(),lunet_platform::util::SystemLook{dark:true,transparency:true,animations:true,h24:true,language:"uk",accent:None});
    assert!(st.playback_progress("Spotify.exe"));
    assert!(st.playback_progress("Stream Tube"));
    assert!(!st.playback_progress("explorer.exe"));
    assert!(!st.playback_progress("chrome.exe"));
}
pub fn degrees(st: &State, t: f32) -> String {
    let t = if st.cfg.weather.units == lunet_core::config::Units::Fahrenheit { t * 1.8 + 32.0 } else { t };
    format!("{}°", t.round() as i32)
}
pub fn net_glyph(st: &State) -> char {
    let n = &st.net;
    if n.name.is_empty() {
        g::OFFLINE
    } else if n.wireless {
        g::WIFI[n.bars.min(4) as usize]
    } else {
        g::ETHERNET
    }
}
pub fn volume_glyph(st: &State) -> char {
    let s = &st.sound;
    match (s.volume * 100.0) as u32 {
        _ if s.muted => g::MUTE,
        0 => g::VOLUME[0],
        1..=33 => g::VOLUME[1],
        34..=66 => g::VOLUME[2],
        _ => g::VOLUME[3],
    }
}
pub fn battery_detail(b: &lunet_platform::power::Battery) -> String {
    if b.charging { return tr("Charging").into(); }
    if b.plugged { return tr("Plugged in").into(); }
    match b.minutes.filter(|&m| m > 0) {
        Some(m) => tr("About {} left").replace("{}", &span(i64::from(m) * 60)),
        None => tr("Time estimate unavailable").into(),
    }
}
pub fn speaker_tip(st: &State) -> String {
    let mut value = format!("{} {}", tr("Volume"), percent(st.sound.volume));
    if st.sound.muted {
        value.extend([' ', '·', ' ']);
        value.push_str(tr("Muted"));
    }
    if st.on(lunet_core::tools::Feature::Output) {
        value.extend([' ', '·', ' ']);
        value.push_str(tr("Ctrl + wheel to switch audio output"));
    }
    value
}

pub fn battery_tip(b: &lunet_platform::power::Battery) -> String {
    format!("{} · {}", lunet_core::i18n::percent(b.percent), battery_detail(b))
}

const BATTERY_SLOT: f32 = 18.;
const TRAY_INK: f32 = 16.;
const TRAY_STROKE: f32 = 1.2;

// Keep the same 16 DIP silhouette as the level changes. The icon's
// centre never depends on a variable-width glyph or a percentage label.
fn tray_network(ui: &Ui, r: Rect) {
    let (x, y) = (r.cx(), r.cy());
    let n = &ui.st.net;
    let ink = if n.online { ui.c.text } else { ui.c.dim };
    if n.name.is_empty() {
        ui.p.icon(g::OFFLINE, r, TRAY_INK, ink);
    } else if n.wireless {
        let center = (x, y + 4.75);
        for (level, radius) in [(2, 3.8), (3, 7.0), (4, 10.2)] {
            let color = if n.bars >= level { ink } else { ink.alpha(0.32) };
            ui.p.arc(center, radius, 1.4, -0.127, 0.127, color);
        }
        ui.p.circle(x, center.1, 1.25, ink);
    } else {
        ui.p.stroke(rect(x - 8., y - 7., TRAY_INK, 11.), 2., TRAY_STROKE, ink);
        ui.p.fill(rect(x - 0.65, y + 3.5, 1.3, 3.), 0., ink);
        ui.p.fill(rect(x - 4., y + 5.8, 8., TRAY_STROKE), 0.6, ink);
    }
}

fn tray_sound(ui: &Ui, r: Rect) {
    let (x, y) = (r.cx(), r.cy());
    let s = &ui.st.sound;
    let ink = if s.muted { ui.c.dim } else { ui.c.text };
    ui.p.outline(&[
        [x - 7.4, y - 2.4], [x - 4.7, y - 2.4], [x - 1., y - 5.65],
        [x - 1., y + 5.65], [x - 4.7, y + 2.4], [x - 7.4, y + 2.4],
    ], TRAY_STROKE, ink);
    if s.muted {
        for dy in [-2.6, 2.6] {
            ui.p.line([x + 2., y - dy], [x + 7.5, y + dy], TRAY_STROKE, ink);
        }
    } else {
        for (threshold, radius) in [(0., 3.25), (0.33, 5.85), (0.66, 8.4)] {
            let color = if s.volume > threshold { ink } else { ink.alpha(0.30) };
            ui.p.arc((x - 1., y), radius, TRAY_STROKE, 0.145, 0.355, color);
        }
    }
}

fn battery_bounds(r: Rect) -> Rect {
    // The two-pixel terminal shares the same slot as the shell. Large power
    // cards keep their own scale; tray glyphs match the 15-DIP Fluent icons.
    let small = r.w <= 30.;
    let (w, h) = if small { (TRAY_INK, 10.) } else { (r.w, 23.) };
    let slot = r.center(w, h);
    if small { rect(slot.x, slot.y, w - 2.25, h) } else { rect(slot.x + 0.5, slot.y, w - 4., h) }
}

pub fn battery_shape(ui: &mut Ui, r: Rect, b: &lunet_platform::power::Battery) {
    let c = ui.c;
    let small = r.w <= 30.;
    let tint = if b.saver { Color::parse("#FFB52E").unwrap_or(c.warn) } else if b.charging { c.good } else if b.percent <= 15 && !b.plugged { c.bad }
        else { c.text };
    let body = battery_bounds(r);
    let h = body.h;
    let line = if small { 1. } else { 1.2 };
    ui.p.stroke(body, (h * 0.21).min(5.), line, tint.alpha(if small { 0.78 } else { 0.84 }));
    ui.p.fill(rect(body.right() + line, r.cy() - h * 0.17, line * 1.25, h * 0.34), 0.7, tint.alpha(0.82));
    // At tray size, a bolt and a level meter overprinted each other.
    if b.charging && small {
        ui.p.icon(g::BOLT, body, h * 0.8, tint);
        return;
    }
    let inset = if small { 1.7 } else { 2. };
    let mut fill = body.inset(inset, inset);
    fill.w *= b.percent.min(100) as f32 / 100.;
    if fill.w > 0. {
        ui.p.fill(fill, (h * 0.12).min(fill.w / 2.), tint.alpha(if small { 0.75 } else { 1. }));
    }
    if b.charging {
        ui.p.fill(body.center(h * 0.70, h * 0.82), 1.7, c.solid);
        ui.p.icon(g::BOLT, body, h * 0.76, tint);
    }
}

#[test]
fn battery_aligns_with_adjacent_icons_at_all_scales() {
    for k in [0.75, 0.88, 1., 1.25, 1.5, 2.] {
        let slot = rect(100., 0., BATTERY_SLOT, PILL_H);
        let body = battery_bounds(slot);
        assert_eq!(body.cy() * k, slot.cy() * k);
        assert!(body.h <= 15. && body.right() + 2.25 <= slot.right());
    }
}

fn pinned_tray(st: &State) -> impl Iterator<Item = usize> + '_ {
    st.cfg.bar.tray_pins.iter().filter_map(|key| st.tray.iter().position(|t| t.available() && t.pin_key == *key))
}

fn status_buttons(f:&mut Flow,st:&State,ctx:Ctx,lane:Island) {
    use crate::views::deck::Deck;
    use lunet_core::tools::Feature as F;
    use crate::icon_order;
    let c=f.c;
    let b=&st.cfg.bar;
    let wide=b.continuous || b.obsidian;
    let day=Date::of(st.now);
    // Never move a control into a lane which is disabled on this monitor.
    let hidden = st.hidden_widgets(ctx.monitor);
    let lane_index = |i| b.order.iter().position(|v| *v == i).filter(|_| !hidden.contains(&i));
    let tray = lane_index(Island::Tray);
    let status = lane_index(Island::Status);
    let pins: Vec<_> = if tray.is_some() { pinned_tray(st).collect() } else { Vec::new() };
    // One optical icon box and the same inset on both sides. Wider controls
    // (weather, language, clock) keep their content width and the same gutters.
    let pad = if ctx.density.compact() { 4.0 } else { 6.0 };
    let cell = 18.0 + 2.0 * pad;
    let slots = ((ctx.w * 0.18 / cell) as usize).max(2);
    let visible=if pins.len()>slots {slots-1} else {pins.len()};
    if lane==Island::Tray && visible==0 {return}
    let battery=st.battery.filter(|_|b.show_battery);
    let mut buttons:Vec<_>=pins[..visible].iter().map(|&i|(format!("pin:{}",st.tray[i].pin_key),Some(i))).collect();
    for (name,on) in [
        ("discord",st.on(F::Discord)&&st.discord_window().is_some()),
        ("monitor",st.on(F::Sensors)),
        ("workspaces",st.on(F::Spaces)),
        ("downloads",st.on(F::Downloads)&&st.downloads().next().is_some()),
        ("weather",st.weather.is_some()),
        ("speech",st.cfg.tools.speech_button&&!st.private_mode()),
        ("mic",b.show_mic&&!st.in_use.microphone.is_empty()),
        ("camera",b.show_camera&&!st.in_use.camera.is_empty()),
        ("bluetooth",b.show_bluetooth),("network",b.show_network),("sound",b.show_sound),
        ("battery",battery.is_some()),("bell",b.show_bell),("language",!st.input_code.is_empty()),("clock",true)
    ] {
        if on && (status.is_some() || lane == Island::Status) { buttons.push((name.to_string(),None)); }
    }
    let drag=icon_order::active(st,ctx.monitor,false);
    let reverse = matches!((status, tray), (Some(a), Some(b)) if a < b);
    if reverse { buttons.rotate_left(visible); }
    icon_order::reorder(&mut buttons,&st.cfg.tools.icon_order,|b|&b.0);
    if let Some(d)=drag{icon_order::reorder(&mut buttons,&d.order,|b|&b.0);}
    let ghost = lane == icon_order::GHOST;
    let detached = matches!(lane, Island::Controls(_));
    buttons.retain(|(key, _)| {
        let held = drag.filter(|d| d.id == *key);
        if ghost { return held.is_some(); }
        let anchor = held.map(|d| d.anchor).unwrap_or_else(|| st.cfg.tools.icon_anchors.get(key).copied())
            .filter(|a| *a == Island::ShowDesktop || lane_index(*a).is_some());
        match anchor {
            Some(a) => lane == icon_order::lane(a),
            None => !detached,
        }
    });
    let pin_count = buttons.iter().filter(|(_, pin)| pin.is_some()).count();
    let split = if reverse { buttons.len() - pin_count } else { pin_count };
    let selected = if detached { &buttons[..] } else if (lane == Island::Tray) ^ reverse { &buttons[..split] } else { &buttons[split..] };
    if selected.is_empty() && lane != Island::Status && !(lane == Island::Tray && visible < pins.len()) { return; }
    // A reordered system icon can land in either surface. Keep the
    // separator and the outside margins on the ends of the full row.
    let joined = b.continuous && !detached && pin_count > 0 && status.zip(tray).is_some_and(|(a, z)| {
        b.order[a.min(z) + 1..a.max(z)].iter().all(|i| *i == Island::ShowDesktop || hidden.contains(i))
    });
    let leading = lane == if joined && !reverse { Island::Tray } else { Island::Status };
    let trailing = lane == if joined && reverse { Island::Tray } else { Island::Status };
    if !ghost && (!joined || leading) {
        if leading && b.continuous && st.obsidian() {
            f.add(1.0, |ui, r| ui.p.fill(r.center(1.0, 25.0), 0.0, Color::WHITE.alpha(0.18)));
        }
        f.gap(if b.continuous { 1. } else { 5. });
    }
    let slide=drag.map(|d|&d.slide).or_else(||st.extra.settling.as_ref().filter(|s|s.monitor==ctx.monitor));
    for (key,pin) in selected {
        let from=f.x;
        let held=drag.filter(|d|d.id==*key);
        let render=|f:&mut Flow|{
            let chunk=|f:&mut Flow,label:&str,detail:String,act:Act,draw:&mut dyn FnMut(&mut Flow)| {
                let from=f.x;
                f.gap(pad);
                draw(f);
                f.gap(pad);
                let r = rect(from, 0., f.x - from, f.h);
                if let Some(ui)=&mut f.ui {
                    let spot = ui.spot(r, label, 8., act);
                    spot.unit=Some(key.clone());
                    spot.alt=Act::Open(What::Menu(Menu::Bar));
                    spot.tip=match key.as_str() {
                        "sound"|"battery"=>Some(detail.clone()),
                        "speech"=>Some(format!("TinyASR · {detail}")),
                        "network"=>Some(detail.clone()),
                        "language"|"mic"|"camera"|"bluetooth"|"bell"=>Some(label.to_owned()),
                        _=>None,
                    };
                    spot.detail=detail;
                }
            };
            if let Some(i)=pin{
                f.add(cell, |ui, r| {
                    super::quick::tray_icon(ui, *i, r);
                    if let Some(p)=ui.out.spots.last_mut(){p.unit=Some(key.clone());}
                });
                return;
            }
            match key.as_str() {
            "discord"=>{
                let d=&st.extra.voice;
                let channel=d.state.as_ref().and_then(|v|v.channel.as_ref()).filter(|_|!st.private_mode());
                let title=channel.cloned().unwrap_or_else(||tr("Discord voice").to_string());
                let time=d.since.map(|t|lunet_core::i18n::exact(t.elapsed().as_secs()as i64)).unwrap_or_default();
                chunk(f,&title,time,Deck::Discord.open(),&mut |f|{
                    f.add(18.,|ui,r|ui.p.icon(g::HEADPHONES,r,15.5,if d.state.as_ref().is_some_and(|v|v.deaf||v.muted){c.warn}else if channel.is_some(){c.good}else{c.dim}));
                });
            }
            "monitor"=>{
                let v = &st.extra.perf.sample;
                let val = if let Some(fps) = v.fps {
                    format!("{fps:.0} FPS")
                } else if let Some(gpu) = v.system_gpu {
                    format!("GPU {gpu:.0}%")
                } else {
                    format!("CPU {:.0}%", st.stats.cpu * 100.)
                };
                chunk(f, tr("Hardware monitor"), val.clone(), Deck::Hardware.open(), &mut |f| {
                    f.add(62., |ui, r| ui.center(&val, r, 12., 600, c.text));
                });
            }
            "workspaces"=>{
                chunk(f, tr("Workspaces"), String::new(), Deck::Workspaces.open(), &mut |f| {
                    f.add(18., |ui, r| ui.p.icon(g::WINDOW, r, 16., c.text));
                });
            }
            "downloads"=>{
                let count = st.downloads().count();
                if count != 0 {
                    chunk(f, tr("Download centre"), count.to_string(), Deck::Transfers.open(), &mut |f| {
                        f.add(16., |ui, r| ui.p.icon(g::DOWNLOAD, r, 15., c.accent));
                        f.text(&count.to_string(), 12., 600, c.text);
                    });
                }
            }
            "weather"=> if let Some(w)=&st.weather {
                chunk(f, tr("Weather"), degrees(st, w.temp), Act::Toggle(What::Weather), &mut |f| {
                    f.add(18.,|ui,r|sky_icon(ui,r,w.sky,w.day,17.));
                    f.gap(5.0);
                    f.text(&degrees(st, w.temp), 13.0, 600, c.text);
                });
            }
            "speech"=>{
                let speech = &st.extra.speech;
                let name = speech.label();
                chunk(f, "TinyASR", name.clone(), Deck::Speech.open(), &mut |f| {
                    f.add(18., |ui, r| crate::speech::wave(ui, r, speech, 1.));
                });
            }
            "network" => {
                let info = if st.net.name.is_empty() { tr("Not connected").to_owned() } else { st.net.name.clone() };
                chunk(f, tr("Network"), info, Act::Toggle(What::Quick(Quick::Main)), &mut |f| {
                    f.add(18., |ui, r| tray_network(ui, r));
                });
            }
            "sound" => chunk(f, tr("Sound"), speaker_tip(st), Act::Tool(crate::tools::Action::Audio), &mut |f| {
                f.add(18., |ui, r| tray_sound(ui, r));
            }),
            "battery"=>if let Some(power)=battery {
                chunk(f,tr("Battery"),battery_tip(&power),Act::Toggle(What::Quick(Quick::Main)),&mut |f|{
                        f.add(BATTERY_SLOT, |ui, r| battery_shape(ui, r, &power));
                        if b.show_charge {
                            f.gap(4.0);
                            let value = lunet_core::i18n::percent(power.percent);
                            f.sized(&value, &lunet_core::i18n::percent(100), 12.0, 400, c.dim);
                        }
                });
            }
            "language"=>chunk(f,tr("Language"),st.input_code.clone(),Act::SwitchLayout,&mut |f|{
                f.add(30.,|ui,r| {
                    let q=r.center(30.,19.);
                    ui.p.fill(q,5.,c.text.alpha(0.09));
                    ui.center(&st.input_code,q,10.5,600,c.text);
                });
            }),
            "clock"=>{
            let now = lunet_core::i18n::long_date(day) + ", " + &st.clock(minutes(st.now));
            chunk(f, tr("Home"), now, Act::Toggle(What::Home), &mut |f| {
                if !st.cfg.general.show_date {
                    let time = st.clock(minutes(st.now));
                    let w = f.sh.measure(&time, 13.5, 500, None).0
                        .max(f.sh.measure(&st.clock(22 * 60 + 58), 13.5, 500, None).0).ceil() + 4.0;
                    return f.add(w, |ui,r| ui.center(&time, r, 13.5, 500, c.text));
                }
                if wide {
                    let time = st.clock(minutes(st.now));
                    let date = format!("{:02}.{:02}.{}", day.d, day.m, day.y);
                    let w = f.sh.measure(&time, 12.5, 400, None).0.max(f.sh.measure(&date, 11.5, 400, None).0).ceil() + 4.0;
                    return f.add(w, |ui, r| {
                        ui.right(&time, rect(r.x, 3.0, w, 17.0), 12.5, 400, c.text);
                        ui.right(&date, rect(r.x, 20.0, w, 16.0), 11.5, 400, c.text);
                    });
                }
                f.text(&format!("{} {}", weekday_short(day.weekday()), day.d), 13.0, 400, c.dim);
                f.gap(7.0);
                f.sized(&st.clock(minutes(st.now)), &st.clock(20 * 60), 13.5, 600, c.text);
            });
            }
            _=>{
                let (label,glyph,size,tint)=match key.as_str(){
                    "mic"=>(tr("Microphone"),g::MIC,13.,c.warn),
                    "camera"=>(tr("Camera"),g::CAMERA,13.,c.good),
                    "bluetooth"=>(tr("Bluetooth"),g::BLUETOOTH,14.,if st.net.bluetooth==Some(true){c.text}else{c.faint}),
                    _=>(tr("Notifications"),g::BELL,14.,if st.unread()>0{c.accent}else{c.text})
                };
                chunk(f, label, String::new(), Act::Toggle(What::Quick(Quick::Main)), &mut |f| f.add(18., |ui,r| ui.p.icon(glyph, r, size, tint)));
            }
            }
        };
        if held.is_some() {
            let mut measurement=Flow{ui:None,sh:f.sh,c,x:0.,h:f.h};
            render(&mut measurement);
            let w=measurement.x;
            let h=f.h;
            if !ghost {
                if let Some(ui)=&mut f.ui{
                    ui.p.fill(rect(from+2.,6.,w-4.,h-12.),8.,c.accent.alpha(0.12));
                }
                f.x+=w;
                continue;
            }
            if let Some(ui)=&mut f.ui{
                let tile=rect(f.x,2.,w,h-4.);
                ui.p.fill(tile,9.,c.solid);
                ui.p.fill(tile,9.,c.accent.alpha(0.20));
                ui.p.stroke(tile,9.,1.,c.accent.alpha(0.68));
            }
            render(f);
            // Presentation only. The captured pointer still owns the gesture.
            if let Some(ui)=&mut f.ui {ui.out.spots.clear();}
        } else {
            let dx=slide.map_or(0.,|a|a.offset(key));
            f.x+=dx;
            render(f);
            f.x-=dx;
        }
    }
    if lane == Island::Tray && visible < pins.len() {
        f.add(36.0, |ui, r| {
            ui.center(&format!("+{}", pins.len() - visible), r, 12.0, 600, ui.c.dim);
            ui.spot(r, tr("In the background"), 11.0, Act::Open(What::Quick(Quick::Main)));
        });
    }
    if lane == Island::Status { status_notice(f, st, ctx); }
    if trailing {
        f.gap(6.0);
    } else if !joined && !ghost {
        f.gap(if b.continuous { 1. } else { 5. });
    }
}
/// The status surface is right-aligned. Adding the notice after its last button
/// grows the whole cluster to the left without taking over any existing button.
pub fn draw_notice(ui: &mut Ui) {
    let (st, ctx, c, h) = (ui.st, ui.ctx, ui.c, ui.p.area().h);
    let sh = ui.p.shared();
    status_notice(&mut Flow { ui: Some(ui), sh, c, x: 0., h }, st, ctx);
}
fn status_notice(f: &mut Flow, st: &State, ctx: Ctx) {
    let c = f.c;
    if let Some(t) = st.status_toast() {
        let n = &t.note;
        // Keep the preview steady while queued messages change. On small screens
        // preserve the two text lines and the dismiss button before the avatar.
        let max = match ctx.density {
            Density::Minimal => 148.0,
            Density::Compact => 192.0,
            _ => 286.0,
        };
        let width = (ctx.w * 0.20).round().clamp(86.0, max);
        f.add(width, |ui, r| {
            let height = 62.;
            let y = if st.cfg.bar.edge == lunet_core::config::Edge::Bottom { r.h - height } else { 0. };
            let r = rect(r.x,y,r.w,height);
            if ui.split_notice { ui.out.notice_layer = Some(r); return; }
            let mut hit = r.inset(1., 1.);
            let radius = 24.;
            ui.p.fill(hit, radius, c.solid.alpha(0.96));
            ui.p.stroke(hit, radius, 0.9, c.text.alpha(0.13));
            ui.out.toast = Some(hit);
            let action = match &t.to {
                To::Sender => Act::NoteOpen(n.id, n.at),
                To::Digest=>super::deck::Deck::Digest.open(),
                To::Thread(id) => Act::Agent(id.clone()),
                To::Update => Act::Open(What::Update),
            };
            let title = if n.title.trim().is_empty() { &n.app } else { &n.title };
            let body = if n.body.trim().is_empty() { &n.app } else { &n.body };
            if st.can_reply(n) && width >= 196. {
                let r = hit.cut_right(40.).center(28., 28.).offset(-5., 0.);
                ui.icon_button(r, g::BACK, tr("Quick reply"), crate::tools::action(crate::tools::Action::Reply(n.id, n.at))).tip = Some(tr("Quick reply").into());
            }
            let spot = ui.spot(hit, title, 6.0, action);
            spot.detail = body.clone();
            spot.alt = Act::Open(What::Menu(Menu::Bar));
            spot.glow = None;
            hit.cut_left(if width < 135.0 { 9.0 } else { 14.0 });
            hit.cut_right(14.);
            if width >= 156.0 {
                let icon = hit.cut_left(34.0).center(34.0, 34.0);
                if !n.aumid.is_empty() || n.face.is_some() {
                    ui.sender(n, icon);
                } else if let Some(picked) = Color::parse(&n.body) {
                    ui.p.fill(icon, 6.0, picked);
                } else if n.app == lunet_core::APP {
                    super::welcome::mark(ui, icon);
                } else {
                    ui.p.icon(g::BELL, icon, 17.0, c.dim);
                }
                hit.cut_left(10.0);
            }
            let first = rect(hit.x, r.cy() - 19.0, hit.w, 19.0);
            let second = rect(hit.x, r.cy(), hit.w, 19.0);
            ui.text(&title.replace(['\r', '\n'], " "), first, 13.5, 600, c.text);
            ui.text(&body.replace('\r', "").replace('\n', " · "), second, 12.5, 400, c.dim);
        });
    } else if let Some(k) = st.status_code() {
        let digits = spaced(&k.digits);
        let w = f.sh.measure(&digits, 14.0, 600, None).0.ceil().min(110.0) + 42.0;
        f.add(w, |ui, r| {
            if ui.split_notice { ui.out.notice_layer = Some(r); return; }
            let label = if k.copied { tr("Copied") } else { tr("Copy") };
            ui.spot(r.inset(0., 2.), &format!("{label} {}", k.digits), 6.0, Act::CopyCode).detail = k.from.clone();
            let mut row = r;
            ui.p.fill(row.cut_left(1.).center(1., 24.), 0., c.faint);
            row.cut_left(9.);
            let icon = row.cut_right(28.);
            ui.text(&digits, row, 14.0, 600, c.text);
            ui.p.icon(if k.copied { g::CHECK } else { g::COPY }, icon, 14., if k.copied { c.good } else { c.dim });
        });
    }
}

fn island(f: &mut Flow, st: &State, ctx: Ctx, i: Island) {
    let c = f.c;
    if ctx.fit.compact(i){
        let glyph=match i{
            Island::Ai=>g::BOLT, Island::Cpu=>g::CPU,Island::Memory=>g::MEMORY,Island::Disk=>g::DISK,
            Island::Network=>g::NETWORK,Island::ScreenTime=>g::CLOCK,Island::Github=>g::CODE,
            _=>g::SCREEN,
        };
        return f.add(H,|ui,r|{
            if i==Island::Ai{
                if let Some((plan,window))=featured_plan(st){
                    let accent=if plan.id=="codex"{codex_color(st)}else{QUOTA_ORANGE};
                    let fraction=st.cfg.ai.shown(window.used/100.).clamp(0.,1.);
                    quota_icon(ui,r.center(20.,20.),Drawn::Gauges(vec![(8.5,2.2,fraction,accent,accent.alpha(0.24))]));
                    return
                }
            }
            if i==Island::Pill{
                if let Some(t)=&st.track{album(ui,st,&t.app,r.center(28.,28.),6.);return}
            }
            ui.p.icon(glyph,r,17.,c.text);
        })
    }
    let ctx=if st.priority(ctx.monitor).is_some()&&st.size_candidate(i){Ctx{density:Density::Regular,..ctx}}else{ctx};
    let day = Date::of(st.now);
    let wide = st.cfg.bar.continuous || st.cfg.bar.obsidian;
    let small = ctx.density.compact();
    if wide {
        match i {
            Island::Ai if st.obsidian() => return quota(f, st, ctx),
            Island::Cpu | Island::Memory => {
                let s = &st.stats;
                let (label, v) = if i == Island::Cpu { ("CPU", s.cpu) } else { ("RAM", s.mem_used as f32 / s.mem_total.max(1) as f32) };
                f.gap(if small { 4.0 } else { 9.0 });
                f.text(label, 11.5, if st.obsidian() { 400 } else { 600 }, if st.obsidian() { c.text } else { c.dim });
                f.gap(if small { 4.0 } else { 6.0 });
                f.sized(&percent(v), "100%", 12.5, if st.obsidian() { 500 } else { 600 }, if v > 0.8 && !st.obsidian() { load_color(&c, v) } else { c.text });
                f.gap(4.0);
                return;
            }
            Island::Disk | Island::Network if ctx.density == Density::Minimal => {
                f.gap(7.0);
                f.icon(if i == Island::Disk { g::DISK } else { g::NETWORK }, 16.0, c.text);
                f.gap(7.0);
                return;
            }
            Island::Disk => {
                f.gap(8.0);
                f.icon(g::DISK, 14.0, c.dim);
                f.gap(6.0);
                let d = st.stats.disks.first();
                let value = d.map_or_else(
                    || "…".to_string(),
                    |d| match st.cfg.bar.disk {
                        DiskShows::Free => bytes(d.free),
                        DiskShows::Activity => percent(d.busy),
                    },
                );
                f.sized(&value, if st.cfg.bar.disk == DiskShows::Free { "888 GB" } else { "100%" }, 12.0, 600, c.text);
                f.gap(6.0);
                return;
            }
            Island::Network => {
                f.gap(8.0);
                let down = speed(st.stats.down);
                let up = speed(st.stats.up);
                let w = [&down[..], &up[..], "888 MB/s"].iter().map(|s| f.sh.measure(s, 11.0, 400, None).0.ceil()).fold(0.0, f32::max);
                f.add(w + 18.0, |ui, r| {
                    for (y, arrow, speed) in [(4.0, "↓", down), (20.0, "↑", up)] {
                        ui.text(arrow, rect(r.x, y, 14.0, 16.0), 12.0, 600, if st.obsidian() { c.dim } else { c.accent });
                        ui.text(&speed, rect(r.x + 14.0, y, w + 3.0, 16.0), 11.0, 400, c.text);
                    }
                });
                f.gap(8.0);
                return;
            }
            Island::ShowDesktop if st.cfg.bar.continuous => {
                return f.add(8.0, |ui, r| ui.p.fill(rect(r.cx(), 8.0, 1.0, r.h - 16.0), 0.0, c.faint));
            }
            Island::Pill if st.pill() == Pill::Media && small => {
                let Some(t) = &st.track else { return };
                f.gap(6.0);
                f.add(28.0, |ui, r| {
                    let cover = r.center(28.0, 28.0);
                    album(ui, st, &t.app, cover, 4.0);
                });
                f.gap(8.0);
                if st.cfg.bar.equalizer && ctx.density == Density::Compact {
                    f.add(26.0, |ui, r| ui.out.wave = Some((r.center(26.0, 18.0), c.text)));
                    f.gap(10.0);
                }
                return;
            }
            Island::Pill if st.pill() == Pill::Idle => {
                // Match the floating glass diameter. On the continuous strip the
                // hover surface is inset symmetrically around the Home glyph.
                f.add(if st.cfg.bar.continuous { H } else { PILL_H },
                    |ui, r| ui.p.icon(g::HOME, r, 16.0, c.text));
                return;
            }
            _ => {}
        }
    }
    match i {
        Island::Pill => return pill(f, st),
        Island::Apps => return apps(f, st, ctx),
        Island::Tray | Island::Status | Island::Controls(_) => return status_buttons(f, st, ctx, i),
        Island::ShowDesktop => return f.add(H, |ui, r| ui.p.icon(g::SCREEN, r, 18.0, c.text)),
        _ => {}
    }
    f.gap(10.0);
    match i {
        Island::Memory => {
            let s = &st.stats;
            let v = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
            gauge(f, v, g::MEMORY);
            f.gap(8.0);
            f.sized(&percent(v), "88%", 13.0, 600, c.text);
            f.gap(6.0);
            f.sized(&bytes(s.mem_used), &bytes(s.mem_total), 12.5, 400, c.dim);
        }
        Island::Cpu => {
            let v = st.stats.cpu;
            f.icon(g::CPU, 15.0, c.dim);
            f.gap(7.0);
            f.sized(&percent(v), "88%", 13.0, 600, c.text);
            f.gap(8.0);
            f.add(52.0, |ui, r| {
                let mut h: Vec<f32> = st.cpu.iter().copied().collect();
                while h.len() < 30 {
                    h.insert(0, 0.0);
                }
                ui.p.chart(rect(r.x, 11.0, r.w, r.h - 22.0), &h[h.len() - 30..], 1.6, load_color(&c, v), true);
            });
        }
        Island::Disk => {
            let d = st.stats.disks.first().cloned().unwrap_or_default();
            match st.cfg.bar.disk {
                DiskShows::Free => {
                    let v = if d.total > 0 { 1.0 - d.free as f32 / d.total as f32 } else { 0.0 };
                    gauge(f, v, g::DISK);
                    f.gap(8.0);
                    f.text(&bytes(d.free), 13.0, 600, c.text);
                    f.gap(5.0);
                    f.text(tr("free"), 12.5, 400, c.dim);
                }
                DiskShows::Activity => {
                    gauge(f, d.busy, g::DISK);
                    f.gap(8.0);
                    f.sized(&percent(d.busy), "88%", 13.0, 600, c.text);
                }
            }
        }
        Island::Network => {
            for (glyph, v) in [('↓', st.stats.down), ('↑', st.stats.up)] {
                f.text(&glyph.to_string(), 13.0, 600, c.accent);
                f.gap(4.0);
                f.sized(&speed(v), "88.8 MB/s", 12.5, 400, c.text);
                f.gap(if glyph == '↓' { 8.0 } else { 0.0 });
            }
        }
        Island::Ai => {
            let mut any = false;
            let cfg = &st.cfg.ai;
            if cfg.detail == Detail::Rings && on_bar(st).next().is_some() {
                // One small thing, quiet until a limit is nearly used up. The rest is a click away.
                f.x = (f.h - 24.0) / 2.0;
                f.add(24.0, |ui, r| {
                    let rings = on_bar(st).take(3).enumerate().map(|(i, (_, w))| {
                        let v = w.used / 100.0;
                        (10.6 - 3.7 * i as f32, 2.3, cfg.shown(v), if v > 0.8 { load_color(&c, v) } else { c.dim }, load_track(&c, v))
                    }).collect();
                    quota_icon(ui, r.center(24., 24.), Drawn::Gauges(rings));
                });
                f.x += (f.h - 24.0) / 2.0;
                return;
            }
            if wide && on_bar(st).next().is_some() {
                f.text("AI", 11.5, 600, c.dim);
                f.gap(7.0);
            }
            for (p, w) in on_bar(st).take(if wide {
                if ctx.w < 1200.0 {
                    1
                } else {
                    3
                }
            } else {
                usize::MAX
            }) {
                let v = w.used / 100.0;
                let shown = cfg.shown(v);
                f.gap(if any { 12.0 } else { 0.0 });
                any = true;
                f.add(20.0, |ui, r| {
                    if p.id.eq_ignore_ascii_case("codex") || p.maker.eq_ignore_ascii_case("codex") {
                        quota_icon(ui, r.center(20., 20.), Drawn::Gauges(vec![(8.5, 3.0, shown, load_color(&c, v), load_track(&c, v))]));
                    } else {
                        ui.p.ring(r.cx(), r.cy(), 8.5, 3.0, shown, load_color(&c, v), load_track(&c, v));
                    }
                });
                f.gap(7.0);
                if cfg.detail == Detail::Names {
                    f.text(&p.name, 12.5, 400, c.dim);
                    f.gap(5.0);
                }
                f.sized(&percent(shown), "100%", 13.0, 600, c.text);
            }
            if !any {
                f.icon(g::BOLT, 14.0, c.dim);
                f.gap(7.0);
                f.text(tr("AI limits"), 12.5, 400, c.dim);
            }
        }
        Island::Github => {
            let today = st.github.iter().find(|d| d.0 == day).map_or(0, |d| d.2);
            f.icon(g::CODE, 14.0, c.dim);
            f.gap(8.0);
            f.text(&today.to_string(), 13.0, 600, c.text);
            f.gap(5.0);
            f.text(tr("today"), 12.5, 400, c.dim);
            f.gap(9.0);
            for i in (0..7).rev() {
                let level = st.github.iter().find(|d| d.0 == day.add(-i)).map_or(0, |d| d.1);
                f.add(10.0, |ui, r| ui.p.fill(r.center(10.0, 10.0), 3.0, level_color(&c, level)));
                f.gap(if i > 0 { 3.0 } else { 0.0 });
            }
        }
        Island::ScreenTime => {
            for (id, _) in st.screen.top(day, 3) {
                f.add(20.0, |ui, r| ui.picture(&IconRef::App(id), r.center(20.0, 20.0)));
                f.gap(3.0);
            }
            f.gap(5.0);
            f.text(&span(st.screen.total(day)), 13.0, 600, c.text);
        }
        Island::Wallpaper => {
            f.x = 5.0;
            f.add(74.0, |ui, r| {
                let r = r.inset(0.0, 5.0);
                match &st.wallpaper {
                    Some(b) => ui.p.image(b, r, r.h / 2.0, 1.0),
                    None => ui.p.fill(r, r.h / 2.0, c.track),
                }
            });
            f.gap(5.0);
            return;
        }
        _ => {}
    }
    f.gap(14.0);
}

/// Seconds since 1970 in UTC; the state keeps local time.
pub fn utc(_: &State) -> i64 {
    lunet_platform::util::now()
}
pub fn level_color(c: &Palette, level: u8) -> Color {
    match level {
        0 => c.track,
        n => c.accent.alpha([0.35, 0.55, 0.78, 1.0][(n as usize - 1).min(3)]),
    }
}

fn apps(f: &mut Flow, st: &State, ctx: Ctx) {
    let c = f.c;
    let step = slot(ctx);
    let icon = st.cfg.bar.icon_size.min(step - 6.0);
    let button = (step - 2.0).min(36.0);
    f.gap(5.0);
    use crate::icon_order::{self, SETTINGS, MORE};
    let tasks = st.bar_tasks(ctx);
    let n = st.shown_apps(ctx,tasks.len());
    let badges = f.ui.is_some().then(|| st.badge_counts(&tasks[..n]));
    if f.ui.is_none(){
        f.gap(step*(1+n+usize::from(st.minimized_settings.is_some())+usize::from(n<tasks.len())) as f32);
        f.gap(5.);
        return;
    }
    let mut keys: Vec<String>=tasks[..n].iter().map(|t|t.id.clone()).collect();
    icon_order::app_slots(&mut keys,&st.cfg.tools.system_slots,st.minimized_settings.is_some(),n<tasks.len());
    let drag=icon_order::active(st,ctx.monitor,true);
    if let Some(d)=drag{icon_order::reorder(&mut keys,&d.order,|t|t);}
    for key in &keys{
        if drag.is_some_and(|d|d.id==*key){
            if let Some(ui)=&mut f.ui{
                ui.p.fill(rect(f.x+1.,3.,step-2.,f.h-6.),6.,c.accent.alpha(0.15));
                ui.p.fill(rect(f.x,8.,2.,f.h-16.),1.,c.accent);
            }
        }
        match key.as_str(){
            START=>{
    f.add(step, |ui, r| {
        let a = r.center(button, 32.0);
        let draw = if st.cfg.bar.continuous || st.cfg.bar.obsidian { Drawn::Tiles } else { Drawn::Mark(st.mark(c.dark)) };
        ui.out.sprites.push(Sprite { key: START.into(), r: a.center(icon, icon), draw, magnify: true });
        let s = ui.spot(r, tr("Start"), 8.0, Act::Toggle(What::Start));
        s.alt = Act::Open(What::Menu(Menu::Power));
        s.pic = Some(START.into());
                s.unit=Some(START.into());
    });
            }
            SETTINGS=>{
    if let Some((page,_))=st.minimized_settings {
        f.add(step,|ui,r|{
            let q=r.center(button,32.);
            let key = "lunet:settings";
            let d = icon.min(19.);
            ui.out.sprites.push(Sprite { key: key.into(), r: q.center(d,d), draw: Drawn::Mark(st.mark(c.dark)), magnify: true });
            ui.p.fill(rect(r.cx()-4.,r.bottom()-4.,8.,2.5),1.2,c.accent);
            let spot = ui.spot(r, tr("Restore settings window"), 6., Act::Open(What::Settings(page)));
            spot.tip = Some(tr("Restore settings window").into());
            spot.pic = Some(key.into());
                spot.unit=Some(SETTINGS.into());
        });
    }
            }
            MORE=>{
        f.add(step, |ui, r| {
            let alert = tasks[n..].iter().any(|t| st.alert(t));
            let count = tasks.len() - n;
            let rows=tasks.len().div_ceil(ctx.apps.max(1));
            let label = format!("{} ({count})", tr("More apps"));
            let more = if st.on(lunet_core::tools::Feature::Pages) && n != 0 { format!("{}/{}", st.page_index(ctx.monitor, rows) + 1, rows) } else { format!("+{count}") };
            if st.cfg.bar.continuous || st.cfg.bar.obsidian || st.on(lunet_core::tools::Feature::Pages) {
                let bg = if alert { c.warn } else { c.text };
                ui.p.fill(r.center(button, 24.0), 6.0, bg.alpha(0.095));
                ui.center(&more, r, if more.len()>=4 { 10.0 } else { 12.0 }, 600, bg);
            } else {
                ui.p.icon(g::MORE, r, 16.0, if alert { c.warn } else { c.dim });
            }
            let spot = ui.spot(r, &label, 7.0, Act::Toggle(What::Widget(Island::Apps)));
            spot.tip = Some(label);
                spot.unit=Some(MORE.into());
        });
            }
            _=>{
                let Some(j)=tasks[..n].iter().position(|t|t.id==*key) else {continue};
                let t=&tasks[j];
        f.add(step, |ui, r| {
            let group = st.group(&t.id);
            let name = group.map(|i| st.cfg.tools.groups[i].name.clone()).unwrap_or_else(|| st.app_name(&t.id));
            if st.extra.drop_target.as_ref() == Some(&t.id) {
                ui.p.fill(r.center(step - 3., 35.), 8., c.accent.alpha(0.45));
            }
            let on = t.windows.contains(&st.active);
            let alert = st.alert(t);
            let progress = st.transfer(t);
            let open = if t.windows.is_empty() { String::new() } else { format!(", {}", plural(t.windows.len() as u64, "window", "windows")) };
            let s = ui.spot(
                r,
                &format!("{name}{open}"),
                if ctx.density.compact() { 6.0 } else { 9.0 },
                group.map_or_else(|| Act::App(t.id.clone()), |i| crate::views::deck::Deck::Group(i).open()),
            );
            s.alt = group.map_or_else(|| Act::Open(What::Menu(Menu::App(t.id.clone()))), |i| crate::views::deck::Deck::Group(i).open());
            if let Some(p) = progress {
                use lunet_platform::tray::ProgressKind::*;
                let amount = lunet_core::i18n::percent(p.percent);
                s.detail = match p.kind {
                    Pending => tr("In progress").into(),
                    Running => format!("{} · {amount}", tr("In progress")),
                    Paused => format!("{} · {amount}", tr("Paused")),
                    Error => format!("{} · {amount}", tr("Error")),
                };
            }
            s.tip = Some(name.clone());
            s.drag = Some(t.id.clone());
            s.pic = s.drag.clone();
            let icon = rect(r.cx() - icon / 2.0, r.cy() - icon / 2.0 - 1.0, icon, icon);
            let key = st.cfg.bar.icons.get(&t.id).unwrap_or(&t.id);
            let draw = if let Some(i)=group{super::deck::folder_icon(st,i)}else{match ui.st.icon(key) {
                Some(b) => Drawn::Icon(b, 1.0),
                None => Drawn::Letter(name),
            }};
            let count = badges.as_ref().map_or(0, |v| v[j]);
            let (draw, icon) = if count > 0 {
                let label = if st.cfg.alerts.badges == lunet_core::config::AppBadges::Dot { String::new() }
                    else if count > 99 { "99+".to_string() } else { count.to_string() };
                (Drawn::Badged(Box::new(draw), label), icon.inset(-3., -3.))
            } else { (draw, icon) };
            ui.out.sprites.push(Sprite { key: t.id.clone(), r: icon, draw, magnify: true });
            if let Some(p) = progress {
                use lunet_platform::tray::ProgressKind::*;
                let color = match p.kind { Paused => c.warn, Error => c.bad, _ => c.accent };
                let width = (step - 6.).min(34.);
                let track = rect(r.cx() - width / 2., r.bottom() - 4.1, width, 3.1);
                let dot = format!("dot:{}", t.id);
                if p.kind == Pending {
                    busy_bar(ui, &dot, track, color);
                } else {
                    let fill = rect(track.x, track.y, (track.w * p.percent as f32 / 100.).max(3.1), track.h);
                    ui.out.sprites.push(Sprite { key: dot.clone(), r: fill, draw: Drawn::Dot(color), magnify: false });
                    ui.out.sprites.push(Sprite { key: format!("track:{dot}"), r: track, draw: Drawn::Dot(c.text.alpha(0.20)), magnify: false });
                }
            } else if !t.windows.is_empty() {
                let w = if on {
                    if st.obsidian() {
                        21.0
                    } else {
                        16.0
                    }
                } else if t.windows.len() > 1 {
                    13.0
                } else {
                    10.0
                };
                let col = if alert {
                    c.warn
                } else if on {
                    if st.obsidian() {
                        c.text
                    } else {
                        c.accent
                    }
                } else {
                    c.faint
                };
                let (inset, height) = if st.obsidian() { (3.0, 2.5) } else { (6.0, 3.4) };
                ui.out.sprites.push(Sprite { key: format!("dot:{}", t.id), r: rect(r.cx() - w / 2.0, r.bottom() - inset, w, height), draw: Drawn::Dot(col), magnify: false });
            }
        });
            }
        }
    }
    f.gap(5.0);
}

/// What an agent is up to.
pub fn doing(p: Phase) -> &'static str {
    match p {
        Phase::Question => tr("Waiting for your answer"),
        Phase::Approval => tr("Waiting for your permission"),
        Phase::Failed => tr("Stopped by an error"),
        Phase::Done => tr("Finished"),
        Phase::Working | Phase::Idle => tr("At work"),
    }
}
pub fn greeting(st: &State) -> String {
    let hello = match minutes(st.now) / 60 {
        5..=11 => tr("Good morning"),
        12..=17 => tr("Good afternoon"),
        18..=22 => tr("Good evening"),
        _ => tr("Good night"),
    };
    let name = if st.cfg.general.name.is_empty() { st.user.split(' ').next().unwrap_or("") } else { &st.cfg.general.name };
    if name.is_empty() {
        hello.into()
    } else {
        format!("{hello}, {name}")
    }
}
/// The colour of the album cover, if that is wanted and there is one.
pub fn music_color(st: &State) -> Color {
    st.cover.as_ref().and_then(|c| c.2).filter(|_| st.cfg.look.album_colour).unwrap_or(st.pal.accent)
}

/// Where the picture of a screenshot sits in the pill.
pub fn shot_place(st: &State) -> Option<Rect> {
    let p = st.stash.get(st.shot?.id)?.picture?;
    let w = (SHOT_H * p.w as f32 / p.h.max(1) as f32).clamp(SHOT_H, 64.0).round();
    Some(rect(SHOT_GAP, (PILL_H - SHOT_H) / 2.0, w, SHOT_H))
}

fn pill(f: &mut Flow, st: &State) {
    let c = f.c;
    match st.pill() {
        Pill::Idle => {
            f.gap(18.0);
            f.add(8.0, |ui, r| ui.p.circle(r.cx(), r.cy(), 3.5, c.accent));
            f.gap(9.0);
            f.text(&greeting(st), 13.5, 600, c.text);
            f.gap(20.0);
        }
        Pill::Agents => {
            let list = st.busy_agents();
            let Some(a) = list.first() else { return };
            let waits = a.phase.waits();
            f.gap(11.0);
            f.add(26.0, |ui, r| match st.t3() {
                Some(a) => ui.picture(&IconRef::App(a.id.clone()), r.center(26.0, 26.0)),
                None => ui.p.icon(g::CODE, r, 16.0, c.dim),
            });
            f.gap(10.0);
            let n = list.len() as u64;
            let title = match n {
                1 => a.title.clone(),
                _ if waits => plural(n, "agent waits for you", "agents wait for you"),
                _ => plural(n, "agent at work", "agents at work"),
            };
            let w = f.sh.measure(&title, 13.0, 600, None).0.ceil() + 2.0;
            f.add(w.clamp(60.0, 230.0), |ui, r| {
                if n > 1 {
                    return ui.text(&title, r, 13.0, 600, if waits { c.warn } else { c.text });
                }
                ui.text(&title, rect(r.x, 6.0, r.w, 18.0), 13.0, 600, c.text);
                ui.text(doing(a.phase), rect(r.x, 23.0, r.w, 16.0), 11.5, 400, if waits { c.warn } else { c.dim });
            });
            f.gap(18.0);
        }
        Pill::Media => {
            let Some(t) = &st.track else { return };
            let compact = st.obsidian();
            f.gap(8.0);
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                album(ui, st, &t.app, r, if compact { 4.0 } else { 9.0 });
            });
            f.gap(10.0);
            let weight = if compact { 500 } else { 600 };
            let artist_w = if compact { 0.0 } else { f.sh.measure(&t.artist, 11.5, 400, None).0 };
            let w = f.sh.measure(&t.title, 13.0, weight, None).0.max(artist_w).ceil() + 2.0;
            let shown = w.clamp(60.0, if compact { 156.0 } else { 210.0 });
            f.add(shown, |ui, r| {
                let full = ui.p.measure(&t.title, 13.0, weight);
                let (title, artist) = if compact || t.artist.is_empty() { (r, None) } else { (rect(r.x, 6.0, r.w, 18.0), Some(rect(r.x, 23.0, r.w, 16.0))) };
                let style = Ui::style(13.0, weight, c.text, Align::Left);
                if full > r.w && st.cfg.look.marquee && st.look.animations {
                    ui.out.marquee = Some((title, t.title.clone(), style));
                } else {
                    ui.p.text(&t.title, title, style);
                }
                if let Some(a) = artist {
                    ui.text(&t.artist, a, 11.5, 400, c.dim);
                }
            });
            if st.cfg.bar.equalizer {
                f.gap(14.0);
                f.add(26.0, |ui, r| ui.out.wave = Some((r.center(26.0, 20.0), if compact { c.text } else { music_color(st) })));
            }
            f.gap(16.0);
        }
        Pill::Timer => {
            let Some(t) = &st.timer else { return };
            let left = t.left().as_secs_f32();
            f.gap(10.0);
            f.add(28.0, |ui, r| {
                ui.p.ring(r.cx(), r.cy(), 12.0, 3.0, left / t.total.max(1) as f32, c.accent, c.track);
                ui.p.icon(if t.focus { g::FOCUS } else { g::TIMER }, r, 11.0, c.dim);
            });
            f.gap(10.0);
            f.sized(&countdown(left.ceil() as i64), &countdown(t.total), 15.0, 600, c.text);
            f.gap(8.0);
            f.text(
                if t.paused.is_some() {
                    tr("Paused")
                } else if t.focus {
                    tr("Focus")
                } else {
                    tr("Timer")
                },
                12.5,
                400,
                c.dim,
            );
            f.gap(10.0);
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                let (gl, l) = if t.paused.is_some() { (g::PLAY, tr("Resume")) } else { (g::PAUSE, tr("Pause")) };
                ui.icon_button(r, gl, l, Act::TimerPause);
            });
            f.gap(8.0);
        }
        Pill::Shot => {
            let Some((shot, item, place)) = st.shot.and_then(|s| Some((s, st.stash.get(s.id)?, shot_place(st)?))) else { return };
            f.gap(SHOT_GAP);
            f.add(place.w, |ui, r| {
                let r = r.center(place.w, place.h);
                match item.face().and_then(|p| st.icon(&format!("{}{p}", crate::icons::BIG))) {
                    Some(b) if !shot.away => {
                        ui.p.image(&b, r, SHOT_ROUND, 1.0);
                        ui.p.stroke(r, SHOT_ROUND, 1.0, c.line);
                    }
                    // Its place, until it is there.
                    _ => ui.p.fill(r, SHOT_ROUND, c.track),
                }
            });
            f.gap(11.0);
            if crate::clips::shot_stack(&st.stash.items,item.id).len() > 1 {
                f.add(46.0, |ui,r| super::clips::stack_badge(ui,item.id,r.center(40.0,28.0)));
                f.gap(6.0);
            }
            let (title, sub) = (tr("Screenshot"), tr("Drag it anywhere"));
            let w = f.sh.measure(title, 13.0, 600, None).0.max(f.sh.measure(sub, 11.5, 400, None).0).ceil() + 2.0;
            f.add(w, |ui, r| {
                ui.text(title, rect(r.x, 6.0, r.w, 18.0), 13.0, 600, c.text);
                ui.text(sub, rect(r.x, 23.0, r.w, 16.0), 11.5, 400, c.dim);
            });
            f.gap(20.0);
        }
        Pill::Volume => {
            let v = if st.sound.muted { 0.0 } else { st.sound.volume };
            f.gap(16.0);
            f.icon(volume_glyph(st), 16.0, c.text);
            f.gap(12.0);
            f.add(130.0, |ui, r| {
                let b = rect(r.x, r.cy() - 3.0, r.w, 6.0);
                ui.p.fill(b, 3.0, c.track);
                ui.p.fill(rect(b.x, b.y, (b.w * v).max(if v > 0.0 { 6.0 } else { 0.0 }), b.h), 3.0, c.accent);
            });
            f.gap(12.0);
            f.sized(&percent(v), "100%", 13.0, 600, c.text);
            f.gap(16.0);
        }
        Pill::Next(start, title) => {
            let min = (start - st.now + 59) / 60;
            f.gap(16.0);
            f.icon(g::CALENDAR, 15.0, c.accent);
            f.gap(10.0);
            let w = f.sh.measure(&title, 13.0, 600, None).0.min(210.0).ceil() + 1.0;
            f.add(w, |ui, r| ui.text(&title, r, 13.0, 600, c.text));
            f.gap(8.0);
            f.text(&if min > 0 { tr("in {}").replace("{}", &format!("{min} {}", tr("min"))) } else { tr("now").to_string() }, 12.5, 400, c.dim);
            f.gap(18.0);
        }
    }
}

/// `482913` → `482 913`.
pub fn spaced(d: &str) -> String {
    let n = d.chars().count();
    if n < 5 || d.contains(['-', ' ']) {
        return d.into();
    }
    d.chars().take(n / 2).chain([' ']).chain(d.chars().skip(n / 2)).collect()
}

/// A one-time code from a notification.
pub fn code(ui: &mut Ui) {
    let Some(k) = &ui.st.code else { return };
    let c = ui.c;
    let mut a = ui.p.area().inset(22.0, 20.0);
    let mut head = a.cut_top(22.0);
    ui.icon_button(head.cut_right(24.0), g::CLOSE, tr("Close"), Act::Close);
    ui.p.icon(g::KEY, head.cut_left(18.0), 14.0, c.dim);
    head.cut_left(8.0);
    ui.text(&tr("Code from {}").replace("{}", &k.from), head, 13.0, 400, c.dim);
    a.cut_top(16.0);
    let row = a.cut_top(60.0);
    let n = k.digits.chars().count();
    let half = if n >= 5 { n / 2 } else { n };
    let (w, gap, mid) = (((row.w - 16.0) / n as f32 - 6.0).min(48.0), 6.0, 14.0);
    let total = n as f32 * w + (n as f32 - 1.0) * gap + if half < n { mid - gap } else { 0.0 };
    let mut x = row.cx() - total / 2.0;
    for (i, ch) in k.digits.chars().enumerate() {
        let r = rect(x, row.y, w, row.h);
        ui.p.fill(r, 13.0, if k.copied { c.good.alpha(0.22) } else { c.card });
        ui.center(&ch.to_string(), r, 28.0, 600, if k.copied { c.good } else { c.text });
        x += w + if i + 1 == half { mid } else { gap };
    }
    let b = a.cut_bottom(38.0);
    let (gl, l) = if k.copied { (g::CHECK, tr("Copied")) } else { (g::COPY, tr("Copy")) };
    ui.button(b, Some(gl), l, if k.copied { Kind::Normal } else { Kind::Primary }, Act::CopyCode);
}

#[cfg(test)]
mod tests {
    #[test]
    fn show_desktop_is_a_button_without_a_panel() {
        use super::*;
        let look = lunet_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let st = State::new(Default::default(), look);
        assert!(matches!(whole(&st, Island::ShowDesktop), Some((_, Act::ShowDesktop))));
    }

    #[test]
    fn codes_are_split_in_half() {
        assert_eq!(super::spaced("482913"), "482 913");
        assert_eq!(super::spaced("1234"), "1234");
        assert_eq!(super::spaced("AB-12-CD"), "AB-12-CD");
    }
}
