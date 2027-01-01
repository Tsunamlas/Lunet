//! The panels that open above the smaller islands.
use super::bar::*;
use crate::state::*;
use crate::jobs::Provider;
use crate::ui::*;
use lunet_core::color::Color;
use lunet_core::config::{Count, Island, Seat};
use lunet_core::date::{Date, DAY};
use lunet_core::i18n::{capital, plural, span, tr, weekday, weekday_short};
use lunet_core::usage::{seats, Plan, Window};
use lunet_core::{rect, Rect};
use lunet_platform::media::{Button, Cmd, Player};
use lunet_platform::wins::Win;

const PAD: f32 = 18.0;
const TOP: usize = 6;
const TRANSPORT: f32 = 44.0;

/// A short overflow is easier to scan as a list. Longer ones use a grid
/// with a fixed header and the same scroll container as the settings pages.
struct Overflow {
    count: usize,
    cols: usize,
    row: f32,
    width: f32,
}
impl Overflow {
    fn new(st: &State, ctx: Ctx) -> Self {
        let total = st.tasks_on(ctx.monitor, ctx.codex_shortcut).len();
        let count = total - st.shown_apps(ctx, total);
        let max_w = (ctx.w - 2.0 * crate::layout::MARGIN).max(1.0);
        let fit = ((max_w - 2.0 * PAD) / 90.0).floor().max(1.0) as usize;
        let cols = if count <= 4 {
            1
        } else {
            fit.min(if count > 20 {
                6
            } else if count <= 8 && count != 5 {
                4
            } else {
                5
            })
        };
        let width = if cols == 1 { 300.0 } else { 2.0 * PAD + 90.0 * cols as f32 };
        Self { count, cols, row: if cols == 1 { 44.0 } else { 78.0 }, width: width.min(max_w) }
    }
    fn total(&self) -> f32 {
        self.count.max(1).div_ceil(self.cols) as f32 * self.row
    }
}
/// One window among those of an app.
pub const PREVIEW: (f32, f32) = (230.0, 170.0);
const WINDOW_ROW: f32 = 42.0;
fn preview_size(st: &State) -> (f32, f32) {
    use lunet_core::config::Bar;
    let scale = f32::from(st.cfg.bar.preview_percent.clamp(Bar::PREVIEW_MIN, Bar::PREVIEW_MAX)) / 100.0;
    // Scale the thumbnail, keeping the title and close target at native size.
    ((PREVIEW.0 - 16.0) * scale + 22.0, (PREVIEW.1 - 42.0) * scale + 48.0)
}
fn preview_columns(st: &State, ctx: Ctx) -> usize {
    ((ctx.w - 2.0 * crate::layout::MARGIN - 20.0) / preview_size(st).0).floor().clamp(1.0, 4.0) as usize
}
fn window_list(st: &State, ctx: Ctx, count: usize, keys: f32) -> bool {
    let available = ctx.h - 90.0 - 20.0 - keys;
    count > 1 && available < count.div_ceil(preview_columns(st, ctx)) as f32 * 96.0
}

pub fn size(st: &State, ctx: Ctx, w: &What) -> (f32, f32) {
    let max = ctx.h - 90.0;
    match w {
        What::Weather => (400.0, 376.0),
        What::Windows(id) => {
            let n = st.windows_on(id, ctx.monitor).len().max(1);
            let keys = if preview_player(st, id).is_some() { TRANSPORT } else { 0.0 };
            let cols = preview_columns(st, ctx);
            let room = (ctx.w - 2.0 * crate::layout::MARGIN).max(1.0);
            if window_list(st, ctx, n, keys) {
                (420.0f32.min(room), (n.min(10) as f32 * WINDOW_ROW + 20.0 + keys).min(max))
            } else {
                ((n.min(cols) as f32 * preview_size(st).0 + 20.0).min(room), (n.div_ceil(cols) as f32 * preview_size(st).1 + 20.0 + keys).min(max))
            }
        }
        What::Widget(i) => match i {
            Island::Memory | Island::Cpu => (380.0, PAD * 2.0 + 30.0 + 106.0 + 34.0 + TOP as f32 * 38.0),
            Island::Network => (380.0, PAD * 2.0 + 30.0 + 150.0 + 66.0),
            Island::Disk => (380.0, PAD * 2.0 + 34.0 + st.stats.disks.len().max(1) as f32 * 72.0 + 40.0),
            Island::Ai => {
                let compact = st.obsidian() && plans(st).next().is_some();
                let content = if compact {
                    plans_height(st)
                } else if plans(st).next().is_none() {
                    210.0
                } else {
                    plans_height(st) - 10.0
                };
                let work = if !st.on(lunet_core::tools::Feature::Codex)&&super::bar::codex_work(st).is_some() { 27. } else { 0. };
                (if compact { 324.0 } else { 404.0 }, (PAD * 2.0 + 34.0 + content + work).min(max).min(620.0))
            }
            Island::Github => (400.0, 260.0),
            Island::ScreenTime => (350.0, PAD * 2.0 + 40.0 + 60.0 + 118.0 + 8.0 + 6.0 * 38.0),
            Island::Wallpaper => (440.0, 460.0f32.min(max)),
            Island::Apps => {
                let grid = Overflow::new(st, ctx);
                (grid.width, (2.0 * PAD + 34.0 + grid.total().min(grid.row * 5.0)).min(max))
            }
            _ => (300.0, 200.0),
        },
        _ => (300.0, 200.0),
    }
}

fn title(ui: &mut Ui, a: &mut Rect, s: &str, right: &str) {
    let mut h = a.cut_top(24.0);
    a.cut_top(6.0);
    let w = ui.p.measure(right, 12.5, 400) + 4.0;
    ui.right(right, h.cut_right(w), 12.5, 400, ui.c.dim);
    ui.text(s, h, 15.0, 600, ui.c.text);
}

pub fn draw(ui: &mut Ui, w: &What) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let i = match w {
        What::Weather => return weather(ui, a),
        What::Windows(id) => return app_windows(ui, id),
        What::Carried(h) => {
            if let Some(w) = st.wins.iter().find(|w| w.hwnd == *h) {
                preview(ui, w, ui.p.area(), false, None);
            }
            return;
        }
        What::Widget(i) => *i,
        _ => return,
    };
    match i {
        Island::Memory => {
            let s = &st.stats;
            let v = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
            title(ui, &mut a, tr("Memory"), &format!("{} / {}", bytes(s.mem_used), bytes(s.mem_total)));
            graph(ui, &mut a, v, true);
            top(ui, a, true);
        }
        Island::Cpu => {
            title(ui, &mut a, tr("Processor"), "CPU");
            graph(ui, &mut a, st.stats.cpu, false);
            top(ui, a, false);
        }
        Island::Network => {
            title(ui, &mut a, tr("Network"), if st.net.name.is_empty() { tr("Not connected") } else { &st.net.name });
            let r = a.cut_top(138.0);
            a.cut_top(12.0);
            panel(ui, r);
            let peak = st.traffic.iter().flat_map(|t| [t.0, t.1]).fold(64.0 * 1024.0, f32::max);
            for (k, col) in [(0, c.accent), (1, c.good)] {
                let mut h: Vec<f32> = st.traffic.iter().map(|t| if k == 0 { t.0 } else { t.1 } / peak).collect();
                while h.len() < 60 {
                    h.insert(0, 0.0);
                }
                ui.p.chart(r.inset(12.0, 16.0), &h, 2.0, col, k == 0);
            }
            ui.right(&speed(peak as f64), rect(r.x, r.y + 5.0, r.w - 10.0, 14.0), 10.5, 400, c.faint);
            for (r, (l, v, col)) in a.columns(2, 10.0).into_iter().zip([(tr("Download"), st.stats.down, c.accent), (tr("Upload"), st.stats.up, c.good)]) {
                panel(ui, r);
                ui.p.circle(r.x + 17.0, r.y + 21.0, 4.0, col);
                ui.text(l, rect(r.x + 28.0, r.y + 11.0, r.w - 34.0, 18.0), 12.0, 400, c.dim);
                ui.text(&speed(v), rect(r.x + 14.0, r.y + 31.0, r.w - 20.0, 22.0), 15.0, 600, c.text);
            }
        }
        Island::Disk => {
            title(ui, &mut a, tr("Disks"), "");
            a.cut_top(4.0);
            for d in &st.stats.disks {
                let r = a.cut_top(72.0).inset(0.0, 4.0);
                panel(ui, r);
                let mut q = r.inset(14.0, 11.0);
                let name = if d.label.is_empty() { format!("{} {}:", tr("Disk"), d.letter) } else { format!("{} ({}:)", d.label, d.letter) };
                let mut t = q.cut_top(20.0);
                ui.right(&format!("{} · {}", tr("{} active").replace("{}", &percent(d.busy)), tr("{} free").replace("{}", &bytes(d.free))), t.cut_right(180.0), 12.0, 400, c.dim);
                ui.text(&name, t, 13.0, 600, c.text);
                let b = rect(q.x, q.bottom() - 10.0, q.w, 7.0);
                let v = 1.0 - d.free as f32 / d.total.max(1) as f32;
                ui.p.fill(b, 3.5, c.track);
                ui.p.fill(rect(b.x, b.y, (b.w * v).max(7.0), b.h), 3.5, load_color(&c, v));
                ui.spot(r, &name, 8.0, Act::Url(format!("{}:\\", d.letter)));
            }
            a.cut_top(6.0);
            ui.button(a.cut_top(34.0), None, tr("Free up space"), Kind::Normal, Act::Url("ms-settings:storagesense".into()));
        }
        Island::Ai => limits(ui, a),
        Island::Github => github(ui, a),
        Island::ScreenTime => screen(ui, a),
        Island::Wallpaper => {
            title(ui, &mut a, tr("Wallpaper"), "");
            a.cut_top(4.0);
            let foot = a.cut_bottom(34.0);
            a.cut_bottom(10.0);
            ui.button(foot, None, tr("Personalisation"), Kind::Normal, Act::Url("ms-settings:personalization-background".into()));
            ui.out.body = Some((a, st.wallpapers.len().div_ceil(3) as f32 * 88.0));
        }
        Island::Apps => {
            let grid = Overflow::new(st, ui.ctx);
            title(ui, &mut a, tr("More apps"), &grid.count.to_string());
            a.cut_top(4.0);
            if grid.count > 0 {
                ui.out.body = Some((a, grid.total()));
            } else {
                ui.center(tr("All apps fit on the bar"), a, 13.0, 400, c.dim);
            }
        }
        _ => {}
    }
}

fn panel(ui: &Ui, r: Rect) {
    ui.p.fill(r, 8.0, ui.c.card);
    ui.p.stroke(r.inset(0.5,0.5), 8.0, 1.0, ui.c.text.alpha(0.06));
}

fn graph(ui: &mut Ui, a: &mut Rect, v: f32, memory: bool) {
    let (st,c) = (ui.st,ui.c);
    let r = a.cut_top(94.0);
    a.cut_top(12.0);
    panel(ui, r);
    let mut q = r.inset(14.0, 12.0);
    let mut value = q.cut_left(98.0);
    value.cut_top(7.0);
    ui.text(&percent(v), value.cut_top(34.0), 26.0, 600, c.text);
    ui.text(tr("in use"), value, 12.0, 400, c.dim);
    let history = if memory { &st.ram_history } else { &st.cpu };
    let mut h: Vec<f32> = vec![v; 60usize.saturating_sub(history.len())];
    h.extend(history.iter().copied());
    for k in 0..=4 {
        ui.p.fill(rect(q.x,q.y+q.h*k as f32/4.0,q.w,1.0),0.0,c.text.alpha(0.07));
    }
    for k in 0..=10 {
        ui.p.fill(rect(q.x+q.w*k as f32/10.0,q.y,1.0,q.h),0.0,c.text.alpha(0.07));
    }
    ui.p.chart(q, &h, 1.8, if memory { c.accent } else { c.good }, true);
}

/// Small loads with a digit after the point, or everything would be 0%.
pub(super) fn share(v: f32) -> String {
    let p = v * 100.0;
    let s = if p < 9.95 { format!("{p:.1}") } else { format!("{p:.0}") };
    lunet_core::i18n::percent(if lunet_core::i18n::decimal_comma() { s.replace('.', ",") } else { s })
}
fn top(ui: &mut Ui, mut a: Rect, memory: bool) {
    let (st, c) = (ui.st, ui.c);
    ui.text(if memory { tr("Takes the most memory") } else { tr("Works the hardest") }, a.cut_top(28.0), 12.5, 600, c.dim);
    a.cut_top(6.0);
    for p in st.top.iter().take(TOP) {
        let row = a.cut_top(38.0).inset(0.0, 1.0);
        ui.p.fill(row, 6.0, c.card);
        let v = if memory { p.memory as f32 / st.stats.mem_total.max(1) as f32 } else { p.cpu };
        let w = row.w * v.clamp(0.0,1.0);
        if w > 1.0 {
            ui.p.fill(rect(row.x,row.y,w,row.h), 6.0, (if memory { c.accent } else { c.good }).alpha(0.17));
        }
        let mut r = row.inset(9.0,0.0);
        ui.picture(&IconRef::App(p.exe.clone()), r.cut_left(26.0).center(24.0, 24.0));
        r.cut_left(10.0);
        ui.right(&if memory { bytes(p.memory) } else { share(p.cpu) }, r.cut_right(74.0), 12.5, 600, c.text);
        ui.text(&st.app_name(&p.exe), r, 13.0, 400, c.text);
    }
}

fn weather(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(w) = &st.weather else { return };
    super::weather_fx::add(ui,w.sky,w.day);
    let town = st.cfg.weather.town.as_ref().map_or("", |t| t.name.as_str());
    let mut h = a.cut_top(64.0);
    sky_icon(ui,h.cut_left(60.),w.sky,w.day,48.);
    h.cut_left(8.0);
    ui.text(&degrees(st, w.temp), h.cut_left(84.0), 38.0, 600, c.text);
    ui.right(town, rect(h.x, h.y + 10.0, h.w, 22.0), 15.0, 600, c.text);
    ui.right(sky_name(w.sky), rect(h.x, h.y + 32.0, h.w, 18.0), 12.5, 400, c.dim);
    a.cut_top(8.0);
    let row = a.cut_top(24.0).columns(3, 4.0);
    for (r, (l, v)) in
        row.into_iter().zip([(tr("Feels like"), degrees(st, w.feels)), (tr("Wind"), format!("{:.0} {}", w.wind, tr("km/h"))), (tr("Humidity"), lunet_core::i18n::percent(w.humidity.round()))])
    {
        let lw = ui.p.measure(l, 12.0, 400) + 5.0;
        ui.text(l, r, 12.0, 400, c.faint);
        ui.text(&v, rect(r.x + lw, r.y, r.w - lw, r.h), 12.0, 600, c.dim);
    }
    a.cut_top(10.0);
    let hours = a.cut_top(92.0);
    ui.card(hours);
    for (r, (time, t, s, rain)) in hours.inset(8.0, 8.0).columns(7, 0.0).into_iter().zip(w.hours.iter().step_by(2)) {
        let minute = lunet_core::date::minutes(*time);
        ui.center(&st.clock(minute), rect(r.x, r.y, r.w, 16.0), 10.8, 400, c.faint);
        sky_icon(ui,rect(r.x,r.y+18.,r.w,24.),*s,(6..21).contains(&(minute / 60)),19.);
        ui.center(&degrees(st, *t), rect(r.x, r.y + 43.0, r.w, 18.0), 13.0, 600, c.text);
        ui.center(&if *rain >= 10.0 { lunet_core::i18n::percent(rain.round()) } else { String::new() }, rect(r.x, r.y + 61.0, r.w, 14.0), 10.5, 400, c.accent);
    }
    a.cut_top(10.0);
    let (lo, hi) = w.days.iter().take(5).fold((f32::MAX, f32::MIN), |m, d| (m.0.min(d.1), m.1.max(d.2)));
    for (n, (d, l, h, s)) in w.days.iter().take(5).enumerate() {
        let mut r = a.cut_top(27.0);
        let name = if n == 0 { tr("Today").to_string() } else { capital(weekday(d.weekday())) };
        ui.text(&name, r.cut_left(108.0), 13.0, 400, c.text);
        sky_icon(ui,r.cut_left(34.),*s,true,17.);
        ui.right(&degrees(st, *l), r.cut_left(38.0), 12.5, 400, c.dim);
        ui.right(&degrees(st, *h), r.cut_right(36.0), 12.5, 600, c.text);
        let b = rect(r.x + 10.0, r.cy() - 2.5, r.w - 14.0, 5.0);
        let k = (hi - lo).max(1.0);
        ui.p.fill(b, 2.5, c.track);
        ui.p.fill_gradient(rect(b.x + b.w * (l - lo) / k, b.y, (b.w * (h - l) / k).max(5.0), 5.0), 2.5, &[(0.0, c.accent), (1.0, c.warn)], true);
    }
}
fn sky_name(s: lunet_core::feeds::Sky) -> &'static str {
    use lunet_core::feeds::Sky::*;
    match s {
        Clear => tr("Clear"),
        Partly => tr("Partly cloudy"),
        Cloudy => tr("Cloudy"),
        Fog => tr("Fog"),
        Rain => tr("Rain"),
        Snow => tr("Snow"),
        Storm => tr("Storm"),
    }
}

/// What a limit is on, in words.
pub fn window_name(w: &Window) -> String {
    match w.length / DAY {
        _ if !w.label.is_empty() => &w.label,
        _ if w.length == 0 => tr("Limit"),
        0 | 1 => tr("Session"),
        2..=10 => tr("Week"),
        _ => tr("Month"),
    }
    .to_string()
}
/// The accounts of the panel.
fn plans(st: &State) -> impl Iterator<Item = &Plan> {
    // Local Claude Code sessions are useful even without the optional
    // status line. Keep this spend-only entry out of quota/alert calculations.
    static CLAUDE: std::sync::LazyLock<Plan> = std::sync::LazyLock::new(|| Plan {
        id: "claude".into(), name: "Claude Code".into(), maker: "Claude".into(),
        windows: vec![], seen: 0, spare: 0,
    });
    let ai = &st.cfg.ai;
    let history = st.found.claude_sessions && ai.claude && !st.private_mode()
        && ai.accounts.get("claude") != Some(&Seat::Hidden)
        && !st.accounts.iter().any(|p| p.id == "claude");
    st.accounts.iter().zip(seats(ai, &st.accounts)).filter(|x| x.1 != Seat::Hidden).map(|x| x.0)
        .chain(history.then(|| &*CLAUDE))
}
const HEAD: f32 = 30.0;
const LIMIT: f32 = 44.0;
const LINE: f32 = 20.0;
const SUMMARY: f32 = 50.0;
const COST_HEIGHT: f32 = 112.0;
fn cost_provider(st: &State, p: &Plan) -> Option<Provider> {
    if st.private_mode() { return None; }
    let provider = Provider::for_id(&p.id)?;
    let enabled = match provider {
        Provider::Claude => st.cfg.ai.claude,
        Provider::Codex => st.cfg.ai.codex,
    };
    enabled.then_some(provider)
}

pub(crate) fn spend_providers(st: &State) -> Vec<(Provider, bool)> {
    plans(st).filter_map(|p| {
        let provider = cost_provider(st, p)?;
        let recent = provider == Provider::Claude || st.on(lunet_core::tools::Feature::Codex) || st.budget(provider)>0;
        Some((provider, recent))
    }).collect()
}

fn cost_height(st: &State, p: &Plan) -> f32 {
    let Some(provider) = cost_provider(st, p) else { return 0.; };
    let data = st.lifetime.data(provider);
    if data.totals.is_none() { return 66.; }
    if st.cfg.ai.currency == "USD" && !data.loading && !data.failed { 94. } else { COST_HEIGHT }
}
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(' ');
        }
        text.push(digit);
    }
    text
}
pub(crate) fn amount(value: f64) -> String {
    amount_with(value, lunet_core::i18n::decimal_comma())
}
fn amount_with(value: f64, comma: bool) -> String {
    let cents = (value * 100.0).round() as u64;
    format!("{}{}{:02}", grouped(cents / 100), if comma { ',' } else { '.' }, cents % 100)
}
fn currency_label(code: &str) -> &str {
    if code == "UAH" { "₴" } else { code }
}

fn lifetime(ui: &mut Ui, r: &mut Rect, p: &Plan) {
    let Some(provider) = cost_provider(ui.st, p) else { return; };
    let mut r = r.cut_top(cost_height(ui.st, p));
    let (c, data) = (ui.c, ui.st.lifetime.data(provider));
    r.cut_top(3.0);
    r.cut_bottom(7.0);
    ui.p.fill(r, 9.0, c.text.alpha(0.055));
    let mut a = r.inset(12.0, 7.0);
    let mut header = a.cut_top(20.0);
    ui.right("CodeBurn", header.cut_right(75.0), 11.5, 400, c.dim);
    ui.text(tr("All time"), header, 13.0, 600, c.text);
    let Some((tokens, usd)) = data.totals else {
        ui.text(if data.loading { tr("Counting tokens…") } else { tr("No data from CodeBurn") }, a, 13.0, 400, c.dim);
        return;
    };
    let mut cost = a.cut_top(28.0);
    let dollars = format!("${}", amount(usd));
    let code = ui.st.cfg.ai.currency.as_str();
    let w = if code == "USD" { cost.w } else { (ui.p.measure(&dollars, 17.0, 600) + 10.0).min(cost.w * 0.5) };
    let tint = if provider == Provider::Codex { codex_color(ui.st) } else { c.text };
    ui.text(&dollars, cost.cut_left(w), 17.0, 600, tint);
    let note = if code == "USD" {
        String::new()
    } else if let Some((rate, date)) = ui.st.lifetime.rate.as_ref().and_then(|table| table.quote(code)) {
        let converted = format!("≈ {} {}", amount(usd * rate), currency_label(code));
        let font = (15. * cost.w / ui.p.measure(&converted, 15., 600).max(1.)).clamp(11., 15.);
        ui.right(&converted, cost, font, 600, c.text);
        let rate = format!("{rate:.4}");
        let rate = if lunet_core::i18n::decimal_comma() { rate.replace('.', ",") } else { rate };
        tr("Estimate · NBU {} · {} {}/$").replacen("{}", date, 1).replacen("{}", &rate, 1).replace("{}", currency_label(code))
    } else if ui.st.lifetime.rate_loading {
        tr("Getting the NBU rate…").to_owned()
    } else {
        tr("Estimate · NBU rate unavailable").to_owned()
    };
    let count = lunet_core::i18n::plural_formatted(tokens, &grouped(tokens), "token", "tokens");
    ui.text(&count, a.cut_top(21.0), 13.0, 500, c.text);
    ui.text(
        if data.loading {
            tr("Refreshing…")
        } else if data.failed {
            tr("Last known data · Refresh failed")
        } else {
            &note
        },
        a,
        11.5,
        400,
        c.dim,
    );
}

#[test]
fn cost_formats_large_totals() {
    assert_eq!(grouped(3653375947), "3 653 375 947");
    assert_eq!(amount_with(1644.358, true), "1 644,36");
    assert_eq!(amount_with(1644.358, false), "1 644.36");
    assert_eq!(amount_with(0.0, true), "0,00");
    assert_eq!(amount_with(0.0, false), "0.00");
}
/// The worst that is about to happen to an account.
type Sample=(i64,i64,i64,f32);
pub(crate) fn observe_limits(history:&mut Vec<Sample>,p:&Plan) {
    history.retain(|&(end,span,t,_)|t>=p.seen-6*3600 && p.windows.iter().any(|w|w.resets_at==end && w.length==span));
    for w in p.windows.iter().filter(|w|w.label.is_empty() && w.resets_at>p.seen && w.used.is_finite()) {
        let same=|s:&Sample|s.0==w.resets_at && s.1==w.length;
        if let Some(&(_,_,t,v))=history.iter().rev().find(|s|same(s)) {
            if p.seen<=t {continue}
            if w.used<v {history.retain(|s|!same(s));}
            else if p.seen-t<60 {continue}
        }
        history.push((w.resets_at,w.length,p.seen,w.used));
    }
}
fn projected(history:&[Sample],w:&Window,seen:i64,now:i64)->Option<(i64,i32)> {
    if seen>now || now-seen>1800 || w.resets_at<=now || w.length<=0 || !(0.0..=100.).contains(&w.used){return None}
    if w.used>=99.95{return Some((0,0))}
    if w.label.is_empty() {
        if let Some(&(_,_,t,v))=history.iter().find(|s|s.0==w.resets_at && s.1==w.length && seen-s.2>=600) {
            let delta=w.used-v;
            if delta<1. {return None}
            let rate=delta as f64/(seen-t)as f64;
            let left=100.-w.used as f64;
            return Some((((left/rate).ceil() as i64-(now-seen)).max(1),(left-rate*(w.resets_at-seen) as f64).clamp(0.,100.).round() as i32));
        }
    }
    forecast(w,seen,now)
}
#[test]
fn recent_usage_stays_with_its_window(){
    let w=Window{label:String::new(),used:80.,length:7200,resets_at:13000};
    assert_eq!(projected(&[(13000,7200,9400,70.)],&w,10000,10000),Some((1200,0)));
    assert_eq!(projected(&[(13000,7200,9400,80.)],&w,10000,10000),None);
    assert_eq!(projected(&[(14000,7200,9400,80.)],&w,10000,10000),forecast(&w,10000,10000));
}
fn trouble(st:&State,p: &Plan, now: i64) -> Option<String> {
    let soon = p.windows.iter().filter(|w| w.used < 99.5).filter_map(|w| {
        let seconds=if p.id=="codex" {projected(&st.limit_samples,w,p.seen,now)?.0}else{w.runs_out(now)?};
        (seconds<w.resets_at-now).then_some((seconds,w))
    });
    soon.min_by_key(|s| s.0).map(|(s, w)| format!("{}: {}", window_name(w), tr("at this pace runs out in {}").replace("{}", &span(s))))
}

fn extra_height(st: &State, p: &Plan) -> f32 {
    use lunet_core::tools::Feature as F;
    if p.id == "claude" {
        return if cost_provider(st, p).is_some() && st.lifetime.claude.totals.is_some() { 50. } else { 0. };
    }
    if p.id!="codex"||st.private_mode(){return 0.}
    96.*u8::from(st.on(F::Codex))as f32+43.*u8::from(st.on(F::Forecast))as f32
}
fn forecast(w:&Window,seen:i64,now:i64)->Option<(i64,i32)>{
    if now-seen>1800||!w.used.is_finite()||!(0.0..=100.).contains(&w.used)||w.length<=0||w.resets_at<=now{return None}
    if seen>now || seen>=w.resets_at {return None}
    let elapsed=w.length-(w.resets_at-seen);
    if elapsed>w.length {return None}
    if elapsed<w.length/20||elapsed<60{return None}
    if w.used>=99.95{return Some((0,0))}
    if w.used<1. {return None}
    let left=(100.-w.used)as f64;
    let rate=w.used as f64/elapsed as f64;
    let remaining=left-rate*(w.resets_at-seen)as f64;
    Some((((left/rate).ceil()as i64-(now-seen)).max(1),remaining.clamp(0.,100.).round()as i32))
}
fn details(ui: &mut Ui, box_: &mut Rect, p: &Plan) {
    use lunet_core::tools::Feature as F;
    let (st,c)=(ui.st,ui.c);
    let height=extra_height(st,p);
    if height==0.{return}
    let mut a=box_.cut_top(height);
    let now=utc(st);
    if p.id == "codex" && st.on(F::Codex){
        let mut row=a.cut_top(24.);
        let status=if st.extra.codex_wait!=0 {tr("Waiting for you")}
            else if st.codex_jobs>0{tr("Codex is working")}
            else if st.extra.codex_finished.is_some(){tr("Completed")}else{tr("Idle")};
        let time=if let Some(t)=st.extra.codex_since{
            lunet_core::i18n::exact((now-t).max(0))
        }else if let Some(t)=st.extra.codex_finished{tr("Last seen {} ago").replace("{}",&span((now-t).max(0)))}
        else{String::new()};
        let w=(ui.p.measure(&time,12.,400)+4.).min(row.w*0.52);
        ui.right(&time,row.cut_right(w),12.,400,c.dim);
        ui.text(status,row,12.5,600,if st.extra.codex_wait>0{c.warn}else{c.text});
        let mut today=a.cut_top(22.);
        let seconds=st.codex_today;
        ui.right(&format!("{:02}:{:02}:{:02}",seconds/3600,seconds/60%60,seconds%60),today.cut_right(86.),12.,500,c.text);
        ui.text(&format!("Codex · {}",tr("Today")),today,12.,400,c.dim);
    }
    if let Some(provider) = cost_provider(st, p).filter(|x| *x == Provider::Claude || st.on(F::Codex)) {
        let data = st.lifetime.data(provider);
        let recent=data.recent.filter(|x|x.0==st.today());
        for (label,cost) in [(tr("Today"),recent.map(|p|p.1)),(tr("Last 7 days"),recent.map(|p|p.2))]{
            let mut q=a.cut_top(22.);
            let val=cost.map(|v|{
                let mut s=format!("${}",amount(v));
                let code = st.cfg.ai.currency.as_str();
                if let Some((rate, _)) = st.lifetime.rate.as_ref().and_then(|t| t.quote(code)) {
                    let converted = format!("≈ {} {}", amount(v * rate), currency_label(code));
                    let both = format!("{s} · {converted}");
                    s = if ui.p.measure(&both, 12., 500) < q.w * 0.62 { both } else { converted };
                }
                s
            }).unwrap_or_else(||if data.loading{"…".into()}else{"–".into()});
            let w=(ui.p.measure(&val,12.,500)+6.).min(q.w*0.66);
            ui.right(&val,q.cut_right(w),12.,500,c.text);
            ui.text(label,q,12.,400,c.dim);
        }
        a.cut_top(6.);
    }
    if p.id == "codex" && st.on(F::Forecast) {
        let window = p.main(st.cfg.ai.number, now);
        let mut h = a.cut_top(20.);
        if let Some(w) = &window {
            let width = h.w * 0.41;
            ui.right(&window_name(w), h.cut_right(width), 11.5, 500, c.dim);
        }
        ui.text(tr("Limit forecast"), h, 12.5, 600, c.text);
        let text = match window.as_ref().and_then(|w| projected(&st.limit_samples,w, p.seen, now)) {
            Some((0, _)) => tr("Limit reached").into(),
            Some((seconds, left)) if window.as_ref().is_some_and(|w| seconds >= w.resets_at - now) => tr("Estimated balance at reset · {}").replace("{}", &format!("{left}%")),
            Some((seconds, _)) => tr("at this pace runs out in {}").replace("{}", &span(seconds)),
            None => tr("Not enough recent data").into(),
        };
        ui.text(&text, a, 11.5, 400, c.dim);
    }
}
#[test]
fn forecast_requires_a_current_window_and_a_sample() {
    let now = 10_000;
    let mut w = Window { label: String::new(), used: 25., length: 7200, resets_at: now + 3600 };
    assert_eq!(forecast(&w, now, now), Some((10800, 50)));
    assert_eq!(forecast(&w, now - 2000, now), None);
    assert_eq!(forecast(&w,now,now+300),Some((10500,50)));
    assert_eq!(forecast(&w, now, now + 3600), None);
    w.used = 75.;
    assert_eq!(forecast(&w, now, now), Some((1200, 0)));
}

fn plan_height(st: &State, p: &Plan) -> f32 {
    let now = utc(st);
    let compact = st.obsidian();
    let summary = SUMMARY + extra_height(st,p) + cost_height(st, p);
    if compact && st.expanded_limit.as_deref() != Some(&p.id) {
        return summary;
    }
    let lines = trouble(st,p, now).is_some() as u8 + (p.spare > 0) as u8;
    let header = if compact { summary + 6.0 } else { 26.0 + HEAD + 10.0 + extra_height(st,p) + cost_height(st, p) };
    header + p.windows.len() as f32 * LIMIT + lines as f32 * LINE
}
fn plans_height(st: &State) -> f32 {
    plans(st).map(|p| plan_height(st, p)).sum()
}

fn limits(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let gear = rect(a.right() - 26.0, a.y - 3.0, 30.0, 30.0);
    let what = if st.cfg.ai.count == Count::Left { tr("what is left") } else { tr("what is used") };
    let heading = tr("AI limits");
    if !st.obsidian() || st.cfg.ai.count != Count::Left {
        let w = ui.p.measure(heading, 15.0, 600) + 9.0;
        ui.text(what, rect(a.x + w, a.y + 1.0, a.w - w - 62.0, 24.0), 12.5, 400, ui.c.faint);
    }
    title(ui, &mut a, heading, "");
    if st.cfg.ai.codex || !spend_providers(st).is_empty() {
        ui.icon_button(gear.offset(-34., 0.), g::REFRESH, tr("Refresh"), Act::RefreshLimits);
    }
    ui.icon_button(gear, g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Ai)));
    a.cut_top(4.0);
    if let Some(status) = super::bar::codex_work(st).filter(|_|!st.on(lunet_core::tools::Feature::Codex)) {
        let mut line = a.cut_top(27.);
        let marker = line.cut_left(17.);
        ui.p.circle(marker.x + 5.5, marker.cy(), 3.6, codex_color(st));
        ui.text(&status, line, 12.5, 500, ui.c.dim);
    }
    if plans(st).next().is_none() {
        let foot = a.cut_bottom(36.0);
        ui.empty(a, g::BOLT, tr("No numbers yet"), tr("Choose where they should come from"));
        ui.button(foot, None, tr("Choose sources"), Kind::Normal, Act::Open(What::Settings(Page::Ai)));
        return;
    }
    ui.out.body = Some((a, plans_height(st)));
}
fn provider_icon(ui: &mut Ui, p: &Plan, icon: Rect) {
    let st = ui.st;
    // The program of that service lends its icon, if it is here.
    let app = st
        .apps
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(&p.maker))
        .or_else(|| st.apps.iter().find(|a| a.name.starts_with(&p.maker)))
        .or_else(|| st.apps.iter().find(|a| p.maker.eq_ignore_ascii_case("codex") && a.id.starts_with("OpenAI.Codex_")));
    match app {
        Some(a) => ui.picture(&IconRef::App(a.id.clone()), icon),
        None => letter(ui.p, &ui.c, &p.maker, icon),
    }
}

/// A compact summary on first click. A second click on a provider reveals
/// every individual window, reset time and pace indicator.
fn summary(ui: &mut Ui, mut r: Rect, p: &Plan, featured: bool) {
    let (st, c, now) = (ui.st, ui.c, utc(ui.st));
    let expanded = st.expanded_limit.as_deref() == Some(&p.id);
    let mut row = r.cut_top(SUMMARY);
    let main = p.main(st.cfg.ai.number, now);
    let value = main.as_ref().map(|w| st.cfg.ai.shown(w.used / 100.0).clamp(0.0, 1.0));
    let label = main.as_ref().map_or_else(|| p.name.clone(), |w| format!("{}  {}", p.name, limit(&st.cfg.ai, w.used)));
    let spot = ui.spot(row, &label, 7.0, Act::LimitDetails(p.id.clone()));
    spot.role = Role::Toggle(expanded);
    provider_icon(ui, p, row.cut_left(28.0).center(25.0, 25.0));
    row.cut_left(11.0);
    row.cut_top(5.0);
    let mut heading = row.cut_top(22.0);
    if let Some(v) = value {
        ui.right(&percent(v), heading.cut_right(52.0), 14.0, 500, if p.id == "codex" { codex_color(st) } else { c.text });
        let bar = rect(row.x, row.y + 7.0, row.w, 5.0);
        ui.p.fill(bar, 2.5, Color::WHITE.alpha(0.17));
        if v > 0.0 {
            let fill = if p.id == "codex" { codex_color(st) } else if featured { QUOTA_ORANGE } else { Color::WHITE.alpha(0.92) };
            ui.p.fill(rect(bar.x, bar.y, (bar.w * v).max(5.0), 5.0), 2.5, fill);
        }
    }
    if p.id == "codex" && p.seen > 0 && now - p.seen <= 1800 {
        let seen = st.clock(lunet_core::date::minutes(lunet_platform::util::to_local(p.seen)));
        let stamp = main.as_ref().map_or_else(|| seen.clone(), |w| format!("{} · {}", window_name(w), seen));
        let width = ui.p.measure(&stamp, 11.0, 400) + 5.0;
        ui.right(&stamp, heading.cut_right(width), 11.0, 400, if now - p.seen >= 300 { c.warn } else { c.dim });
    } else if p.seen > 0 && now - p.seen > 1800 {
        let age = span(now - p.seen);
        let mut old = tr("Last seen {} ago").replace("{}", &age);
        let available = (heading.w - ui.p.measure(&p.name, 14., 500) - 12.).max(50.);
        if ui.p.measure(&old, 11., 400) + 3. > available {
            old = age;
        }
        let width = (ui.p.measure(&old, 11.0, 400) + 3.).min(available);
        ui.right(&old, heading.cut_right(width), 11.0, 400, c.faint);
        heading.cut_right(4.0);
    }
    ui.text(&p.name, heading, 14.0, 500, c.text);
    lifetime(ui, &mut r, p);
    details(ui,&mut r,p);
    if expanded {
        plan_lines(ui, r, p);
    }
}

fn plan(ui: &mut Ui, r: Rect, p: &Plan) {
    let (c, now) = (ui.c, utc(ui.st));
    ui.card(r);
    let mut q = r.inset(15.0, 13.0);
    let mut h = q.cut_top(HEAD).inset(0.0, 1.0);
    h.h = 22.0;
    provider_icon(ui, p, h.cut_left(22.0));
    h.cut_left(9.0);
    if p.seen > 0 && now - p.seen > 1800 {
        let old = tr("Last seen {} ago").replace("{}", &span(now - p.seen));
        let w = ui.p.measure(&old, 11.5, 400) + 4.0;
        ui.right(&old, h.cut_right(w), 11.5, 400, c.faint);
    }
    let w = ui.p.measure(&p.name, 14.0, 600).min(h.w) + 7.0;
    ui.text(&p.name, h.cut_left(w), 14.0, 600, c.text);
    if p.name != p.maker {
        ui.text(&p.maker, h, 12.0, 400, c.faint);
    }
    lifetime(ui, &mut q, p);
    details(ui,&mut q,p);
    plan_lines(ui, q, p);
}

fn plan_lines(ui: &mut Ui, mut q: Rect, p: &Plan) {
    let (st, c, now) = (ui.st, ui.c, utc(ui.st));
    for w in &p.windows {
        let mut l = q.cut_top(LIMIT);
        let w = w.current(now);
        let v = w.used / 100.0;
        let shown = st.cfg.ai.shown(v);
        let mut t = l.cut_top(20.0);
        ui.right(&percent(shown), t.cut_right(42.0), 13.0, 600, if v > 0.8 { load_color(&c, v) } else { c.text });
        let left = w.resets_at - now;
        let when = match left {
            _ if w.resets_at == 0 => String::new(),
            1.. => tr("resets in {}").replace("{}", &span(left)),
            _ => tr("just reset").into(),
        };
        let long = ui.p.measure(&when, 12.0, 400) + 6.0;
        ui.right(&when, t.cut_right(long), 12.0, 400, c.faint);
        ui.text(&window_name(&w), t, 13.0, 400, c.dim);
        let bar = rect(l.x, l.y + 5.0, l.w, 7.0);
        let color = if p.id == "codex" { codex_color(st) } else { load_color(&c,v) };
        ui.p.fill(bar, 3.5, if p.id == "codex" { color.alpha(0.2) } else { load_track(&c, v) });
        if shown > 0.0 {
            ui.p.fill(rect(bar.x, bar.y, (bar.w * shown.min(1.0)).max(7.0), 7.0), 3.5, color);
        }
        // Where an even pace would be by now.
        if let Some(g) = w.gone(now) {
            let x = bar.x + bar.w * st.cfg.ai.shown(g);
            ui.p.fill(rect(x.clamp(bar.x + 1.0, bar.right() - 3.0), bar.y - 2.0, 2.0, 11.0), 1.0, c.text.alpha(0.55));
        }
    }
    if let Some(t) = trouble(st,p, now) {
        ui.text(&t, q.cut_top(LINE), 12.0, 400, c.warn);
    }
    if p.spare > 0 {
        ui.text(&plural(p.spare as u64, "reset left to use", "resets left to use"), q.cut_top(LINE), 12.0, 400, c.dim);
    }
}

fn github(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let user = &st.cfg.feeds.github;
    title(ui, &mut a, "GitHub", user);
    if user.is_empty() || st.github.is_empty() {
        ui.empty(rect(a.x, a.y, a.w, a.h - 46.0), g::CODE, if user.is_empty() { tr("Whose contributions?") } else { tr("Nothing to show yet") }, tr("Enter a user name in settings"));
        ui.button(a.cut_bottom(36.0), None, tr("Open settings"), Kind::Normal, Act::Open(What::Settings(Page::Feeds)));
        return;
    }
    let today = st.today();
    let sum = |n: i64| st.github.iter().filter(|d| d.0 > today.add(-n) && d.0 <= today).map(|d| d.2 as u64).sum::<u64>();
    let row = a.cut_top(56.0).columns(3, 8.0);
    for (r, (l, v)) in row.into_iter().zip([(tr("Today"), sum(1)), (tr("Week"), sum(7)), (tr("Streak"), streak(st, today))]) {
        ui.card(r);
        ui.text(&v.to_string(), rect(r.x + 13.0, r.y + 7.0, r.w - 20.0, 24.0), 18.0, 600, c.text);
        ui.text(l, rect(r.x + 13.0, r.y + 31.0, r.w - 20.0, 16.0), 11.5, 400, c.dim);
    }
    a.cut_top(12.0);
    let weeks = 24;
    let first = today.week_start(st.cfg.general.week_starts_monday).add(-(weeks - 1) * 7);
    let cell = (a.w + 3.0) / weeks as f32;
    for d in &st.github {
        let n = d.0.days() - first.days();
        if n >= 0 && d.0 <= today {
            ui.p.fill(rect(a.x + (n / 7) as f32 * cell, a.y + (n % 7) as f32 * cell, cell - 3.0, cell - 3.0), 3.4, level_color(&c, d.1));
        }
    }
    let area = rect(a.x, a.y, a.w, 7.0 * cell);
    ui.spot(area, tr("Open profile"), 6.0, Act::Url(format!("https://github.com/{user}"))).glow = None;
}
fn streak(st: &State, today: Date) -> u64 {
    let n = |d: Date| st.github.iter().find(|x| x.0 == d).map_or(0, |x| x.2);
    // Today does not break the streak until it is over.
    let start = if n(today) > 0 { 0 } else { 1 };
    (start..400i64).take_while(|i| n(today.add(-i)) > 0).count() as u64
}

fn screen(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let today = st.today();
    let day = today.add(st.screen_day);
    let mut h = a.cut_top(34.0);
    a.cut_top(6.0);
    if st.screen_day < 0 {
        ui.icon_button(h.cut_right(30.0).center(28.0, 28.0), g::RIGHT, tr("Next day"), Act::ScreenDay(st.screen_day + 1));
    } else {
        h.cut_right(30.0);
    }
    ui.icon_button(h.cut_right(30.0).center(28.0, 28.0), g::LEFT, tr("Previous day"), Act::ScreenDay(st.screen_day - 1));
    let name = match st.screen_day {
        0 => tr("Today").to_string(),
        -1 => tr("Yesterday").to_string(),
        _ => lunet_core::i18n::long_date(day),
    };
    ui.text(tr("Screen time"), h, 15.0, 600, c.text);
    let mut t = a.cut_top(60.0);
    ui.text(&span(st.screen.total(day)), rect(t.x, t.y, t.w, 34.0), 28.0, 600, c.text);
    ui.text(&name, rect(t.x, t.y + 35.0, t.w, 18.0), 12.5, 400, c.dim);
    t = a.cut_top(118.0);
    a.cut_top(8.0);
    let first = day.week_start(st.cfg.general.week_starts_monday);
    let week: Vec<_> = (0..7).map(|i| first.add(i)).collect();
    let max = week.iter().map(|d| st.screen.total(*d)).max().unwrap_or(0).max(3600) as f32;
    for (d, r) in week.into_iter().zip(t.columns(7, 8.0)) {
        let v = st.screen.total(d) as f32 / max;
        let bar = rect(r.x + 4.0, r.y, r.w - 8.0, r.h - 24.0);
        ui.p.fill(bar, 8.0, c.card);
        let q = rect(bar.x, bar.bottom() - (bar.h * v).max(if v > 0.0 { 8.0 } else { 0.0 }), bar.w, (bar.h * v).max(8.0));
        if v > 0.0 {
            ui.p.fill(q, 8.0, if d == day { c.accent } else { c.accent.alpha(0.38) });
        }
        ui.center(
            weekday_short(d.weekday()).trim_end_matches('.'),
            rect(r.x - 4.0, r.bottom() - 19.0, r.w + 8.0, 16.0),
            11.0,
            if d == day { 600 } else { 400 },
            if d == day { c.text } else { c.faint },
        );
        if d <= today {
            ui.spot(r, &format!("{}: {}", weekday(d.weekday()), span(st.screen.total(d))), 9.0, Act::ScreenDay(d.days() - today.days())).role = Role::Radio(d == day);
        }
    }
    let top = st.screen.top(day, 6);
    if top.is_empty() {
        ui.text(tr("Nothing recorded that day"), a.cut_top(38.0), 13.0, 400, c.faint);
    }
    for (id, s) in top {
        let mut r = a.cut_top(38.0);
        ui.picture(&IconRef::App(id.clone()), r.cut_left(26.0).center(24.0, 24.0));
        r.cut_left(10.0);
        ui.right(&span(s), r.cut_right(74.0), 12.5, 600, c.text);
        ui.text(&st.app_name(&id), r, 13.0, 400, c.text);
    }
}

/// A preview represents the whole app. Never guess between two sessions or use the current player as a fallback.
fn preview_player<'a>(st: &'a State, id: &str) -> Option<&'a Player> {
    if !st.cfg.home.media || st.players.is_empty() {
        return None;
    }
    let windows = st.wins.iter().filter_map(|w| Some((st.owner.get(&w.hwnd)?.as_str(), w.aumid.as_str(), w.exe.as_str())));
    let mut matches = st.players.iter().filter(|p| lunet_core::tasks::media_owner(&p.app, windows.clone()) == Some(id));
    let p = matches.next()?;
    (matches.next().is_none() && (p.can_prev || p.can_play_pause || p.can_next || p.can_seek)).then_some(p)
}

/// All windows of one app, as live pictures.
fn app_windows(ui: &mut Ui, id: &str) {
    let (st, c) = (ui.st, ui.c);
    let list = st.windows_on(id, ui.ctx.monitor);
    let mut area = ui.p.area();
    let player = preview_player(st, id);
    if let Some(p) = player {
        let keys = area.cut_bottom(TRANSPORT).offset(0.0, -10.0);
        let cmd = |b| Cmd::Preview(p.key, b);
        let toggle = if p.playing { Button::Pause } else { Button::Play };
        super::home::transport_keys(ui, keys, p.playing, p.can_seek.then(|| [cmd(Button::Jump(-10)), cmd(Button::Jump(10))]), p.can_prev.then(|| cmd(Button::Previous)), p.can_play_pause.then(|| cmd(toggle)), p.can_next.then(|| cmd(Button::Next)));
    }
    if window_list(st, ui.ctx, list.len(), if player.is_some() { TRANSPORT } else { 0.0 }) {
        ui.out.body = Some((area.inset(10.0, 10.0), list.len() as f32 * WINDOW_ROW));
        return;
    }
    let cols = preview_columns(st, ui.ctx);
    let rows = list.len().div_ceil(cols).max(1);
    let width = (area.w - 20.0) / list.len().clamp(1, cols) as f32;
    let step = ((area.h - 20.0) / rows as f32).min(preview_size(st).1);
    for (n, w) in list.iter().enumerate() {
        let r = rect(13.0 + (n % cols) as f32 * width, 13.0 + (n / cols) as f32 * step, width - 6.0, step - 6.0);
        let on = w.hwnd == st.active;
        if on {
            ui.p.fill(r, 15.0, c.accent.alpha(0.18));
        }
        ui.spot(r, &st.window_caption(w), 15.0, Act::Window(w.hwnd)).role = Role::Radio(on);
        preview(ui, w, r, true, player);
    }
}
/// The name of a window and what it looks like now. `closes`: with a button for that.
fn preview(ui: &mut Ui, w: &Win, r: Rect, closes: bool, player: Option<&Player>) {
    let mut h = rect(r.x + 10.0, r.y + 4.0, r.w - 14.0, 28.0);
    let x = h.cut_right(26.0);
    if closes {
        ui.icon_button(x.center(24.0, 24.0), g::CLOSE, &format!("{} {}", tr("Close"), ui.st.window_caption(w)), Act::CloseWindow(w.hwnd));
    }
    if ui.st.on(lunet_core::tools::Feature::LivePin)&&!ui.st.private_mode()&&w.pid!=std::process::id(){
        let pinned=ui.st.extra.more.pin.as_ref().is_some_and(|p|p.source==w.hwnd);
        let q=if closes{h.cut_right(26.)}else{x};
        ui.icon_button(q.center(24.,24.),if pinned{g::UNPIN}else{g::PIN},if pinned{tr("Unpin")}else{tr("Pin a live preview")},
            crate::extras::act(crate::extras::Command::Pin(w.hwnd))).role=Role::Toggle(pinned);
    }
    ui.text(&ui.st.window_caption(w), h, 12.0, 400, ui.c.text);
    let shot = rect(r.x + 8.0, r.y + 34.0, r.w - 16.0, r.h - 42.0);
    if shot.h <= 0.0 {
        return;
    }
    ui.p.fill(shot, 9.0, ui.c.card);
    // DWM can still supply the last video frame when a browser is minimized.
    // Leave the cover or app icon underneath in case the source is unavailable.
    if ui.st.private_mode() {
        if let Some(id) = ui.st.owner.get(&w.hwnd) {
            ui.picture(&IconRef::App(id.clone()), shot.center(44., 44.));
        }
        return;
    }
    ui.out.thumbs.push((w.hwnd, shot));
    if let Some(id) = ui.st.owner.get(&w.hwnd).filter(|_| w.minimized) {
        if let (Some(p), Some(t), Some(cover)) = (player, &ui.st.track, &ui.st.cover) {
            if shot.h > 24.0 && p.app.eq_ignore_ascii_case(&t.app) {
                let side = (shot.h - 16.0).min(104.0);
                let tint = music_color(ui.st);
                ui.p.fill_gradient(shot, 9.0, &[(0.0, tint.alpha(0.26)), (1.0, tint.alpha(0.08))], true);
                ui.p.image(&cover.1, shot.center(side, side), 10.0, 1.0);
                return;
            }
        }
        ui.picture(&IconRef::App(id.clone()), shot.center(40.0, 40.0));
    }
}

fn overflow_body(ui: &mut Ui) {
    let (st, c, ctx) = (ui.st, ui.c, ui.ctx);
    let grid = Overflow::new(st, ctx);
    let width = ui.p.area().w / grid.cols as f32;
    let tasks = st.bar_tasks(ctx);
    for (n, t) in tasks.iter().skip(st.shown_apps(ctx,tasks.len())).enumerate() {
        let r = rect((n % grid.cols) as f32 * width, (n / grid.cols) as f32 * grid.row, width, grid.row).inset(2.0, 2.0);
        let group = st.group(&t.id);
        let name = group.map(|i| st.cfg.tools.groups[i].name.clone()).unwrap_or_else(|| st.app_name(&t.id));
        let key = st.cfg.bar.icons.get(&t.id).unwrap_or(&t.id);
        let s = ui.spot(r, &name, 8.0, group.map_or_else(|| Act::App(t.id.clone()), |i| super::deck::Deck::Group(i).open()));
        s.alt = group.map_or_else(|| Act::Open(What::Menu(Menu::App(t.id.clone()))), |i| super::deck::Deck::Group(i).open());
        s.tip = Some(name.clone());
        if !t.windows.is_empty() {
            s.detail = plural(t.windows.len() as u64, "window", "windows");
        }
        let on = t.windows.contains(&st.active);
        if on {
            ui.p.fill(r, 8.0, c.text.alpha(0.09));
        }
        let marker = if st.alert(t) {
            c.warn
        } else if st.obsidian() {
            c.text
        } else {
            c.accent
        };
        if grid.cols == 1 {
            let mut row = r.inset(8.0, 0.0);
            let q=row.cut_left(30.0).center(25.0, 25.0); if let Some(i)=group {draw_sprite(ui.p,&c,&super::deck::folder_icon(st,i),q);}else{ui.picture(&IconRef::App(key.clone()),q);}
            row.cut_left(10.0);
            if t.windows.len() > 1 {
                ui.right(&t.windows.len().to_string(), row.cut_right(30.0), 12.0, 600, marker);
            } else if !t.windows.is_empty() {
                let at = row.cut_right(18.0);
                ui.p.circle(at.cx(), at.cy(), 2.0, marker);
            }
            ui.text(&name, row, 13.0, 400, c.text);
        } else {
            let q=rect(r.cx() - 16.0, r.y + 7.0, 32.0, 32.0); if let Some(i)=group {draw_sprite(ui.p,&c,&super::deck::folder_icon(st,i),q);}else{ui.picture(&IconRef::App(key.clone()),q);}
            if !t.windows.is_empty() {
                let w = if t.windows.len() > 1 { 12.0 } else { 5.0 };
                ui.p.fill(rect(r.cx() - w * 0.5, r.y + 43.0, w, 2.5), 1.25, marker.alpha(0.75));
            }
            ui.center(&name, rect(r.x + 2.0, r.bottom() - 23.0, r.w - 4.0, 18.0), 11.5, 400, c.text);
        }
    }
}

pub fn body(ui: &mut Ui, w: &What) {
    let st = ui.st;
    let mut a = ui.p.area();
    if let What::Windows(id) = w {
        let key = st.cfg.bar.icons.get(id).unwrap_or(id);
        for window in st.windows_on(id, ui.ctx.monitor) {
            let mut row = a.cut_top(WINDOW_ROW).inset(2.0, 1.0);
            let on = window.hwnd == st.active;
            if on {
                ui.p.fill(row, 7.0, ui.c.text.alpha(0.09));
            }
            let close = row.cut_right(34.0).center(26.0, 26.0);
            let name = st.window_caption(window);
            let spot = ui.spot(row, &name, 7.0, Act::Window(window.hwnd));
            spot.role = Role::Radio(on);
            spot.tip = Some(name.clone());
            ui.icon_button(close, g::CLOSE, &format!("{} {}", tr("Close"), name), Act::CloseWindow(window.hwnd));
            ui.picture(&IconRef::App(key.clone()), row.cut_left(38.0).center(22.0, 22.0));
            ui.text(&name, row, 12.5, 400, ui.c.text);
        }
        return;
    }
    if *w == What::Widget(Island::Apps) {
        return overflow_body(ui);
    }
    if *w == What::Widget(Island::Ai) {
        let mut all: Vec<_> = plans(st).collect();
        let featured = if st.obsidian() { featured_plan(st).map(|(p, _)| &p.id) } else { None };
        if let Some(id) = featured {
            all.sort_by_key(|p| &p.id != id);
        }
        for p in all {
            let r = a.cut_top(plan_height(st, p));
            if st.obsidian() {
                summary(ui, r, p, featured == Some(&p.id));
            } else {
                plan(ui, rect(r.x, r.y, r.w, r.h - 10.0), p);
            }
        }
        return;
    }
    if *w != What::Widget(Island::Wallpaper) {
        return;
    }
    for row in st.wallpapers.chunks(3) {
        for (p, r) in row.iter().zip(a.cut_top(88.0).columns(3, 8.0)) {
            let r = rect(r.x, r.y, r.w, r.h - 8.0);
            match st.icon(&format!("wall:{p}")) {
                Some(b) => ui.p.image(&b, r, 12.0, 1.0),
                None => ui.p.fill(r, 12.0, ui.c.card),
            }
            let name = lunet_platform::util::file_stem(p);
            ui.spot(r, &name, 12.0, Act::Wallpaper(p.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> State {
        let mut st = State::new(Default::default(), lunet_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.owner.insert(1, "Player".into());
        st.wins.push(Win { hwnd: 1, title: "Other.exe".into(), aumid: "Player.Id".into(), exe: r"C:\Apps\Player.exe".into(), pid: 1, minimized: false, monitor: 1 });
        for (key, app) in [(1, "Other.exe"), (2, "player.EXE")] {
            st.players.push(Player { key, app: app.into(), playing: key == 1, can_seek: false, can_play_pause: true, can_prev: false, can_next: false });
        }
        st
    }

    #[test]
    fn shared_executable_does_not_target_another_profile() {
        let mut st = example();
        st.owner.insert(2, "Work".into());
        st.wins.push(Win { hwnd: 2, aumid: "Work.Id".into(), ..st.wins[0].clone() });
        assert!(preview_player(&st, "Player").is_none());
        assert!(preview_player(&st, "Work").is_none());
        st.players[1].app = "Work.Id".into();
        assert!(preview_player(&st, "Player").is_none());
        assert_eq!(preview_player(&st, "Work").unwrap().key, 2);
    }

    #[test]
    fn preview_targets_the_owner_even_when_paused() {
        let mut st = example();
        assert_eq!(preview_player(&st, "Player").unwrap().key, 2);
        assert!(preview_player(&st, "Unrelated").is_none());
        for name in ["PLAYER.ID", "player", r"C:\Apps\Player.exe"] {
            st.players[1].app = name.into();
            assert_eq!(preview_player(&st, "Player").unwrap().key, 2);
        }
        st.players.pop();
        assert!(preview_player(&st, "Player").is_none());
    }

    #[test]
    fn preview_has_no_controls_for_ambiguous_disabled_or_read_only_sessions() {
        let mut st = example();
        st.players[0].app = "Player.exe".into();
        assert!(preview_player(&st, "Player").is_none());
        st.players.pop();
        st.cfg.home.media = false;
        assert!(preview_player(&st, "Player").is_none());
        st.cfg.home.media = true;
        st.players[0].can_play_pause = false;
        assert!(preview_player(&st, "Player").is_none());
        st.players[0].can_next = true;
        assert!(preview_player(&st, "Player").is_some());
    }

    #[test]
    fn previews_scale_with_fixed_title_and_bounded_grid() {
        let mut st = example();
        let ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), w: 640.0, h: 480.0, monitor: 1, apps: 1 };
        let mut previous = (0.0, 0.0);
        for scale in [75, 100, 117, 125, 150, 175, 220] {
            st.cfg.bar.preview_percent = scale;
            let dims = size(&st, ctx, &What::Windows("Player".into()));
            assert!(dims.0 > previous.0 && dims.1 > previous.1);
            assert!(dims.0 < ctx.w && dims.1 <= ctx.h - 90.0);
            previous = dims;
        }
    }

    #[test]
    fn crowded_previews_switch_to_a_bounded_list() {
        let mut st = example();
        let ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), w: 640.0, h: 480.0, monitor: 1, apps: 1 };
        assert_eq!(preview_columns(&st, ctx), 2);
        assert!(!window_list(&st, ctx, 4, TRANSPORT));
        assert!(window_list(&st, ctx, 50, TRANSPORT));
        for hwnd in 2..=50 {
            st.owner.insert(hwnd, "Player".into());
            st.wins.push(Win { hwnd, ..st.wins[0].clone() });
        }
        let (w, h) = size(&st, ctx, &What::Windows("Player".into()));
        assert!(w <= ctx.w - 16.0 && h <= ctx.h - 90.0);
    }

    #[test]
    fn preview_reserves_one_row_per_app_and_respects_screen_height() {
        let mut st = example();
        let mut ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), w: 1366.0, h: 768.0, monitor: 1, apps: 1 };
        let what = What::Windows("Player".into());
        let height = size(&st, ctx, &what).1;
        st.cfg.home.media = false;
        assert_eq!(height, size(&st, ctx, &what).1 + TRANSPORT);
        st.cfg.home.media = true;
        ctx.h = 300.0;
        assert_eq!(size(&st, ctx, &what).1, 210.0);
    }
}
