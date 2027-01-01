//! Settings. Each page is a list of rows; every change applies at once.
use super::bar::{limit, utc};
use super::welcome::mark;
use crate::state::*;
use crate::ui::*;
use lunet_core::config::*;
use lunet_core::date::minutes;
use lunet_core::i18n::{plural, tr};
use lunet_core::release::Version;
use lunet_core::usage::seats;
use lunet_core::{rect, Rect};
use std::rc::Rc;

pub const W: f32 = 880.0;
pub const H: f32 = 620.0;
const NAV: f32 = 216.0;
const ROW_PAD: f32 = 16.0;
const ROW_RADIUS: f32 = 14.0;

fn page(p: Page) -> (char, &'static str) {
    match p {
        Page::General => (g::SETTINGS, tr("General")),
        Page::Look => (g::BRUSH, tr("Appearance")),
        Page::Background => (g::PICTURE, tr("Bar background")),
        Page::Bar => (g::SCREEN, tr("Taskbar")),
        Page::Apps => (g::WINDOW, tr("Apps and windows")),
        Page::Tray => (g::PIN, tr("System tray")),
        Page::Player => (g::PLAY, tr("Player")),
        Page::Home => (g::CALENDAR, tr("Date and clipboard")),
        Page::Search => (g::SEARCH, tr("Start and search")),
        Page::Alerts => (g::BELL, tr("Notifications")),
        Page::Keys => (g::KEYBOARD, tr("Shortcuts")),
        Page::Ai => (g::BOLT, tr("AI limits")),
        Page::Feeds => (g::GLOBE, tr("Weather and accounts")),
        Page::Privacy => (g::SHIELD, tr("Privacy")),
        Page::About => (g::INFO, tr("About")),
    }
}

pub fn draw(ui: &mut Ui, p: Page) {
    let c = ui.c;
    let mut a = ui.p.area();
    let mut nav = a.cut_left(NAV).inset(12.0, 14.0);
    let mut top = nav.cut_top(46.0);
    top.cut_left(8.0);
    mark(ui, top.cut_left(22.0).center(20.0, 20.0));
    top.cut_left(10.0);
    ui.text(lunet_core::APP, top, 15.0, 600, c.text);
    nav.cut_top(6.0);
    let query = ui.st.draft(Field::SettingsQuery);
    let finding = !query.trim().is_empty();
    let step = (nav.h / Page::ALL.len() as f32).min(40.0);
    for x in Page::ALL {
        let r = nav.cut_top(step).inset(0.0, 1.5);
        let on = x == p && !finding;
        let (gl, name) = page(x);
        if on {
            ui.out.ring = Some((r, 12.0));
        }
        ui.spot(r, name, 12.0, Act::Open(What::Settings(x))).role = Role::Radio(on);
        let mut q = r.inset(11.0, 0.0);
        ui.p.icon(gl, q.cut_left(18.0), 15.0, if on { c.accent } else { c.dim });
        q.cut_left(11.0);
        let weight = if on { 600 } else { 400 };
        let size = (13.0 * (q.w - 1.0) / ui.p.measure(name, 13.0, 600).max(1.0)).min(13.0);
        if size < 11.0 {
            let h = ui.p.height(name, 11.0, 400, q.w).min(q.h);
            ui.para(name, q.center(q.w, h), 11.0, c.text);
        } else {
            ui.text(name, q, size, weight, c.text);
        }
        if x == Page::About && ui.st.update.newer().is_some() {
            ui.p.circle(r.right() - 14.0, r.cy(), 3.5, c.accent);
        }
    }
    ui.p.fill(rect(a.x, a.y + 16.0, 1.0, a.h - 32.0), 0.0, c.line);
    let mut a = a.inset(26.0, 16.0);
    let mut head = a.cut_top(42.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::CloseSettings);
    let minimize=head.cut_right(34.).center(32.,32.);
    ui.spot(minimize,tr("Minimise"),6.,Act::Close).tip=Some(tr("Minimise").into());
    ui.p.fill(minimize.center(12.,1.3),0.6,c.text);
    head.cut_right(12.);
    // Keep search in the same place across tabs, including longer translations.
    let widest = Page::ALL.into_iter().map(|x| ui.p.measure(page(x).1, 20.0, 600)).fold(0.0, f32::max);
    let space = (head.w - widest - 14.).max(190.);
    let box_r = head.cut_right((head.w * 0.52).min(282.).min(space)).inset(0., 4.);
    head.cut_right(12.);
    let active = ui.st.field == Some(Field::SettingsQuery);
    ui.p.fill(box_r,6.,c.card);
    ui.p.stroke(box_r,6.,0.9,c.line);
    if active { ui.p.fill(rect(box_r.x+3.,box_r.bottom()-2.,box_r.w-6.,2.),1.,c.accent); }
    let hint = tr("Search settings");
    let s=ui.spot(box_r,hint,6.,Act::Field(Field::SettingsQuery));
    s.role=Role::Field;
    s.tip=Some("Ctrl+F".into());
    let mut field=box_r.inset(10.,0.);
    ui.p.icon(g::SEARCH,field.cut_left(18.),13.,c.dim);
    field.cut_left(7.);
    if !query.is_empty() {
        ui.icon_button(field.cut_right(24.).center(24.,24.),g::CLOSE,tr("Clear search"),Act::ClearSettingsQuery);
        field.cut_right(4.);
    }
    ui.edit(field,Field::SettingsQuery,hint,13.);
    let title = if finding { tr("Search") } else { page(p).1 };
    let size = (20. * (head.w - 1.) / ui.p.measure(title, 20., 600).max(1.)).clamp(16., 20.);
    ui.text(title, head, size, 600, c.text);
    a.cut_top(8.0);
    // Measure the page by laying it out without painting.
    if !finding && p==Page::Look {
        if let Some(compare)=&ui.st.extra.more.comparison {
            compare.draw(ui,a);
            return;
        }
    }
    let h = if finding {
        (find(ui,a.w).len() as f32 * HIT_H).max(124.)
    } else {
        let mut l = List { ui, a: rect(0.0, 0.0, a.w, 1e5), dry: true, index: None };
        rows(&mut l, p);
        1e5 - l.a.h
    };
    ui.out.body = Some((a, h + 12.0));
}

pub fn body(ui: &mut Ui, p: Page) {
    let a = ui.p.area();
    if !ui.st.draft(Field::SettingsQuery).trim().is_empty() {
        let hits=find(ui,a.w);
        if hits.is_empty() { ui.empty(a,g::SEARCH,tr("Nothing found"),""); }
        let mut area=a;
        for hit in hits {
            let (glyph,section)=page(hit.page);
            let r=area.cut_top(HIT_H).inset(0.,3.);
            ui.p.fill(r,9.,ui.c.card);
            let mut q=r.inset(16.,0.);
            ui.p.icon(glyph,q.cut_left(24.),17.,ui.c.accent);
            q.cut_left(12.);
            let switch=hit.feature.map(|f|(q.cut_right(62.).center(56.,40.),f));
            ui.p.icon(g::RIGHT,q.cut_right(16.),11.,ui.c.dim);
            let caption=if hit.section.is_empty() || hit.section==section {section.to_owned()} else {format!("{section}  ›  {}",hit.section)};
            ui.text(&hit.title,rect(q.x,q.y+7.,q.w,21.),13.5,600,ui.c.text);
            ui.text(&caption,rect(q.x,q.y+29.,q.w,18.),12.,400,ui.c.dim);
            ui.spot(r,&hit.title,9.,Act::FindSetting(hit.page,hit.y,hit.title.clone())).detail=caption;
            if let Some((target,f))=switch{
                ui.toggle(target,7.,10.,ui.st.on(f),&hit.title,crate::tools::action(crate::tools::Action::Feature(f)));
            }
        }
        return;
    }
    rows(&mut List { ui, a, dry: false, index: None }, p);
}

struct List<'u, 'a, 'p> {
    ui: &'u mut Ui<'a, 'p>,
    a: Rect,
    dry: bool,
    index: Option<Index>,
}

const HIT_H:f32=60.;
struct Hit { page:Page, section:String, title:String, y:f32, rank:u8,feature:Option<lunet_core::tools::Feature> }
struct Index { page:Page, section:String, tags:String, query:String, hits:Vec<Hit>,feature:Option<lunet_core::tools::Feature> }

fn normalize(s:&str)->String {
    s.to_lowercase().replace(['’','\'','ʼ'], "").split_whitespace().collect::<Vec<_>>().join(" ")
}
fn rank(query:&str, title:&str, context:&str) -> Option<u8> {
    let title=normalize(title);
    if title==query { return Some(0); }
    if title.starts_with(query) {return Some(1);}
    if title.contains(query) {return Some(2);}
    let mut words=normalize(&format!("{title} {context}"));
    for (stem,aliases) in [
        ("оновлен","update оновити апдейт версія"), ("акумул","заряд батарея батарейка battery"),
        ("програвач","плеєр player музика трек"), ("еквалайзер","equalizer"),
        ("сповіщен","notifications повідомлення"), ("буфер","clipboard скріншоти"),
        ("translucenttb","ttb"), ("розмит","blur прозорість акрил"), ("фон панелі","тло blur прозорість акрил"),
        ("пуск","start"), ("папк","folder теки"), ("значк","іконки icons"),
        ("трей","tray"), ("codex","кодекс"), ("ліміт","limit"), ("запуск","автозапуск startup"),
        ("календар","calendar"), ("яскрав","brightness"), ("звук","гучність audio volume"),
    ] {
        if words.contains(stem) {words.push(' '); words.push_str(aliases);}
    }
    query.split_whitespace().all(|q| words.contains(q)).then_some(if query.split_whitespace().any(|q|title.contains(q)){3}else{4})
}

#[test]
fn settings_matches_names_options_and_keywords() {
    assert_eq!(rank("акцент","Акцент",""),Some(0));
    assert!(rank("кодекс колір","Акцент","Колір ліміту Codex").is_some());
    assert!(rank("blur","Робочий стіл","Фон панелі").is_some());
    assert!(rank("праворуч","Розташування програвача","Ліворуч Праворуч").is_some());
    assert!(rank("теки","Папки програм","Пуск").is_some());
    assert!(rank("xyzq","Папки програм","Пуск").is_none());
}
fn find(ui:&mut Ui,width:f32)->Vec<Hit> {
    let query=normalize(ui.st.draft(Field::SettingsQuery));
    if query.is_empty() { return vec![]; }
    let mut l=List {ui,a:Rect::default(),dry:true,index:Some(Index {page:Page::General,section:String::new(),tags:String::new(),query,hits:vec![],feature:None})};
    for p in Page::ALL {
        l.a=rect(0.,0.,width,1e5);
        let idx=l.index.as_mut().unwrap();
        idx.page=p;
        idx.section.clear();
        rows(&mut l,p);
    }
    let mut hits=l.index.unwrap().hits;
    hits.sort_by_key(|h|h.rank);
    hits
}

type Pick<'x> = (&'x str, bool, Change);

impl List<'_, '_, '_> {
    fn section(&mut self, s: &str) {
        if let Some(idx)=&mut self.index {idx.section=s.into();}
        self.a.cut_top(8.0);
        let r = self.a.cut_top(28.0);
        if !self.dry {
            self.ui.text(s, r.inset(4.0, 0.0), 12.5, 600, self.ui.c.dim);
        }
    }
    /// Inline controls use the padded content area. A switch uses the entire card.
    fn row(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        self.card(title, sub, ctl).map(|r| r.inset(ROW_PAD, 0.0))
    }
    fn card(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        let y=self.a.y;
        let w = (self.a.w - ROW_PAD * 2.0 - ctl - 14.0).max(1.0);
        // Use the identical control widths when measuring, searching and drawing.
        let height = |s: &str, px: f32, line: f32| {
            if s.is_empty() || self.ui.p.measure(s, px, 400) <= w { line }
            else { self.ui.p.height(s, px, 400, w).ceil().clamp(line, 3.0 * line) }
        };
        let th = height(title, 13.5, 20.0);
        let sh = height(sub, 12.0, 18.0);
        let h = if sub.is_empty() { (th + 20.).max(50.) } else { th + sh + 24. };
        let r = self.a.cut_top(h).inset(0.0, 3.0);
        if let Some(idx)=&mut self.index {
            let context=format!("{} {} {sub} {}",page(idx.page).1,idx.section,idx.tags);
            idx.tags.clear();
            let release=idx.query==crate::extras::VERSION;
            let feature=idx.feature.take().filter(|_|release);
            let relevance=if release{feature.map(|_|0)}else{rank(&idx.query,title,&context)};
            if let Some(rank)=relevance {
                idx.hits.push(Hit { page:idx.page,section:idx.section.clone(),title:title.into(),y,rank,feature });
            }
        }
        if self.dry {
            return None;
        }
        let c = self.ui.c;
        self.ui.p.fill(r, ROW_RADIUS, c.card);
        if self.ui.st.setting_hit.as_ref().is_some_and(|(top,label)| (y-*top).abs()<1. && label==title) {
            self.ui.p.stroke(r, ROW_RADIUS,1.6,c.accent);
        }
        let q = r.inset(ROW_PAD, 0.0);
        let top = if sub.is_empty() { q.cy() - th * 0.5 } else { q.y + 9.0 };
        let label = rect(q.x, top, w, th);
        if th > 20.0 { self.ui.para(title, label, 13.5, c.text); }
        else { self.ui.text(title, label, 13.5, 400, c.text); }
        if !sub.is_empty() {
            let hint = rect(q.x, label.bottom(), w, sh);
            if sh > 18.0 { self.ui.para(sub, hint, 12.0, c.faint); }
            else { self.ui.text(sub, hint, 12.0, 400, c.faint); }
        }
        Some(r)
    }
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config)) {
        self.switch(title, sub, on, Act::Set(Rc::new(f)));
    }
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: Act) {
        if let Some(r) = self.card(title, sub, 44.0) {
            self.ui.toggle(r, ROW_PAD, ROW_RADIUS, on, title, act);
        }
    }
    fn pick(&mut self, title: &str, sub: &str, items: &[Pick]) {
        self.choose(title, sub, &items.iter().map(|(l, on, f)| (l.to_string(), *on, Act::Set(f.clone()))).collect::<Vec<_>>());
    }
    fn choose(&mut self, title: &str, sub: &str, items: &[(String, bool, Act)]) {
        if let Some(idx)=&mut self.index {idx.tags=items.iter().map(|i|i.0.as_str()).collect::<Vec<_>>().join(" ");}
        let w = items.iter().map(|i| self.ui.p.measure(&i.0, 12.5, 600)).fold(0.0, f32::max) + 26.0;
        let width = if items.len() >= 5 { 0.76 } else { 0.62 };
        let w = (w * items.len() as f32).min((self.a.w - 2.0 * ROW_PAD) * width);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 17.0, w, 34.0);
        let from = self.ui.out.spots.len();
        self.ui.segments(r, items);
        // Whoever cannot see the row hears which one it is.
        self.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = title.into());
    }
    /// A choice among many, which opens as a menu under the pointer.
    fn select(&mut self, title: &str, sub: &str, label: &str, widest: f32, menu: Menu) {
        if let Some(idx) = &mut self.index {
            idx.tags = if matches!(menu, Menu::NoticeSounds) {
                NoticeSound::ALL.iter().map(|s| s.label()).chain(["diode"]).collect::<Vec<_>>().join(" ")
            } else if matches!(menu, Menu::Currency) {
                CURRENCIES.join(" ")
            } else { label.to_owned() };
        }
        let w = (widest + 52.0).min((self.a.w - 2.0 * ROW_PAD) * 0.5);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 16.0, w, 32.0);
        self.ui.p.icon(g::DOWN, rect(r.right() - 30.0, r.y, 20.0, r.h), 12.0, self.ui.c.dim);
        self.ui.button(r.inset(0.0, 0.0), None, label, Kind::Normal, Act::Open(What::Menu(menu))).detail = title.into();
    }
    fn button(&mut self, title: &str, sub: &str, label: &str, act: Act) {
        if let Some(idx)=&mut self.index {idx.tags=label.to_owned();}
        let w = self.ui.p.measure(label, 13.0, 600) + 32.0;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.button(rect(q.right() - w, q.cy() - 16.0, w, 32.0), None, label, Kind::Normal, act).detail =
                [title, sub].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
        }
    }
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str) {
        let w = (self.a.w - 2.0 * ROW_PAD) * 0.36;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.field(rect(q.right() - w, q.cy() - 17.0, w, 34.0), f, hint, None, 13.0);
            if let Some(s) = self.ui.out.spots.last_mut() {
                s.detail = title.into();
            }
        }
    }
    fn note(&mut self, s: &str) {
        let w = self.a.w - 8.0;
        let h = self.ui.p.shared().measure(s, 12.5, 400, Some(w)).1;
        let r = self.a.cut_top(h + 12.0);
        if !self.dry {
            self.ui.para(s, rect(r.x + 4.0, r.y + 4.0, w, h), 12.5, self.ui.c.dim);
        }
    }
}

macro_rules! picks {
    ($cur:expr, $a:ident . $b:ident; $($label:expr => $val:expr),+ $(,)?) => {
        &[$(($label, $cur == $val, Rc::new(|c: &mut Config| c.$a.$b = $val) as Change)),+]
    };
}

pub fn island_name(i: Island) -> &'static str {
    match i {
        Island::Status | Island::Controls(_) => tr("Clock and status"),
        Island::Tray => tr("Tray icons"),
        Island::Pill => tr("Pill"),
        Island::Apps => tr("Apps"),
        Island::Memory => tr("Memory"),
        Island::Cpu => tr("Processor"),
        Island::Disk => tr("Disks"),
        Island::Network => tr("Network"),
        Island::Ai => tr("AI limits"),
        Island::Github => "GitHub",
        Island::ScreenTime => tr("Screen time"),
        Island::Wallpaper => tr("Wallpaper"),
        Island::ShowDesktop => tr("Show desktop"),
    }
}

mod tools;
mod extras;
fn rows(l: &mut List, p: Page) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    match p {
        Page::General => {
            l.section(tr("Basics"));
            l.button(tr("See what is new"),"",crate::extras::VERSION,crate::extras::act(crate::extras::Command::ShowNew));
            let all = lunet_core::i18n::locales();
            let label = lunet_core::i18n::find(&cfg.general.language).map_or(tr("Auto"), |l| l.name());
            let widest = all.iter().map(|l| l.name()).chain([tr("Auto")]).map(|n| l.ui.p.measure(n, 13.0, 600)).fold(0.0, f32::max);
            l.select(tr("Language"), "", label, widest, Menu::Language);
            l.field(tr("What to call you"), "", Field::Name, st.user.split(' ').next().unwrap_or(""));
            l.section("Windows");
            use crate::install::startup::Startup;
            let labels = [tr("Off"), tr("Normal"), tr("Immediate")];
            let hint = tr("When you sign in to Windows");
            l.choose(tr("Start with Windows"), hint, &[Startup::Off, Startup::Normal, Startup::Immediate]
                .into_iter().zip(labels).map(|(mode, label)| (label.into(), st.autostart == mode, Act::Autostart(mode))).collect::<Vec<_>>());
            l.toggle(tr("Replace the taskbar"), tr("The Windows taskbar hides while this runs"), cfg.general.replace_taskbar, |c| c.general.replace_taskbar ^= true);
            l.toggle(tr("Step aside for games"), tr("Hides the bar in full-screen games. Win and Alt+Tab follow your shortcut settings"), cfg.games.step_aside, |c| c.games.step_aside ^= true);
            use crate::profiles::Task;
            l.section(tr("Settings backup"));
            tools::export_controls(l);
            l.button(tr("Export settings"), "", tr("Export"), Act::TransferSettings(Task::Export));
            l.button(tr("Import settings"), tr("Save current settings before applying a file"), tr("Import"), Act::TransferSettings(Task::Import));
            if st.transfer.can_restore {
                l.button(tr("Previous settings"), "", tr("Undo import"), Act::TransferSettings(Task::Restore));
            }
            if st.transfer.busy { l.note(tr("Working…")); }
            else if let Some(msg) = st.transfer.status { l.note(tr(msg)); }
            if !st.on(lunet_core::tools::Feature::Transfer){l.note(tr("Includes app paths and layout. Accounts, secrets and clipboard history stay on this PC."));}
        }
        Page::Look => {
            l.section(tr("Taskbar"));
            l.pick(tr("Size"), "", picks!(cfg.general.size, general.size; tr("Mini") => Size::Tiny, tr("Small") => Size::Small, tr("Standard") => Size::Normal, tr("Large") => Size::Large, tr("Max.") => Size::Larger));
            l.toggle(
                tr("Full-width bar"),
                tr("Turn off to split the bar into floating groups"),
                cfg.bar.continuous,
                |c| c.bar.continuous ^= true,
            );
            if !cfg.bar.continuous {
                let rules = &cfg.bar.fill_apps;
                let enabled = cfg.bar.island_fill;
                l.section(tr("Space under floating bars"));
                l.pick(tr("Reserve space"), "", &[
                    (tr("Off"), !enabled, Rc::new(|c| c.bar.island_fill = false)),
                    (tr("All apps"), enabled && !rules.only, Rc::new(|c| {
                        c.bar.island_fill = true;
                        c.bar.fill_apps.only = false;
                        c.bar.fill_apps.exceptions.clear();
                    })),
                    (tr("Selected"), enabled && rules.only, Rc::new(|c| {
                        c.bar.island_fill = true;
                        c.bar.fill_apps.only = true;
                    })),
                ]);
                if enabled {
                    if cfg.bar.hide != Hide::Never || !cfg.general.replace_taskbar {
                        l.note(tr("Requires taskbar replacement with auto-hide off."));
                    } else {
                        l.note(tr("Maximised windows stop above the bar. The desktop stays clear."));
                    }
                    if rules.only || !rules.exceptions.is_empty() {
                        l.section(if rules.only { tr("Choose apps") } else { tr("Exceptions") });
                        l.note(tr("You can also right-click the bar or an app icon to change this."));
                        if rules.only {
                            l.button(tr("Add an app"), ".exe", tr("Choose file"), Act::ChooseSpaceApp);
                        }
                        for (key, name) in st.space_choices() {
                            let on = rules.includes(&key);
                            if !rules.only && on { continue; }
                            let k = key.clone();
                            l.switch(&name, &key, on, Act::Set(Rc::new(move |c| c.bar.set_app_space(&k, !on))));
                        }
                    }
                }
                l.section(tr("Appearance"));
            }
            l.toggle("Obsidian", tr("Adaptive background and colourful AI meter"), cfg.bar.obsidian, |c| {
                c.bar.obsidian ^= true
            });
            l.pick(
                tr("Icon spacing"),
                tr("Auto uses the available space"),
                picks!(cfg.bar.app_spacing, bar.app_spacing; tr("Auto") => AppSpacing::Auto, (tr("Roomy")) => AppSpacing::Roomy, (tr("Compact")) => AppSpacing::Compact),
            );
            if let Some(q) = l.row(tr("App icon size"), "", 250.0) {
                let size = cfg.bar.icon_size;
                let slider = rect(q.right() - 198.0, q.cy() - 14.0, 132.0, 28.0);
                let range = Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN;
                l.ui.slider(slider, (size - Bar::ICON_SIZE_MIN) / range, None, tr("App icon size"), Slide::IconSize);
                let color = l.ui.c.text;
                l.ui.right(&format!("{} px", size as u32), rect(q.right() - 58.0, q.y, 58.0, q.h), 12.5, 400, color);
            }
            l.button(tr("Bar background"), tr("Colours, blur and TranslucentTB profiles"), tr("Configure"), Act::Open(What::Settings(Page::Background)));
            l.section(tr("Glass"));
            l.pick(tr("Theme"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Windows") => Theme::Auto));
            l.pick(
                tr("Background"),
                tr("Live blurs what is behind; wallpaper costs less"),
                picks!(cfg.look.glass, look.glass; tr("Live") => Glass::Live, tr("Wallpaper") => Glass::Wallpaper, tr("Solid") => Glass::Solid),
            );
            if let Some(q) = l.row(tr("Tint"), tr("How strongly the glass is coloured"), 230.0) {
                let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                l.ui.slider(r, (cfg.look.tint - 0.3) / 0.65, None, tr("Tint"), Slide::Tint);
            }
            accent(l);
            l.section(tr("Text"));
            l.field(tr("Typeface"), tr("Name of an installed font; empty for the system one"), Field::Font, "Segoe UI");
            l.section(tr("Motion"));
            l.toggle(tr("Animate icons when opening windows"), tr("Applies to apps, the Codex meter and album art"), cfg.look.animate_windows, |c| c.look.animate_windows ^= true);
            l.pick(tr("Character"), "", picks!(cfg.look.style, look.style; tr("Springy") => MotionStyle::Springy, tr("Calm") => MotionStyle::Calm));
            l.pick(tr("Speed"), "", picks!(cfg.look.speed, look.speed; tr("Relaxed") => MotionSpeed::Relaxed, tr("Normal") => MotionSpeed::Normal, tr("Snappy") => MotionSpeed::Snappy));
            if !st.look.animations {
                l.note(tr("Animation effects are switched off in Windows, so everything appears at once here too."));
            }
        }
        Page::Background => {
            l.toggle(tr("Stable blur"), tr("With live wallpapers, the bar uses the current background"), cfg.bar.stable_blur, |c| c.bar.stable_blur ^= true);
            l.section(tr("Background by screen state"));
            for (n, label) in super::menu::scenes().iter().enumerate() {
                let b = cfg.bar.backgrounds[n];
                let name = if b.enabled { super::menu::style_name(b.style) } else { tr("Off") };
                l.button(label, "", name, Act::Open(What::Menu(Menu::SettingsBackdrop(n))));
            }
            l.section(tr("TranslucentTB profiles"));
            l.switch(tr("Temporary preview"), tr("Changes last until you quit. Turn this off to save them."), st.preview_background.is_some(), Act::PreviewBackground);
            l.button(tr("Import appearance"), tr("States, exceptions and window rules from JSON"), tr("Choose file"), Act::ImportBackground);
            if st.previous_background.is_some() {
                l.button(tr("Previous background"), "", tr("Undo import"), Act::UndoBackground);
            }
            l.button(tr("Export appearance"), tr("Save JSON in the Lunet folder"), tr("Export"), Act::ExportBackground);
            l.button(tr("Default appearance"), tr("Clear rules and restore the adaptive background"), tr("Reset"), Act::Set(Rc::new(|c| {
                c.bar.backgrounds = [Strip::default(); 7];
                c.bar.window_rules = WindowRules::default();
            })));
            l.section(tr("Window rules"));
            l.note(tr("Right-click an app icon to exclude its windows from background selection. Set separate colours for active and inactive windows in JSON."));
            for k in &cfg.bar.window_rules.ignored {
                let key = k.clone();
                l.button(&k.value, tr("Exception"), tr("Remove"), Act::Set(Rc::new(move |c| c.bar.window_rules.ignored.retain(|x| *x != key))));
            }
            for rule in &cfg.bar.window_rules.overrides {
                let saved = rule.clone();
                let label = if rule.maximized { tr("Maximised window") } else { tr("Visible window") };
                l.button(&rule.key.value, label, tr("Remove"), Act::Set(Rc::new(move |c| c.bar.window_rules.overrides.retain(|x| *x != saved))));
            }
        }
        Page::Bar => {
            l.section(tr("What is on the bar"));
            l.toggle(tr("Home button"), tr("Show the house when no track or timer is active"), cfg.bar.show_home, |c| c.bar.show_home ^= true);
            l.section(tr("Position"));
            l.pick(tr("Place on the screen"), "", picks!(cfg.bar.edge, bar.edge; tr("Bottom") => Edge::Bottom, tr("Top") => Edge::Top));
            l.toggle(tr("On every screen"), "", cfg.bar.all_screens, |c| c.bar.all_screens ^= true);
            if cfg.bar.all_screens {
                l.pick(
                    tr("Open apps"),
                    tr("On the bar of each screen"),
                    picks!(cfg.bar.apps_on, bar.apps_on; tr("All") => AppsOn::Everywhere, tr("All on main") => AppsOn::MainAndOwn, tr("Only its own") => AppsOn::Own),
                );
            }
            l.section(tr("Bar behaviour"));
            l.toggle(tr("Floating panels"), tr("Open panels without moving the icons on the bar"), cfg.bar.floating_panels, |c| c.bar.floating_panels ^= true);
            l.pick(
                tr("Hide by itself"),
                tr("Touch the screen edge to bring it back"),
                picks!(cfg.bar.hide, bar.hide; tr("Never") => Hide::Never, tr("When in the way") => Hide::Covered, tr("Always") => Hide::Always),
            );
            match cfg.bar.hide {
                Hide::Never if !cfg.bar.continuous => l.note(if cfg.bar.island_fill {
                    tr("Space is reserved under floating groups. Change this in Appearance.")
                } else { tr("Reserve space under floating groups in Appearance.") }),
                Hide::Never => l.toggle(tr("Keep space for the bar"), tr("Maximised windows end above it"), cfg.bar.reserve_space, |c| c.bar.reserve_space ^= true),
                Hide::Covered => l.note(tr("The bar leaves while a window reaches it. The pill still comes out for notifications, codes and the volume.")),
                Hide::Always => l.note(tr("The pill still comes out for notifications, codes and the volume.")),
            }
            l.section(tr("Islands"));
            l.note(tr("Drag islands along the bar to arrange them."));
            for i in Island::ALL.iter().copied().filter(|i| !i.fixed() && *i != Island::Tray) {
                let on = cfg.bar.order.contains(&i);
                l.switch(island_name(i), "", on, Act::Set(Rc::new(move |c| c.bar.toggle_widget(i))));
            }
            if cfg.bar.order.contains(&Island::Disk) {
                l.pick(tr("On the disk island"), "", picks!(cfg.bar.disk, bar.disk; tr("Free space") => DiskShows::Free, tr("Activity") => DiskShows::Activity));
            }
        }
        Page::Tray => {
            l.section("TinyASR");
            l.toggle(tr("Voice typing"), tr("Show TinyASR next to the clock"), cfg.tools.speech_button, |c| c.tools.speech_button ^= true);
            l.button("TinyASR", tr("Local speech recognition"), tr("Open"), Act::Open(What::Deck(crate::views::deck::Deck::Speech)));
            l.section(tr("Apps in the background"));
            l.button(tr("Tray icons"), "", tr("Choose"), Act::Open(What::Quick(Quick::Tray)));
            l.section(tr("Icons by the clock"));
            l.toggle(tr("Microphone"), tr("When an app uses the microphone"), cfg.bar.show_mic, |c| c.bar.show_mic ^= true);
            l.toggle(tr("Camera"), tr("When an app uses the camera"), cfg.bar.show_camera, |c| c.bar.show_camera ^= true);
            l.toggle(tr("Network"), "", cfg.bar.show_network, |c| c.bar.show_network ^= true);
            l.toggle(tr("Sound"), "", cfg.bar.show_sound, |c| c.bar.show_sound ^= true);
            l.toggle("Bluetooth", "", cfg.bar.show_bluetooth, |c| c.bar.show_bluetooth ^= true);
            l.toggle(tr("Notifications"), tr("Highlight the bell for new notifications"), cfg.bar.show_bell, |c| c.bar.show_bell ^= true);
            if st.battery.is_some() {
                if let Some(s) = st.saver {
                    l.section(tr("Battery saving"));
                    l.choose(tr("Turn on at"), "", &super::quick::saver_thresholds(s));
                    if let Some(on) = s.aggressive {
                        l.switch(tr("Extra power saving"), tr("For the current power plan"), on,
                            Act::Saver(s.plan, lunet_platform::power::Saving::Aggressive(!on)));
                    }
                    l.section(tr("Battery icon"));
                }
                l.toggle(tr("Battery"), "", cfg.bar.show_battery, |c| c.bar.show_battery ^= true);
                if cfg.bar.show_battery {
                    l.toggle(tr("Show the percentage next to the icon"), "", cfg.bar.show_charge, |c| c.bar.show_charge ^= true);
                }
            }
        }
        Page::Apps => {
            l.section("AltSnap");
            l.toggle(tr("Move and resize with Alt"), tr("Alt + left drag to move, Alt + right drag to resize"), cfg.tools.altsnap, |c| c.tools.altsnap ^= true);
            if cfg.tools.altsnap {
                use lunet_platform::alt_snap::Status;
                let (note, label) = match st.extra.alt_status {
                    Status::Running => (tr("Buttons, snapping and exceptions"),tr("Open")),
                    Status::External => (tr("Another copy is running"),tr("Open")),
                    Status::Starting => (tr("Starting"),"…"),
                    Status::Off | Status::Exited | Status::Error => (tr("AltSnap is not running"),tr("Retry")),
                };
                l.button("AltSnap 1.68",note,label,crate::tools::action(crate::tools::Action::AltOptions));
            }
            l.section(tr("Apps"));
            l.toggle(tr("Middle-click to close an app"), tr("Closes all its windows instead of opening a new one"), cfg.bar.middle_click_closes, |c| c.bar.middle_click_closes ^= true);
            l.toggle(tr("Progress under icons"), tr("Downloads and copies that apps report to Windows"), cfg.bar.task_progress, |c| c.bar.task_progress ^= true);
            if let Some(mut q) = l.row(tr("Window previews"), "", 276.0) {
                let value = lunet_core::i18n::percent(f32::from(cfg.bar.preview_percent));
                let reset = q.cut_right(64.0).center(64.0, 30.0);
                let slider = q.cut_right(212.0).center(192.0, 28.0);
                l.ui.slider(slider, cfg.bar.preview_slider(), None, tr("Window previews"), Slide::PreviewSize);
                let reset_scale = Act::Set(Rc::new(|c| c.bar.preview_percent = 100));
                let button = l.ui.button(reset, None, &value, Kind::Quiet, reset_scale);
                button.tip = Some(format!("{} · 100%", tr("Reset")));
                button.detail = tr("Reset").into();
            }
            l.toggle(tr("Magnify icons"), "", cfg.bar.magnify, |c| c.bar.magnify ^= true);
            l.toggle(tr("Show names while pointing"), "", cfg.bar.labels, |c| c.bar.labels ^= true);
            for id in &cfg.bar.hidden_apps {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Hidden from the bar"), tr("Show again"), Act::Set(Rc::new(move |c| c.bar.hidden_apps.retain(|x| *x != k))));
            }
        }
        Page::Player => {
            l.section(tr("Position on the bar"));
            l.pick(tr("Player position"), tr("The player and timer move together"), &[
                (tr("Left"), cfg.bar.player_left(), Rc::new(|c| c.bar.move_player(true))),
                (tr("Right"), !cfg.bar.player_left(), Rc::new(|c| c.bar.move_player(false))),
            ]);
            l.section(tr("Controls and appearance"));
            l.toggle(tr("Music"), tr("Controls in window previews"), cfg.home.media, |c| c.home.media ^= true);
            l.toggle(tr("Show equaliser"), tr("Animated bars beside the track title"), cfg.bar.equalizer, |c| c.bar.equalizer ^= true);
            l.section(tr("Lights in time with music"));
            l.pick(tr("Bar effect"), "", picks!(cfg.bar.music_effect, bar.music_effect;
                tr("Off") => MusicEffect::Off, tr("Glow") => MusicEffect::Glow, tr("Pulse") => MusicEffect::Pulse, tr("Wave") => MusicEffect::Flow));
            if cfg.bar.music_effect != MusicEffect::Off {
                l.pick(tr("Intensity"), "", picks!(cfg.bar.music_intensity, bar.music_intensity;
                    tr("Soft") => MusicIntensity::Soft, tr("Medium") => MusicIntensity::Normal, tr("Strong") => MusicIntensity::Strong));
                l.note(if !st.look.animations {
                    tr("Turn on Windows animations to see the effect.")
                } else { match cfg.bar.music_effect {
                    MusicEffect::Glow => tr("Soft highlights follow the bass, mids and treble."),
                    MusicEffect::Pulse => tr("Each bass beat sends light out from the centre of the bar."),
                    _ => tr("The wave moves faster during loud or rhythmic passages."),
                }});
            }
            l.toggle(tr("Colour from the album cover"), "", cfg.look.album_colour, |c| c.look.album_colour ^= true);
            l.toggle(tr("Scroll long titles"), "", cfg.look.marquee, |c| c.look.marquee ^= true);
        }
        Page::Home => {
            l.section(tr("Date and time"));
            l.toggle(tr("Show date"), tr("Turn off to show only the time on the bar"), cfg.general.show_date, |c| c.general.show_date ^= true);
            l.pick(tr("Clock"), "", picks!(cfg.general.clock, general.clock; tr("Automatic") => Clock::Auto, tr("24 h") => Clock::H24, tr("12 h") => Clock::H12));
            l.toggle(tr("Week starts on Monday"), "", cfg.general.week_starts_monday, |c| c.general.week_starts_monday ^= true);
            l.section(tr("When you click the clock"));
            l.toggle(tr("Timer and focus"), "", cfg.home.timer, |c| c.home.timer ^= true);
            l.toggle(tr("Stash"), tr("Remembers what you copied"), cfg.home.stash, |c| c.home.stash ^= true);
            l.toggle(tr("To do"), "", cfg.home.todo, |c| c.home.todo ^= true);
            l.toggle(tr("Notifications"), "", cfg.home.notifications, |c| c.home.notifications ^= true);
            l.toggle(tr("Calendar"), "", cfg.home.calendar, |c| c.home.calendar ^= true);
            l.section(tr("Menu height"));
            l.pick(tr("Clipboard"), "Win + V", picks!(cfg.home.clips_height, home.clips_height; "320" => 320, "440" => 440, "560" => 560, "680" => 680));
            l.pick(tr("Lists"), tr("Clipboard, to-dos and notifications"), picks!(cfg.home.list_height, home.list_height; "128" => 128, "186" => 186, "244" => 244, "302" => 302));
            l.section(tr("Focus"));
            l.pick(tr("Length"), "", picks!(cfg.home.focus_minutes, home.focus_minutes; "15" => 15, "25" => 25, "45" => 45, "60" => 60, "90" => 90));
            l.section(tr("Calendars"));
            for (i, u) in cfg.feeds.calendars.iter().enumerate() {
                l.button(
                    &short_url(u),
                    tr("Refreshes every half hour"),
                    tr("Remove"),
                    Act::Set(Rc::new(move |c| {
                        if i < c.feeds.calendars.len() {
                            c.feeds.calendars.remove(i);
                        }
                    })),
                );
            }
            l.field(tr("Add a calendar"), tr("Private .ics address from Google, Outlook or Apple"), Field::Calendar, "https://…");
        }
        Page::Search => {
            l.section(tr("Start"));
            l.pick(tr("Menu height"), "", picks!(cfg.home.start_height, home.start_height; tr("Auto") => 0, "520" => 520, "620" => 620, "760" => 760));
            l.toggle(tr("Recent files"),tr("Show in Start"),cfg.search.show_recent_files,|c| c.search.show_recent_files ^= true);
            l.pick(tr("App folders"), "", picks!(cfg.search.folder_style, search.folder_style; tr("Icons") => 0, tr("List") => 1, tr("Tiles") => 2));
            l.toggle(tr("Show all apps"), tr("Without them only the pinned ones; search still finds everything"), cfg.search.all_apps, |c| c.search.all_apps ^= true);
            l.section(tr("Search"));
            l.pick(
                tr("Search the web with"),
                "",
                picks!(cfg.search.engine, search.engine; "Google" => Engine::Google, "DuckDuckGo" => Engine::DuckDuckGo, "Bing" => Engine::Bing, "Brave" => Engine::Brave),
            );
            l.toggle(tr("Find files"), tr("Uses the index Windows already keeps"), cfg.search.files, |c| c.search.files ^= true);
            l.section(tr("Good to know"));
            l.note(tr("Type a sum to calculate it, “timer 10” to start a timer, “yt”, “gh”, “wiki” or “maps” and a few words to search there."));
        }
        Page::Alerts => {
            l.section(tr("Bar notifications"));
            l.pick(tr("App badges"), tr("Notifications in Lunet"), picks!(cfg.alerts.badges, alerts.badges;
                tr("Off") => AppBadges::Off, tr("Dot") => AppBadges::Dot, tr("Count") => AppBadges::Count));
            if !cfg.reads_notifications() && cfg.alerts.badges != AppBadges::Off {
                l.note(tr("Enable the notification list or bar notifications to see badges."));
            }
            l.toggle(tr("Show on the bar"), tr("New notifications appear to the right of the clock"), cfg.alerts.in_pill, |c| c.alerts.in_pill ^= true);
            l.toggle(tr("List in the calendar"), tr("Notifications tab next to the date"), cfg.home.notifications, |c| c.home.notifications ^= true);
            let widest = NoticeSound::ALL.iter().map(|s| l.ui.p.measure(s.label(),13.,600)).fold(90.,f32::max);
            l.select(tr("Notification sound"), tr("Click a name to listen"), cfg.alerts.sound.label(), widest, Menu::NoticeSounds);
            l.toggle(tr("Do not disturb in Lunet"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
            l.section("Windows");
            l.switch(tr("Hide Windows banners on the right"),
                if st.windows_banners_hidden { tr("Turn off to restore previous banner settings") }
                else { tr("For all apps in this account, even after you quit Lunet") },
                st.windows_banners_hidden, Act::ToggleWindowsBanners);
            l.toggle(tr("Keep in Windows Notification Centre"), tr("Also keep notifications in Windows"), !cfg.alerts.move_to_lunet, |c| {
                c.alerts.move_to_lunet ^= true;
                if c.alerts.move_to_lunet {
                    c.home.notifications = true;
                    c.alerts.in_pill = true;
                }
            });
            if cfg.alerts.move_to_lunet {
                l.note(tr("Moved notifications stay until you quit Lunet. Enable both the list and bar notifications."));
            }
            l.button(tr("Windows notification settings"), tr("App permissions and exceptions"), tr("Open"), Act::Url("ms-settings:notifications".into()));
            l.section(tr("Display in Lunet"));
            l.pick(tr("For how long"), "", picks!(cfg.alerts.seconds, alerts.seconds; tr("4 s") => 4, tr("6 s") => 6, tr("10 s") => 10, tr("20 s") => 20));
            l.toggle(tr("Offer login codes"), tr("Click the code by the clock to copy it"), cfg.alerts.codes, |c| c.alerts.codes ^= true);
            l.toggle(tr("Screenshots"), tr("They wait in the pill for a moment, to be dragged where you need them"), cfg.alerts.shots, |c| c.alerts.shots ^= true);
            l.section("T3 Code");
            l.pick(
                tr("Agents"),
                if st.found.t3.is_some() { tr("Click a notification to open the chat") } else { tr("T3 Code is not on this computer") },
                picks!(cfg.alerts.agents, alerts.agents; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All),
            );
            l.section(tr("From other programs"));
            for id in &cfg.alerts.muted {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Muted"), tr("Unmute"), Act::Set(Rc::new(move |c| c.alerts.muted.retain(|x| *x != k))));
            }
            if st.notes_denied {
                l.button(tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"), tr("Open settings"), Act::Url("ms-settings:privacy-notifications".into()));
            }
        }
        Page::Keys => {
            l.section(tr("Taken over from Windows"));
            l.toggle(tr("Windows key"), tr("Start, Win+1–9, Win+A, Win+N, Win+B, Win+S"), cfg.general.win_key, |c| c.general.win_key ^= true);
            l.toggle("Alt+Tab", tr("Live window switcher; type to filter, Del closes"), cfg.general.alt_tab, |c| c.general.alt_tab ^= true);
            l.toggle(tr("Volume keys"), tr("The pill shows the volume instead of the Windows bubble"), cfg.general.media_keys, |c| c.general.media_keys ^= true);
            l.toggle(
                "Win+V",
                if cfg.feeds.clipboard { tr("What you copied, with pictures and a search") } else { tr("Needs “Remember what I copy”, under Privacy") },
                cfg.general.clips_key,
                |c| c.general.clips_key ^= true,
            );
            l.section(tr("All shortcuts"));
            for (k, t) in [
                ("Win", tr("Start and search")),
                ("Win + 1…9", tr("Open or switch to an app on the bar")),
                ("Win + Shift + 1…9", tr("New window of that app")),
                ("Win + A", tr("Quick settings")),
                ("Win + N", tr("Notifications")),
                ("Win + B", tr("Apps in the background")),
                ("Win + V", tr("What you copied")),
                ("Win + Ctrl + V", tr("Sound")),
                ("Alt + Tab", tr("Switch windows")),
                ("Ctrl + ↵", tr("Open a result as administrator")),
                ("Esc", tr("Close")),
            ] {
                if let Some(idx)=&mut l.index {idx.tags=k.into();}
                if let Some(q) = l.row(t, "", 190.0) {
                    let w = l.ui.p.measure(k, 12.5, 600) + 20.0;
                    let r = rect(q.right() - w, q.cy() - 13.0, w, 26.0);
                    l.ui.p.fill(r, 8.0, l.ui.c.track);
                    l.ui.center(k, r, 12.5, 600, l.ui.c.dim);
                }
            }
            l.note(tr("While a window that runs as administrator is in front, Windows keeps these keys to itself."));
        }
        Page::Ai => {
            l.section(tr("Codex limit colour"));
            let current = super::bar::codex_color(st);
            if let Some(q) = l.row(tr("Accent"), tr("Ring, percentage and progress bar"), 306.0) {
                let colors = ["#ff8528","#ffca48","#64de88","#38dfc4","#52ceff","#779bff","#b392ff","#f585c5","#ff6e70","#ffffff"];
                for (n, hex) in colors.into_iter().enumerate() {
                    let color = lunet_core::color::Color::parse(hex).unwrap();
                    let r = rect(q.right()-302.0+30.0*n as f32,q.cy()-14.0,28.0,28.0);
                    let selected = current.hex() == hex;
                    l.ui.p.circle(r.cx(),r.cy(),10.0,color);
                    if selected { l.ui.p.ring(r.cx(),r.cy(),12.7,1.6,1.0,l.ui.c.text,l.ui.c.text); }
                    let spot = l.ui.spot(r,hex,14.0,Act::CodexColor(hex.into()));
                    spot.role = Role::Radio(selected);
                    spot.tip = Some(hex.into());
                }
            }
            l.field(tr("Custom colour"), tr("Enter six hex digits and press Enter"), Field::CodexColor, &current.hex());
            l.section(tr("Where the numbers come from"));
            match st.found.t3 {
                Some(n) => {
                    let sub = format!("{} {}", tr("Found:"), plural(n as u64, "account with limits", "accounts with limits"));
                    l.toggle("T3 Code", &sub, cfg.ai.t3, |c| c.ai.t3 ^= true)
                }
                None => {
                    l.row("T3 Code", tr("Not on this PC. It knows the limits of all accounts you use in it"), 0.0);
                }
            }
            let (now, sub) = match (cfg.ai.claude, st.claude_ready, st.found.claude) {
                (true, true, _) => (Claude::Code, tr("Connected: limits update while you use it")),
                (true, _, true) => (Claude::App, tr("Claude Code also tells when limits start over")),
                (true, _, false) if st.found.claude_sessions => (Claude::App, "CodeBurn · Claude Code"),
                (false, _, _) => (Claude::Off, tr("Nothing is read")),
                _ => (Claude::Off, tr("Reads your limits from Claude Code, never your account")),
            };
            let mut ways = vec![(tr("Off"), Claude::Off), (tr("App"), Claude::App), ("Claude Code", Claude::Code)];
            // Local CodeBurn history also works without installing a status line.
            if !st.found.claude && st.found.claude_sessions { ways[1].0 = "CodeBurn"; }
            ways.retain(|w| w.1 != Claude::App || st.found.claude || st.found.claude_sessions);
            l.choose("Claude", sub, &ways.into_iter().map(|(n, c)| (n.to_string(), now == c, Act::Claude(c))).collect::<Vec<_>>());
            l.toggle(tr("Show limits on hover"),
                if cfg.ai.open_on_hover { tr("One click opens or minimises Codex") }
                else { tr("Click for limits, double-click to open Codex") },
                cfg.ai.open_on_hover, |c| c.ai.open_on_hover ^= true);
            l.toggle("Codex", tr("Read limits from local sessions"), cfg.ai.codex, |c| c.ai.codex ^= true);
            if cfg.ai.codex {
                l.toggle(tr("Codex background activity"), tr("Show activity below the meter and task count in the panel"), cfg.ai.codex_activity, |c| c.ai.codex_activity ^= true);
                l.toggle(tr("Refresh limits through Codex"), tr("Ask the installed Codex app when data is out of date"), cfg.ai.codex_live, |c| c.ai.codex_live ^= true);
            }
            for (i, s) in cfg.ai.sources.iter().enumerate() {
                let name = if s.starts_with("https://") { short_url(s) } else { lunet_platform::util::file_stem(s) };
                let sub = match st.found.own.get(i) {
                    Some(0) => tr("No limits in there").to_string(),
                    Some(n) => plural(*n as u64, "account with limits", "accounts with limits"),
                    None => String::new(),
                };
                let gone = s.clone();
                l.button(&name, &sub, tr("Remove"), Act::Set(Rc::new(move |c| c.ai.sources.retain(|x| *x != gone))));
            }
            l.field(tr("Something else"), tr("A JSON file or an https:// address"), Field::Limits, "C:\\…\\limits.json");
            l.button(tr("Example of such a file"), tr("Any program or script can write one"), tr("Copy"), Act::Copy(EXAMPLE.into()));
            if !st.accounts.is_empty() {
                l.section(tr("Accounts"));
                for (p, seat) in st.accounts.iter().zip(seats(&cfg.ai, &st.accounts)) {
                    let used = p.main(cfg.ai.number, utc(st)).map_or(String::new(), |w| limit(&cfg.ai, w.used));
                    let sub = if p.maker == p.name { used } else { format!("{}, {used}", p.maker) };
                    let to = |s: Seat| -> Change {
                        let id = p.id.clone();
                        Rc::new(move |c: &mut Config| {
                            c.ai.accounts.insert(id.clone(), s);
                        })
                    };
                    l.pick(&p.name, &sub, &[(tr("On the bar"), Seat::Bar), (tr("In the panel"), Seat::Panel), (tr("Hidden"), Seat::Hidden)].map(|(n, s)| (n, seat == s, to(s))));
                }
            }
            l.section(tr("On the bar"));
            l.pick(
                tr("How much to show"),
                tr("A click always shows everything"),
                picks!(cfg.ai.detail, ai.detail; tr("Only rings") => Detail::Rings, tr("Numbers") => Detail::Numbers, tr("Names too") => Detail::Names),
            );
            l.pick(tr("Numbers and rings show"), "", picks!(cfg.ai.count, ai.count; tr("What is left") => Count::Left, tr("What is used") => Count::Used));
            l.pick(tr("Which limit"), "", picks!(cfg.ai.number, ai.number; tr("The most used") => Number::Fullest, tr("Session") => Number::Session, tr("Week") => Number::Week));
            l.select(tr("Conversion currency"), "", &cfg.ai.currency, 58., Menu::Currency);
            let on = cfg.bar.order.contains(&Island::Ai);
            l.switch(tr("Show this island"), "", on, Act::Set(Rc::new(|c| c.bar.toggle_widget(Island::Ai))));
            if on {
                let left = cfg.bar.widget_left(Island::Ai);
                l.pick(tr("Widget position"), tr("Relative to app icons"), &[
                    (tr("Left"), left, Rc::new(|c| c.bar.place_widget(Island::Ai, true, 0))),
                    (tr("Right"), !left, Rc::new(|c| c.bar.place_widget(Island::Ai, false, 0))),
                ]);
            }
            l.section(tr("Notifications"));
            l.toggle(tr("Tell me about my limits"), tr("When one is nearly used up, and when it is back"), cfg.ai.warn, |c| c.ai.warn ^= true);
        }
        Page::Feeds => {
            l.section(tr("Weather"));
            match &cfg.weather.town {
                Some(t) => l.button(&t.name, &t.region, tr("Remove"), Act::Set(Rc::new(|c| c.weather.town = None))),
                None => {
                    l.field(tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), Field::Town, tr("Search for a town"));
                    for t in st.towns.iter().take(6) {
                        l.button(&t.name, &t.region, tr("Choose"), Act::Town(t.clone()));
                    }
                }
            }
            l.pick(tr("Units"), "", picks!(cfg.weather.units, weather.units; "°C" => Units::Celsius, "°F" => Units::Fahrenheit));
            tools::controls(l,p);
            l.section(tr("Accounts"));
            l.field("GitHub", tr("Shows public contributions of this user"), Field::Github, tr("User name"));
        }
        Page::Privacy => {
            l.section(tr("What stays here"));
            l.note(tr("There is no account and no tracking. Notes, clipboard and screen time live in one folder on this PC and are never sent anywhere."));
            l.note(tr("Lunet forgets unpinned login codes on exit. Notifications are read only for the calendar, alerts by the clock and login codes."));
            l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
            l.section(tr("What goes online"));
            l.note(tr("Version checks contact Lunet. Weather, calendars and GitHub activity are optional. Web searches open in your browser."));
            l.button(tr("Your data"), "", tr("Open folder"), Act::Url(lunet_platform::util::data_dir().to_string_lossy().into_owned()));
        }
        Page::About => {
            l.section(tr("Lunet updates"));
            let u = &st.update;
            let title = format!("{} {}", tr("Version"), Version::own());
            let last = || u.looked.map_or(String::new(), |t| tr("looked at {}").replace("{}", &st.clock(minutes(t))));
            match (&u.stage, u.newer()) {
                (Stage::Fetching(_) | Stage::Ready, _) => drop(l.row(&title, tr("Fetching the new version"), 0.0)),
                (Stage::Failed(e), _) => l.button(&title, e, tr("Look again"), Act::LookForUpdate),
                (_, Some(r)) => l.button(&title, &tr("Lunet {} is here").replace("{}", &r.version.to_string()), tr("View"), Act::Open(What::Update)),
                (Stage::Looking, _) => drop(l.row(&title, tr("Looking for a new version…"), 0.0)),
                (Stage::Rest, None) if u.looked.is_some() => l.button(&title, &format!("{} · {}", tr("This is the newest version"), last()), tr("Look again"), Act::LookForUpdate),
                (Stage::Rest, None) => l.button(&title, "", tr("Look for a new one"), Act::LookForUpdate),
            }
            l.toggle(tr("Notify me of updates"), tr("Check hourly. Install only after confirmation."), cfg.general.updates, |c| c.general.updates ^= true);
            l.section(tr("About"));
            l.note(tr("Free software under the GPL 3.0 licence. An independent project, not connected with Microsoft."));
            l.button(tr("Quit"), tr("The Windows taskbar comes back at once"), tr("Quit"), Act::Quit);
        }
    }
    if p!=Page::Feeds{tools::controls(l,p);}
    extras::controls(l,p);
}

/// Limits from anywhere, in the format of `usage::own`.
const EXAMPLE: &str = r#"{"name": "Budget", "windows": [{"label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200}]}"#;

fn accent(l: &mut List) {
    let st = l.ui.st;
    let cur = st.cfg.look.accent.clone();
    let Some(q) = l.row(tr("Accent"), tr("Automatic follows the wallpaper"), 321.0) else { return };
    let c = l.ui.c;
    let choices = ["", "windows", "#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf"];
    let mut x = q.right();
    for hex in choices.iter().rev() {
        let r = rect(x - 28.0, q.cy() - 13.0, 26.0, 26.0);
        x -= 31.0;
        let letter = match *hex {
            "" => "A",
            "windows" => "W",
            _ => "",
        };
        let own = st.look.accent.filter(|_| *hex == "windows").map(|c| lunet_core::color::readable(lunet_core::color::rgb(c)));
        let col = own.or(lunet_core::color::Color::parse(hex)).unwrap_or(st.accent);
        l.ui.p.circle(r.cx(), r.cy(), 10.0, col);
        if !letter.is_empty() {
            l.ui.center(letter, r, 11.0, 600, lunet_core::color::rgb(0x101014));
        }
        if *hex == cur {
            l.ui.p.ring(r.cx(), r.cy(), 12.6, 1.8, 1.0, c.text, c.text);
        }
        let v = hex.to_string();
        let name = match *hex {
            "" => tr("Automatic"),
            "windows" => tr("As in Windows"),
            _ => hex,
        };
        l.ui.spot(r, name, 13.0, Act::Set(Rc::new(move |c| c.look.accent = v.clone()))).role = Role::Radio(*hex == cur);
    }
}

fn short_url(u: &str) -> String {
    let host = u.split("//").nth(1).unwrap_or(u).split('/').next().unwrap_or(u);
    format!("{host}/…")
}
