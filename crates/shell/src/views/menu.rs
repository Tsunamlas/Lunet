//! Right-click menus.
use crate::search;
use crate::state::*;
use crate::ui::*;
use lunet_compose::painter::Shared;
use lunet_core::i18n::tr;
use lunet_core::rect;
use lunet_core::removal::{self, Remove};
use lunet_core::stash::StashKind;

struct Item {
    glyph: char,
    label: String,
    act: Act,
    bad: bool,
}
const ROW: f32 = 34.0;
const GAP: f32 = 9.0;
const CURRENCY_COLUMNS: usize = 6;

// A separator is not clickable. Keep the visual highlight on a neighbour
// while crossing it, so the spring retains its origin across groups.
fn separator(a: lunet_core::Rect, b: lunet_core::Rect, x: f32, y: f32) -> Option<usize> {
    let gap = b.y - a.bottom();
    if (gap-GAP).abs() > 0.1 || (a.w-b.w).abs() > 0.1 || (a.x-b.x).abs() > 0.1
        || x < a.x || x >= a.right() || y < a.bottom() || y >= b.y { return None; }
    Some(usize::from(y >= a.bottom() + gap * 0.5))
}

pub fn separator_hover(spots: &[Spot], x: f32, y: f32) -> Option<crate::surface::Place> {
    spots.windows(2).enumerate().find_map(|(i, p)| {
        let offset = separator(p[0].r,p[1].r,x,y)?;
        Some(crate::surface::Place::Chrome(i+offset))
    })
}

#[test]
fn highlights_cross_menu_groups_without_clicking_the_separator() {
    let a = rect(7., 41., 320., ROW);
    let b = a.offset(0.,ROW+GAP);
    for y in 0..GAP as i32 {
        assert!(separator(a,b,18.,a.bottom()+y as f32).is_some());
    }
    assert_eq!(separator(a,b,5.,a.bottom()+2.),None);
    assert_eq!(separator(a,b,18.,b.y-1.),Some(1));
}
/// Marks a line that only says something.
const QUESTION: char = ' ';
/// Leaves the place of the icon empty.
const NONE: char = '\0';

/// Names what the uninstaller belongs to, which may be more than the app that was clicked.
pub fn question(st: &State, id: &str) -> String {
    let name = match st.app(id).map(|a| &a.remove) {
        Some(Remove::Entry(e)) => removal::title(&st.app_name(id), e),
        _ => st.app_name(id),
    };
    tr("Uninstall {}?").replace("{}", &name)
}
pub fn scenes() -> [&'static str; 7] { [tr("Desktop"), tr("Visible window"), tr("Maximised window"), tr("Start menu open"), tr("Search"), tr("Task view"), tr("Energy saver")] }
pub fn style_name(s: lunet_core::config::StripStyle) -> &'static str {
    use lunet_core::config::StripStyle::*;
    match s {
        Adaptive => tr("Adaptive"), Opaque => tr("Opaque"), Clear => tr("Transparent"),
        Blur => tr("Blur"), Acrylic => tr("Acrylic"), Accent => tr("Accent"),
    }
}
fn items(st: &State, monitor: isize, m: &Menu) -> Vec<Option<Item>> {
    let i = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: false });
    let space = |app| {
        let (key, name) = st.space_target(monitor, app)?;
        let on = st.cfg.bar.island_fill && st.cfg.bar.fill_apps.includes(&key);
        let label = if on { tr("Release space for {}") } else { tr("Reserve space for {}") }.replace("{}", &name);
        i(if on { g::CHECK } else { g::WINDOW }, &label, Act::Set(std::rc::Rc::new(move |c| {
            c.bar.set_app_space(&key, !on);
        })))
    };
    let bad = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: true });
    match m {
        Menu::Shelf(key)=>{
            use crate::extras::{act,Command,shelf::*};
            let mut v=Vec::new();
            let action=|op|act(Command::ShelfDo(op,key.clone()));
            if st.shelf_on(PREVIEW)&&key.is_some(){v.push(i(g::SEARCH,tr(OPTIONS[PREVIEW]),action(Op::Preview)));}
            if st.shelf_on(PASTE){v.push(i(g::ADD,tr("Paste"),action(Op::Paste)));}
            if !key.as_ref().is_some_and(|s|s.starts_with('\0')) {
                if st.shelf_on(OPS){
                    v.push(i(g::FILE,tr("Copy to folder"),action(Op::Copy)));
                    v.push(i(g::FOLDER,tr("Move to folder"),action(Op::Move)));
                    v.push(i(g::LINK,tr("Create shortcut"),action(Op::Link)));
                }
                if st.shelf_on(ZIP){v.push(i(g::FOLDER,tr(OPTIONS[ZIP]),action(Op::Zip)));}
            } else {v.push(i(g::FILE,tr("Copy"),action(Op::CopyText)));}
            if let Some(path)=key{v.push(i(g::CLOSE,tr("Remove"),act(Command::RemoveShelf(path.clone()))));}
            v
        }
        Menu::App(id) => {
            let t = st.tasks.iter().find(|t| t.id == *id);
            let windows = st.windows_on(id, monitor).len();
            let open = windows > 0;
            let game = id.starts_with("steam:") || id.starts_with(lunet_platform::apps::EPIC);
            let mut v = vec![];
            if let Some(item) = space(Some(id.as_str())) {
                v.extend([Some(item), None]);
            }
            if open && !game {
                v.push(i(g::ADD, tr("New window"), Act::NewWindow(id.clone())));
            } else if !open {
                v.push(i(g::WINDOW, tr("Open"), Act::Launch(id.clone())));
            }
            if !game {
                v.push(i(g::SHIELD, tr("Run as administrator"), Act::Admin(id.clone())));
            }
            v.extend(search::place(st, id).map(|(glyph, label, act)| i(glyph, label, act)));
            if windows > 1 {
                // The way to them without a mouse to hover with.
                v.push(i(g::APPS, tr("All windows"), Act::Windows(id.clone())));
            }
            v.push(None);
            v.push(if t.is_some_and(|t| t.pinned) { i(g::UNPIN, tr("Unpin from the bar"), Act::Unpin(id.clone())) } else { i(g::PIN, tr("Pin to the bar"), Act::Pin(id.clone())) });
            v.push(if st.cfg.bar.icons.contains_key(id) { i(g::RESTART, tr("Original icon"), Act::ResetIcon(id.clone())) } else { i(g::PICTURE, tr("Change icon…"), Act::ChooseIcon(id.clone())) });
            if st.cfg.bar.task_progress || st.on(lunet_core::tools::Feature::Downloads) || st.cfg.tools.progress_hidden.contains(id) {
                let id=id.clone();
                let hidden=st.cfg.tools.progress_hidden.contains(&id);
                v.push(i(g::DOWNLOAD,if hidden {tr("Show download progress")} else {tr("Hide download progress")},Act::Set(std::rc::Rc::new(move |c|{
                    if hidden {c.tools.progress_hidden.remove(&id);} else {c.tools.progress_hidden.insert(id.clone());}
                }))));
            }
            if let Some(exe) = st.windows_on(id,monitor).first().and_then(|w|std::path::Path::new(&w.exe).file_name()) {
                let key = lunet_core::config::WindowKey{kind:"process_name".into(),value:exe.to_string_lossy().into_owned()};
                let ignored = st.cfg.bar.window_rules.ignored.iter().any(|x|x.kind==key.kind && x.value.eq_ignore_ascii_case(&key.value));
                v.push(i(g::BRUSH, if ignored {tr("Include in background rules")} else {tr("Ignore in background rules")}, Act::Set(std::rc::Rc::new(move |c|{
                    let list=&mut c.bar.window_rules.ignored;
                    if ignored {list.retain(|x|x.kind!=key.kind || !x.value.eq_ignore_ascii_case(&key.value));}
                    else {list.push(key.clone());}
                }))));
            }
            v.push(i(g::HIDE, tr("Hide from the bar"), Act::HideApp(id.clone())));
            if open {
                v.push(None);
                v.push(i(g::CLOSE, if windows > 1 { tr("Close all windows") } else { tr("Close") }, Act::CloseApp(id.clone())));
                // Explorer is also the desktop.
                if !id.eq_ignore_ascii_case(lunet_core::tasks::EXPLORER) {
                    v.push(bad(g::STOP, tr("End task"), Act::EndTask(id.clone())));
                }
            }
            v
        }
        Menu::FavoriteTile(id) => vec![
            i(QUESTION,super::start::folder_name(st,*id),Act::None),
            i(g::FOLDER,tr("Open"),Act::OpenFavorite(*id)),
            i(g::EDIT,tr("Rename"),Act::EditFolder(*id)),
            i(g::UNPIN,tr("Remove from favourites"),Act::FavoriteFolder(*id)),
        ],
        Menu::FolderTile(id) => {
            let id = *id;
            let order = super::start::visible_folders(st);
            let mut v = vec![
                i(QUESTION,super::start::folder_name(st,id),Act::None),
                i(g::FOLDER,tr("Open"),Act::StartFolder(id)),
                i(g::EDIT,tr("Rename"),Act::EditFolder(id)),
                if st.cfg.search.favorite_folders.contains(&id) {
                    i(g::UNPIN,tr("Remove from favourites"),Act::FavoriteFolder(id))
                } else { i(g::PIN,tr("Add to favourites"),Act::FavoriteFolder(id)) },
            ];
            if let Some(pos) = order.iter().position(|&n| n==id) {
                if pos>0 { v.push(i(g::LEFT,tr("Move earlier"),Act::MoveTile(id,order[pos-1]))); }
                if pos+1<order.len() { v.push(i(g::RIGHT,tr("Move later"),Act::MoveTile(id,order[pos+1]))); }
            }
            v.push(None);
            v.push(i(g::ADD,tr("New folder"),Act::EditFolder(super::start::folder_count(st))));
            v.push(bad(g::DELETE,tr("Remove tile"),Act::RemoveTile(id)));
            v
        }
        Menu::StartApp(id) => {
            let [run, pins, gone] = search::with_app(st, id);
            let mut v = vec![i(g::WINDOW, tr("Open"), Act::Launch(id.clone()))];
            v.extend(run.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            v.push(None);
            v.extend(pins.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            if !gone.is_empty() {
                v.push(None);
                v.extend(gone.into_iter().map(|(glyph, label, act)| bad(glyph, label, act)));
            }
            v
        }
        Menu::Uninstall(id) => {
            // The question comes first, right under the pointer, so a second click hits nothing.
            let first = Item { glyph: QUESTION, label: question(st, id), act: Act::None, bad: false };
            vec![Some(first), None, bad(g::DELETE, tr("Uninstall"), Act::Uninstall(id.clone())), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::File(path) => {
            vec![i(g::WINDOW, tr("Open"), Act::Url(path.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(path.clone())), i(g::COPY, tr("Copy the path"), Act::Copy(path.clone()))]
        }
        Menu::SettingsBackdrop(_) => vec![], // custom controls below
        Menu::Modes=>{
            use crate::extras::{Command,act,modes};
            let mut v=vec![i(g::LEFT,tr("Mode"),Act::Open(What::Menu(Menu::Bar))),None];
            let current=st.extra.more.scene.index;
            v.push(i(if current.is_none(){g::CHECK}else{NONE},tr("Off"),act(Command::Mode(None))));
            for (n,name) in modes().into_iter().enumerate(){
                v.push(i(if current==Some(n){g::CHECK}else{NONE},name,act(Command::Mode(Some(n)))));
            }
            v
        }
        Menu::Widgets => {
            use lunet_core::config::Island;
            let mut v = vec![i(g::LEFT, tr("Widgets"), Act::Open(What::Menu(Menu::Bar))), None];
            if st.on(lunet_core::tools::Feature::Collapse){
                if let Some((_,open))=super::bar::whole(st,Island::Pill){v.push(i(g::VOLUME[3],tr("Player"),open));}
            }
            for (glyph, widget) in [
                (g::CPU, Island::Cpu), (g::MEMORY, Island::Memory), (g::DISK, Island::Disk),
                (g::NETWORK, Island::Network), (g::BOLT, Island::Ai), (g::CLOCK, Island::ScreenTime),
                (g::CODE, Island::Github), (g::SCREEN, Island::Wallpaper),
            ] {
                v.push(i(glyph, super::settings::island_name(widget), Act::Open(What::Widget(widget))));
            }
            v
        }
        Menu::Codex => {
            let mut rows=vec![i(g::WINDOW,"Codex",super::bar::codex_target(st))];
            let pid=st.wins.iter().find(|w|super::bar::codex_window(st,w)).map(|w|w.pid)
                .or_else(||st.tray.iter().find(|t|t.pin_key.starts_with("app:codex:")).map(lunet_platform::tray::owner_pid));
            if let Some(pid)=pid.filter(|p|*p!=0){
                rows.push(bad(g::STOP,&format!("{} · Codex",tr("End task")),Act::EndProcess(pid)));
            }
            rows
        }
        Menu::Bar => {
            let mut v = vec![];
            use crate::extras::{act,Command};
            if st.extra.more.trial{
                v.push(i(g::WINDOW,tr("Exit trial"),act(Command::Trial(false))));
            }
            for redo in [false,true] {
                if st.extra.more.moves.can(redo) {
                    v.push(i(if redo{g::RIGHT}else{g::LEFT}, if redo{tr("Redo")}else{tr("Undo")},act(Command::Undo(redo))));
                }
            }
            if !st.cfg.bar.continuous {
                if st.on(lunet_core::tools::Feature::UnderBar){
                    v.push(i(g::WINDOW,tr("Click beneath the bar"),act(Command::UnderBar)));
                }
                let action = space(None).or_else(|| i(g::WINDOW, tr("Reserve space"), Act::Open(What::Settings(Page::Look))));
                v.extend([action, None]);
            }
            if st.update.newer().is_some() {
                v.extend([i(g::DOWNLOAD, tr("Update Lunet"), Act::Open(What::Update)), None]);
            }
            v.push(i(g::VOLUME[3], tr("Quick settings"), Act::Open(What::Quick(Quick::Main))));
            if st.on(lunet_core::tools::Feature::Scenes){
                let current=st.extra.more.scene.index.and_then(|i|crate::extras::modes().get(i).copied());
                v.push(i(g::WINDOW,current.unwrap_or(tr("Mode")),Act::Open(What::Menu(Menu::Modes))));
            }
            v.push(i(g::CPU, tr("Widgets"), Act::Open(What::Menu(Menu::Widgets))));
            if st.can_shelve(){v.push(i(g::FOLDER,tr("File shelf"),super::deck::Deck::Shelf.open()));}
            if st.digest_enabled() && st.extra.more.digest.len()>0{v.push(i(g::CLOCK,tr("While you were away"),super::deck::Deck::Digest.open()));}
            v.extend([
                i(g::APPS, tr("What is on the bar"), Act::Open(What::Settings(Page::Bar))),
                None,
                i(g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::General))),
                i(g::SPEED, tr("Task Manager"), Act::Url("taskmgr.exe".into())),
                i(g::RESTART, tr("Restart Explorer"), Act::RestartExplorer),
                None,
                i(g::CLOSE, tr("Quit"), Act::Quit),
            ]);
            v
        }
        Menu::NoticeSounds => {
            use lunet_core::config::NoticeSound;
            let entry = |sound: NoticeSound| i(
                if st.cfg.alerts.sound == sound { g::CHECK } else { NONE },
                sound.label(), Act::NoticeSound(sound)
            );
            let mut entries = vec![entry(NoticeSound::Off), None];
            for &sound in NoticeSound::ALL {
                if sound == NoticeSound::Off { continue; }
                if sound == NoticeSound::Glass { entries.push(None); }
                entries.push(entry(sound));
            }
            entries
        }
        Menu::Currency => lunet_core::config::CURRENCIES.iter().map(|&code| {
            let act = Act::Set(std::rc::Rc::new(move |c| c.ai.currency = code.to_string()));
            i(if st.cfg.ai.currency == code { g::CHECK } else { NONE }, code, act)
        }).collect(),
        Menu::Language => {
            let now = st.cfg.general.language.as_str();
            let line = |code: &str, label: &str| {
                let chosen = code.to_string();
                let act = Act::Set(std::rc::Rc::new(move |c: &mut lunet_core::config::Config| c.general.language = chosen.clone()));
                i(if now == code { g::CHECK } else { NONE }, label, act)
            };
            let mut v = vec![line(lunet_core::i18n::AUTO, tr("Auto"))];
            v.extend(lunet_core::i18n::locales().iter().map(|l| line(l.code, l.name())));
            v
        }
        Menu::Power => vec![
            i(g::LOCK, tr("Lock"), Act::Session(Session::Lock)),
            i(g::MOON, tr("Sleep"), Act::Session(Session::Sleep)),
            i(g::SIGN_OUT, tr("Sign out"), Act::Session(Session::SignOut)),
            None,
            i(g::RESTART, tr("Restart"), Act::Session(Session::Restart)),
            i(g::POWER, tr("Shut down"), Act::Session(Session::ShutDown)),
        ],
        Menu::Tray(pid, key) => {
            let (glyph, label) = if st.cfg.bar.tray_pins.contains(key) { (g::UNPIN, tr("Unpin from the bar")) } else { (g::PIN, tr("Pin to the bar")) };
            let mut rows = vec![i(glyph, label, super::quick::toggle_pin(key.clone()))];
            if let Some(pid) = pid {
                rows.push(bad(g::STOP, tr("End task"), Act::EndProcess(*pid)));
            }
            rows
        }
        Menu::Stash(id) => {
            let Some(x) = st.stash.items.iter().find(|i| i.id == *id) else { return vec![] };
            let mut v = vec![
                i(g::PASTE, tr("Paste"), Act::Paste(*id)),
                i(g::COPY, tr("Copy"), Act::StashCopy(*id)),
                i(if x.pinned { g::UNPIN } else { g::PIN }, if x.pinned { tr("Unpin") } else { tr("Keep") }, Act::StashPin(*id)),
                None,
            ];
            match &x.kind {
                StashKind::Files(f) => {
                    if let Some(f) = f.first() {
                        v.push(i(g::WINDOW, tr("Open"), Act::Url(f.clone())));
                        v.push(i(g::FOLDER, tr("Show in folder"), Act::Reveal(f.clone())));
                    }
                }
                StashKind::Text(_) if x.link().is_some() => v.extend(x.link().map(|l| i(g::GLOBE, tr("Open link"), Act::Url(l.into())))),
                StashKind::Image(p) => {
                    v.extend([i(g::WINDOW, tr("Open"), Act::Url(p.clone())), i(g::EDIT, tr("Draw on it"), Act::Edit(p.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(p.clone()))])
                }
                _ => {}
            }
            if v.last().is_some_and(|l| l.is_some()) {
                v.push(None);
            }
            v.push(bad(g::DELETE, tr("Delete"), Act::StashDelete(*id)));
            v
        }
    }
}

#[test]
fn space_menu_toggles_the_app_under_the_bar_or_the_clicked_icon_only() {
    use lunet_platform::{wins::Win, util::SystemLook};
    let look = SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
    let mut st = State::new(Default::default(), look);
    st.cfg.bar.continuous = true;
    let entries = items(&st, 1, &Menu::Bar);
    assert!(!entries.iter().flatten().any(|i| matches!(i.act, Act::Open(What::Menu(Menu::SettingsBackdrop(_)) | What::Settings(Page::Background)))));
    assert!(entries.iter().flatten().any(|i| matches!(i.act, Act::Open(What::Menu(Menu::Widgets)))));
    st.cfg.bar.continuous = false;
    st.cfg.bar.island_fill = false;
    st.main = 1;
    for (hwnd, app, exe, monitor) in [
        (10, "editor", r"C:\Apps\write.exe", 1),
        (11, "editor", r"c:\apps\Write.exe", 1),
        (12, "terminal", r"C:\Apps\term.exe", 1),
        (13, "pkg!App", r"C:\Store\2\reader.exe", 2),
        (14, "minimized", r"D:\Apps\write.exe", 1),
        (15, "lunet", r"D:\lunet.exe", 1),
    ] {
        st.wins.push(Win { hwnd, title: "document".into(), aumid: app.into(), exe: exe.into(),
            pid: if hwnd == 15 { std::process::id() } else { 1 }, minimized: hwnd == 14, monitor });
        st.owner.insert(hwnd, app.into());
        st.names.insert(app.into(), app.into());
    }
    st.active = 12;
    let click = |st: &mut State, monitor, menu, name, checked| {
        let expected = if checked { tr("Release space for {}") } else { tr("Reserve space for {}") }.replace("{}", name);
        let item = items(st, monitor, &menu).into_iter().flatten().next().unwrap();
        assert_eq!(item.label, expected);
        assert_eq!(item.glyph == g::CHECK, checked);
        let Act::Set(change) = item.act else { panic!("not a settings action") };
        change(&mut st.cfg);
        st.cfg.repair();
    };
    assert_eq!(st.space_choices().len(), 4);
    assert!(st.space_target(3, None).is_none());
    let menu = items(&st, 3, &Menu::Bar);
    assert!(matches!(menu[0].as_ref().unwrap().act, Act::Open(What::Settings(Page::Look))));
    assert!(st.space_target(1, Some("lunet")).is_none());
    click(&mut st, 1, Menu::Bar, "terminal", false);
    assert!(st.cfg.bar.individual_space());
    assert_eq!(st.cfg.bar.fill_apps.selected, [r"C:\Apps\term.exe"]);
    click(&mut st, 1, Menu::App("editor".into()), "editor", false);
    click(&mut st, 2, Menu::Bar, "pkg!App", false);
    assert_eq!(st.cfg.bar.fill_apps.selected.len(), 3);
    assert!(st.cfg.bar.fill_apps.includes("pkg!App"));
    assert!(!st.cfg.bar.fill_apps.includes(r"D:\Apps\write.exe"));
    click(&mut st, 1, Menu::Bar, "terminal", true);
    assert_eq!(st.cfg.bar.fill_apps.selected.len(), 2);
    // Removing one app preserves the others, including closed ones.
    st.wins.retain(|w| w.monitor != 2);
    assert!(st.space_choices().iter().any(|w| w.0 == "pkg!App"));
    st.active = 15;
    click(&mut st, 1, Menu::Bar, "editor", true);
    assert_eq!(st.cfg.bar.fill_apps.selected, ["pkg!App"]);
    st.cfg.bar.fill_apps.only = false;
    click(&mut st, 1, Menu::Bar, "editor", true);
    assert!(st.cfg.bar.fill_apps.includes(r"C:\Apps\term.exe"));
    assert!(!st.cfg.bar.fill_apps.includes(r"C:\Apps\write.exe"));
    click(&mut st, 1, Menu::Bar, "editor", false);
    assert!(st.cfg.bar.reserves_space());
    st.active = 12;
    st.wins.iter_mut().find(|w| w.hwnd == 12).unwrap().aumid = "OpenAI.Codex_test!App".into();
    st.names.insert("terminal".into(), "ChatGPT".into());
    assert_eq!(st.space_target(1, None), Some(("OpenAI.Codex_test!App".into(), "Codex".into())));
    click(&mut st, 1, Menu::Bar, "Codex", true);
    click(&mut st, 1, Menu::Bar, "Codex", false);
    st.cfg.bar.continuous = true;
    assert!(st.space_target(1, None).is_none());
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, m: &Menu) -> (f32, f32) {
    let child = column_size(st,sh,ctx,m);
    if matches!(m, Menu::Widgets|Menu::Modes) {
        let main = column_size(st,sh,ctx,&Menu::Bar);
        let width = main.0 + child.0;
        if width <= ctx.w - 2.0 * crate::layout::MARGIN { return (width, main.1.max(child.1)); }
    }
    child
}
fn row_height(ctx: Ctx, m: &Menu, count:usize) -> f32 {
    if matches!(m, Menu::Bar) {
        // Fit optional commands on small displays, including a two-column submenu.
        ((ctx.h - 96.0 - 14.0 - 4.0 * GAP) / count.max(1) as f32).floor().clamp(21., ROW)
    } else if matches!(m, Menu::NoticeSounds) {
        ((ctx.h - 96.0) / lunet_core::config::NoticeSound::ALL.len() as f32).floor().clamp(21., ROW)
    } else { ROW }
}
pub fn column_size(st: &State, sh: &Shared, ctx: Ctx, m: &Menu) -> (f32, f32) {
    if matches!(m, Menu::Currency) {
        let rows = lunet_core::config::CURRENCIES.len().div_ceil(CURRENCY_COLUMNS);
        return ((ctx.w - 16.).clamp(250., 374.), 16. + rows as f32 * ROW);
    }
    if matches!(m, Menu::SettingsBackdrop(_)) { return (320.0, 498.0); }
    let v = items(st, ctx.monitor, m);
    let w = v.iter().flatten().map(|i| sh.measure(&i.label, 13.0, if i.glyph == QUESTION { 600 } else { 400 }, None).0 - if i.glyph == QUESTION { 28.0 } else { 0.0 });
    let w = w.fold(120.0, f32::max).min(320.0);
    (w.ceil() + if matches!(m, Menu::Bar) { 78.0 } else { 68.0 }, v.iter().map(|i| if i.is_some() { row_height(ctx,m,v.len()) } else { GAP }).sum::<f32>() + 14.0)
}

pub fn draw(ui: &mut Ui, m: &Menu) {
    let c = ui.c;
    let mut area = ui.p.area();
    if matches!(m, Menu::Widgets|Menu::Modes) {
        let main = column_size(ui.st,ui.p.shared(),ui.ctx,&Menu::Bar);
        if area.w > main.0 + 80.0 {
            let left = ui.st.submenu_left;
            let parent = if left { area.cut_right(main.0) } else { area.cut_left(main.0) };
            ui.p.fill(area.inset(3.0,3.0), 10.0, c.text.alpha(0.035));
            ui.p.fill(rect(if left { parent.x } else { area.x }, 8.0, 1.0, area.h-16.0),0.0,c.line);
            column(ui, &Menu::Bar, parent, Some(m));
        }
    }
    match m {
        Menu::Currency => {
            let grid = area.inset(8., 8.);
            let width = grid.w / CURRENCY_COLUMNS as f32;
            for (n, item) in items(ui.st, ui.ctx.monitor, m).into_iter().flatten().enumerate() {
                let r = rect(grid.x + (n % CURRENCY_COLUMNS) as f32 * width, grid.y + (n / CURRENCY_COLUMNS) as f32 * ROW, width, ROW).inset(1., 1.);
                let active = item.glyph == g::CHECK;
                if active { ui.p.fill(r, 7., c.accent.alpha(0.22)); }
                ui.center(&item.label, r, 12.5, if active { 600 } else { 400 }, c.text);
                ui.spot(r, &item.label, 7., item.act).role = Role::Radio(active);
            }
        }
        Menu::SettingsBackdrop(n) => backdrop(ui, area, *n, Act::CloseMenu),
        _ => column(ui, m, area, None),
    }
}

fn backdrop(ui: &mut Ui, area: lunet_core::Rect, n: usize, back: Act) {
    use lunet_core::color::{rgb, Color};
    use lunet_core::config::{Island, StripStyle};
    use std::rc::Rc;

    let c = ui.c;
    let b = ui.st.cfg.bar.backgrounds[n];
    let mut a = area.inset(16., 13.);
    let mut head = a.cut_top(34.);
    ui.icon_button(head.cut_left(30.), g::LEFT, tr("Back"), back);
    head.cut_left(5.);
    let reset = (ui.p.measure(tr("Reset"), 13., 600) + 20.).max(78.);
    ui.start_button(head.cut_right(reset), None, tr("Reset"), Kind::Normal, Act::Set(Rc::new(move |cfg| {
        cfg.bar.backgrounds[n] = Default::default();
    })));
    head.cut_right(5.);
    let title = scenes()[n];
    let size = (13. * (head.w - 1.) / ui.p.measure(title, 13., 600).max(1.)).clamp(11., 13.);
    ui.text(title, head, size, 600, c.text);
    a.cut_top(6.);
    if n > 0 {
        let r = a.cut_top(34.);
        ui.text(tr("Use this mode"), r, 13., 400, c.text);
        ui.toggle(r, 0., 5., b.enabled, tr("Use this mode"), Act::Set(Rc::new(move |cfg| cfg.bar.backgrounds[n].enabled ^= true)));
    } else {
        ui.text(tr("Default taskbar mode"), a.cut_top(34.), 12., 400, c.dim);
    }
    let r = a.cut_top(34.);
    ui.text(tr("Taskbar border"), r, 13., 400, c.text);
    ui.toggle(r, 0., 5., b.border, tr("Taskbar border"), Act::Set(Rc::new(move |cfg| cfg.bar.backgrounds[n].border ^= true)));
    let r = a.cut_top(34.);
    let show = b.peek && ui.st.cfg.bar.order.contains(&Island::ShowDesktop);
    ui.text(tr("Show desktop strip"), r, 13., 400, c.text);
    ui.toggle(r, 0., 5., show, tr("Show desktop strip"), Act::Set(Rc::new(move |cfg| {
        if !cfg.bar.order.contains(&Island::ShowDesktop) {
            cfg.bar.order.push(Island::ShowDesktop);
            for bg in &mut cfg.bar.backgrounds { bg.peek = false; }
        }
        cfg.bar.backgrounds[n].peek = !show;
    })));
    a.cut_top(7.);
    for styles in StripStyle::ALL.chunks(3) {
        for (r, &style) in a.cut_top(36.).columns(3, 4.).into_iter().zip(styles) {
            let r = r.inset(0., 2.);
            let on = style == b.style;
            let label = if style == StripStyle::Accent { tr("Accent") } else { style_name(style) };
            ui.p.fill(r, 5., if on { c.accent } else { c.track });
            ui.center(label, r, 12., if on { 600 } else { 400 }, if on { c.on_accent } else { c.text });
            ui.spot(r, label, 5., Act::Set(Rc::new(move |cfg| {
                let bg = &mut cfg.bar.backgrounds[n];
                bg.style = style;
                bg.enabled = true;
            }))).role = Role::Radio(on);
        }
    }
    a.cut_top(9.);
    let rgba = ui.st.strip_rgba(n);
    let [red,green,blue,alpha] = rgba;
    let mut r = a.cut_top(30.);
    let tint = ui.st.strip_tint(b, None);
    ui.p.fill(r.cut_left(27.).inset(1., 4.), 4., tint.alpha(1.));
    r.cut_left(6.);
    let auto = (ui.p.measure(tr("Auto colour"), 13., 600) + 20.).max(100.);
    ui.start_button(r.cut_right(auto), None, tr("Auto colour"), Kind::Normal, Act::Set(Rc::new(move |cfg| cfg.bar.backgrounds[n].color = None)));
    ui.text(&format!("#{red:02X}{green:02X}{blue:02X}{alpha:02X}"), r, 12.5, 600, c.text);
    let swatches = [0x121212, 0xf9f9f9, 0xf05f64, 0xffac43, 0x61d89e, 0x49d3e4, 0x5681fa, 0xb776ed];
    for (r, hex) in a.cut_top(38.).columns(swatches.len(), 4.).into_iter().zip(swatches) {
        let dot = r.center(22., 22.);
        ui.p.fill(dot, 11., rgb(hex));
        ui.p.stroke(dot, 11., 1., c.line);
        let [_, r0, g0, b0] = hex.to_be_bytes();
        let color = [r0, g0, b0, if alpha == 0 { 160 } else { alpha }];
        ui.spot(r, &format!("#{hex:06X}"), 6., Act::Set(Rc::new(move |cfg| {
            cfg.bar.backgrounds[n].color = Some(color);
        })));
    }
    for (i, label) in [tr("Red"), tr("Green"), tr("Blue"), tr("Opacity"), tr("Blur")].into_iter().enumerate() {
        let mut row = a.cut_top(34.);
        ui.text(label, row.cut_left(84.), 12., 400, c.dim);
        let (v, text, slide, color) = if i < 4 {
            let v = rgba[i] as f32 / 255.;
            let text = if i == 3 { format!("{:.0}%", v * 100.) } else { rgba[i].to_string() };
            (v, text, Slide::StripChannel(n,i), [rgb(0xfa7777), rgb(0x69c488), rgb(0x6c9fff), c.accent][i])
        } else {
            ((b.blur_radius / 750.).cbrt(), format!("{:.0} px", b.blur_radius), Slide::StripRadius(n), c.accent)
        };
        ui.right(&text, row.cut_right(54.), 11.5, 400, c.text);
        let track = row.center(row.w, 5.);
        ui.p.fill(track, 2.5, c.track);
        let x = track.x + track.w * v;
        if v > 0. { ui.p.fill(rect(track.x, track.y, track.w * v, track.h), 2.5, color); }
        ui.p.circle(x, track.cy(), 7.5, Color::BLACK.alpha(0.4));
        ui.p.circle(x, track.cy(), 6., color);
        let spot = ui.spot(row.center(row.w, 26.), label, 4., Act::Slide(slide));
        spot.role = Role::Slider;
        spot.glow = None;
        spot.value = v;
    }
}

fn column(ui: &mut Ui, m:&Menu, area:lunet_core::Rect, selected:Option<&Menu>) {
    let c = ui.c;
    let mut a = area.inset(7.0,7.0);
    let entries=items(ui.st,ui.ctx.monitor,m);
    let height=row_height(ui.ctx,m,entries.len());
    for i in entries {
        let Some(i) = i else {
            let r = a.cut_top(GAP);
            ui.p.fill(rect(r.x + 8.0, r.cy() - 0.5, r.w - 16.0, 1.0), 0.0, c.line);
            continue;
        };
        let r = a.cut_top(height);
        if i.glyph == QUESTION {
            ui.text(&i.label, r.inset(11.0, 0.0), 13.0, 600, c.text);
            continue;
        }
        if matches!(&i.act,Act::Open(What::Menu(child)) if selected == Some(child)) {
            ui.p.fill(r,7.0,c.accent.alpha(0.18));
        }
        let submenu = matches!(i.act, Act::Open(What::Menu(Menu::Widgets|Menu::Modes)));
        if submenu {
            ui.p.icon(g::RIGHT, rect(r.right() - 24.0, r.y, 18.0, r.h), 10.0, c.dim);
        }
        let spot = ui.spot(r, &i.label, 11.0, i.act);
        if matches!(m, Menu::NoticeSounds) {
            spot.role = Role::Radio(i.glyph == g::CHECK);
        }
        let mut q = r.inset(11.0, 0.0);
        let col = if i.bad { c.bad } else { c.text };
        let place = q.cut_left(16.0);
        if i.glyph != NONE {
            ui.p.icon(i.glyph, place, 14.0, if i.bad { c.bad } else { c.dim });
        }
        q.cut_left(12.0);
        if submenu { q.cut_right(21.0); }
        ui.text(&i.label, q, 13.0, 400, col);
    }
}

#[test]
fn shelf_menu_respects_individual_controls(){
    use crate::extras::shelf::*;
    use lunet_platform::util::SystemLook;
    let look=SystemLook{dark:true,transparency:true,animations:true,h24:true,language:"en",accent:None};
    let mut st=State::new(Default::default(),look);
    let target=Menu::Shelf(Some(r"C:\example.png".into()));
    let count=|st:&State|items(st,1,&target).into_iter().flatten().count();
    assert_eq!(count(&st),7);
    for (id,n) in [(OPS,4),(PASTE,3),(PREVIEW,2),(ZIP,1)] {
        st.cfg.tools.extras.shelf_options.insert(OPTIONS[id].into());
        assert_eq!(count(&st),n);
    }
}
