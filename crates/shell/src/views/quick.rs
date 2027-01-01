//! Quick settings: what the status island grows into.
use super::bar::{battery_shape, net_glyph, percent, volume_glyph};
use crate::state::*;
use crate::ui::*;
use lunet_core::i18n::tr;
use lunet_core::{rect, Rect};
use lunet_platform::power::Mode;
use std::rc::Rc;

const W: f32 = 384.0;
const PAD: f32 = 16.0;
const TRAY_COLS: usize = 8;

fn tray(st: &State) -> Vec<usize> {
    st.tray.iter().enumerate().filter(|(_, i)| i.available()).map(|(i, _)| i).collect()
}

pub fn tray_keys(st:&State)->Vec<String>{
    let mut keys=st.cfg.bar.tray_order.clone();
    for i in tray(st) {
        let k=&st.tray[i].pin_key;
        if !keys.contains(k){keys.push(k.clone());}
    }
    keys
}
fn quick_order(saved:&[usize])->Vec<usize>{
    let mut v=Vec::new();
    for i in saved.iter().copied().chain(0..8) {if i<8 && !v.contains(&i){v.push(i);}}
    v
}
fn shift<T:PartialEq>(v:&mut [T],a:&T,b:&T)->bool {
    let (Some(i),Some(j))=(v.iter().position(|k|k==a),v.iter().position(|k|k==b)) else{return false};
    if i<j {v[i..=j].rotate_left(1)} else {v[j..=i].rotate_right(1)}
    i!=j
}
pub fn reorder(b:&mut lunet_core::config::Bar,mut order:Vec<String>,from:&str,to:&str,center:bool,inside:bool)->bool {
    if let (Some(a),Some(z))=(from.strip_prefix("q:"),to.strip_prefix("q:")) {
        let (Ok(i),Ok(j))=(a.parse::<usize>(),z.parse::<usize>()) else{return false};
        b.quick_order=quick_order(&b.quick_order);
        return shift(&mut b.quick_order,&i,&j);
    }
    let Some(src)=from.strip_prefix("t:").or_else(||from.strip_prefix("g:")) else{return false};
    let a=src.to_owned();
    if to=="out" && inside {
        for g in &mut b.tray_groups {g.retain(|k|k!=src);}
        b.tray_groups.retain(|g|g.len()>1);
        return true;
    }
    let Some(dst)=to.strip_prefix("t:").or_else(||to.strip_prefix("g:")) else{return false};
    let z=dst.to_owned();
    if a==z || !order.contains(&a) || !order.contains(&z){return false}
    if center && !inside && from.starts_with("t:") {
        if let Some(g)=b.tray_groups.iter_mut().find(|g|g.contains(&z)){
            if !g.contains(&a){g.push(a);}
        } else {b.tray_groups.push(vec![z,a]);}
    } else {
        if !shift(&mut order,&a,&z){return false}
        b.tray_order=order;
    }
    true
}

#[test]
fn move_and_group() {
    let mut b=lunet_core::config::Bar::default();
    let keys=vec!["a".to_string(),"b".to_string(),"c".to_string()];
    assert!(reorder(&mut b,keys.clone(),"q:5","q:0",true,false));
    assert_eq!(b.quick_order,[5,0,1,2,3,4,6,7]);
    assert!(reorder(&mut b,keys.clone(),"t:a","t:b",false,false));
    assert_eq!(b.tray_order,["b","a","c"]);
    assert!(reorder(&mut b,keys.clone(),"t:a","t:b",true,false));
    assert!(reorder(&mut b,keys.clone(),"t:c","g:b",true,false));
    assert_eq!(b.tray_groups[0],["b","a","c"]);
    assert!(reorder(&mut b,keys,"t:b","out",true,true));
    assert_eq!(b.tray_groups[0],["a","c"]);
}
pub(crate) fn profile_name(label: &str) -> &str {
    let mut name = label.trim();
    while let Some(v) = name.strip_suffix('%') {
        let head = v.trim_end().trim_end_matches(|c: char| c.is_ascii_digit());
        if head == v.trim_end() { break; }
        name = head.trim_end_matches([' ', '·', ':', '-', '|']);
    }
    if name.is_empty() { tr("Brightness") } else { name }
}

#[test]
fn profile_tooltip_uses_one_live_percentage() {
    assert_eq!(profile_name("Робочі характеристики · 100%"), "Робочі характеристики");
    assert_eq!(profile_name("Профіль 2 · 15 % · 20%"), "Профіль 2");
    assert_eq!(profile_name("Темний"), "Темний");
}

fn tray_label(st: &State, i: usize, monitor: isize) -> String {
    let tip = &st.tray[i].tip;
    if st.tray[i].pin_key.starts_with("app:profilebrightnesstray:") {
        if let Some(screen) = st.screens.iter().find(|s| s.monitor == monitor) {
            return format!("{} · {}", profile_name(tip), percent(screen.level));
        }
    }
    if tip.is_empty() {
        tr("App in the background").to_string()
    } else {
        tip.replace(['\r', '\n'], " ")
    }
}

pub(super) fn toggle_pin(key: String) -> Act {
    Act::Set(Rc::new(move |cfg| cfg.bar.toggle_tray_pin(&key)))
}

// The order on the bar is independent of groups and icon positions in Quick Settings.
// Keep unavailable pins visible here so an uninstalled app can still be removed.
fn pin_rows(st: &State) -> Vec<(String, Option<usize>)> {
    let mut rows: Vec<_> = st.cfg.bar.tray_pins.iter().map(|key| (key.clone(), None)).collect();
    for i in tray(st) {
        let key = &st.tray[i].pin_key;
        if let Some((_, icon)) = rows.iter_mut().find(|(k, _)| k == key) {
            if icon.is_none() { *icon = Some(i); }
        } else {
            rows.push((key.clone(), Some(i)));
        }
    }
    rows
}
fn pin_height(st: &State) -> f32 {
    let n = pin_rows(st).len();
    let pins = st.cfg.bar.tray_pins.len();
    n as f32 * 46. + 30. * ((pins != 0) as u8 + (pins < n) as u8) as f32
}
fn move_pin(key: String, neighbor: String) -> Act {
    Act::Set(Rc::new(move |cfg| { shift(&mut cfg.bar.tray_pins, &key, &neighbor); }))
}

#[test]
fn pin_order_changes_without_moving_background_icons() {
    let mut cfg = lunet_core::config::Config::default();
    for k in ["first", "offline", "third"] { cfg.bar.toggle_tray_pin(k); }
    cfg.bar.tray_order = vec!["third".into(), "first".into()];
    let Act::Set(reorder) = move_pin("third".into(), "offline".into()) else { panic!() };
    reorder(&mut cfg);
    assert_eq!(cfg.bar.tray_pins, ["first", "third", "offline"]);
    let Act::Set(remove) = toggle_pin("offline".into()) else { panic!() };
    remove(&mut cfg);
    assert_eq!(cfg.bar.tray_pins, ["first", "third"]);
    assert_eq!(cfg.bar.tray_order, ["third", "first"]);
}

pub(super) fn tray_icon(ui: &mut Ui, i: usize, q: Rect) {
    let tip = tray_label(ui.st, i, ui.ctx.monitor);
    let s = ui.spot(q, &tip, 11.0, Act::Tray(i));
    s.alt = Act::TrayMenu(i);
    s.tip = Some(tip);
    if ui.c.dark && (ui.st.tray[i].pin_key.starts_with("app:codex:") || ui.st.tray[i].tip.eq_ignore_ascii_case("Codex")) {
        ui.p.fill(q.center(21.,21.),6.,ui.c.text.alpha(0.85));
    }
    ui.picture(&IconRef::File(format!("tray:{i}")), q.center(16.0, 16.0));
}
fn brightness(st: &State, ctx: Ctx) -> Option<&lunet_platform::power::Screen> {
    st.screens.iter().find(|s| s.monitor == ctx.monitor)
}

#[test]
fn brightness_never_controls_a_different_screen() {
    let look = lunet_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
    let mut st = State::new(Default::default(), look);
    let ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
    st.screens.push(lunet_platform::power::Screen { monitor: 2, level: 0.5 });
    assert!(brightness(&st, ctx).is_none());
    st.screens.push(lunet_platform::power::Screen { monitor: 1, level: 0.3 });
    assert_eq!(brightness(&st, ctx).unwrap().level, 0.3);
}

fn tile_height(st:&State,available:f32)->f32 {
    if !st.mixer {return 152.}
    let footer=if tray(st).is_empty(){36.} else {72.+42.*tray(st).len().div_ceil(TRAY_COLS) as f32};
    (session_height(st)+40.).clamp(152.,320.).min((available-footer).max(96.))
}
pub fn size(st: &State, ctx: Ctx, q: Quick) -> (f32, f32) {
    let h = match q {
        Quick::Main => {
            let sliders = 1.0 + brightness(st, ctx).is_some() as u8 as f32;
            let n = tray(st).len().div_ceil(TRAY_COLS) as f32;
            PAD * 2.0 + 2.0 * 62.0 + 8.0 + 12.0 + sliders * 48.0 + tile_height(st,ctx.h) + if n > 0.0 || !st.cfg.bar.tray_pins.is_empty() { 28.0 + n * 42.0 + 8.0 } else { 0.0 } + 36.0
        }
        Quick::Wifi | Quick::Bluetooth => 440.0,
        Quick::Brightness => if st.armoury.is_some_and(|p| p.monitor == ctx.monitor) { 494.0 } else { 380.0 },
        Quick::Tray => (PAD * 2.0 + 48.0 + pin_height(st).max(52.)).min(540.0),
        Quick::Sound => (PAD * 2.0 + 48.0 + 28.0 + st.sound.devices.len() as f32 * 44.0 + 44.0 + session_height(st)).min(620.0),
        Quick::Power => (PAD * 2.0 + 48.0 + power_height(st)).min((ctx.h - 90.).max(200.)),
    };
    (W, h.min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui, q: Quick) {
    let a = ui.p.area().inset(PAD, PAD);
    match q {
        Quick::Main => {
            main(ui,a);
            if let Some((key,x,y))=&ui.st.quick_drag {
                let box_r=rect(*x-17.,*y-17.,34.,34.);
                ui.p.fill(box_r,9.,ui.c.card);
                ui.p.stroke(box_r,9.,1.4,ui.c.accent);
                if let Some(i)=key.strip_prefix("q:").and_then(|s|s.parse::<usize>().ok()) {
                    if let Some(&g)=[g::BELL,g::FOCUS,g::BRUSH,g::PICTURE,g::PICKER,g::NIGHT,g::CAST,g::ACCESS].get(i){
                        ui.p.icon(g,box_r,17.,ui.c.text);
                    }
                } else if key.starts_with("g:"){ui.p.icon(g::FOLDER,box_r,18.,ui.c.text);}
                else if let Some(i)=ui.st.tray.iter().position(|t|Some(t.pin_key.as_str())==key.strip_prefix("t:")){
                    ui.picture(&IconRef::File(format!("tray:{i}")),box_r.center(20.,20.));
                }
            }
        },
        Quick::Tray => {
            let mut a = a;
            head(ui, &mut a, tr("Taskbar icons"), None);
            let height = pin_height(ui.st);
            if height == 0. {
                ui.center(tr("No tray icons"), a, 13.0, 400, ui.c.dim);
            } else {
                ui.out.body = Some((a, height));
            }
        }
        Quick::Wifi => wifi(ui, a),
        Quick::Bluetooth => bluetooth(ui, a),
        Quick::Sound => {
            let mut a = a;
            head(ui, &mut a, tr("Sound"), None);
            let st = ui.st;
            ui.out.body = Some((a, 28.0 + st.sound.devices.len() as f32 * 44.0 + 44.0 + session_height(st)));
        }
        Quick::Power => {
            let mut a = a;
            head(ui, &mut a, tr("Power"), None);
            ui.out.body = Some((a, power_height(ui.st)));
        }
        Quick::Brightness => profiles(ui, a),
    }
}

fn head(ui: &mut Ui, a: &mut Rect, title: &str, switch: Option<(bool, Act)>) {
    let mut h = a.cut_top(36.0);
    a.cut_top(12.0);
    ui.icon_button(h.cut_left(34.0).center(32.0, 32.0), g::BACK, tr("Back"), Act::Open(What::Quick(Quick::Main)));
    h.cut_left(8.0);
    if let Some((on, act)) = switch {
        ui.toggle(h.cut_right(46.0), 0.0, 12.0, on, title, act);
    }
    ui.text(title, h, 15.0, 600, ui.c.text);
}

/// A wide tile: the left part switches, the arrow leads further.
#[allow(clippy::too_many_arguments)]
fn wide(ui: &mut Ui, r: Rect, glyph: char, title: &str, sub: &str, on: bool, act: Act, more: Option<Act>) {
    let c = ui.c;
    ui.p.fill(r, 17.0, if on { c.accent.alpha(0.24) } else { c.card });
    let s = ui.spot(r, &format!("{title}: {sub}"), 17.0, act);
    s.role = Role::Toggle(on);
    let mut a = r.inset(11.0, 0.0);
    let i = a.cut_left(36.0).center(36.0, 36.0);
    ui.p.circle(i.cx(), i.cy(), 18.0, if on { c.accent } else { c.track });
    ui.p.icon(glyph, i, 16.0, if on { c.on_accent } else { c.text });
    a.cut_left(10.0);
    if let Some(m) = more {
        let b = a.cut_right(22.0);
        ui.p.icon(g::RIGHT, b, 11.0, c.dim);
        ui.spot(rect(b.x - 6.0, r.y, r.right() - b.x + 6.0, r.h), &format!("{title}: {}", tr("more")), 17.0, m);
    }
    let title_size = (13. * (a.w - 1.) / ui.p.measure(title, 13., 600).max(1.)).clamp(11., 13.);
    if ui.p.measure(sub, 11.5, 400) > a.w {
        // Built-in power plan names can take two lines. Device names are
        // user-defined and may be arbitrarily long.
        let size = if ui.p.height(sub, 11., 400, a.w) <= 31. { 11. } else { 10. };
        let h = ui.p.height(sub, size, 400, a.w);
        if h <= 32. {
            let mut block = a.center(a.w, h + 19.);
            ui.text(title, block.cut_top(19.), title_size, 600, c.text);
            ui.para(sub, block, size, c.dim);
            return;
        }
    }
    ui.text(title, rect(a.x, a.cy() - 18.0, a.w, 18.0), title_size, 600, c.text);
    ui.text(sub, rect(a.x, a.cy() + 1.0, a.w, 16.0), 11.5, 400, c.dim);
}

fn small(ui: &mut Ui, r: Rect, glyph: char, label: &str, on: Option<bool>, act: Act) {
    let c = ui.c;
    let lit = on == Some(true);
    ui.p.fill(r, 15.0, if lit { c.accent } else { c.card });
    ui.p.icon(glyph, rect(r.x, r.y + 9.0, r.w, 24.0), 17.0, if lit { c.on_accent } else { c.text });
    ui.center(label, rect(r.x + 3.0, r.bottom() - 25.0, r.w - 6.0, 16.0), 10.8, 400, if lit { c.on_accent } else { c.dim });
    let s = ui.spot(r, label, 15.0, act);
    if let Some(v) = on {
        s.role = Role::Toggle(v);
    }
}

pub fn mode_name(m: Mode) -> &'static str {
    match m {
        Mode::Efficiency => tr("Efficiency"),
        Mode::Balanced => tr("Balanced"),
        Mode::Performance => tr("Performance"),
    }
}

fn main(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let n = &st.net;
    let row = a.cut_top(62.0).columns(2, 8.0);
    let name = if n.name.is_empty() { tr("Not connected") } else { &n.name };
    match n.wifi {
        Some(on) if n.wireless || n.name.is_empty() => {
            wide(ui, row[0], if on { net_glyph(st) } else { g::WIFI[0] }, "Wi-Fi", if on { name } else { tr("Off") }, on, Act::Wifi(!on), Some(Act::Open(What::Quick(Quick::Wifi))))
        }
        w => wide(
            ui,
            row[0],
            net_glyph(st),
            tr("Network"),
            name,
            n.online,
            if w.is_some() { Act::Open(What::Quick(Quick::Wifi)) } else { Act::Url("ms-settings:network".into()) },
            w.map(|_| Act::Open(What::Quick(Quick::Wifi))),
        ),
    }
    let bt = n.bluetooth.unwrap_or(false);
    let sub = match n.devices.iter().find(|d| d.connected) {
        _ if n.bluetooth.is_none() => tr("Not available"),
        _ if !bt => tr("Off"),
        Some(d) => &d.name,
        None => tr("On"),
    };
    wide(ui, row[1], g::BLUETOOTH, "Bluetooth", sub, bt, Act::Bluetooth(!bt), n.bluetooth.map(|_| Act::Open(What::Quick(Quick::Bluetooth))));
    a.cut_top(8.0);
    let row = a.cut_top(62.0).columns(2, 8.0);
    let out = st.sound.devices.iter().find(|d| d.id == st.sound.device);
    wide(
        ui,
        row[0],
        if out.is_some_and(|d| d.headphones) { g::HEADPHONES } else { g::SPEAKER },
        tr("Sound"),
        out.map_or(tr("No output"), |d| &d.name),
        !st.sound.muted && out.is_some(),
        Act::Mute,
        Some(Act::Open(What::Quick(Quick::Sound))),
    );
    let power = Act::Open(What::Quick(Quick::Power));
    if let (Some(b), Some(s)) = (st.battery, st.saver) {
        let on = s.enabled(b);
        let sub = if on && b.plugged { tr("On battery") } else if on { tr("On") } else { tr("Off") };
        wide(ui, row[1], g::LEAF, tr("Efficiency"), sub, on, Act::ToggleSaver(s.plan), Some(power));
    } else {
        let plan = st.mode.map(mode_name).or(st.plans.iter().find(|p| p.active).map(|p| p.label())).unwrap_or("");
        let saver = st.battery.is_some_and(|b| b.saver) || st.mode == Some(Mode::Efficiency);
        wide(ui, row[1], if saver { g::LEAF } else { g::SPEED }, tr("Power"), plan, saver, power.clone(), Some(power));
    }
    a.cut_top(12.0);
    if let Some(s) = brightness(st, ui.ctx) {
        let mut light = a.cut_top(38.0);
        let next = light.cut_right(38.0);
        light.cut_right(6.0);
        ui.slider(light, s.level, Some(g::SUN), tr("Brightness"), Slide::Brightness(s.monitor));
        let button = ui.icon_button(next, g::RIGHT, tr("Brightness profiles"), Act::Open(What::Quick(Quick::Brightness)));
        button.tip = Some(format!("{} · {}", tr("Brightness profiles"), percent(s.level)));
        a.cut_top(10.0);
    }
    let mut volume = a.cut_top(38.0);
    let button = volume.cut_right(38.0);
    volume.cut_right(6.0);
    ui.slider(volume, if st.sound.muted { 0.0 } else { st.sound.volume }, Some(volume_glyph(st)), tr("Volume"), Slide::Volume);
    a.cut_top(10.0);

    let label = tr("Volume mixer");
    let toggle = ui.icon_button(button, if st.mixer { g::UP } else { g::DOWN }, label, Act::Mixer);
    toggle.role = Role::Toggle(st.mixer);
    toggle.tip = Some(label.into());

    let mut tiles = a.cut_top(tile_height(st,a.h));
    if st.mixer {
        ui.text(label, tiles.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
        tiles.cut_bottom(12.0);
        ui.out.body = Some((tiles, session_height(st)));
    } else {
        shortcuts(ui, tiles);
    }
    let mut icons=tray(st);
    let bar=&st.cfg.bar;
    icons.sort_by_key(|&i|bar.tray_order.iter().position(|k|k==&st.tray[i].pin_key).unwrap_or(usize::MAX));
    let group=|i:usize|bar.tray_groups.iter().position(|g|g.contains(&st.tray[i].pin_key));
    let open=st.tray_group.as_ref().and_then(|k|bar.tray_groups.iter().position(|g|g.contains(k)));
    if !icons.is_empty() || !bar.tray_pins.is_empty() {
        let mut heading=a.cut_top(28.).inset(4.,0.);
        let dragging=st.quick_drag.as_ref().is_some_and(|d|!d.0.starts_with("q:"));
        if open.is_some() {
            let label=if dragging {tr("Remove from group")} else {tr("Back to icons")};
            ui.button(heading,Some(g::BACK),label,Kind::Normal,Act::TrayGroup(String::new())).drag=Some("out".into());
        } else if dragging {
            ui.center(tr("Drop on the centre to group or the edge to move"),heading,11.,500,c.dim);
        } else {
            let label=tr("Edit icons");
            let width=ui.p.measure(label,13.,600)+40.;
            ui.button(heading.cut_right(width),Some(g::PIN),label,Kind::Normal,Act::Open(What::Quick(Quick::Tray)));
            ui.text(tr("In the background"),heading,12.5,600,c.dim);
        }
        let mut seen=Vec::new();
        let visible:Vec<_>=icons.iter().copied().filter(|&i|{
            if open.is_some(){return group(i)==open}
            if let Some(id)=group(i){if seen.contains(&id){return false} seen.push(id);}
            true
        }).collect();
        let mut grid=a.cut_top(icons.len().div_ceil(TRAY_COLS) as f32*42.);
        for row in visible.chunks(TRAY_COLS) {
            for (&i,r) in row.iter().zip(grid.cut_top(42.).columns(TRAY_COLS,0.)) {
                let q=r.center(38.,38.);
                let key=st.tray[i].pin_key.clone();
                let members:Vec<_>=icons.iter().copied().filter(|&j|group(i).is_some() && group(i)==group(j)).collect();
                let folder=open.is_none() && members.len()>1;
                if folder {
                    ui.p.fill(q,9.,c.card);
                    let label=tr("Group · {}").replace("{}", &members.len().to_string());
                    ui.spot(q,&label,9.,Act::TrayGroup(key.clone())).drag=Some(format!("g:{key}"));
                    for (n,j) in members.iter().take(4).enumerate(){
                        ui.picture(&IconRef::File(format!("tray:{j}")),rect(q.x+5.+15.*(n%2) as f32,q.y+5.+15.*(n/2) as f32,13.,13.));
                    }
                } else {
                    tray_icon(ui,i,q);
                    ui.out.spots.last_mut().unwrap().drag=Some(format!("t:{key}"));
                    if bar.tray_pins.contains(&key) {
                        ui.p.circle(q.cx(), q.bottom()-4., 2., c.accent);
                    }
                }
                if let Some((src,x,y))=&st.quick_drag {
                    if dragging && q.contains(*x,*y) {
                        if (*x-q.cx()).abs()<11. && (*y-q.cy()).abs()<12. && open.is_none() && src.starts_with("t:") {
                            ui.p.stroke(q,10.,1.8,c.accent);
                        } else {ui.p.fill(rect(if *x<q.cx(){q.x}else{q.right()-2.},q.y+4.,2.,30.),1.,c.accent);}
                    }
                }
            }
        }
        a.cut_top(8.);
    }
    let mut foot = a.cut_top(36.0);
    ui.icon_button(foot.cut_right(36.0), g::POWER, tr("Power"), Act::Open(What::Menu(Menu::Power)));
    ui.icon_button(foot.cut_right(36.0), g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::General)));
    ui.icon_button(foot.cut_right(36.0), g::LOCK, tr("Lock"), Act::Session(Session::Lock));
    if let Some(b) = &st.battery {
        ui.spot(foot,tr("Power"),6.0,Act::Open(What::Quick(Quick::Power)));
        battery_shape(ui, foot.cut_left(30.), b);
        foot.cut_left(6.0);
        let left = if b.charging { format!(" · {}",tr("Charging")) }
            else if b.plugged { format!(" · {}",tr("Plugged in")) }
            else { b.minutes.map(|m| format!(" · {}", lunet_core::i18n::span(m as i64 * 60))).unwrap_or_default() };
        ui.text(&(lunet_core::i18n::percent(b.percent) + &left), foot, 12.5, 400, c.dim);
    } else if let Some(m) = st.in_use.microphone.first() {
        ui.p.icon(g::MIC, foot.cut_left(20.0), 14.0, c.warn);
        foot.cut_left(6.0);
        ui.text(&tr("{} is listening").replace("{}", &st.app_name(m)), foot, 12.5, 400, c.dim);
    }
}

fn shortcuts(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let focus = st.timer.as_ref().is_some_and(|t| t.focus);
    let tiles: [(char, &str, Option<bool>, Act); 8] = [
        (g::BELL, tr("Quiet"), Some(st.cfg.alerts.do_not_disturb), Act::Set(Rc::new(|c| c.alerts.do_not_disturb ^= true))),
        (g::FOCUS, tr("Focus"), Some(focus), if focus { Act::TimerStop } else { Act::Focus }),
        (g::BRUSH, if c.dark { tr("Dark") } else { tr("Light") }, Some(c.dark), {
            let dark = c.dark;
            Act::Set(Rc::new(move |c| c.look.theme = if dark { lunet_core::config::Theme::Light } else { lunet_core::config::Theme::Dark }))
        }),
        (g::PICTURE, tr("Screenshot"), None, Act::Url("ms-screenclip:".into())),
        (g::PICKER, tr("Colour picker"), None, Act::ColorPicker),
        (g::NIGHT, tr("Night light"), st.night_light, Act::NightLight),
        (g::CAST, tr("Cast"), None, Act::Url("ms-settings-connectabledevices:devicediscovery".into())),
        (g::ACCESS, tr("Accessibility"), None, Act::Url("ms-settings:easeofaccess".into())),
    ];
    let mut it = quick_order(&st.cfg.bar.quick_order).into_iter();
    for _ in 0..2 {
        for r in a.cut_top(66.0).columns(4, 8.0) {
            if let Some(i) = it.next() {
                let (gl,l,on,act)=tiles[i].clone();
                small(ui,r,gl,l,on,act);
                ui.out.spots.last_mut().unwrap().drag=Some(format!("q:{i}"));
                if let Some((key,x,y))=&st.quick_drag {
                    if key.starts_with("q:") && r.contains(*x,*y){ui.p.stroke(r,15.,2.,c.accent);}
                    if key==&format!("q:{i}"){ui.p.fill(r,15.,c.card.alpha(0.56));}
                }
            }
        }
        a.cut_top(8.0);
    }
}

fn profiles(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let bar = &st.cfg.bar;
    let armoury = st.armoury.filter(|p| p.monitor == ui.ctx.monitor);
    head(ui, &mut a, tr("Brightness profiles"), None);
    let Some(screen) = brightness(st, ui.ctx) else {
        ui.empty(a, g::SUN, tr("Display unavailable"), tr("Check the display connection"));
        return;
    };
    let m = screen.monitor;
    let mut current = a.cut_top(38.0);
    ui.right(&percent(screen.level), current.cut_right(54.0), 13.0, 600, c.text);
    ui.slider(current, screen.level, Some(g::SUN), tr("Brightness"), Slide::Brightness(m));
    a.cut_top(10.0);
    if armoury.is_some() {
        let line = a.cut_top(34.0);
        let title = tr("Sync with Armoury Crate");
        ui.text(title, line.inset(4.0, 0.0), 13.0, 600, c.text);
        ui.toggle(line, 4.0, 8.0, bar.brightness_sync, title, Act::Set(Rc::new(|c| c.bar.brightness_sync ^= true)));
    }
    let labels: &[&str] = if armoury.is_some() {
        &["Windows", tr("Quiet"), tr("Performance"), tr("Turbo"), tr("Manual")]
    } else {
        &[tr("Evening"), tr("Work"), tr("Daytime")]
    };
    let hint = match armoury {
        Some(p) if p.locked => tr("Armoury Crate blocked the mode change"),
        Some(_) => tr("Choose a mode or edit its saved brightness"),
        None => tr("Use the button to apply and the slider to save"),
    };
    ui.text(hint, a.cut_top(30.0).inset(4.0, 0.0), 12.0, 400, c.dim);
    for (i, label) in labels.iter().enumerate() {
        let mut row = a.cut_top(44.0).inset(0.0, 4.0);
        let target = if armoury.is_some() { bar.brightness_levels[i] } else { bar.brightness_presets[i] };
        let active = armoury.map_or((screen.level * 100.0).round() as u8 == target, |p| p.selected == i);
        let button = row.cut_left(128.0);
        if armoury.is_none_or(|p| p.switchable(i)) {
            ui.button(button, None, label, if active { Kind::Primary } else { Kind::Normal },
                Act::BrightnessPreset(m, i, armoury.is_some()));
        } else {
            if active { ui.p.fill(button, 6.0, c.accent.alpha(0.24)); }
            ui.center(label, button, 12.5, 600, if active { c.text } else { c.dim });
        }
        row.cut_left(10.0);
        let v = if target <= 100 { target as f32 / 100.0 } else { screen.level };
        let value = if target <= 100 { percent(v) } else { tr("Auto").to_owned() };
        ui.right(&value, row.cut_right(48.0), 12.0, 500, c.dim);
        ui.slider(row.inset(0.0, 5.0), v, None, &format!("{} · {label}", tr("Brightness")), Slide::Preset(m, i, armoury.is_some()));
    }
    a.cut_top(8.0);
    ui.text(tr("Mouse wheel step"), a.cut_top(30.0).inset(4.0, 0.0), 13.0, 600, c.text);
    let steps: Vec<_> = [1, 2, 5, 10, 15, 20, 25].into_iter().map(|value| {
        (format!("{value}%"), bar.brightness_step == value, Act::Set(Rc::new(move |c| c.bar.brightness_step = value)))
    }).collect();
    ui.segments(a.cut_top(38.0), &steps);
}

fn wifi(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let on = st.net.wifi.unwrap_or(false);
    head(ui, &mut a, "Wi-Fi", st.net.wifi.map(|on| (on, Act::Wifi(!on))));
    let mut foot = a.cut_bottom(36.0);
    if on {
        let refresh = foot.cut_left(132.0);
        foot.cut_left(8.0);
        if st.net.scanning {
            ui.button(refresh, None, tr("Refreshing…"), Kind::Quiet, Act::None).glow = None;
        } else {
            ui.button(refresh, Some(g::REFRESH), tr("Refresh"), Kind::Normal, Act::RefreshWifi);
        }
    }
    ui.button(foot, None, tr("Network settings"), Kind::Normal, Act::Url("ms-settings:network-wifi".into()));
    a.cut_bottom(10.0);
    if !on {
        ui.empty(a, g::WIFI[0], tr("Wi-Fi is off"), "");
    } else if st.net.blocked {
        ui.empty(rect(a.x, a.y, a.w, a.h - 40.0), g::PLACE, tr("Windows hides the network list"), tr("Allow location access for desktop apps"));
        ui.button(rect(a.cx() - 90.0, a.bottom() - 110.0, 180.0, 34.0), None, tr("Open settings"), Kind::Normal, Act::Url("ms-settings:privacy-location".into()));
    } else if st.net.networks.is_empty() {
        ui.empty(a, g::WIFI[4], tr("Looking for networks…"), "");
    } else {
        let ask = st.wifi_ask.is_some() as u8 as f32 * 46.0;
        ui.out.body = Some((a, st.net.networks.len() as f32 * 48.0 + ask));
    }
}

fn bluetooth(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let on = st.net.bluetooth.unwrap_or(false);
    head(ui, &mut a, "Bluetooth", st.net.bluetooth.map(|on| (on, Act::Bluetooth(!on))));
    let foot = a.cut_bottom(36.0);
    ui.button(foot, Some(g::ADD), tr("Devices"), Kind::Normal, Act::Url("ms-settings:bluetooth".into()));
    a.cut_bottom(10.0);
    if !on {
        ui.empty(a, g::BLUETOOTH, tr("Bluetooth is off"), "");
    } else if st.net.devices.is_empty() {
        ui.empty(a, g::BLUETOOTH, tr("No paired devices"), "");
    } else {
        ui.out.body = Some((a, st.net.devices.len() as f32 * 48.0));
    }
}

fn power_height(st: &State) -> f32 {
    let battery = if st.battery.is_none() { 0. } else {
        76. + if st.saver.is_some() { 54. } else { 0. }
    };
    let mode = if st.mode.is_some() { 80. } else { 0. };
    battery + mode + 28. + st.plans.len() as f32 * 42. + 44.
}

pub fn saver_thresholds(s: lunet_platform::power::Saver) -> Vec<(String, bool, Act)> {
    let mut values = [0, 20, 30, 50, 100];
    if !values.contains(&s.threshold) {
        values[2] = s.threshold;
        values.sort_unstable();
    }
    values.into_iter().map(|n| {
        let label = match n { 0 => tr("Never").into(), 100 => tr("Always").into(), _ => format!("{n}%") };
        (label, s.threshold == n, Act::Saver(s.plan, lunet_platform::power::Saving::Threshold(n)))
    }).collect()
}

#[test]
fn nonstandard_saver_threshold_is_never_shown_as_a_different_value() {
    for threshold in 0..=100 {
        let options = saver_thresholds(lunet_platform::power::Saver { plan: 42, threshold, aggressive: None });
        assert_eq!(options.iter().filter(|o| o.1).count(), 1);
        assert!(options.iter().any(|o| o.1 && matches!(o.2, Act::Saver(42, lunet_platform::power::Saving::Threshold(v)) if v == threshold)));
    }
}

fn power(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    if let Some(b) = &st.battery {
        let mut r = a.cut_top(64.0);
        a.cut_top(12.0);
        ui.card(r);
        r = r.inset(16.0, 0.0);
        battery_shape(ui, r.cut_left(54.), b);
        r.cut_left(12.0);
        let pct = lunet_core::i18n::percent(b.percent);
        let mut row = rect(r.x, r.cy() - 21., r.w, 22.);
        ui.text(&pct, row.cut_left(ui.p.measure(&pct, 17., 600) + 10.), 17., 600, c.text);
        if b.saver { ui.text(tr("Saver active"), row, 12., 400, c.dim); }
        let sub = super::bar::battery_detail(b);
        let size = (12.5 * (r.w - 1.) / ui.p.measure(&sub, 12.5, 400).max(1.)).clamp(11., 12.5);
        ui.text(&sub, rect(r.x, r.cy() + 2., r.w, 18.), size, 400, c.dim);
        if let Some(s) = st.saver {
            let row = a.cut_top(44.);
            let on = s.enabled(*b);
            let mut text = row.inset(14., 0.);
            ui.card(row);
            ui.p.icon(g::LEAF, text.cut_left(26.), 16., if on { c.accent } else { c.dim });
            text.cut_right(48.);
            text.cut_left(6.);
            let label = if b.plugged { tr("Save power on battery") } else { tr("Battery saver") };
            ui.text(label, text, 13., 600, c.text);
            ui.toggle(row, 14., 12., on, label, Act::ToggleSaver(s.plan));
            a.cut_top(10.);
        }
    }
    if let Some(m) = st.mode {
        ui.text(tr("Mode"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
        let items: Vec<_> = [Mode::Efficiency, Mode::Balanced, Mode::Performance].into_iter().map(|x| (mode_name(x).to_string(), x == m, Act::Mode(x))).collect();
        ui.segments(a.cut_top(40.0), &items);
        a.cut_top(12.0);
    }
    ui.text(tr("Plan"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
    for p in &st.plans {
        let r = a.cut_top(42.0).inset(0.0, 2.0);
        choice(ui, r, p.label(), p.active, Act::Plan(p.id));
    }
    a.cut_top(8.0);
    ui.button(a.cut_top(36.0), None, tr("Power settings"), Kind::Normal, Act::Url("ms-settings:powersleep".into()));
}

fn choice(ui: &mut Ui, r: Rect, label: &str, on: bool, act: Act) {
    let c = ui.c;
    ui.p.fill(r, 12.0, if on { c.accent.alpha(0.22) } else { c.card });
    let mut a = r.inset(14.0, 0.0);
    if on {
        ui.p.icon(g::CHECK, a.cut_right(20.0), 13.0, c.accent);
    }
    ui.text(label, a, 13.0, if on { 600 } else { 400 }, c.text);
    ui.spot(r, label, 12.0, act).role = Role::Radio(on);
}

pub fn body(ui: &mut Ui, q: Quick) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    match q {
        Quick::Power => power(ui, a),
        Quick::Tray => {
            let pins = &st.cfg.bar.tray_pins;
            use crate::extras::{act,Command};
            let replace=st.on(lunet_core::tools::Feature::Rebind);
            let from=st.extra.more.replace.as_ref().filter(|k|pins.contains(k)&&!st.tray.iter().any(|i|i.available() && i.pin_key==**k));
            for (pos, (key, icon)) in pin_rows(st).into_iter().enumerate() {
                let on = pos < pins.len();
                if pos == 0 || pos == pins.len() {
                    let title = if on { tr("Pinned · left to right") } else { tr("Available apps") };
                    ui.text(title, a.cut_top(30.).inset(4., 0.), 12.5, 600, c.dim);
                }
                let r = a.cut_top(46.0).inset(0.0, 2.0);
                ui.p.fill(r, 7., c.card);
                let mut row = r.inset(6., 3.);
                let tile = row.cut_left(34.);
                let label = if let Some(i) = icon {
                    ui.picture(&IconRef::File(format!("tray:{i}")), tile.center(18., 18.));
                    tray_label(st, i, ui.ctx.monitor)
                } else {
                    ui.p.icon(g::APPS, tile, 16., c.dim);
                    let name = key.strip_prefix("app:").and_then(|k| k.rsplit_once(':')).map_or(key.as_str(), |p| p.0);
                    tr("{} · inactive").replace("{}", name)
                };
                let verb = if on { tr("Unpin") } else { tr("Pin") };
                let title = format!("{verb} · {label}");
                let pin = row.cut_right(34.);
                ui.icon_button(pin, if on { g::UNPIN } else { g::PIN }, &title, toggle_pin(key.clone())).tip = Some(title.clone());
                if on && pins.len() > 1 {
                    let down = row.cut_right(32.);
                    let up = row.cut_right(32.);
                    if pos > 0 {
                        ui.icon_button(up, g::UP, tr("Move left"), move_pin(key.clone(), pins[pos-1].clone())).tip = Some(tr("Move left").into());
                    }
                    if let Some(next) = pins.get(pos+1) {
                        ui.icon_button(down, g::DOWN, tr("Move right"), move_pin(key.clone(), next.clone())).tip = Some(tr("Move right").into());
                    }
                }
                if replace && on && icon.is_none(){
                    let cancel=from==Some(&key);
                    let hint=if cancel{tr("Cancel")}else{tr("Replace")};
                    let button=row.cut_right(32.);
                    ui.icon_button(button,if cancel{g::CLOSE}else{g::RESTART},hint,act(Command::Replace((!cancel).then(||key.clone())))).tip=Some(hint.into());
                    if cancel {ui.p.fill(row,7.,c.track);}
                }
                if replace && !on && from.is_some(){
                    let hint=tr("Replace");
                    ui.button(row.cut_right(94.),None,hint,Kind::Normal,act(Command::Bind(key.clone()))).tip=Some(format!("{} · {}",hint,label));
                }
                ui.text(&label, row.inset(3., 0.), 13., 500, if icon.is_some() { c.text } else { c.dim });
                ui.spot(row, &label, 4., toggle_pin(key)).tip = Some(format!("{verb} · {label}"));
            }
        }
        Quick::Wifi => {
            for w in &st.net.networks {
                let mut r = a.cut_top(48.0).inset(0.0, 2.0);
                if let Some(on)=w.automatic{
                    let cell=r.cut_right(38.);
                    let box_r=cell.center(16.,16.);
                    ui.p.stroke(box_r,4.,1.,c.dim);
                    if on{ui.p.fill(box_r,4.,c.accent);ui.p.icon(g::CHECK,box_r,11.,c.on_accent);}
                    let label=if tr("Connected")=="Підключено"{"Підключатися автоматично"}else{"Connect automatically"};
                    let s=ui.spot(cell,label,6.,Act::WifiAuto(w.ssid.clone(),!on));s.tip=Some(label.into());s.role=Role::Toggle(on);
                }
                let ask = w.secure && !w.known;
                ui.spot(r, &w.ssid, 12.0, if w.connected { Act::Disconnect } else { Act::Connect(w.ssid.clone(), ask) }).role = Role::Radio(w.connected);
                let mut r = r.inset(12.0, 0.0);
                ui.p.icon(g::WIFI[(w.signal as usize / 25).clamp(1, 4)], r.cut_left(20.0), 16.0, if w.connected { c.accent } else { c.text });
                r.cut_left(12.0);
                if w.secure {
                    ui.p.icon(g::LOCK, r.cut_right(18.0), 11.0, c.faint);
                }
                if w.connected {
                    ui.text(&w.ssid, rect(r.x, r.y + 4.0, r.w, 20.0), 13.0, 600, c.text);
                    ui.text(tr("Connected"), rect(r.x, r.y + 22.0, r.w, 16.0), 11.5, 400, c.dim);
                } else if st.net.failed.as_deref() == Some(&w.ssid) {
                    ui.text(&w.ssid, rect(r.x, r.y + 4.0, r.w, 20.0), 13.0, 400, c.text);
                    ui.text(tr("Could not connect"), rect(r.x, r.y + 22.0, r.w, 16.0), 11.5, 400, c.warn);
                } else {
                    ui.text(&w.ssid, r, 13.0, 400, c.text);
                }
                if st.wifi_ask.as_deref() == Some(&w.ssid) {
                    let mut f = a.cut_top(46.0).inset(0.0, 4.0);
                    ui.button(f.cut_right(124.0), None, tr("Connect"), Kind::Primary, Act::Submit(Field::WifiPassword));
                    f.cut_right(8.0);
                    ui.field(f, Field::WifiPassword, tr("Password"), Some(g::KEY), 13.0);
                }
            }
        }
        Quick::Bluetooth => {
            for d in &st.net.devices {
                let mut r = a.cut_top(48.0).inset(12.0, 2.0);
                ui.p.icon(g::BLUETOOTH, r.cut_left(20.0), 15.0, if d.connected { c.accent } else { c.dim });
                r.cut_left(12.0);
                if let Some(b) = d.battery {
                    ui.right(&lunet_core::i18n::percent(b), r.cut_right(44.0), 12.5, 600, c.dim);
                }
                ui.text(&d.name, rect(r.x, r.y + 4.0, r.w, 20.0), 13.0, 600, c.text);
                ui.text(if d.connected { tr("Connected") } else { tr("Paired") }, rect(r.x, r.y + 22.0, r.w, 16.0), 11.5, 400, c.dim);
            }
        }
        Quick::Sound => {
            ui.text(tr("Play through"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
            for d in &st.sound.devices {
                let r = a.cut_top(44.0).inset(0.0, 2.0);
                choice(ui, r, &d.name, d.id == st.sound.device, Act::Output(d.id.clone()));
            }
            a.cut_top(12.0);
            ui.text(tr("Apps"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
            a.cut_top(4.0);
            sessions(ui, a);
        }
        Quick::Main if st.mixer => sessions(ui, a),
        _ => {}
    }
}

fn show_profiles(st:&State)->bool{st.on(lunet_core::tools::Feature::Mixes)&&!st.private_mode()}
fn session_height(st: &State) -> f32 {
    let rows=if show_profiles(st){1+st.cfg.tools.extras.mixes.len()+usize::from(!st.sound.active_mix.is_empty())}else{0};
    st.sound.sessions.len().max(1) as f32 * 56.0+rows as f32*40.
}

fn sessions(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    if show_profiles(st){
        use crate::extras::{act,Command};
        let mut row=a.cut_top(40.).inset(4.,3.);
        let btn=row.cut_right((ui.p.measure(tr("Save mix"),13.,600)+28.).min(row.w*0.56));
        ui.button(btn,None,tr("Save mix"),Kind::Normal,act(Command::EditMix));
        ui.text(tr("Audio profiles"),row,12.5,600,c.dim);
        if !st.sound.active_mix.is_empty(){
            ui.button(a.cut_top(40.).inset(4.,3.),None,tr("Restore"),Kind::Normal,act(Command::ApplyMix(None)));
        }
        for (i,p) in st.cfg.tools.extras.mixes.iter().enumerate(){
            choice(ui,a.cut_top(40.).inset(0.,2.),&p.name,p.name==st.sound.active_mix,act(Command::ApplyMix(Some(i))));
        }
    }
    if st.sound.sessions.is_empty() {
        ui.text(tr("Nothing is playing"), a.cut_top(40.0).inset(4.0, 0.0), 13.0, 400, c.faint);
    }
    for s in &st.sound.sessions {
        let mut r = a.cut_top(56.0).inset(4.0, 2.0);
        let name = if s.exe.is_empty() { tr("System sounds").to_string() } else { st.app_name(&s.exe) };
        let i = r.cut_left(32.0).center(30.0, 30.0);
        if s.exe.is_empty() {
            ui.p.icon(g::SPEAKER, i, 18.0, c.dim);
        } else {
            ui.picture(&IconRef::App(s.exe.clone()), i);
        }
        ui.spot(i, &format!("{} {name}", if s.muted { tr("Unmute") } else { tr("Mute") }), 9.0, Act::MuteApp(s.exe.clone(), !s.muted)).role = Role::Toggle(s.muted);
        r.cut_left(12.0);
        let mut top = r.cut_top(24.0);
        ui.right(&if s.muted { tr("Muted").to_string() } else { percent(s.volume) }, top.cut_right(if s.muted { 108.0 } else { 64.0 }), 11.5, 400, c.dim);
        ui.text(&name, top, 12.5, 600, c.text);
        let line = r.cut_top(18.0);
        let v = if s.muted { 0.0 } else { s.volume };
        let b = rect(line.x, line.cy() - 3.0, line.w, 6.0);
        ui.p.fill(b, 3.0, c.track);
        ui.p.fill(rect(b.x, b.y, (b.w * v).max(6.0), 6.0), 3.0, c.accent);
        ui.p.circle(b.x + 6.0 + (b.w - 12.0) * v, b.cy(), 7.0, c.accent.mix(c.text, 0.35));
        let s = ui.spot(line, &name, 0.0, Act::Slide(Slide::App(s.exe.clone())));
        s.role = Role::Slider;
        s.glow = None;
        s.value = v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixer_expands_to_five_sessions() {
        let look = lunet_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let closed = size(&st, ctx, Quick::Main);
        st.mixer = true;
        assert_eq!(size(&st, ctx, Quick::Main), closed);
        assert_eq!(session_height(&st), 56.0);
        st.sound.sessions = vec![lunet_platform::audio::Session { exe: String::new(), volume: 0.5, muted: false, playing: true }; 10];
        assert_eq!(size(&st, ctx, Quick::Main).1,closed.1+168.);
        assert_eq!(session_height(&st), 560.0);
    }
}
