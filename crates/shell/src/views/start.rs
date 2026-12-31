//! Start and search are one panel: typing turns the first into the second.
use crate::state::*;
use super::bar::{percent, speed};
use lunet_core::config::Island;
use crate::ui::*;
use lunet_core::i18n::tr;
use lunet_core::{rect, Rect};

const PAD: f32 = 18.0;
const COLS: usize = 6;
const TILE: f32 = 80.0;
pub const ROWS: usize = 7;
const ROW: f32 = 50.0;
/// The card next to the results: its picture, names and button, and a line for everything else that can be done.
const CARD: f32 = 198.0;
const LINE: f32 = 34.0;

/// What is pinned in Start: the user's choice, or else the taskbar's pins.
pub fn pinned(st: &State) -> Vec<String> {
    match &st.cfg.bar.start_pins {
        Some(p) => p.clone(),
        None => st.pins().to_vec(),
    }
}
/// The apps listed below the pins.
fn listed(st: &State) -> &[lunet_platform::apps::App] {
    if st.cfg.search.all_apps {
        &st.apps
    } else {
        &[]
    }
}
fn searching(st: &State) -> bool {
    !st.draft(Field::Search).trim().is_empty()
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    if searching(st) {
        let list = (st.results.len().min(ROWS) as f32 * ROW).max(CARD + 3.0 * LINE);
        // Enough for any of them, so that it stays as it is while going through the list.
        let list = st.results.iter().take(ROWS).map(|h| CARD + h.more.len() as f32 * LINE).fold(list, f32::max);
        return (800.0f32.min(ctx.w - 24.0), PAD + 48.0 + 12.0 + list + 12.0 + 20.0 + PAD);
    }
    let pins = favorite_rows(st).min(3.0);
    let list = pins * TILE + folder_height(st) + recent_height(st).min(140.0);
    let height = match st.cfg.home.start_height {
        0 => (198.0 + list).clamp(532.0,740.0),
        h => h.clamp(520, 760) as f32,
    };
    ((632.0 + side(ctx)).min(ctx.w - 24.0), height.min(ctx.h - 80.0))
}

fn side(ctx: Ctx) -> f32 {
    if ctx.w >= 820.0 { 278.0 } else { 0.0 }
}

/// A handset, drawn at native resolution. Its wallpaper follows the desktop accent.
fn phone_art(ui: &mut Ui, shell: Rect) {
    use lunet_core::color::rgb;
    let ink = rgb(0x11151c);
    let accent = ui.c.accent;
    let r = shell.inset(2.,2.);
    ui.p.fill(shell.offset(0.,2.),6.,ink.alpha(0.20));
    ui.p.fill(shell,6.,ink);
    ui.p.stroke(shell,6.,0.8,ui.c.text.alpha(0.36));
    ui.p.fill_gradient(r,4.,&[(0.,rgb(0xf6bd87)),(0.52,accent.mix(rgb(0xdf7083),0.45)),(1.,rgb(0x1a2643))],false);
    ui.p.clip(r.inset(0.,5.));
    for (n,col) in [rgb(0xffe1ad),rgb(0xe97b66),rgb(0xb45b86),accent,rgb(0x293855)].into_iter().enumerate() {
        ui.p.circle(r.right()+r.w*0.36,r.bottom()+r.w*0.15,r.w*(1.70-n as f32*0.25),col.alpha(0.86));
    }
    ui.p.unclip();
    ui.p.fill_gradient(rect(r.x,r.bottom()-7.,r.w,7.),3.,&[(0.,rgb(0x293855)),(1.,rgb(0x1a2643))],false);
    ui.p.circle(shell.cx(),shell.y+4.,1.15,ink);
    ui.p.fill(rect(shell.cx()-5.,shell.bottom()-4.,10.,1.),0.5,rgb(0xffffff).alpha(0.8));
}

fn linked_pane(ui:&mut Ui, a:&mut Rect) {
    let (st,c)=(ui.st,ui.c);
    let Some(phone)=st.linked_phone.as_ref() else {return};
    let roomy = a.h>=600.;
    let short = a.h < 420.;
    let h = if short {42.} else if roomy {74.} else {60.};
    let mut head = a.cut_top(h+52.);
    let card = head;
    let link = ui.spot(card, tr("Phone Link"), 8., Act::Launch(PHONE.into()));
    link.tip=Some(tr("Open Phone Link").into());
    ui.start_icon(rect(head.right()-32.,head.y,32.,32.),g::SETTINGS,tr("Mobile devices"),Act::Url("ms-settings:mobile-devices".into()));
    let shell=head.cut_top(h).center((h-2.)*0.5,h-2.);
    phone_art(ui,shell);
    ui.spot(shell,tr("Phone screen"),5.,Act::Phone(PhoneSection::Apps)).tip=Some(tr("Open phone screen").into());
    head.cut_top(4.);
    ui.center(if st.private_mode(){tr("Phone Link")}else{&phone.name},head.cut_top(24.),15.,600,c.text);
    let (status,color)=match phone.connected {
        Some(true)=>(tr("Connected"),c.good),
        Some(false)=>(tr("Not connected"),c.faint),
        None=>(tr("Paired with this PC"),c.faint),
    };
    let w=ui.p.measure(status,12.,400);
    let extra=if phone.bluetooth==Some(true) {21.}else{0.};
    let mut info=head.center(w+16.+extra+if phone.battery.is_some(){70.}else{0.},22.);
    ui.p.circle(info.cut_left(15.).cx(),info.cy(),3.3,color);
    ui.text(status,info.cut_left(w+1.),12.,400,c.dim);
    if phone.bluetooth==Some(true) { info.cut_left(5.); ui.p.icon(g::BLUETOOTH,info.cut_left(16.),13.,c.dim); }
    if let Some(level)=phone.battery {
        info.cut_left(10.);
        let battery=info.cut_left(20.).center(16.,9.);
        ui.p.stroke(battery,2.,1.,c.dim);
        ui.p.fill(rect(battery.right()+1.,battery.cy()-2.,1.5,4.),0.7,c.dim);
        let bar=battery.inset(1.5,1.5);
        if level>0 {ui.p.fill(rect(bar.x,bar.y,bar.w*level.min(100) as f32/100.,bar.h),0.7,
            if phone.charging==Some(true){c.good}else{c.text});}
        info.cut_left(3.);
        ui.text(&format!("{level}%"),info,12.,400,c.dim);
    }
    a.cut_top(6.);
    let actions=[
        ('\u{E8BD}',tr("Messages"),PhoneSection::Messages),
        ('\u{E717}',tr("Calls"),PhoneSection::Calls),
        (g::PICTURE,tr("Photos"),PhoneSection::Photos),
        (g::FILE,tr("Send files"),PhoneSection::Files),
    ];
    let row_h=if roomy {40.} else if short {29.} else {35.};
    for (glyph,label,target) in actions {
        let r=a.cut_top(row_h).inset(0.,1.);
        let mut inner=r.inset(14.,0.);
        ui.p.icon(glyph,inner.cut_left(24.),16.,c.accent.mix(c.text,0.18));
        inner.cut_left(9.);
        ui.p.icon(g::RIGHT,inner.cut_right(12.),9.,c.faint);
        ui.text(label,inner,13.,400,c.text);
        ui.spot(r,label,6.,Act::Phone(target));
    }

    // Keep the four system actions reachable at every supported panel height.
    let reserve = if roomy {228.} else {142.};
    let count = if st.private_mode() { 0 } else { ((a.h-reserve-36.)/41.).floor().clamp(0.,3.) as usize };
    let mut recent = Vec::new();
    for (name,uri) in phone.apps.iter().take(count) {
        let icon=st.apps.iter().find(|p|p.target==*uri).map(|p|IconRef::App(p.id.clone()));
        recent.push((name.clone(), String::new(), icon, Act::Url(uri.clone())));
    }
    for n in st.notes.iter().filter(|n|n.aumid.to_ascii_lowercase().starts_with("microsoft.yourphone_8wekyb3d8bbwe!")).take(count-recent.len()) {
        // Keep message contents, contact names and avatars off the Start screen.
        let app=if n.app.is_empty() {tr("Phone Link")} else {&n.app};
        recent.push((app.to_owned(),super::home::ago(st,n.at),Some(IconRef::App(st.sender(n))),Act::NoteOpen(n.id, n.at)));
    }
    if !recent.is_empty() {
        a.cut_top(6.);
        ui.text(tr("App activity"),a.cut_top(30.).inset(8.,0.),13.,600,c.text);
        for (name,age,icon,act) in recent {
            let r=a.cut_top(41.).inset(0.,1.);
            let mut line=r.inset(10.,0.);
            let pic=line.cut_left(28.).center(26.,26.);
            if let Some(icon)=icon {ui.picture(&icon,pic);}
            else {crate::ui::letter(ui.p,&c,&name,pic);}
            line.cut_left(10.);
            if !age.is_empty(){ui.right(&age,line.cut_right(62.),11.,400,c.faint);}
            ui.text(&name,line,12.5,400,c.text);
            ui.spot(r,&name,6.,act);
        }
    }
}

const PHONE: &str = "Microsoft.YourPhone_8wekyb3d8bbwe!App";
fn sidebar(ui: &mut Ui, mut a: Rect) {
    if let Some(i) = ui.st.start_system { return system_details(ui,a,i); }
    let (st, c) = (ui.st, ui.c);
    if st.linked_phone.is_some() {
        linked_pane(ui,&mut a);
    } else {
        let compact = a.h < 460.0;
        let mut phone = a.cut_top(if compact { 108.0 } else { 188.0 });
        ui.p.fill_gradient(phone, 8.0, &[(0.0, c.accent.alpha(0.14)), (1.0, c.card)], true);
        phone = phone.inset(14.0, 12.0);
        let mut head = phone.cut_top(38.0);
        let icon = head.cut_left(34.0).center(21.0, 34.0);
        ui.p.stroke(icon, 5.0, 1.6, c.text);
        ui.p.fill(rect(icon.cx()-4.0, icon.bottom()-5.0, 8.0, 1.6), 0.8, c.text);
        ui.start_icon(head.cut_right(32.0), g::SETTINGS, tr("Mobile devices"), Act::Url("ms-settings:mobile-devices".into()));
        ui.text(tr("Phone"), head, 16.0, 600, c.text);
        if !compact {
            phone.cut_top(8.0);
            ui.text(tr("Calls, messages and photos"), phone.cut_top(19.0), 12.5, 400, c.dim);
            ui.text(tr("via Phone Link"), phone.cut_top(19.0), 12.5, 400, c.dim);
            ui.start_button(phone.cut_bottom(32.0), Some(g::ADD), tr("Connect a phone"), Kind::Quiet, Act::Url("ms-settings:mobile-devices-addphone".into()));
        }
        ui.start_button(phone.cut_bottom(36.0), None, tr("Open app"), Kind::Primary, Act::Launch(PHONE.into()));
    }
    a.cut_top(12.0);
    ui.text(tr("System"), a.cut_top(30.0).inset(4.0, 0.0), 14.0, 600, c.text);
    a.cut_top(5.0);
    if a.h < 168. {
        let stats=&st.stats;
        let h=(a.h * 0.5).min(62.);
        let ram=stats.mem_used as f32 / stats.mem_total.max(1) as f32;
        let free=stats.disks.first().map_or_else(||"…".into(),|d|bytes(d.free));
        let mut cells=(0..2).flat_map(|_| a.cut_top(h).columns(2,6.));
        for (id,icon,title,value) in [
            (Island::Cpu,g::CPU,tr("Processor"),percent(stats.cpu)),
            (Island::Memory,g::MEMORY,tr("Memory"),percent(ram)),
            (Island::Disk,g::DISK,tr("Free space"),free),
            (Island::Network,g::NETWORK,tr("Network"),format!("↓ {}",speed(stats.down))),
        ] {
            let Some(cell)=cells.next() else {break};
            let tile=cell.inset(0.,2.);
            ui.p.fill(tile,6.,c.text.alpha(0.05));
            let mut row=tile.inset(8.,0.);
            ui.p.icon(icon,row.cut_left(17.),14.,c.dim);
            row.cut_left(7.);
            if h>=40. {
                let mut labels=row.center(row.w,36.);
                ui.text(title,labels.cut_top(18.),11.5,400,c.dim);
                ui.text(&value,labels,12.,600,c.text);
            } else {
                ui.text(&value,row,12.,600,c.text);
            }
            ui.spot(tile,title,6.,Act::StartSystem(Some(id),0)).tip=Some(title.into());
        }
        return;
    }
    let h = (a.h / 4.0).min(68.0);
    let block = a.cut_top(4.0*h);
    ui.p.fill(block,9.0,c.text.alpha(0.05));
    ui.p.stroke(block,9.0,0.7,c.text.alpha(0.075));
    let mut rows = block;
    let s = &st.stats;
    let ram = s.mem_used as f32 / s.mem_total.max(1) as f32;
    let disk = s.disks.first();
    for (i, glyph, name, value) in [
        (Island::Cpu, g::CPU, tr("Processor"), percent(s.cpu)),
        (Island::Memory, g::MEMORY, tr("Memory"), percent(ram)),
        (Island::Disk, g::DISK, tr("Disk"), disk.map_or_else(|| "…".into(), |d| format!("{}: {}", d.letter, tr("{} free").replace("{}", &bytes(d.free))))),
        (Island::Network, g::NETWORK, tr("Network"), format!("↓ {}   ↑ {}", speed(s.down), speed(s.up))),
    ] {
        let r = rows.cut_top(h);
        let mut line = r.inset(12.0,0.0);
        ui.p.icon(glyph,line.cut_left(26.0),16.0,c.text);
        line.cut_left(6.0);
        ui.p.icon(g::RIGHT,line.cut_right(12.0),10.0,c.dim);
        line.cut_right(8.0);
        if h >= 44.0 && matches!(i,Island::Disk | Island::Network) {
            let mut labels = line.center(line.w,38.0);
            ui.text(name,labels.cut_top(20.0),13.0,600,c.text);
            ui.text(&value,labels,11.5,400,c.dim);
        } else {
            let w = (line.w - ui.p.measure(&value, 13., 600) - 6.).max(75.);
            ui.text(name,line.cut_left(w),13.0,600,c.text);
            ui.right(&value,line,13.0,600,c.text);
        }
        if i != Island::Network { ui.p.fill(rect(r.x+44.0,r.bottom(),r.w-56.0,1.0),0.0,c.text.alpha(0.07)); }
        ui.spot(r.inset(2.0,1.0),name,7.0,Act::StartSystem(Some(i),0));
    }
}

fn system_details(ui: &mut Ui, mut a: Rect, selected: Island) {
    let (st,c) = (ui.st,ui.c);
    let stats = &st.stats;
    let tabs = [(Island::Cpu,g::CPU,tr("Processor")),(Island::Memory,g::MEMORY,tr("Memory")),
                (Island::Disk,g::DISK,tr("Disks")),(Island::Network,g::NETWORK,tr("Network"))];
    let mut header = a.cut_top(36.0);
    ui.start_icon(header.cut_left(34.0),g::LEFT,tr("Back"),Act::StartSystem(None,0)).tip = Some(tr("Back to system overview").into());
    header.cut_left(6.0);
    let title = tabs.iter().find(|t|t.0==selected).map_or(tr("System"),|t|t.2);
    ui.text(title,header,16.0,600,c.text);
    a.cut_top(10.0);
    let strip = a.cut_top(38.0);
    ui.p.fill(strip,8.0,c.text.alpha(0.055));
    for ((i,icon,label),r) in tabs.into_iter().zip(strip.inset(3.0,3.0).columns(4,2.0)) {
        if i == selected {
            ui.p.fill(r,4.0,c.text.alpha(0.09));
            ui.p.fill(rect(r.cx()-9.0,r.bottom()-3.0,18.0,2.5),1.25,c.accent);
        }
        ui.p.icon(icon,r,15.0,if i==selected {c.text} else {c.dim});
        ui.spot(r,label,4.0,Act::StartSystem(Some(i),0)).tip = Some(label.into());
    }
    a.cut_top(12.0);
    let card = |ui: &Ui, r: Rect| {
        ui.p.fill(r,9.0,c.text.alpha(0.05));
        ui.p.stroke(r,9.0,0.7,c.text.alpha(0.075));
    };
    match selected {
        Island::Cpu | Island::Memory => {
            let mem = selected == Island::Memory;
            let v = if mem {stats.mem_used as f32 / stats.mem_total.max(1) as f32} else {stats.cpu};
            let h = (a.h*0.32).clamp(78.0,148.0);
            let hero = a.cut_top(h);
            card(ui,hero);
            let mut inner = hero.inset(12.0,9.0);
            let mut line = inner.cut_top(34.0);
            ui.text(&percent(v),line.cut_left(76.0),23.0,600,c.text);
            let note = if mem { format!("{} / {}",bytes(stats.mem_used),bytes(stats.mem_total)) } else { tr("in use").into() };
            ui.right(&note,line,11.5,400,c.dim);
            inner.cut_top(6.0);
            let hist = if mem {&st.ram_history} else {&st.cpu};
            let mut values = vec![v;60usize.saturating_sub(hist.len())];
            values.extend(hist.iter().copied());
            for k in 0..=3 {
                ui.p.fill(rect(inner.x,inner.y+inner.h*k as f32/3.0,inner.w,0.8),0.0,c.text.alpha(0.065));
            }
            ui.p.chart(inner,&values,1.7,c.accent,true);
            if a.h >= 255.0 {
                ui.start_button(a.cut_bottom(34.0),Some(g::SPEED),tr("Task Manager"),Kind::Normal,Act::Url("taskmgr.exe".into()));
                a.cut_bottom(10.0);
            }
            ui.text(if mem {tr("Memory usage")} else {tr("CPU usage by app")},a.cut_top(38.0).inset(4.0,0.0),12.5,600,c.dim);
            let n = st.top.len().min((a.h/30.0) as usize).min(6);
            if n == 0 { ui.center(tr("Collecting data…"),a.cut_top(44.0),12.0,400,c.dim); return; }
            let rh = (a.h/n as f32).min(46.0);
            let mut rows = a.cut_top(rh*n as f32);
            card(ui,rows);
            for (j,p) in st.top.iter().take(n).enumerate() {
                let mut row = rows.cut_top(rh).inset(10.0,0.0);
                if j > 0 { ui.p.fill(rect(row.x+30.0,row.y,row.w-30.0,0.8),0.0,c.text.alpha(0.07)); }
                ui.picture(&IconRef::App(p.exe.clone()),row.cut_left(22.0).center(20.0,20.0));
                row.cut_left(9.0);
                let value = if mem {bytes(p.memory)} else {super::widgets::share(p.cpu)};
                ui.right(&value,row.cut_right(if mem {68.0} else {52.0}),12.0,600,c.text);
                let label = st.app_name(&p.exe);
                ui.text(&label,row,12.0,400,c.text);
                ui.spot(row,&label,4.0,Act::None).tip = Some(label.clone());
            }
        }
        Island::Network => {
            let link = if st.net.name.is_empty() {tr("Not connected")} else {&st.net.name};
            ui.text(link,a.cut_top(32.0).inset(4.0,0.0),13.0,600,c.dim);
            let hero = a.cut_top((a.h*0.48).min(184.0));
            card(ui,hero);
            let mut plot = hero.inset(13.0,13.0);
            let peak = st.traffic.iter().flat_map(|p|[p.0,p.1]).fold(65536.0,f32::max);
            ui.right(&speed(peak as f64),plot.cut_top(20.0),11.0,400,c.dim);
            for (down,col) in [(true,c.accent),(false,c.good)] {
                let mut data = vec![0.0;60usize.saturating_sub(st.traffic.len())];
                data.extend(st.traffic.iter().map(|p|(if down {p.0} else {p.1})/peak));
                ui.p.chart(plot,&data,1.8,col,down);
            }
            a.cut_top(12.0);
            let mut rows = a.cut_top(a.h.min(112.0));
            card(ui,rows);
            let h = rows.h/2.0;
            for (label,v,col) in [(tr("Download"),stats.down,c.accent),(tr("Upload"),stats.up,c.good)] {
                let mut row = rows.cut_top(h).inset(12.0,0.0);
                ui.p.circle(row.cut_left(17.0).x+4.0,row.cy(),4.0,col);
                ui.text(label,row.cut_left(88.0),12.0,400,c.text);
                ui.right(&speed(v),row,12.0,600,c.text);
            }
        }
        Island::Disk => {
            ui.start_button(a.cut_bottom(34.0),None,tr("Free up space"),Kind::Normal,Act::Url("ms-settings:storagesense".into()));
            a.cut_bottom(10.0);
            if stats.disks.is_empty() { ui.center(tr("No data"),a,13.0,400,c.dim); return; }
            let per = (((a.h-38.0)/86.0) as usize).max(1);
            let pages = stats.disks.len().div_ceil(per);
            let page = st.disk_page.min(pages-1);
            if pages>1 {
                let mut nav = a.cut_bottom(36.0);
                if page>0 { ui.start_icon(nav.cut_left(36.0),g::LEFT,tr("Previous"),Act::StartSystem(Some(selected),page-1)); }
                if page+1<pages { ui.start_icon(nav.cut_right(36.0),g::RIGHT,tr("Next"),Act::StartSystem(Some(selected),page+1)); }
                ui.center(&format!("{} / {}",page+1,pages),nav,12.0,400,c.dim);
            }
            for d in stats.disks.iter().skip(page*per).take(per) {
                let r = a.cut_top(86.0).inset(0.0,4.0);
                card(ui,r);
                let mut q = r.inset(12.0,9.0);
                let name = if d.label.is_empty() {format!("{} {}:", tr("Disk"), d.letter)} else {format!("{} ({}:)",d.label,d.letter)};
                let mut line = q.cut_top(22.0);
                ui.right(&percent(d.busy),line.cut_right(50.0),12.0,600,c.dim);
                ui.text(&name,line,13.0,600,c.text);
                q.cut_top(6.0);
                let bar = q.cut_top(5.0);
                let used = (1.0 - d.free as f32/d.total.max(1) as f32).clamp(0.0,1.0);
                ui.p.fill(bar,2.5,c.track);
                if used>0.0 { ui.p.fill(rect(bar.x,bar.y,bar.w*used,bar.h),2.5,if used>0.9 {c.bad} else {c.accent}); }
                ui.text(&tr("{} free of {}").replacen("{}", &bytes(d.free), 1).replace("{}", &bytes(d.total)),q,11.5,400,c.dim);
                ui.spot(r,&name,9.0,Act::Url(format!("{}:\\",d.letter))).tip=Some(tr("Disk activity · {}").replace("{}", &percent(d.busy).to_string()));
            }
        }
        _ => {}
    }
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let area = ui.p.area();
    let mut a = area.inset(PAD, PAD);
    let shade = if c.dark { lunet_core::color::rgb(0x26272a) } else { lunet_core::color::rgb(0xf2f4f8) };
    ui.p.fill_gradient(area.inset(1.0,1.0), 9.0, &[(0.0, shade.mix(c.accent, 0.045).alpha(0.67)),(1.0,shade.alpha(0.68))], false);
    if !searching(st) && side(ui.ctx) > 0.0 {
        let panel = a.cut_right(side(ui.ctx) - PAD);
        let edge = panel.x - PAD;
        if st.linked_phone.is_some() {
            let pane=rect(edge,1.,area.right()-edge-1.,area.h-2.);
            ui.p.fill_gradient(pane,9.,&[(0., c.accent.alpha(if c.dark {0.07}else{0.055})),(1.,c.text.alpha(0.015))],false);
        }
        ui.p.fill(rect(edge, 1.0, 1.0, area.h - 2.0), 0.0, c.text.alpha(0.09));
        a.cut_right(PAD * 2.0);
        sidebar(ui, panel);
    }
    let mut top = a.cut_top(34.0).inset(14.0, 0.0);
    let editing = st.editing_folder.is_some() && popup(st).is_none();
    if editing {
        ui.start_icon(top.cut_right(36.0),g::CLOSE,tr("Cancel"),Act::CancelFolder);
        ui.start_icon(top.cut_right(36.0),g::CHECK,tr("Save"),Act::Submit(Field::FolderName));
        top.cut_right(6.0);
    }
    ui.p.fill(top, 17.0, if c.dark { c.text.alpha(0.095) } else { c.card });
    ui.p.stroke(top, 17.0, 1.0, c.text.alpha(0.095));
    let mut field = top.inset(14.0,0.0);
    ui.p.icon(if editing {g::FOLDER} else {g::SEARCH}, field.cut_left(18.0), 14.0, c.text);
    field.cut_left(9.0);
    let hint = if editing { tr("Folder name") } else { tr("Search apps, files and the web") };
    let edit = if editing { Field::FolderName } else { Field::Search };
    let search = ui.spot(top, hint, 17.0, Act::Field(edit));
    search.role = Role::Field;
    search.glow = None;
    ui.edit(field, edit, hint, 13.0);
    a.cut_top(17.0);
    if searching(st) { return results(ui, a); }
    if side(ui.ctx) == 0.0 {
        if let Some(i) = st.start_system { return system_details(ui,a.inset(14.0,0.0),i); }
    }
    let mut foot = a.cut_bottom(34.0).inset(26.0,0.0);
    let strip = rect(1.0,foot.y-13.0,a.w+PAD*2.0-2.0,64.0);
    ui.p.fill(strip, 0.0, lunet_core::color::Color::BLACK.alpha(if c.dark {0.10} else {0.025}));
    ui.p.fill(rect(strip.x,strip.y,strip.w,1.0),0.0,c.text.alpha(0.08));
    a.cut_bottom(22.0);
    a = a.inset(12.0,0.0);
    if dragging(st).is_some() {
        let mut head = a.cut_top(38.0).inset(14.0,0.0);
        if st.drag_favorite {
            let remove = head.cut_right(208.0).inset(0.0,3.0);
            ui.p.fill(remove,4.0,lunet_core::color::rgb(0xe64b50).alpha(0.16));
            ui.start_button(remove,Some(g::DELETE),tr("Remove from favourites"),Kind::Quiet,Act::UnfavoriteDrop);
            head.cut_right(8.0);
        }
        let label = if st.drag_favorite {tr("Favourites")} else {tr("Add to favourites")};
        ui.p.fill(head.inset(0.0,3.0),4.0,c.accent.alpha(0.14));
        ui.center(label,head,13.0,600,c.text);
        ui.spot(head,label,4.0,Act::FavoriteSlot(usize::MAX));
        ui.out.body = Some((a,favorite_rows(st)*TILE+folder_height(st)+recent_height(st)));
        return;
    }
    let all = st.start_all && !listed(st).is_empty();
    let mut head = a.cut_top(38.0).inset(14.0,0.0);
    if !listed(st).is_empty() {
        let label = if all { tr("Back") } else { tr("All apps") };
        let width = (ui.p.measure(label, 12., 400) + 40.).max(if all { 88. } else { 128. });
        let button = head.cut_right(width).inset(0.0,5.0);
        ui.p.fill(button, 4.0, c.text.alpha(0.075));
        ui.p.stroke(button, 4.0, 0.7, c.text.alpha(0.09));
        let mut line = button.inset(9.0,0.0);
        if all { ui.p.icon(g::LEFT,line.cut_left(14.0),10.0,c.text); }
        else { ui.p.icon(g::RIGHT,line.cut_right(14.0),10.0,c.text); }
        ui.center(label,line,12.0,400,c.text);
        ui.spot(button,label,4.0,Act::StartAll(!all));
    }
    ui.text(if all { tr("All apps") } else { tr("Favourites") },head,14.0,600,c.text);
    let list = if all { listed(st).len() as f32 * 44.0 } else {
        favorite_rows(st) * TILE + folder_height(st) + recent_height(st)
    };
    ui.out.body = Some((a, list));

    if side(ui.ctx) == 0.0 {
        ui.start_icon(foot.cut_left(36.0), g::CAST, ui.st.linked_phone.as_ref().map(|p|p.name.as_str()).unwrap_or(tr("Phone")), Act::Launch(PHONE.into()));
        for (i, label) in [(Island::Cpu,"CPU"),(Island::Memory,"RAM"),(Island::Disk,tr("Disk")),(Island::Network,tr("Network"))] {
            ui.start_button(foot.cut_left(68.0).inset(2.0,2.0), None, label, Kind::Quiet, Act::StartSystem(Some(i),0));
        }
    }
    let me = foot.cut_left((foot.w - 124.0).clamp(0.0,260.0));
    let pic = rect(me.x, me.cy() - 15.0, 30.0, 30.0);
    if me.w > 42.0 {
    ui.p.fill(pic, 15.0, c.accent);
    let name = if st.private_mode() { lunet_core::APP } else if st.user.is_empty() { &st.cfg.general.name } else { &st.user };
    let initial: String = name.chars().next().unwrap_or('S').to_uppercase().collect();
    ui.center(&initial, pic, 13.5, 600, c.on_accent);
    ui.text(name, rect(pic.right() + 10.0, me.y, me.w - 40.0, me.h), 13.0, 600, c.text);
    ui.spot(me.inset(-4.0, 1.0), tr("Account settings"), 4.0, Act::Url("ms-settings:yourinfo".into()));
    }
    for (gl, l, act) in [
        // Behind a menu, so that no single click turns the computer off.
        (g::POWER, tr("Power"), Act::Open(What::Menu(Menu::Power))),
        (g::LOCK, tr("Lock"), Act::Session(Session::Lock)),
        (g::SETTINGS, tr("Windows settings"), Act::Url("ms-settings:".into())),
    ] {
        let b = foot.cut_right(40.0);
        ui.start_icon(b.center(36.0, 36.0), gl, l, act).tip = Some(l.into());
    }
}
const GROUPS: &[(&str, &[&str])] = &[
    ("Internet", &["vivaldi","firefox","chrome","edge","opera","brave","browser","браузер","tor browser","vpn"]),
    ("Chat", &["discord","telegram","viber","whatsapp","zoom","skype","teams","signal","messenger","outlook","пошта"]),
    ("Media", &["spotify","aimp","vlc","youtube","music","музик","медіа","програвач","player","відео","netflix","soundcloud"]),
    ("Games", &["steam","epic games","xbox","minecraft","valorant","roblox","battle.net","counter-strike","risk of rain","r2modman","raft","bodycam","ubisoft","game","riot","ігри","dota","rockstar","fortnite"]),
    ("Creativity", &["paint","blender","adobe","photoshop","illustrator","figma","canva","krita","obs studio","фотограф","lightroom","davinci","gimp","capcut"]),
    ("Work", &["word","excel","office","powerpoint","notes","notepad","блокнот","нотат","календар","miyrozklad","onenote","notion","pdf","acrobat","chatgpt","claude","onedrive","калькулятор"]),
    ("Development", &["visual studio","codex","github","git ","python","terminal","powershell","термінал","docker","android studio","jetbrains","unity","java","node.js","rustup"]),
    ("System", &["windows","параметри","провідник","керування","диспетчер","монітор","zip","nvidia","amd ","realtek","gpu","cpu","argus","intel","систем","налаштування","утиліт","settings","control panel"]),
    ("Other", &[]),
];
fn category(name: &str) -> usize {
    let n = name.to_lowercase();
    if n == "dia" { return 0; }
    if n.contains("roblox") { return 3; }
    GROUPS.iter().position(|(_,words)| words.iter().any(|w| n.contains(*w))).unwrap_or(GROUPS.len()-1)
}
pub fn folder_count(st: &State) -> usize { st.cfg.search.folder_names.len().max(GROUPS.len()) }
fn tile_order(st: &State) -> Vec<usize> {
    let n = folder_count(st);
    let mut seen = vec![false;n];
    st.cfg.search.folder_order.iter().copied().chain(0..n)
        .filter(|&i| i<n && !std::mem::replace(&mut seen[i],true)).collect()
}
pub fn visible_folders(st: &State) -> Vec<usize> {
    tile_order(st).into_iter().filter(|i| !st.cfg.search.removed_folders.contains(i)).collect()
}
pub fn reordered(st: &State,from:usize,to:usize) -> Option<Vec<usize>> {
    if from==to { return None; }
    let mut visible = visible_folders(st);
    let a = visible.iter().position(|&i| i==from)?;
    let b = visible.iter().position(|&i| i==to)?;
    visible.remove(a);
    visible.insert(b,from);
    let mut next = visible.into_iter();
    Some(tile_order(st).into_iter().map(|i| {
        if st.cfg.search.removed_folders.contains(&i) { i } else { next.next().unwrap_or(i) }
    }).collect())
}
pub fn folder_name(st: &State,i: usize) -> &str {
    st.cfg.search.folder_names.get(i).filter(|n| !n.is_empty()).map(String::as_str)
        .or_else(|| GROUPS.get(i).map(|g|tr(g.0))).unwrap_or("")
}
#[test]
fn custom_folders_keep_members_after_rename() {
    let mut st = State::new(Default::default(),lunet_platform::util::SystemLook { dark:true, transparency:true, animations:true, h24:true, language:"uk", accent:None });
    st.apps.push(lunet_platform::apps::App { id:"a".into(), name:"Spotify".into(), ..Default::default() });
    st.cfg.search.folder_style = 0;
    assert_eq!(layout(&st),(COLS,86.0));
    let i = folder_count(&st);
    st.cfg.search.folder_names.resize(i+1,String::new());
    st.cfg.search.folder_names[i] = "Моє".into();
    assert!(groups(&st)[i].is_empty());
    st.cfg.search.app_folders.insert("a".into(),i);
    st.cfg.search.folder_names[i] = "Плейлисти".into();
    st.start_folder = Some(i);
    st.editing_folder = Some(i);
    assert_eq!(popup(&st),Some(i));
    st.editing_folder = None;
    assert_eq!(popup(&st),Some(i));
    st.start_folder = None;
    assert_eq!(folder_name(&st,i),"Плейлисти");
    assert_eq!(groups(&st)[i],["a"]);
    st.moving_tile = Some(i);
    st.tile_target = Some(0);
    assert_eq!(preview_order(&st)[0],i);
    assert_eq!(visible_folders(&st)[0],0);
    st.tile_target = Some(2);
    assert_eq!(&preview_order(&st)[..4],&[0,1,i,2]);
    st.moving_tile = None;
    assert_eq!(preview_order(&st),visible_folders(&st));
    st.cfg.search.folder_order = reordered(&st,i,0).unwrap();
    assert_eq!(visible_folders(&st)[0],i);
    st.cfg.search.removed_folders.push(i);
    assert!(!visible_folders(&st).contains(&i));
    assert_eq!(groups(&st)[2],["a"]);
    st.cfg.search.folder_order = reordered(&st,0,2).unwrap();
    assert_eq!(&visible_folders(&st)[..3],&[1,2,0]);
    assert!(reordered(&st,i,0).is_none());
    st.cfg.search.removed_folders.pop();
    assert_eq!(visible_folders(&st)[0],i);
    assert_eq!(groups(&st)[i],["a"]);
    assert!(groups(&st)[2].is_empty());
    st.cfg.search.app_folders.insert("a".into(),i+1);
    assert_eq!(groups(&st)[2],["a"]);
}
#[test]
fn installed_games_follow_manual_moves() {
    let mut st = State::new(Default::default(),lunet_platform::util::SystemLook { dark:true, transparency:true, animations:true, h24:true, language:"uk", accent:None });
    st.apps.push(lunet_platform::apps::App {id:"shortcut".into(),name:"The Spell Brigade".into(),library_game:true,..Default::default()});
    assert_eq!(groups(&st)[3],["shortcut"]);
    st.cfg.search.app_folders.insert("shortcut".into(),2);
    assert_eq!(groups(&st)[2],["shortcut"]);
    assert!(groups(&st)[3].is_empty());
}
fn groups(st: &State) -> Vec<Vec<&str>> {
    let mut out = vec![Vec::new(); folder_count(st)];
    for app in listed(st) {
        let natural = if app.library_game {3} else {category(&app.name)};
        let i = st.cfg.search.app_folders.get(&app.id).copied().filter(|&i| i < out.len()).unwrap_or(natural);
        let i = if st.cfg.search.removed_folders.contains(&i) {
            if st.cfg.search.removed_folders.contains(&natural) { GROUPS.len()-1 } else { natural }
        } else { i };
        if !st.cfg.search.removed_folders.contains(&i) { out[i].push(app); }
    }
    for (apps,(_,words)) in out.iter_mut().zip(GROUPS) {
        apps.sort_by_cached_key(|app| {
            let name = app.name.to_lowercase();
            let rank = words.iter().position(|w| name.contains(*w)).unwrap_or(words.len());
            (name.contains("uninstall") || name.contains("видал"),rank)
        });
    }
    out.into_iter().map(|apps| apps.into_iter().map(|app| app.id.as_str()).collect()).collect()
}
fn layout(st: &State) -> (usize, f32) {
    match st.cfg.search.folder_style { 1 => (2, 56.0), 2 => (3, 94.0), _ => (COLS, 86.0) }
}
fn folder_height(st: &State) -> f32 {
    let (cols,h) = layout(st);
    if !st.cfg.search.all_apps { return 0.0; }
    46.0 + visible_folders(st).len().div_ceil(cols) as f32 * h
}
// Keep hit targets tied to their original cells as the visible tiles shift.
fn preview_order(st:&State) -> Vec<usize> {
    st.moving_tile.zip(st.tile_target).and_then(|(from,to)| reordered(st,from,to))
        .map(|ids|ids.into_iter().filter(|i| !st.cfg.search.removed_folders.contains(i)).collect())
        .unwrap_or_else(||visible_folders(st))
}
fn folders(ui: &mut Ui, mut a: Rect) {
    let (st,c) = (ui.st,ui.c);
    let data = groups(st);
    let visible: Vec<_> = visible_folders(st).into_iter().zip(preview_order(st)).collect();
    if !st.cfg.search.all_apps { return; }
    let (cols,h) = layout(st);
    let mut heading = a.cut_top(46.0).inset(14.0,0.0);
    let new_width = (ui.p.measure(tr("New folder"), 13., 600) + 38.).max(132.);
    ui.start_button(heading.cut_right(new_width).inset(0.0,8.0),Some(g::ADD),tr("New folder"),Kind::Quiet,Act::EditFolder(folder_count(st)));
    if let Some(&id) = st.cfg.search.removed_folders.last() {
        let restore_width = (ui.p.measure(tr("Restore"), 13., 600) + 38.).max(114.);
        ui.start_button(heading.cut_right(restore_width).inset(0.0,8.0),Some(g::LEFT),tr("Restore"),Kind::Quiet,Act::RestoreTile).tip =
            Some(tr("Restore “{}”").replace("{}", folder_name(st,id)));
    }
    ui.text(tr("App folders"),heading,14.0,600,c.text);
    for row in visible.chunks(cols) {
        for (&(target,i),cell) in row.iter().zip(a.cut_top(h).columns(cols,0.0)) {
            let ids = &data[i];
            let name = folder_name(st,i);
            let mut r = cell.inset(4.0,4.0);
            let spot = ui.spot(if st.moving_tile.is_some() {cell} else {r},name,8.0,Act::StartFolder(target));
            spot.alt = Act::Open(What::Menu(Menu::FolderTile(i)));
            if name.chars().count()>10 { spot.tip = Some(name.into()); }
            if st.moving_tile == Some(i) && !st.drag_favorite && st.favorite_target.is_none() {
                ui.p.fill(r,8.0,c.accent.alpha(0.08));
                ui.p.stroke(r.inset(1.0,1.0),8.0,1.2,c.accent.alpha(0.48));
                continue;
            }
            let style = st.cfg.search.folder_style;
            let (box_r,sz,step) = match style {
                1 | 2 => {
                    ui.p.fill(r,8.0,c.text.alpha(0.055));
                    ui.p.stroke(r,8.0,0.7,c.text.alpha(0.07));
                    r = r.inset(12.0,0.0);
                    if style == 1 {
                        let icon = r.cut_left(48.0);
                        ui.p.icon(g::RIGHT,r.cut_right(12.0),10.0,c.dim);
                        ui.text(name,r.cut_left(r.w.min(126.0)),13.0,600,c.text);
                        ui.center(&ids.len().to_string(),r,12.0,400,c.dim);
                        (icon,16.0,19.0)
                    } else {
                        let mut label = r.cut_bottom(36.0);
                        ui.center(&ids.len().to_string(),label.cut_right(30.0),11.5,400,c.dim);
                        ui.text(name,label,13.0,600,c.text);
                        r.cut_top(8.0);
                        (r,28.0,37.0)
                    }
                }
                _ => {
                    let icon = rect(r.cx()-27.0,r.y+1.0,54.0,54.0);
                    ui.p.fill(icon,12.0,c.text.alpha(0.09));
                    ui.p.stroke(icon,12.0,0.8,c.text.alpha(0.12));
                    ui.center(name,r.cut_bottom(22.0).inset(-3.0,0.0),12.0,400,c.text);
                    (icon,19.0,22.0)
                }
            };
            if ids.is_empty() { ui.p.icon(g::FOLDER,box_r,sz,c.dim); }
            for (j,&id) in ids.iter().take(4).enumerate() {
                let (x,y) = if style == 2 { (j as f32 - (ids.len().min(4)-1) as f32 / 2.0,0.0) }
                    else { ((j%2) as f32-0.5,(j/2) as f32-0.5) };
                let key = st.cfg.bar.icons.get(id).map_or(id,|s|s.as_str());
                ui.picture(&IconRef::App(key.into()),rect(box_r.cx()+step*x-sz/2.0,box_r.cy()+step*y-sz/2.0,sz,sz));
            }
        }
    }
}
#[test]
fn start_categories() {
    assert_eq!(category("Dia"),0);
    assert_eq!(category("Spotify"),2);
    assert_eq!(category("Невідома програма"),GROUPS.len()-1);
}

fn tile(ui: &mut Ui, r: Rect, id: &str) {
    let name = ui.st.app_name(id);
    let q = r.inset(4.0, 3.0);
    let spot = ui.spot(q, &name, 5.0, Act::Launch(id.into()));
    spot.drag = Some(id.into());
    spot.tip = Some(name.clone());
    spot.alt = Act::Open(What::Menu(Menu::StartApp(id.into())));
    let key = ui.st.cfg.bar.icons.get(id).map_or(id, |s| s.as_str());
    ui.picture(&IconRef::App(key.into()), rect(q.cx() - 16.0, q.y + 10.0, 32.0, 32.0));
    ui.center(&name, rect(q.x + 5.0, q.bottom() - 27.0, q.w - 10.0, 20.0), 12.0, 400, ui.c.text);
}

pub fn popup(st:&State) -> Option<usize> {
    st.start_folder.filter(|&i| st.moving_app.is_none() && !searching(st) && i<folder_count(st))
}
fn capacity(h:f32) -> usize { (((h-142.0)/TILE) as usize).clamp(1,3)*4 }
pub fn folder_pages(st:&State,i:usize,h:f32) -> usize {
    groups(st).get(i).map_or(1,|items| items.len().div_ceil(capacity(h)).max(1))
}
pub fn folder_anchor(out:&Out,i:usize,area:Rect,scroll:f32,favorite:bool) -> Option<(f32,f32)> {
    let r = out.spots.iter().find(|s| if favorite {matches!(s.act,Act::OpenFavorite(id) if id==i)}
        else {matches!(s.act,Act::StartFolder(id) if id==i)})?.r;
    let y = area.y+r.cy()-scroll;
    Some((area.x+r.cx(),y.clamp(area.y,area.bottom())))
}
fn place_folder(full:Rect,side:f32,anchor:(f32,f32),w:f32,h:f32) -> Rect {
    let left = full.x+12.0;
    let top = full.y+12.0;
    let end = (full.right()-side-w-12.0).max(left);
    let bottom = (full.bottom()-h-12.0).max(top);
    rect((anchor.0-w*0.5).clamp(left,end),(anchor.1-h*0.5).clamp(top,bottom),w,h)
}
#[test]
fn popup_follows_the_tile_and_stays_inside_start() {
    let a = rect(0.0,0.0,910.0,532.0);
    let left = place_folder(a,278.0,(78.0,312.0),376.0,342.0);
    let right = place_folder(a,278.0,(550.0,469.0),376.0,342.0);
    assert!(left.x<right.x && right.right()<=632.0 && right.bottom()<532.0);
    assert!(left.contains(78.0,312.0) && right.contains(550.0,469.0));
}
pub fn draw_folder(ui:&mut Ui,i:usize,anchor:(f32,f32),frost:bool) -> Rect {
    let (st,c,full) = (ui.st,ui.c,ui.p.area());
    let data = groups(st);
    let items = &data[i];
    let cap = capacity(full.h);
    let pages = items.len().div_ceil(cap).max(1);
    let page = st.folder_page.min(pages-1);
    let cols = items.len().clamp(3,4);
    let rows = items.len().min(cap).div_ceil(cols).max(1);
    let w = (cols as f32*88.0+24.0).min(full.w-32.0);
    let h = 64.0 + rows as f32*TILE + if pages>1 {38.0} else {0.0};
    let bounds = place_folder(full,side(ui.ctx),anchor,w,h);
    let mut r = bounds;
    let outside = ui.spot(full,tr("Close folder"),0.0,Act::StartAll(false));
    outside.glow = None;
    outside.alt = Act::StartAll(false);
    for j in (1..=8).rev() {
        let d = j as f32*1.35;
        ui.p.stroke(r.inset(-d,-d).offset(0.0,d*0.26),10.0+d,2.1,lunet_core::color::Color::BLACK.alpha(0.105-j as f32*0.011));
    }
    let bg = lunet_core::color::rgb(if c.dark {0x303136} else {0xf5f6fa});
    let alpha = if frost {0.69} else {0.91};
    ui.p.fill_gradient(r,10.0,&[(0.0,bg.mix(c.accent,0.06).alpha(alpha)),(1.0,bg.alpha(alpha+0.035))],false);
    ui.p.stroke(r,10.0,1.0,c.text.alpha(0.18));
    ui.spot(r,folder_name(st,i),0.0,Act::None).glow = None;
    r = r.inset(12.0,8.0);
    let mut header = r.cut_top(46.0);
    if st.editing_folder == Some(i) {
        ui.start_icon(header.cut_right(32.0).center(30.0,30.0),g::CLOSE,tr("Cancel"),Act::CancelFolder);
        ui.start_icon(header.cut_right(32.0).center(30.0,30.0),g::CHECK,tr("Save"),Act::Submit(Field::FolderName));
        let field = header.inset(3.0, 6.0);
        ui.p.fill(field, 5.0, c.card);
        ui.p.stroke(field, 5.0, 1.5, c.accent);
        let s = ui.spot(field,tr("Folder name"),5.0,Act::Field(Field::FolderName));
        s.role = Role::Field;
        s.glow = None;
        ui.edit(field.inset(9.0,0.0),Field::FolderName,tr("Folder name"),14.0);
    } else {
        ui.start_icon(header.cut_right(32.0).center(30.0,30.0),g::CLOSE,tr("Close folder"),Act::StartAll(false));
        ui.start_icon(header.cut_right(32.0).center(30.0,30.0),g::EDIT,tr("Rename"),Act::EditFolder(i));
        header.cut_left(10.0);
        ui.text(folder_name(st,i),header,16.0,600,c.text);
        ui.spot(header,tr("Rename folder"),4.0,Act::EditFolder(i));
    }
    if items.is_empty() { ui.center(tr("Drag an app into this folder"),r,12.0,400,c.dim); }
    for row in items[page*cap..items.len().min((page+1)*cap)].chunks(cols) {
        for (id,slot) in row.iter().zip(r.cut_top(TILE).columns(cols,0.0)) { tile(ui,slot,id); }
    }
    if pages>1 {
        let mut nav = r.cut_bottom(36.0).center(142.0,32.0);
        let back = nav.cut_left(32.0);
        let next = nav.cut_right(32.0);
        if page>0 { ui.start_icon(back,g::LEFT,tr("Previous page"),Act::FolderPage(page-1)); }
        if page+1<pages { ui.start_icon(next,g::RIGHT,tr("Next page"),Act::FolderPage(page+1)); }
        ui.center(&format!("{} / {}",page+1,pages),nav,12.0,600,c.dim);
    }
    bounds
}

pub fn drag_image(ui:&mut Ui) {
    let (st,c,r) = (ui.st,ui.c,ui.p.area());
    let card = r.inset(5.0,5.0);
    ui.p.fill(card.inset(-3.0,-3.0).offset(0.0,2.0),16.0,lunet_core::color::Color::BLACK.alpha(0.2));
    ui.p.fill(card,13.0,lunet_core::color::rgb(if c.dark {0x36383f} else {0xf4f6fc}).alpha(0.97));
    ui.p.stroke(card,13.0,1.3,c.accent);
    if let Some(id) = &st.moving_app {
        let icon = st.cfg.bar.icons.get(id).unwrap_or(id);
        ui.picture(&IconRef::App(icon.clone()),r.center(38.0,38.0));
    } else if let Some(i) = st.moving_tile {
        let data = groups(st);
        if let Some(ids) = data.get(i) {
            if ids.is_empty() {ui.p.icon(g::FOLDER,r,28.0,c.accent);}
            for (j,&id) in ids.iter().take(4).enumerate() {
                let icon = st.cfg.bar.icons.get(id).map_or(id,|s|s.as_str());
                ui.picture(&IconRef::App(icon.into()),rect(r.x+12.0+(j%2) as f32*25.0,r.y+12.0+(j/2) as f32*25.0,21.0,21.0));
            }
        }
    }
}

fn favorite_ids(st:&State) -> Vec<usize> {
    st.cfg.search.favorite_folders.iter().copied().filter(|&i|i<folder_count(st) && !st.cfg.search.removed_folders.contains(&i)).collect()
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Favorite {
    App(String),
    Folder(usize),
}
impl Favorite {
    fn key(&self) -> String {
        match self {
            Self::App(id) => format!("a:{id}"),
            Self::Folder(i) => format!("f:{i}"),
        }
    }
}
pub fn dragging(st:&State) -> Option<Favorite> {
    st.moving_tile.map(Favorite::Folder).or_else(|| st.moving_app.clone().map(Favorite::App))
}
fn favorites(st:&State) -> Vec<Favorite> {
    let mut items: Vec<_> = favorite_ids(st).into_iter().map(Favorite::Folder)
        .chain(pinned(st).into_iter().map(Favorite::App)).collect();
    items.sort_by_cached_key(|item| {
        let key = item.key();
        st.cfg.search.favorite_order.iter().position(|k| k==&key).unwrap_or(usize::MAX)
    });
    items
}
pub fn placed(st:&State, item:Favorite, pos:Option<usize>) -> Vec<Favorite> {
    let mut items = favorites(st);
    items.retain(|it| it!=&item);
    if let Some(i) = pos { items.insert(i.min(items.len()),item); }
    items
}
pub fn save_favorites(c:&mut lunet_core::config::Config, items:&[Favorite], app:bool) {
    c.search.favorite_order = items.iter().map(Favorite::key).collect();
    c.search.favorite_folders.retain(|i| c.search.removed_folders.contains(i));
    let mut pins = Vec::new();
    for item in items {
        match item {
            Favorite::Folder(i) => c.search.favorite_folders.push(*i),
            Favorite::App(id) => pins.push(id.clone()),
        }
    }
    if app { c.bar.start_pins = Some(pins); }
}
#[test]
fn mixed_favorite_order() {
    use Favorite::*;
    let mut st = State::new(Default::default(),lunet_platform::util::SystemLook { dark:true, transparency:true, animations:true, h24:true, language:"uk", accent:None });
    let a=App("a".into());
    let b=App("b".into());
    st.cfg.bar.start_pins=Some(vec!["a".into(),"b".into()]);
    for (item,pos,expected) in [
        (Folder(2),Some(1),vec![a.clone(),Folder(2),b.clone()]),
        (b.clone(),Some(0),vec![b.clone(),a.clone(),Folder(2)]),
        (Folder(2),Some(0),vec![Folder(2),b.clone(),a.clone()]),
        (b,None,vec![Folder(2),a.clone()]),
        (Folder(2),None,vec![a]),
    ] {
        let app=matches!(item,App(_));
        let items=placed(&st,item,pos);
        save_favorites(&mut st.cfg,&items,app);
        assert_eq!(favorites(&st),expected);
        assert!(st.cfg.search.removed_folders.is_empty());
    }
}
fn favorite_rows(st:&State) -> f32 {
    (pinned(st).len()+favorite_ids(st).len()).div_ceil(COLS).max(1) as f32
}
fn recent_height(st:&State) -> f32 {
    if st.private_mode()||!st.cfg.search.show_recent_files {return 0.0;}
    let n = if st.recent_expanded {st.recent_files.len()} else {st.recent_files.len().min(4)};
    44.0 + n.div_ceil(2).max(1) as f32*48.0
}
fn recent_files(ui:&mut Ui,mut a:Rect) {
    let (st,c) = (ui.st,ui.c);
    if st.private_mode()||!st.cfg.search.show_recent_files {return;}
    let mut title = a.cut_top(44.0).inset(14.0,0.0);
    if st.recent_files.len()>4 {
        ui.start_button(title.cut_right(106.0).inset(0.0,7.0),Some(if st.recent_expanded {g::UP} else {g::DOWN}),
            if st.recent_expanded {tr("Minimise")} else {tr("More")},Kind::Quiet,Act::ToggleRecent);
    }
    ui.text(tr("Recent files"),title,14.0,600,c.text);
    if st.recent_files.is_empty() {
        ui.text(tr("No recent files"),a.cut_top(48.0).inset(14.0,0.0),12.5,400,c.dim);
    }
    for row in st.recent_files.chunks(2).take(if st.recent_expanded {6} else {2}) {
        for ((name,path),cell) in row.iter().zip(a.cut_top(48.0).columns(2,8.0)) {
            let mut r = cell.inset(3.0,1.0);
            let s = ui.spot(r,name,4.0,Act::Url(path.clone()));
            s.alt = Act::Open(What::Menu(Menu::File(path.clone())));
            s.tip = Some(path.clone());
            r.cut_left(10.0);
            ui.picture(&IconRef::File(path.clone()),r.cut_left(30.0).center(26.0,26.0));
            r.cut_left(9.0);
            let folder = std::path::Path::new(path).parent().and_then(|p|p.file_name()).and_then(|p|p.to_str()).unwrap_or("");
            ui.text(name,r.cut_top(25.0),12.5,400,c.text);
            ui.text(folder,r.cut_top(16.0),11.5,400,c.dim);
        }
    }
}
pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    let moving = dragging(st);
    if moving.is_none() && st.start_all && !listed(st).is_empty() {
        for app in listed(st) {
            let mut r = a.cut_top(44.0).inset(4.0,1.0);
            let spot = ui.spot(r, &app.name, 5.0, Act::Launch(app.id.clone()));
            spot.drag = Some(app.id.clone());
            spot.alt = Act::Open(What::Menu(Menu::StartApp(app.id.clone())));
            r.cut_left(10.0);
            let icon = st.cfg.bar.icons.get(&app.id).unwrap_or(&app.id);
            ui.picture(&IconRef::App(icon.clone()),r.cut_left(32.0).center(26.0,26.0));
            r.cut_left(12.0);
            ui.text(&app.name,r,13.0,400,c.text);
        }
        return;
    }
    let fav = match (moving.clone(),st.favorite_target) {
        (Some(item),Some(i)) => placed(st,item,Some(i)),
        _ => favorites(st),
    };
    let data = if fav.iter().any(|it|matches!(it,Favorite::Folder(_))) {groups(st)} else {vec![]};
    if fav.is_empty() && moving.is_none() {
        ui.text(tr("Drag an app or folder here"),a.cut_top(TILE).inset(12.0,0.0),13.0,400,c.faint);
    }
    let rows = if moving.is_some() {favorite_rows(st) as usize} else {fav.len().div_ceil(COLS)};
    for row in 0..rows {
        for (index,r) in (row*COLS..).zip(a.cut_top(TILE).columns(COLS,0.0)) {
            let item = fav.get(index);
            if moving.is_some() && (item.is_none() || (item==moving.as_ref() && (st.drag_favorite || st.favorite_target.is_some()))) {
                let q = r.inset(4.0,3.0);
                ui.p.fill(q,5.0,c.accent.alpha(if item.is_some(){0.18}else{0.045}));
                ui.p.stroke(q,5.0,1.2,c.accent.alpha(if item.is_some(){0.9}else{0.22}));
            } else if let Some(&Favorite::Folder(i)) = item {
                let name = folder_name(st,i);
                let s = ui.spot(r.inset(4.0,3.0),name,4.0,Act::OpenFavorite(i));
                s.alt = Act::Open(What::Menu(Menu::FavoriteTile(i)));
                let icon = rect(r.cx()-21.0,r.y+8.0,42.0,42.0);
                ui.p.fill(icon,9.0,c.text.alpha(0.09));
                ui.p.stroke(icon,9.0,0.8,c.text.alpha(0.15));
                if data[i].is_empty() {ui.p.icon(g::FOLDER,icon,20.0,c.accent);}
                for (j,&id) in data[i].iter().take(4).enumerate() {
                    let key = st.cfg.bar.icons.get(id).map_or(id,|s|s.as_str());
                    ui.picture(&IconRef::App(key.into()),rect(icon.x+5.0+17.0*(j%2) as f32,icon.y+5.0+17.0*(j/2) as f32,15.0,15.0));
                }
                ui.center(name,rect(r.x+5.0,r.bottom()-30.0,r.w-10.0,20.0),12.0,400,c.text);
            } else if let Some(Favorite::App(id)) = item { tile(ui,r,id); }
            if moving.is_some() { ui.spot(r,tr("Favourites"),4.0,Act::FavoriteSlot(index)); }
        }
    }
    folders(ui,a.cut_top(folder_height(st)));
    recent_files(ui,a);
}

fn results(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let mut foot = a.cut_bottom(20.0);
    for (key, what) in [("Enter", tr("Open")), ("Ctrl + Enter", tr("As administrator")), ("↑ ↓", tr("Choose")), ("Esc", tr("Close"))] {
        let w = ui.p.measure(key, 11.0, 600) + 12.0;
        let k = foot.cut_left(w);
        ui.p.fill(k, 6.0, c.track);
        ui.center(key, k, 11.0, 600, c.dim);
        foot.cut_left(7.0);
        let w = ui.p.measure(what, 11.5, 400) + 18.0;
        ui.text(what, foot.cut_left(w), 11.5, 400, c.faint);
    }
    a.cut_bottom(12.0);
    let mut side = a.cut_right(a.w * 0.4);
    a.cut_right(14.0);
    if st.results.is_empty() {
        ui.empty(a, g::SEARCH, tr("Nothing found"), st.draft(Field::Search));
        return;
    }
    for (i, h) in st.results.iter().take(ROWS).enumerate() {
        let r = a.cut_top(ROW);
        let q = r.inset(0.0, 1.5);
        if i == st.selected {
            ui.out.ring = Some((q, 13.0));
        }
        let s = ui.spot(q, &format!("{}. {}", h.title, h.kind), 13.0, Act::Result(i));
        s.role = Role::Radio(i == st.selected);
        s.alt = match (&h.act, &h.icon) {
            (Act::Launch(id), _) => Act::Open(What::Menu(Menu::StartApp(id.clone()))),
            (_, IconRef::File(p)) => Act::Open(What::Menu(Menu::File(p.clone()))),
            _ => Act::None,
        };
        let mut r = q.inset(10.0, 0.0);
        ui.picture(&h.icon, r.cut_left(30.0).center(28.0, 28.0));
        r.cut_left(12.0);
        let w = ui.p.measure(h.kind, 11.5, 400) + 4.0;
        ui.right(h.kind, r.cut_right(w), 11.5, 400, c.faint);
        r.cut_right(8.0);
        if h.sub.is_empty() {
            ui.text(&h.title, r, 13.5, 600, c.text);
        } else {
            ui.text(&h.title, rect(r.x, r.y + 5.0, r.w, 20.0), 13.5, 600, c.text);
            ui.text(&h.sub, rect(r.x, r.y + 24.0, r.w, 17.0), 11.5, 400, c.dim);
        }
    }
    let Some(h) = st.results.get(st.selected) else { return };
    ui.card(side);
    side = side.inset(14.0, 16.0);
    let file = matches!(h.icon, IconRef::File(_));
    let pic = side.cut_top(if file { 76.0 } else { 62.0 });
    match &h.icon {
        IconRef::File(p) => ui.picture(&IconRef::File(format!("preview:{p}")), pic.center(110.0, 72.0)),
        i => ui.picture(i, pic.center(58.0, 58.0)),
    }
    side.cut_top(10.0);
    ui.center(&h.title, side.cut_top(24.0), 16.0, 600, c.text);
    ui.center(if h.sub.is_empty() { h.kind } else { &h.sub }, side.cut_top(20.0), 12.0, 400, c.dim);
    side.cut_top(12.0);
    ui.start_button(side.cut_top(36.0), None, tr("Open"), Kind::Primary, Act::Result(st.selected));
    for (gl, l, act) in &h.more {
        if side.h < LINE {
            break;
        }
        side.cut_top(2.0);
        let mut r = side.cut_top(32.0);
        let bad = *gl == g::DELETE;
        ui.spot(r, l, 10.0, act.clone());
        r.cut_left(10.0);
        ui.p.icon(*gl, r.cut_left(18.0), 14.0, if bad { c.bad } else { c.dim });
        r.cut_left(10.0);
        ui.text(l, r, 13.0, 400, if bad { c.bad } else { c.text });
    }
}
