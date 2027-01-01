use super::*;
use crate::tools::{action, Action as A};
use crate::views::deck::Deck;
use lunet_core::tools::{Display, Feature as F, Param, Rule};

pub(super) fn feature(l: &mut List, f: F, name: &'static str, hint: &'static str) -> bool {
    // Include familiar technical names in every language, even when a translation
    // has no trace of the English acronym. Search never starts an integration.
    if let Some(index) = &mut l.index {
        let tags = match f {
            F::Refraction => "glass lens refraction скло лінза заломлення",
            F::Resize => "resize width анімації ширина",
            F::Light => "glow cursor миша підсвітка",
            F::Album => "album gradient player музика обкладинка",
            F::Style => "blur height radius border shadow opacity прозорість радіус тінь висота стиль",
            F::Themes => "theme json export import експорт імпорт теми",
            F::Move => "move widgets ctrl drag порядок розташування перетягування",
            F::Groups => "folders групи папки",
            F::Pages => "scroll overflow pages сторінки коліщатко ряди",
            F::Downloads => "download progress transfer копіювання передача завантаження",
            F::Rules => "app rule opacity tint widgets правила програми колір",
            F::Spaces => "workspace layout робочі простори вікна",
            F::Codex => "codex codeburn cost tokens токени витрати",
            F::Forecast => "codex forecast ліміти прогноз",
            F::Sensors => "hardware CPU GPU VRAM FPS temperature watts PresentMon LibreHardwareMonitor датчики температура відеокарта",
            F::Discord => "discord voice mute mic дс діскорд дискорд мікрофон голос",
            F::Output => "audio volume sound ctrl wheel аудіо навушники звук",
            F::Ocr => "ocr text screenshot знімок скрин скрін текст",
            F::Annotate => "editor crop redact arrow скріншот обрізати стрілка редактор",
            F::Join => "merge stitch join скріншоти з'єднати склеїти об'єднати",
            F::Private => "stream obs streamlabs privacy трансляція стрім приватність",
            F::Reply => "reply notifications відповідь повідомлення",
            F::Transfer => "backup export import clipboard transfer експорт імпорт буфер обміну перенесення",
            F::Game => "game gaming fullscreen fps ігровий режим ігри",
            F::Displays => "display monitor screen екрани монітор",
            F::Battery => "battery power laptop акумулятор батарея енергозбереження",
            F::Rollback => "rollback backup restore відкат повернути версію оновлення",
            F::Diagnostics => "diagnostics performance CPU GPU VRAM RAM FPS навантаження пам'ять продуктивність",
            F::Weather => "weather animations rain snow погода дощ сніг краплі",
            F::UnderBar => "peek pass through overlap пропустити клік",
            F::UndoMove => "ctrl z redo undo скасувати переміщення",
            F::FileShelf => "files drag drop полиця файли",
            F::Explain => "why hidden widgets чому приховано",
            F::Rebind => "tray repair missing іконка відновити",
            F::TryFirst => "trial try first пробний запуск",
            F::Mixes => "mix audio volume мікшер звук",
            F::Vocabulary => "TinyASR speech dictionary диктування словник",
            F::Digest => "digest missed focus games ігри пропущені",
            F::Budgets => "budget codeburn claude codex витрати бюджет",
            F::Peaks => "performance diagnostics піки навантаження",
            F::Scenes => "workspace scenes modes сценарії робота гра ефір",
            F::Collapse => "compact compress hide стискати порядок ширина",
            F::LivePin => "preview pin pip window превʼю закріпити",
            F::ThemeCard => "preview png export тема картки",
        };
        index.tags = format!("{name} {hint} {tags}");
        index.feature=crate::extras::NEW.contains(&f).then_some(f);
    }
    debug_assert!(lunet_core::i18n::known(name), "untranslated switch {name}");
    debug_assert!(hint.is_empty() || lunet_core::i18n::known(hint), "untranslated hint {hint}");
    let on = l.ui.st.on(f);
    let name = tr(name);
    let hint = if hint.is_empty() { "" } else { tr(hint) };
    let deck = match f {
        F::Downloads => Some(Deck::Transfers),
        F::Sensors => Some(Deck::Hardware),
        F::Spaces => Some(Deck::Workspaces),
        F::Discord => Some(Deck::Discord),
        _ => None,
    };
    if let Some(deck) = deck.filter(|_| on) {
        let label = tr("Open");
        let width = l.ui.p.measure(label, 13., 600) + 32.;
        if let Some(idx) = &mut l.index {
            idx.tags.push(' ');
            idx.tags.push_str(label);
        }
        if let Some(r) = l.card(name, hint, width + 58.) {
            // The last spot wins the hit test. The button opens the panel,
            // the remainder of the row keeps the usual switch behaviour.
            l.ui.toggle(r, ROW_PAD, ROW_RADIUS, on, name, action(A::Feature(f)));
            l.ui.button(rect(r.right() - ROW_PAD - 56. - width, r.cy() - 16., width, 32.), None, label, Kind::Normal, deck.open()).detail = name.into();
        }
    } else {
        l.switch(name, hint, on, action(A::Feature(f)));
    }
    on
}
pub(super) fn name_and_save(l: &mut List, title: &str, field: Field, action: Act) {
    let label = tr("Save");
    let w = l.ui.p.measure(label, 13., 600) + 32.;
    let edit = ((l.a.w - 2. * ROW_PAD) * 0.31).clamp(94., 188.);
    if let Some(idx) = &mut l.index {
        idx.tags = format!("{} {}", tr("Name"), label);
    }
    if let Some(r) = l.row(title, "", edit + 8. + w) {
        l.ui.field(rect(r.right() - w - 8. - edit, r.cy() - 17., edit, 34.), field, tr("Name"), None, 13.);
        if let Some(s) = l.ui.out.spots.last_mut() {
            s.detail = title.into();
        }
        l.ui.button(rect(r.right() - w, r.cy() - 16., w, 32.), None, label, Kind::Normal, action).detail = title.into();
    }
}
fn slider(l: &mut List, title: &str, p: Param, px: bool) {
    let mut shape = l.ui.st.cfg.tools.shape;
    let v = *p.get(&mut shape);
    let (a, b) = p.range();
    let Some(q) = l.row(title, "", 244.) else { return };
    l.ui.slider(rect(q.right() - 229., q.cy() - 14., 152., 28.), (v - a) as f32 / (b - a) as f32, None, title, Slide::Shape(p));
    l.ui.right(&format!("{v}{}", if px { " px" } else { "%" }), rect(q.right() - 70., q.y, 70., q.h), 12.5, 500, l.ui.c.text);
}
pub(super) fn remove(l: &mut List, title: &str, on: Act, delete: Act) {
    if let Some(q) = l.row(title, "", 150.) {
        l.ui.button(rect(q.right() - 144., q.cy() - 16., 103., 32.), None, tr("Apply"), Kind::Normal, on).detail = title.into();
        l.ui.button(rect(q.right() - 34., q.cy() - 16., 34., 32.), Some(g::CLOSE), "", Kind::Normal, delete).tip = Some(tr("Remove").into());
    }
}
pub(super) fn export_controls(l: &mut List) {
    let p = l.ui.st.extra.parts;
    if feature(l, F::Transfer, "Choose what to transfer", "") {
        for (i, (label, checked)) in
            [(tr("Settings"), p.settings), (tr("App folders"), p.folders), (tr("Pinned apps"), p.pins), (tr("Themes"), p.themes), (tr("Clipboard history"), p.clipboard)].into_iter().enumerate()
        {
            l.switch(label, "", checked, action(A::Part(i as u8)));
        }
        if p.clipboard {
            l.note(tr("Text, pictures and file paths are unencrypted. Sign-in codes are excluded."));
        }
        if !p.any() {
            l.note(tr("Choose at least one item"));
        }
    }
}
fn visual(l: &mut List) {
    let st = l.ui.st;
    l.section(tr("Bar style"));
    if feature(l, F::Style, "Live style editor", "") {
        slider(l, tr("Corner radius"), Param::Radius, true);
        slider(l, tr("Height"), Param::Height, false);
        slider(l, tr("Spacing"), Param::Gap, true);
        slider(l, tr("Opacity"), Param::Opacity, false);
        slider(l, tr("Blur"), Param::Blur, true);
        slider(l, tr("Shadow"), Param::Shade, false);
        slider(l, tr("Outline"), Param::Border, false);
        l.button(tr("Bar style"), "", tr("Reset"), Act::Set(Rc::new(|c| c.tools.shape = Default::default())));
    }
    if feature(l, F::Refraction, "Glass refraction", "Bends the background along glass edges") {
        slider(l, tr("Intensity"), Param::Lens, false);
    }
    feature(l, F::Resize, "Animate changes to bar width", "");
    feature(l, F::Light, "Pointer glow", "");
    l.section(tr("Themes"));
    if feature(l, F::Themes, "Saved themes", "") {
        name_and_save(l, tr("Current style"), Field::ToolName, action(A::SaveTheme));
        l.button(tr("Theme"), "Lunet-Theme.json", tr("Import"), action(A::ImportTheme));
        if st.extra.theme_wait {
            l.note(tr("Working…"));
        }
        for (i, t) in st.cfg.tools.themes.iter().enumerate() {
            let cards=st.on(F::ThemeCard);
            if let Some(q) = l.row(&t.name, "", if cards{386.}else{348.}) {
                let mut x = q.right();
                if cards {
                    x-=36.;
                    l.ui.icon_button(rect(x,q.cy()-16.,32.,32.),g::PICTURE,tr("Save preview"),crate::extras::act(crate::extras::Command::Card(Some(i))));
                }
                for (label, a) in [
                    (
                        tr("Remove"),
                        Act::Set(Rc::new(move |c| {
                            if i < c.tools.themes.len() {
                                c.tools.themes.remove(i);
                            }
                        })),
                    ),
                    (tr("Export"), action(A::ExportTheme(i))),
                    (tr("Apply"), action(A::LoadTheme(i))),
                ] {
                    let w = (l.ui.p.measure(label, 13., 600) + 24.).clamp(61., 112.);
                    x -= w;
                    l.ui.button(rect(x, q.cy() - 16., w, 32.), None, label, Kind::Normal, a).detail = t.name.clone();
                    x -= 4.;
                }
            }
        }
    }
}
#[derive(Clone)]
enum Scope {
    App(String),
    Screen(String),
    Power,
}
fn change_rule(scope: Scope, f: impl Fn(&mut Vec<Island>) + 'static) -> Act {
    Act::Set(Rc::new(move |c| {
        f(match &scope {
            Scope::App(k) => &mut c.tools.rules.entry(k.clone()).or_default().hidden,
            Scope::Screen(k) => &mut c.tools.displays.entry(k.clone()).or_default().hidden,
            Scope::Power => &mut c.tools.on_battery_hide,
        })
    }))
}
fn hide_widgets(l: &mut List, scope: Scope, hidden: &[Island]) {
    l.section(tr("Visible widgets"));
    for &i in &l.ui.st.cfg.bar.order {
        if matches!(i, Island::Apps | Island::ShowDesktop) {
            continue;
        }
        l.switch(island_name(i), "", !hidden.contains(&i), change_rule(scope.clone(), move |v| if v.contains(&i) { v.retain(|k| *k != i) } else { v.push(i) }));
    }
}
fn opacity(l: &mut List, scope: Scope, current: Option<u8>) {
    let mut picks = vec![];
    for v in [None, Some(0), Some(35), Some(70), Some(100)] {
        let scope = scope.clone();
        picks.push((
            v.map_or_else(|| tr("Auto").into(), |n| format!("{n}%")),
            current == v,
            Act::Set(Rc::new(move |c| match &scope {
                Scope::App(k) => c.tools.rules.entry(k.clone()).or_default().opacity = v,
                Scope::Screen(k) => c.tools.displays.entry(k.clone()).or_default().opacity = v,
                _ => (),
            })),
        ));
    }
    l.choose(tr("Opacity"), "", &picks);
}
fn sizes(l: &mut List, screen: Option<&str>, current: Option<Size>) {
    let mut options = vec![];
    for (v, label) in
        [(None, tr("Auto")), (Some(Size::Tiny), tr("Mini")), (Some(Size::Small), tr("Small")), (Some(Size::Normal), tr("Standard")), (Some(Size::Large), tr("Large")), (Some(Size::Larger), tr("Max."))]
    {
        if v.is_none() && screen.is_none() {
            continue;
        }
        let device = screen.map(str::to_owned);
        options.push((
            label.to_string(),
            v == current,
            Act::Set(Rc::new(move |c| {
                if let Some(d) = &device {
                    c.tools.displays.entry(d.clone()).or_default().size = v;
                } else if let Some(size) = v {
                    c.tools.battery_size = size;
                }
            })),
        ));
    }
    l.choose(tr("Size"), "", &options);
}
fn displays(l: &mut List) {
    let st = l.ui.st;
    if feature(l, F::Displays, "Per-display settings", "") {
        if !st.cfg.bar.all_screens {
            l.note(tr("Turn on the bar on every screen to edit other displays."));
        }
        for m in &st.extra.monitors {
            let key = &m.name;
            let open = *key == st.extra.device_edit;
            let id = if open { String::new() } else { key.clone() };
            l.button(&format!("{} × {}  ·  {}%", m.w, m.h, (m.scale * 100.).round() as i32), key, if open { tr("Back") } else { tr("Configure") }, action(A::Display(id)));
            if open {
                let d = st.cfg.tools.displays.get(key).cloned().unwrap_or_else(Display::default);
                sizes(l, Some(key), d.size);
                opacity(l, Scope::Screen(key.clone()), d.opacity);
                hide_widgets(l, Scope::Screen(key.clone()), &d.hidden);
            }
        }
    }
}
fn rule(l: &mut List, key: &str, name: &str) {
    let st = l.ui.st;
    let id = key.to_owned();
    let d = st.cfg.tools.rules.get(key).cloned().unwrap_or_else(Rule::default);
    l.button(name, "", tr("Back"), action(A::EditApp(String::new())));
    if !st.cfg.bar.continuous && st.cfg.bar.hide == Hide::Never {
        let set = st.cfg.bar.island_fill && st.cfg.bar.fill_apps.includes(key);
        let k = id.clone();
        l.switch(tr("Reserve space"), "", set, Act::Set(Rc::new(move |c| c.bar.set_app_space(&k, !set))));
    }
    opacity(l, Scope::App(id.clone()), d.opacity);
    if let Some(q) = l.row(tr("Colour"), "", 306.) {
        for (i, color) in [None, Some(0x19191f), Some(0xf3f4f7), Some(0x3066bc), Some(0x7450a8), Some(0x9d3e53), Some(0xc9762a), Some(0x167366), Some(0x1f5365)].into_iter().enumerate() {
            let r = rect(q.right() - 273. + i as f32 * 30., q.cy() - 13., 26., 26.);
            let c = color.map(lunet_core::color::rgb).unwrap_or(st.accent);
            let rgb = color.map(|n| [(n >> 16) as u8, (n >> 8) as u8, n as u8]);
            l.ui.p.circle(r.cx(), r.cy(), 10., c);
            if i == 0 {
                l.ui.center("A", r, 11., 600, lunet_core::color::rgb(0x101014));
            }
            if d.tint == rgb {
                l.ui.p.ring(r.cx(), r.cy(), 12.6, 1.8, 1., l.ui.c.text, l.ui.c.text);
            }
            let k = id.clone();
            let a = Act::Set(Rc::new(move |cfg| cfg.tools.rules.entry(k.clone()).or_default().tint = rgb));
            l.ui.spot(r, &if i == 0 { tr("Auto").to_owned() } else { c.hex() }, 13., a).role = Role::Radio(d.tint == rgb);
        }
    }
    hide_widgets(l, Scope::App(id.clone()), &d.hidden);
    l.button(
        tr("Bar style"),
        "",
        tr("Reset"),
        Act::Set(Rc::new(move |c| {
            c.tools.rules.remove(&id);
        })),
    );
}
fn rules(l: &mut List) {
    let st = l.ui.st;
    if !feature(l, F::Rules, "Per-app style and widgets", "") {
        return;
    }
    let mut choices = st.space_choices();
    for key in st.cfg.tools.rules.keys() {
        if !choices.iter().any(|(k, _)| k.eq_ignore_ascii_case(key)) {
            choices.push((key.clone(), lunet_platform::util::file_stem(key)));
        }
    }
    if let Some((k, n)) = choices.iter().find(|(k, _)| k == &st.extra.app_edit) {
        return rule(l, k, n);
    }
    for (k, n) in choices {
        l.button(&n, &k, tr("Configure"), action(A::EditApp(k.clone())));
    }
}
fn battery(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    if !feature(l, F::Battery, "Battery profile", "Only while running on battery") {
        return;
    }
    sizes(l, None, Some(cfg.tools.battery_size));
    l.pick(
        tr("Refresh interval"),
        "",
        picks!(cfg.tools.battery_period,tools.battery_period;
        tr("2 s")=>2,tr("4 s")=>4,tr("8 s")=>8,tr("15 s")=>15),
    );
    l.toggle(tr("Visual effects"), "", cfg.tools.battery_effects, |c| c.tools.battery_effects ^= true);
    hide_widgets(l, Scope::Power, &cfg.tools.on_battery_hide);
}

pub(super) fn controls(l: &mut List, p: Page) {
    match p {
        Page::General => {
            l.section(tr("Power"));
            feature(l, F::Game, "Reduce background work in games", "");
            battery(l);
        }
        Page::Look => visual(l),
        Page::Background => {
            l.section(tr("Apps and windows"));
            rules(l);
        }
        Page::Bar => {
            l.section(tr("Position"));
            feature(l, F::Move, "Move widgets with Ctrl + drag", "Drag individual tray icons. Hold Shift to move the entire group.");
            if !l.ui.st.cfg.tools.icon_order.is_empty() || !l.ui.st.cfg.tools.system_slots.is_empty() {
                l.button(tr("Icon order"),"",tr("Reset"),Act::Set(Rc::new(|c| {
                    c.tools.icon_order.clear();
                    c.tools.icon_anchors.clear();
                    c.tools.system_slots.clear();
                })));
            }
            displays(l);
        }
        Page::Apps => {
            l.section(tr("Taskbar"));
            if feature(l, F::Groups, "App folders", "Drop one app onto another") {
                for (i, g) in l.ui.st.cfg.tools.groups.iter().enumerate() {
                    l.button(&g.name, "", tr("Ungroup"), action(A::Ungroup(i, None)));
                }
            }
            feature(l, F::Pages, "More rows of apps", "Scroll to switch rows. Ctrl + wheel adjusts app volume");
            feature(l, F::Downloads, "Download centre", "");
            if !l.ui.st.cfg.tools.progress_hidden.is_empty() {
                l.section(tr("Hidden download progress"));
                for id in l.ui.st.cfg.tools.progress_hidden.clone() {
                    let name=l.ui.st.app_name(&id);
                    l.button(&name,"",tr("Show"),Act::Set(Rc::new(move |c| {c.tools.progress_hidden.remove(&id);})));
                }
            }
            if feature(l, F::Spaces, "Workspaces", "") {
                name_and_save(l, tr("Save your open windows"), Field::Workspace, action(A::Capture));
                for (i, ws) in l.ui.st.cfg.tools.spaces.iter().enumerate() {
                    remove(l, &ws.name, action(A::Restore(i)), action(A::DeleteWorkspace(i)));
                }
            }
            if feature(l, F::Sensors, "Hardware monitor", "") {
                l.note(tr("For missing sensors, enable shared memory in HWiNFO or the LibreHardwareMonitor web server."));
                let t = &l.ui.st.cfg.tools;
                l.toggle("LibreHardwareMonitor", "127.0.0.1:8085/data.json", t.sensors_http, |c| c.tools.sensors_http ^= true);
                l.button("FPS · PresentMon", &t.fps_file, tr("Choose file"), action(A::PickFrames));
                if !t.fps_file.is_empty() {
                    l.button("PresentMon CSV", "", tr("Remove"), Act::Set(Rc::new(|c| c.tools.fps_file.clear())));
                }
            }
        }
        Page::Tray => {
            l.section(tr("Sound"));
            feature(l, F::Output, "Ctrl + wheel to switch audio output", "");
            feature(l, F::Discord, "Discord voice", "");
        }
        Page::Player => {
            feature(l, F::Album, "Animated artwork gradient", "");
        }
        Page::Home => {
            l.section(tr("Screenshots"));
            feature(l, F::Ocr, "Recognise text", "");
            feature(l, F::Annotate, "Screenshot editor", "");
            feature(l, F::Join, "Join screenshots", "");
        }
        Page::Alerts => {
            feature(l, F::Reply, "Quick reply", "For compatible Windows notifications");
        }
        Page::Ai => {
            l.section("Codex");
            feature(l, F::Codex, "Activity and spend", "");
            feature(l, F::Forecast, "Limit forecast", "");
        }
        Page::Feeds => {
            if feature(l, F::Weather, "Weather animations", "Raindrops, snowflakes, clouds and sunlight") {
                l.pick(
                    tr("Intensity"),
                    "",
                    picks!(l.ui.st.cfg.tools.weather_level,tools.weather_level;
                    tr("Subtle")=>1,tr("Medium")=>2,tr("Vivid")=>3),
                );
            }
        }
        Page::Privacy => {
            if feature(l, F::Private, "Streamer mode", "Hide private content in Lunet") {
                l.toggle(tr("Only while OBS or Streamlabs is open"), "", l.ui.st.cfg.tools.auto_private, |c| c.tools.auto_private ^= true);
                l.toggle(tr("Exclude Lunet from screen capture"), tr("In compatible programs"), l.ui.st.cfg.tools.hide_private, |c| c.tools.hide_private ^= true);
            }
        }
        Page::About => {
            l.section("Lunet");
            if feature(l, F::Rollback, "Keep a rollback copy", "Only the last verified version. Turning this off deletes the copy.") {
                if let Some(v) = &l.ui.st.extra.backup {
                    if !l.ui.st.update.busy() {
                        l.button(&format!("{} {v}", tr("Previous version")), tr("Lunet will restart and keep your data."), tr("Roll back"), action(A::RollBack));
                    }
                } else {
                    l.note(tr("No verified previous version on this computer"));
                }
            }
            if feature(l, F::Diagnostics, "Diagnostics", "") {
                l.button(tr("Export diagnostics"),tr("JSON with timings and memory use. No messages or files."),if l.ui.st.extra.history.saving{"…"}else{tr("Export")},action(A::Diagnostics));
                use crate::telemetry::{memory, unit};
                let perf = &l.ui.st.extra.perf;
                let s = &perf.sample;
                let cpu = s.cpu.map_or_else(|| "–".into(), |v| {
                    let text = format!("{v:.2}%");
                    if lunet_core::i18n::decimal_comma() { text.replace('.', ",") } else { text }
                });
                l.note(&format!("CPU  {cpu}      GPU  {}      VRAM  {}", unit(s.gpu, "%"), memory(s.vram)));
                l.note(&format!("{}  {}      {}  {}", tr("Private RAM"), memory(s.private_memory), tr("RAM including shared pages"), memory(s.memory)));
                l.section(tr("Redraws per second · average draw time"));
                for (i, label) in [tr("All panels"), tr("System tray"), tr("Apps"), tr("Player"), tr("Start"), tr("Settings"), tr("Other")].into_iter().enumerate() {
                    let (rate, cost) = perf.recent[i];
                    if let Some(q) = l.row(label, "", 200.) {
                        l.ui.right(&format!("{rate:.1}/s   ·   {cost:.2} ms"), q, 12., 500, l.ui.c.text);
                    }
                }
                l.note(&format!("{}  {:.1} ms", tr("Sensor read time"), s.sampled_ms));
            }
        }
        _ => (),
    }
}
