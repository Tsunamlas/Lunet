//! Draws any view into a file, without touching the screen: `smooth --render home out.png`.
//! Used to look at the interface while working on it, and for the pictures in the docs.
use crate::state::*;
use crate::ui::*;
use crate::{layout, views};
use lunet_compose::{Bitmap, Gfx, Painter};
use lunet_core::agents::{Agent, Phase};
use lunet_core::color::{rgb, Color, Palette};
use lunet_core::config::{Agents, Config, Island};
use lunet_core::date::Date;
use lunet_core::edit::TextBox;
use lunet_core::feeds::{Sky, Town, Weather};
use lunet_core::i18n::tr;
use lunet_core::ics::Event;
use lunet_core::release::{Note, Release, Version};
use lunet_core::removal::{Entry, Remove};
use lunet_core::stash::{Picture, Sort, StashKind};
use lunet_core::store::{OwnEvent, Todo};
use lunet_core::tasks::Task;
use lunet_core::usage::{Plan, Window};
use lunet_core::{rect, Rect};
use lunet_platform as os;
use lunet_platform::image::Pixels;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::System::WinRT::*;

/// `what out.png [light] [en|pl|uk|…] [scale=1.5] [wall=picture.jpg] [accent=#rrggbb]`
/// With an accent the picture is used as it is, so that several views can be put back into one scene.
pub fn run(args: &[String]) -> Result<()> {
    if args.len() < 2 {
        return Err(windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, "Usage: --render VIEW OUTPUT.png [OPTIONS]"));
    }
    unsafe {
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        let _queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
        let has = |f: &str| args.iter().any(|a| a == f);
        let val = |f: &str| args.iter().find_map(|a| a.strip_prefix(f)?.strip_prefix('='));
        lunet_core::i18n::set_language(args.iter().find(|a| lunet_core::i18n::find(a).is_some()).map_or("en", |a| a.as_str()));
        let gfx = Gfx::new()?;
        gfx.shared.set_locale(lunet_core::i18n::tag());
        let scale: f32 = val("scale").and_then(|s| s.parse().ok()).unwrap_or(1.0);
        if args.first().is_some_and(|a|a=="theme-card") {
            let theme=lunet_core::tools::ThemeFile::capture(&Config::default(),String::new());
            let pixels=crate::extras::card::paint(&gfx,&theme,!has("light"),2.)?;
            return os::image::save_png(std::path::Path::new(&args[1]),&pixels);
        }
        let mut st = demo(!has("light"), val("wall"), val("accent").and_then(Color::parse));
        if has("phone") {
            st.linked_phone = crate::jobs::current_phone();
        }
        if let Some(style) = val("folder-style").and_then(|s| s.parse().ok()) {
            st.cfg.search.folder_style = style;
            st.apps = crate::jobs::library_apps();
            let pins: Vec<_> = ["explorer","dia","vivaldi","spotify","miyrozklad","samsung notes","telegram","discord","steam","codex"]
                .iter().filter_map(|n| st.apps.iter().find(|a| if *n=="explorer" {a.id=="Microsoft.Windows.Explorer"} else {a.name.to_lowercase().starts_with(n)}).map(|a|a.id.clone())).take(6).collect();
            st.cfg.bar.start_pins = Some(pins);
            if has("favorites") {
                st.cfg.search.favorite_folders = vec![3];
                st.cfg.search.favorite_order = st.cfg.bar.start_pins.iter().flatten().take(2)
                    .map(|id|format!("a:{id}")).chain(["f:3".into()]).collect();
                if let Some(pins)=&mut st.cfg.bar.start_pins {pins.truncate(5);}
            }
            st.recent_files = [("План.docx","Документи"),("Кошторис.xlsx","Робота"),("Презентація.pptx","Проєкти"),("Нотатки.txt","Документи")].into_iter()
                .map(|(n,f)|(n.into(),format!("C:\\{f}\\{n}"))).collect();
            if has("open-folder") { st.start_folder = val("folder-id").and_then(|v|v.parse().ok()).or(Some(3)); }
            if has("drop-folders") {
                st.cfg.search.folder_names.resize(crate::views::start::folder_count(&st),String::new());
                st.cfg.search.folder_names.push("Моя папка".into());
                st.moving_app = st.apps.iter().find(|a| a.name=="Spotify").or(st.apps.first()).map(|a| a.id.clone());
            }
        }
        st.cfg.bar.equalizer = !has("no-wave");
        if let Some(w) = st.weather.as_mut() {
            w.sky = match val("sky") {
                Some("rain") => Sky::Rain,
                Some("snow") => Sky::Snow,
                Some("fog") => Sky::Fog,
                Some("storm") => Sky::Storm,
                Some("sun" | "night") => Sky::Clear,
                Some("cloud") => Sky::Cloudy,
                _ => w.sky,
            };
            w.day = val("sky") != Some("night");
        }
        if let Some(code)=val("keyboard"){st.input_code=code.to_ascii_uppercase();}
        if has("ethernet") { st.net.wireless = false; }
        if has("muted") { st.sound.muted = true; }
        if let Some(volume) = val("volume").and_then(|s| s.parse::<u8>().ok()) {
            st.sound.volume = volume.min(100) as f32 / 100.;
        }
        if let Some(phase) = val("speech") { st.extra.speech.fixture(phase); }
        if has("still"){st.cfg.tools.enable(lunet_core::tools::Feature::Weather,false);}
        if let Some(hex) = val("codex-color").and_then(Color::parse) { st.cfg.ai.codex_color = hex.hex(); }
        if has("custom-status") {
            st.cfg.bar.show_network = false;
            st.cfg.bar.show_bluetooth = true;
            st.cfg.bar.show_bell = true;
        }
        if let Some(n) = val("preview").and_then(|p| p.parse().ok()) { st.cfg.bar.preview_percent = n; }
        if let Some(n) = val("clipheight").and_then(|p| p.parse().ok()) { st.cfg.home.clips_height = n; }
        let name = args.first().map_or("bar", |s| s.as_str());
        if has("obsidian") && name != "bar" {
            st.cfg.bar.continuous = true;
            st.cfg.bar.obsidian = true;
            st.cfg.bar.magnify = false;
            st.cfg.home.media = true;
            st.cfg.bar.icon_size = 23.0;
            st.cfg.bar.floating_panels = true;
        }
        if (has("continuous") || has("obsidian")) && name == "bar" {
            st.code = None;
            st.events.clear();
            st.own.clear();
            st.weather = None;
            st.pal = Palette::new(!has("light"), st.accent, 0.66);
            st.cfg.bar.continuous = true;
            st.cfg.bar.icon_size = 23.0;
            if has("obsidian") {
                st.cfg.bar.obsidian = true;
                st.cfg.ai.detail = lunet_core::config::Detail::Names;
                st.cfg.ai.count = lunet_core::config::Count::Left;
                st.cfg.bar.order = vec![Island::Ai, Island::Apps, Island::Pill, Island::Tray, Island::Status, Island::ShowDesktop];
                if let Some(style) = val("battery") {
                    st.cfg.bar.show_charge = style != "icon";
                    if let Some(b) = &mut st.battery {
                        b.charging = has("charging");
                        b.plugged = b.charging;
                        if has("full") { b.percent = 100; }
                    }
                } else { st.battery = None; }
                st.stats.cpu = 0.24;
                st.stats.mem_used = st.stats.mem_total * 62 / 100;
                st.tasks.retain(|t| !matches!(t.id.as_str(), "Notes" | "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App" | "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"));
                st.active = 41;
                st.attention.clear();
                if has("lifetime") {
                    let provider = if has("claude") { crate::jobs::Provider::Claude } else { crate::jobs::Provider::Codex };
                    let spend = crate::jobs::codeburn(provider);
                    // Live report rows use the local calendar, not the demo's fixed date.
                    st.now = os::util::local_now();
                    st.day = st.today();
                    st.lifetime.cache(provider).finish(spend);
                    if st.cfg.ai.currency != "USD" { st.lifetime.rate = crate::jobs::dollar(); }
                    st.accounts.retain(|p| p.id == provider.id());
                    eprintln!("CodeBurn {} {:?} {:?}", provider.id(), st.lifetime.data(provider).totals, st.lifetime.data(provider).recent);
                } else {
                    st.lifetime.codex.loading = true;
                }
                if let Some(path) = val("apps") {
                    // Optional TSV (app id, display name) for repeatable layout previews.
                    // No windows are opened and no real taskbar state is read.
                    let Ok(rows) = std::fs::read_to_string(path) else {
                        eprintln!("Could not read app list");
                        std::process::exit(2);
                    };
                    let count = val("count").and_then(|s| s.parse::<usize>().ok()).unwrap_or(usize::MAX);
                    st.tasks.clear();
                    st.apps.clear();
                    for (i, (id, name)) in rows.lines().filter_map(|s| s.split_once('\t')).take(count).enumerate() {
                        st.apps.push(os::apps::App { id: id.into(), name: name.into(), ..Default::default() });
                        st.tasks.push(Task { id: id.into(), windows: vec![i as isize + 1], pinned: i < 5 });
                    }
                    st.active = st.tasks.len() as isize;
                    st.cfg.bar.app_spacing = match val("spacing") {
                        Some("roomy") => lunet_core::config::AppSpacing::Roomy,
                        Some("compact") => lunet_core::config::AppSpacing::Compact,
                        _ => lunet_core::config::AppSpacing::Auto,
                    };
                } else {
                    st.apps.extend(os::apps::installed().into_iter().filter(|a| a.id.starts_with("OpenAI.Codex_") || a.name == "Claude"));
                }
                let now = views::bar::utc(&st);
                for plan in &mut st.accounts {
                    plan.seen = now;
                    let used = if plan.id == "codex" { 60.0 } else { 28.0 };
                    for window in &mut plan.windows {
                        window.used = window.used.min(used);
                    }
                }
            } else {
                st.track = None;
                st.cfg.ai.detail = lunet_core::config::Detail::Numbers;
                st.cfg.bar.order = vec![Island::Cpu, Island::Memory, Island::Disk, Island::Network, Island::Apps, Island::Ai, Island::Pill, Island::Tray, Island::Status, Island::ShowDesktop];
            }
        }
        if has("downloads") {
            use lunet_platform::tray::{Progress, ProgressKind::*};
            for (w, (kind, percent)) in st.tasks.iter().filter_map(|t| t.windows.first()).zip([(Running, 43), (Paused, 65), (Error, 89), (Pending, 0)]) {
                st.transfers.insert(*w, (1, Progress { kind, percent }));
            }
        }
        if has("saving") {
            if let Some(b) = &mut st.battery { b.saver = true; }
            if let Some(s) = &mut st.saver { s.threshold = 100; }
        }
        if has("working") {
            st.codex_jobs = 2;
            st.accounts.retain(|a| a.id == "codex");
            st.cfg.ai.codex = true;
            for plan in &mut st.accounts { plan.seen = lunet_platform::util::now(); }
            st.lifetime.codex.totals = Some((100_000, 0.66));
        }
        if has("islands") { st.cfg.bar.continuous = false; }
        if has("fill") { st.cfg.bar.island_fill = true; }
        if has("selected") {
            st.cfg.bar.continuous = false;
            st.cfg.bar.island_fill = true;
            st.cfg.bar.fill_apps.only = true;
            for w in &mut st.wins {
                if w.hwnd == 1 { w.exe = r"C:\Windows\explorer.exe".into(); }
                if w.hwnd >= 61 { w.exe = r"C:\Program Files\Notes\notes.exe".into(); }
            }
            st.cfg.bar.set_app_space("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", true);
            st.cfg.bar.set_app_space(r"C:\Program Files\Notes\notes.exe", true);
        }
        if has("no-estimate") {
            if let Some(b) = &mut st.battery { b.minutes = None; }
        }
        if has("desktop") {
            st.battery = None;
            st.mode = None;
            st.saver = None;
            for p in &mut st.plans { p.active = p.id == 2; }
        }
        if has("glow") { st.cfg.bar.music_effect = lunet_core::config::MusicEffect::Glow; }
        if let Some(mode) = val("badges") {
            use lunet_core::config::AppBadges;
            st.cfg.alerts.badges = match mode { "off" => AppBadges::Off, "dot" => AppBadges::Dot, _ => AppBadges::Count };
            let mut sample = st.notes[0].clone();
            st.notes.clear();
            for (t,n) in st.tasks.iter().zip([1,0,4,0,12,0,104]) {
                sample.aumid.clone_from(&t.id);
                for _ in 0..n { sample.id+=1; st.notes.push(sample.clone()); }
            }
        }
        if has("status-note") {
            let mut note = st.notes[0].clone();
            note.title = "Олена".into();
            note.body = "Буду за п’ять хвилин".into();
            st.toast = Some(Toast { note, until: Instant::now() + Duration::from_secs(30), to: To::Sender });
        }
        if has("time-only") { st.cfg.general.show_date = false; }
        if has("immediate") { st.autostart = crate::install::startup::Startup::Immediate; }
        if has("player-left") { st.cfg.bar.move_player(true); }
        if name == "layers" {
            let dir = std::path::PathBuf::from(args.get(1).map_or(".", |s| s.as_str()));
            let names: Vec<_> = args[2.min(args.len())..].iter().filter(|a| *a != "light" && lunet_core::i18n::find(a).is_none() && !a.contains('=')).collect();
            // Sharp enough to be seen from up close.
            crate::icons::SIZE.store(256, std::sync::atomic::Ordering::Relaxed);
            let picture = |f: &str| val(f).and_then(|p| os::image::load(p, 512).ok()).map(|p| Bitmap::new(p.w, p.h, p.bgra));
            let mut icons = std::collections::HashMap::from([("Notes".to_string(), picture("icon"))]);
            icons.insert(format!("{}{}", crate::icons::FACE, val("face").unwrap_or("")), picture("face"));
            let staged = || {
                let mut st = demo(!has("light"), None, val("accent").and_then(Color::parse));
                st.notes[0].face = val("face").map(|f| lunet_core::toast::Face { path: f.into(), round: true });
                if let Some(p) = val("cover").and_then(|p| os::image::load(p, 640).ok()) {
                    let tint = lunet_core::color::accent(&p.rgba());
                    st.cover = Some((Arc::new(p.clone()), Bitmap::new(p.w, p.h, p.bgra), tint));
                }
                st
            };
            return layers(&gfx, staged, icons, &dir, &names, scale);
        }
        st.extra.render_time=val("time").and_then(|v|v.parse::<f32>().ok()).filter(|v|v.is_finite()).unwrap_or_default();
        st.extra.render_scroll=val("scroll").and_then(|s|s.parse::<f32>().ok());
        if has("tools"){
            use lunet_core::tools::{Feature,Workspace,LayoutEntry,ThemeFile};
            for f in Feature::ALL{st.cfg.tools.enable(f,true);}
            st.cfg.tools.enable(Feature::Private,has("private"));
            let theme=ThemeFile::capture(&st.cfg,"Obsidian".to_owned());
            st.cfg.tools.themes.push(theme);
            let ids: Vec<_> = st.apps.iter().take(4).map(|a| a.id.clone()).collect();
            st.cfg.tools.move_into(&ids[1], &ids[0], "Office".to_owned());
            st.cfg.tools.move_into(&ids[2], &ids[0], "Office".to_owned());
            st.cfg
                .tools
                .spaces
                .push(Workspace { name: "Studio".to_owned(), windows: ids.into_iter().map(|app| LayoutEntry { app, device: String::new(), bounds: [0, 0, 1200, 800], maximized: false }).collect() });
            for (i, w) in st.wins.iter().take(3).enumerate() {
                use os::tray::ProgressKind::*;
                st.transfers.insert(w.hwnd, (w.pid, os::tray::Progress { kind: [Running, Paused, Pending][i], percent: [47, 68, 0][i] }));
            }
            st.extra.backup=Some("0.7.0".into());
            if let Some(w)=st.wins.last_mut(){w.exe=r"C:\Apps\Discord.exe".into();}
            if let Some(s)=st.sound.sessions.last_mut(){s.exe=r"C:\Apps\Discord.exe".into();}
            st.extra.voice.since=Instant::now().checked_sub(Duration::from_secs(370));
            st.extra.voice.state=Some(os::discord::Voice{channel:Some("Studio".into()),muted:false,deaf:false});
            st.extra.perf.sample=os::metrics::Vitals{cpu:Some(1.),gpu:Some(0.7),memory:Some(78400000),private_memory:Some(31200000),private_commit:Some(51000000),vram:Some(60000000),system_gpu:Some(27.),system_vram:Some(2360000000),fps:Some(115.8),sensors:os::metrics::Sensors{cpu_c:Some(54.),gpu_c:Some(59.),cpu_w:Some(32.),gpu_w:Some(81.)},sampled_ms:1.5,threads:None};
            if let Some(n)=st.notes.first().cloned(){
                let mut n=n;n.id=1;
                n.reply=os::notify::reply_for(r#"<toast><actions><input id="msg" type="text"/><action activationType="foreground" content="Send" arguments="reply" hint-inputId="msg"/></actions></toast>"#);
                st.extra.target=Some(n);
            }
            if let Some(pic)=val("sample").and_then(|s|os::image::load(s,880).ok()){
                st.extra.pictures.editor=Some(if name=="ocr" {
                let words=val("sample").and_then(|path|os::picture_tools::recognize(path,true)).unwrap_or_default();
                crate::picture_editor::Editor::ocr_demo(pic,words)
            } else {crate::picture_editor::Editor::demo(pic)});
            }
        }
        let Some(list) = pick(&mut st, name) else {
            eprintln!("unknown view: {name}");
            std::process::exit(2);
        };
        if matches!(name,"shelf"|"shelf-list"){
            for path in args.iter().filter_map(|s|s.strip_prefix("card=")){
                st.extra.more.shelf.add(vec![path.into()]);
            }
        }
        let out = args.get(1).cloned().unwrap_or("out.png".into());
        // The first pass finds out which pictures are needed.
        for _ in 0..2 {
            gfx.shared.cut();
            let popup = if !st.obsidian() || has("strip") {
                None
            } else if val("apps").is_some() {
                Some(Island::Apps)
            } else {
                Some(Island::Ai)
            };
            let (w, h, px) = paint(&gfx, &st, &list, scale, popup)?;
            let wanted: Vec<String> = st.wanted.borrow_mut().drain().collect();
            for k in wanted {
                let i = crate::icons::load(&k, None).map(|p| Bitmap::new(p.w, p.h, p.bgra));
                st.icons.borrow_mut().insert(k, i);
            }
            os::image::save_png(std::path::Path::new(&out), &Pixels { w, h, bgra: px })?;
        }
        for s in gfx.shared.cut() {
            eprintln!("does not fit: {s}");
        }
        Ok(())
    }
}

fn pick(st: &mut State, name: &str) -> Option<Vec<What>> {
    let page = |s: &str| Page::ALL.into_iter().find(|p| format!("{p:?}").to_lowercase() == s);
    let island = |s: &str| Island::ALL.iter().copied().find(|i| format!("{i:?}").to_lowercase() == s);
    Some(vec![match name {
        "bar" => return Some(vec![]),
        "player" => What::Player,
        "home" => What::Home,
        "calendar-today" => {
            st.month = true;
            st.day = st.today().add_months(1);
            What::Home
        }
        "month" => {
            st.month = true;
            st.tab = Tab::Todo;
            What::Home
        }
        "notes" => {
            st.tab = Tab::Notes;
            What::Home
        }
        "start" => What::Start,
        section @ ("start-cpu" | "start-ram" | "start-disk" | "start-net") => {
            st.start_system = Some(match section {
                "start-cpu" => Island::Cpu, "start-ram" => Island::Memory,
                "start-disk" => Island::Disk, _ => Island::Network,
            });
            What::Start
        }
        "all-apps" => { st.start_all = true; What::Start },
        "search" => {
            st.drafts.insert(Field::Search, TextBox::new("no"));
            st.field = Some(Field::Search);
            st.results = crate::search::results(st, "no");
            What::Start
        }
        "code" => What::Code,
        "update" | "updating" | "updated" | "stuck" => {
            st.update = new_version(name != "updated");
            match name {
                "updating" => st.update.stage = Stage::Fetching(0.46),
                "stuck" => st.update.stage = Stage::Failed(tr("What arrived is not what was published").into()),
                _ => {}
            }
            What::Update
        }
        "clips-tree" | "clips-folded" | "clips" | "clips-multi" | "clips-pictures" | "clips-search" | "clips-empty" | "shot" | "pill-shot" => {
            copy(st);
            if matches!(name,"clips-multi"|"clips-tree"|"clips-folded") {
                let now = os::util::now();
                for (i,path) in ["Screen\\img100.jpg","Screen\\img101.jpg","Screen\\img102.jpg"].iter().enumerate() {
                    st.stash.push(StashKind::Image(format!(r"C:\Windows\Web\{path}")), now-30+i as i64*10, Some(Picture {shot:true, w:1920, h:1080, bytes:0}));
                }
            }
            if name.ends_with("pictures") {
                st.sort = Sort::Pictures;
            }
            if name.ends_with("search") {
                st.drafts.insert(Field::Clips, TextBox::new("the"));
            }
            if name.ends_with("empty") {
                st.stash = Default::default();
            }
            st.field = Some(Field::Clips);
            crate::clips::rebuild_tree(st);
            if matches!(name,"clips-multi"|"clips-tree") {
                st.open_shots.extend(st.shot_roots.iter().copied());
                crate::clips::rebuild_tree(st);
            }
            st.selected = st.newest();
            if name == "clips-multi" { st.marked = st.clips.iter().skip(st.selected).take(3).copied().collect(); }
            match name {
                "shot" => What::Shot,
                "pill-shot" => {
                    (st.track, st.code) = (None, None);
                    What::Island(Island::Pill)
                }
                _ => What::Clips,
            }
        }
        "about" => {
            st.update = new_version(true);
            What::Settings(Page::About)
        }
        "newer" => {
            st.update = new_version(true);
            What::Home
        }
        "switcher" => What::Switcher,
        "windows" => What::Windows("Notes".into()),
        "media-preview" | "media-paused" | "video-preview" => {
            let id = "MSEdge";
            st.players.push(os::media::Player { key: 1, app: id.into(), playing: name != "media-paused", can_seek: true, can_play_pause: true, can_prev: name != "video-preview", can_next: name != "video-preview" });
            st.owner.insert(401, id.into());
            st.wins.push(os::wins::Win { hwnd: 401, title: "Northern Lights – The Quiet Hours".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized: true, monitor: 1 });
            What::Windows(id.into())
        }
        "carried" => What::Carried(61),
        "quick" => What::Quick(Quick::Main),
        "tray-quick" | "tray-pins" | "tray-bar" => {
            for (id, label) in [
                ("Microsoft.Windows.Explorer", "Explorer"),
                (r"C:\Windows\System32\notepad.exe", "Notepad"),
                (r"C:\Windows\System32\Taskmgr.exe", "Task Manager"),
                ("MSEdge", "Microsoft Edge"),
                (r"C:\Windows\System32\SnippingTool.exe", "Snipping Tool"),
                (r"C:\Windows\System32\mstsc.exe", "Remote Desktop"),
            ] {
                let Some(p) = crate::icons::load(id, None) else { continue };
                let i = st.tray.len();
                st.icons.borrow_mut().insert(format!("tray:{i}"), Some(Bitmap::new(p.w, p.h, p.bgra.clone())));
                let mut icon = os::tray::Icon::default();
                icon.tip = label.into();
                icon.pin_key = id.into();
                icon.image = Some(Arc::new(p));
                st.tray.push(icon);
                if matches!(i, 0 | 2 | 3) {
                    st.cfg.bar.toggle_tray_pin(id);
                }
            }
            match name {
                "tray-bar" => {
                    st.cfg.bar.order.retain(|i| !matches!(i, Island::Wallpaper | Island::Github | Island::Ai));
                    st.tasks.retain(|t| matches!(t.id.as_str(), "Microsoft.Windows.Explorer" | "MSEdge" | "Notes"));
                    st.code = None;
                    return Some(vec![]);
                }
                "tray-quick" => What::Quick(Quick::Main),
                _ => What::Quick(Quick::Tray),
            }
        }
        "wifi" | "wifi-refreshing" => {
            st.net.scanning = name == "wifi-refreshing";
            What::Quick(Quick::Wifi)
        }
        "bluetooth" => What::Quick(Quick::Bluetooth),
        "mixer" | "mixer-empty" => {
            st.mixer = true;
            if name == "mixer-empty" {
                st.sound.sessions.clear();
            }
            What::Quick(Quick::Main)
        }
        "sound" => What::Quick(Quick::Sound),
        "power" => What::Quick(Quick::Power),
        "battery-tip" => What::Tip(views::bar::battery_tip(st.battery.as_ref()?)),
        "brightness" => What::Quick(Quick::Brightness),
        "armoury" => {
            st.armoury = Some(os::power::Armoury { monitor: 1, selected: 2, enabled: 14, locked: false });
            st.cfg.bar.brightness_levels = [101, 30, 70, 90, 101];
            What::Quick(Quick::Brightness)
        }
        "weather" => What::Weather,
        "shelf" | "shelf-list" => {
            st.cfg.tools.enable(lunet_core::tools::Feature::FileShelf,true);
            let shelf=&mut st.extra.more.shelf;
            shelf.add_text("https://example.org".into());
            shelf.add_text("Lunet\nFile shelf\n\nIdeas for later".into());
            shelf.expanded=name=="shelf-list";
            What::Deck(views::deck::Deck::Shelf)
        }
        "hardware" => What::Deck(views::deck::Deck::Hardware),
        "workspace" => What::Deck(views::deck::Deck::Workspaces),
        "downloads" => What::Deck(views::deck::Deck::Transfers),
        "speech" => What::Deck(views::deck::Deck::Speech),
        "voice" => What::Deck(views::deck::Deck::Discord),
        "annotate" | "ocr" => What::Deck(views::deck::Deck::Picture),
        "reply" => What::Deck(views::deck::Deck::Reply),
        "group" => What::Deck(views::deck::Deck::Group(0)),
        "menu" => What::Menu(Menu::App("Notes".into())),
        "menu-tile" => What::Menu(Menu::FolderTile(2)),
        "menu-start" => What::Menu(Menu::StartApp("Notes".into())),
        "bar-menu" => What::Menu(Menu::Bar),
        "bar-style" | "settings-style" => What::Menu(Menu::SettingsBackdrop(0)),
        "menu-sounds" => What::Menu(Menu::NoticeSounds),
        "menu-language" => What::Menu(Menu::Language),
        "menu-uninstall" => What::Menu(Menu::Uninstall("Notes".into())),
        "tip" => What::Tip("Visual Studio Code".into()),
        "welcome-trial" => {st.extra.more.trial=true;What::Welcome(3)},
        "new-settings" => {
            st.drafts.insert(Field::SettingsQuery,TextBox::new(crate::extras::VERSION));
            What::Settings(Page::General)
        },
        "welcome0" => What::Welcome(0),
        "welcome1" => What::Welcome(1),
        "welcome2" => What::Welcome(2),
        _ => match name.split_once('-') {
            Some(("settings", p)) => What::Settings(page(p)?),
            Some(("widget", i)) => What::Widget(island(i)?),
            Some(("pill", mode)) => {
                if mode != "music" {
                    st.track = None;
                }
                let soon = Instant::now() + Duration::from_secs(60);
                match mode {
                    "toast" => st.toast = st.notes.first().map(|n| Toast { note: n.clone(), until: soon, to: To::Sender }),
                    "agent" => st.agents = Some(vec![agent("Dark theme for the settings", Phase::Question)]),
                    "agents" => st.agents = Some(vec![agent("Dark theme for the settings", Phase::Working), agent("Release notes", Phase::Working)]),
                    "code" => {}
                    "volume" => st.volume_until = Some(soon),
                    "timer" => st.timer = Some(Timer { total: 1500, ends: Instant::now() + Duration::from_secs(1112), paused: None, focus: true }),
                    _ => {}
                }
                st.cfg.alerts.agents = Agents::All;
                if mode != "code" {
                    st.code = None;
                }
                if mode == "next" {
                    st.events[0].start = st.now + 720;
                }
                What::Island(if matches!(mode, "toast" | "code") { Island::Status } else { Island::Pill })
            }
            _ => return None,
        },
    }])
}

/// Somebody has been copying for a while; the pictures are the ones Windows comes with.
fn copy(st: &mut State) {
    let utc = os::util::now();
    let mut put = |k, ago, p| {
        st.stash.push(k, utc - ago, p);
    };
    let mut at = 86400 * 3;
    for (i, name) in [
        "Screen\\img105",
        "Wallpaper\\ThemeB\\img25",
        "Wallpaper\\ThemeC\\img30",
        "Screen\\img104",
        "Wallpaper\\ThemeD\\img33",
        "Wallpaper\\ThemeA\\img21",
        "Wallpaper\\Windows\\img19",
        "Screen\\img101",
    ]
    .into_iter()
    .enumerate()
    {
        let path = format!("C:\\Windows\\Web\\{name}.jpg");
        if let Ok(Pixels { w, h, .. }) = os::image::load(&path, 4096) {
            let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
            put(StashKind::Image(path), at, Some(Picture { w, h, bytes, shot: i % 2 == 1 }));
            at /= 3;
        }
    }
    put(StashKind::Text("#2f7cf6".into()), 400, None);
    put(
        StashKind::Text("The harbour office opens at eight. Bring the blue folder and both sets of keys, and ask for the tide table at the desk.\n\nThe boat leaves from the second pier.".into()),
        200,
        None,
    );
    put(StashKind::Files(vec![r"C:\Windows\notepad.exe".into(), r"C:\Windows\win.ini".into()]), 120, None);
    put(StashKind::Text("https://www.rust-lang.org/learn".into()), 50, None);
    if let Some(i) = st.stash.items.iter().find(|i| i.shot()) {
        st.shot = Some(Shot { id: i.id, until: Instant::now() + Duration::from_secs(60), away: false });
    }
}

/// The parts of views, each in a file of its own and without the glass, for putting them together elsewhere.
/// `layers.json` says where everything goes. A view can have a value: `pill-volume:0.4`, `search:timer 10`.
fn layers(gfx: &Rc<Gfx>, demo: impl Fn() -> State, mut icons: std::collections::HashMap<String, Option<Rc<Bitmap>>>, dir: &std::path::Path, names: &[&String], scale: f32) -> Result<()> {
    let _ = std::fs::create_dir_all(dir);
    let sh = &gfx.shared;
    let four = |r: Rect| serde_json::json!([r.x, r.y, r.w, r.h]);
    let hex = |c: Color| serde_json::json!([c.r, c.g, c.b, c.a]);
    let mut all = serde_json::Map::new();
    for (n, full) in names.iter().enumerate() {
        let (name, value) = full.split_once(':').unwrap_or((full, ""));
        let mut st = demo();
        let Some(list) = pick(&mut st, name) else {
            eprintln!("unknown view: {name}");
            continue;
        };
        let number = value.parse::<f32>().ok();
        match (name, number) {
            ("pill-volume", Some(v)) => st.sound.volume = v,
            ("pill-timer", Some(v)) => st.timer = Some(Timer { total: 600, ends: Instant::now(), paused: None, focus: false }).map(|t| Timer { ends: t.ends + Duration::from_secs_f32(v), ..t }),
            ("switcher", Some(v)) => {
                st.selected = v as usize;
                st.switch.truncate(6);
            }
            ("search", _) if !value.is_empty() => {
                st.drafts.insert(Field::Search, TextBox::new(value));
                st.results = crate::search::results(&st, value);
                st.selected = 0;
            }
            _ => {}
        }
        let mut ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let whole = list.is_empty();
        let parts: Vec<(What, Rect)> = if whole {
            layout::islands(&st, sh, &mut ctx, None).into_iter().map(|(i, r)| (What::Island(i), r)).collect()
        } else {
            let s = views::size(&st, sh, ctx, &list[0]);
            vec![(list[0].clone(), rect(0.0, 0.0, s.0, s.1))]
        };
        for (what, r) in parts {
            let key = match &what {
                What::Island(i) if whole => format!("{full}/{}", format!("{i:?}").to_lowercase()),
                _ => full.to_string(),
            };
            let file = |k: &str| format!("{n}{}{k}.png", if whole { key.rsplit('/').next().unwrap_or("") } else { "" });
            let mut out = Out::default();
            // Twice: the first time finds out which pictures are needed.
            for _ in 0..2 {
                st.icons.borrow_mut().extend(icons.clone());
                let (w, h) = ((r.w * scale).ceil() as u32, (r.h * scale).ceil() as u32);
                let bgra = gfx.offscreen(w, h, scale, |p| {
                    p.inner(rect(0.0, 0.0, r.w, r.h), |p| {
                        let mut ui = Ui::new(p, &st, ctx);
                        views::draw(&mut ui, &what);
                        out = ui.out;
                    });
                    if let Some((a, h)) = out.body {
                        p.clip(a);
                        p.inner(rect(a.x, a.y, a.w, h), |p| views::body(&mut Ui::new(p, &st, ctx), &what));
                        p.unclip();
                    }
                })?;
                os::image::save_png(&dir.join(file("")), &Pixels { w, h, bgra })?;
                for k in st.wanted.borrow_mut().drain() {
                    icons.entry(k.clone()).or_insert_with(|| crate::icons::load(&k, None).map(|p| Bitmap::new(p.w, p.h, p.bgra)));
                }
            }
            let mut sprites = vec![];
            for (i, s) in out.sprites.iter().enumerate() {
                let (w, h) = ((s.r.w * scale * 1.5).ceil() as u32, (s.r.h * scale * 1.5).ceil() as u32);
                let bgra = gfx.offscreen(w, h, scale * 1.5, |p| draw_sprite(p, &st.pal, &s.draw, p.area()))?;
                let name = file(&format!("-{i}"));
                os::image::save_png(&dir.join(&name), &Pixels { w, h, bgra })?;
                sprites.push(serde_json::json!({ "key": s.key, "at": four(s.r), "file": name }));
            }
            let view = serde_json::json!({
                "file": file(""), "at": four(r), "radius": views::radius(&what, r.h), "sprites": sprites,
                "ring": out.ring.map(|(r, q)| serde_json::json!([r.x, r.y, r.w, r.h, q])),
                "wave": out.wave.map(|(r, c)| serde_json::json!({ "at": four(r), "colour": hex(c) })),
                "caret": out.caret.map(four),
                "windows": out.thumbs.iter().map(|(h, r)| serde_json::json!({ "id": h, "at": four(*r) })).collect::<Vec<_>>(),
                "spots": out.spots.iter().map(|s| serde_json::json!({ "name": s.label, "at": four(s.r) })).collect::<Vec<_>>(),
            });
            all.insert(key, view);
        }
        let p = &st.pal;
        all.insert("palette".into(), serde_json::json!({ "accent": hex(p.accent), "text": hex(p.text), "dim": hex(p.dim), "rim": hex(p.rim), "top": hex(p.tint.0), "bottom": hex(p.tint.1) }));
    }
    let _ = std::fs::write(dir.join("layers.json"), serde_json::Value::Object(all).to_string());
    Ok(())
}

fn new_version(newer: bool) -> Update {
    let own = Version::own();
    let notes = vec![Note::Text(tr("Signature verified. Lunet will restart after installation and keep your settings.").into())];
    let version = if newer { Version(own.0, own.1 + 1, 0) } else { own };
    let release = Release { version, notes, url: String::new(), api: String::new(), size: 1, sum: String::new(), page: String::new() };
    Update { release: Some(release), stage: Stage::Rest, looked: Some(Date::new(2026, 5, 14).at(16 * 60)) }
}

fn agent(title: &str, phase: Phase) -> Agent {
    Agent { id: title.into(), title: title.into(), project: "Notes".into(), run: String::new(), phase }
}

fn glass(p: &mut Painter, st: &State, what: &What, r: Rect) {
    let radius = views::radius(what, r.h);
    for i in (1..=14).rev() {
        let g = i as f32 * 1.6;
        p.fill(rect(r.x - g, r.y - g + 5.0, r.w + 2.0 * g, r.h + 2.0 * g), radius + g, Color::BLACK.alpha(if st.pal.dark { 0.018 } else { 0.007 }));
    }
    let pal = st.surface_palette(what);
    if matches!(what, What::Island(_)) && !st.cfg.bar.continuous && r.h <= layout::strip_height(st) {
        let scene = st.cfg.bar.backgrounds[0];
        p.fill(r, radius, st.strip_tint(scene, None));
        if scene.border { p.stroke(r, radius, 1.0, pal.rim); }
    } else {
        p.fill_gradient(r, radius, &[(0.0, pal.tint.0), (1.0, pal.tint.1)], false);
        p.stroke(r, radius, 1.0, pal.rim);
    }
}

/// One view the way the compositor would show it.
pub fn view(p: &mut Painter, st: &State, ctx: Ctx, w: &What, r: Rect) -> Out {
    let mut out = Out::default();
    p.inner(r, |p| {
        let mut ui = Ui::new(p, st, ctx);
        views::draw(&mut ui, w);
        out = ui.out;
        if let Some((r, q)) = out.ring {
            p.stroke(r, q, 2.0, st.pal.accent);
        }
        for s in &out.sprites {
            if let crate::ui::Drawn::Weather(m) = s.draw {
                let (x, y, a) = m.at(st.extra.render_time * 1000. / m.ms as f32);
                if a > 0.05 {
                    let mut q = s.r;
                    q.x += x;
                    q.y += y;
                    crate::views::weather_fx::draw_preview(p, q, m, a);
                }
            } else {
                draw_sprite(p, &st.pal, &s.draw, s.r);
            }
        }
        if let Some((r, c)) = out.wave {
            for i in 0..5 {
                let h = r.h * [0.45, 0.8, 1.0, 0.6, 0.3][i];
                p.fill(rect(r.x + i as f32 * 5.6, r.cy() - h / 2.0, 3.4, h), 1.7, c);
            }
        }
        if let Some((r, t, s)) = &out.marquee {
            p.text(t, *r, *s);
        }
        if let Some(r) = out.caret {
            p.fill(r, 0.8, st.pal.accent);
        }
        for (_, r) in &out.thumbs {
            p.fill_gradient(*r, 9.0, &[(0.0, rgb(0x2b3350)), (1.0, rgb(0x10131f))], false);
        }
        let mut anchor = None;
        if let Some((r, h)) = out.body {
            p.clip(r);
            let offset = st.extra.render_scroll.map_or(0., |v| v.clamp(0., (h - r.h).max(0.)));
            p.inner(rect(r.x, r.y - offset, r.w, h), |p| {
                let mut ui = Ui::new(p, st, ctx);
                views::body(&mut ui, w);
                let o = ui.out;
                if let Some(i) = st.start_folder {anchor = views::start::folder_anchor(&o,i,r,0.0,st.from_favorites);}
                if let Some((r, q)) = o.ring {
                    p.stroke(r, q, 2.0, st.pal.accent);
                }
                if let Some(c) = o.caret {
                    p.fill(c, 0.8, st.pal.accent);
                }
            });
            p.unclip();
        }
        if *w == What::Start {
            if let Some(i) = views::start::popup(st) {
                let mut ui = Ui::new(p,st,ctx);
                let area = ui.p.area();
                ui.p.fill(area,10.0,Color::BLACK.alpha(0.22));
                views::start::draw_folder(&mut ui,i,anchor.unwrap_or((area.cx(),area.cy())),false);
                out.spots = ui.out.spots;
            }
        }
    });
    out
}
fn paint(gfx: &Rc<Gfx>, st: &State, list: &[What], scale: f32, popup: Option<Island>) -> Result<(u32, u32, Vec<u8>)> {
    let sh = &gfx.shared;
    let mut ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 10, monitor: 1, w: if st.cfg.bar.continuous { 1536.0 } else { 1920.0 }, h: if st.obsidian() { 864.0 } else { 1080.0 } };
    let all = if list.is_empty() { layout::islands(st, sh, &mut ctx, None) } else { vec![] };
    let popup = popup.filter(|i| *i != Island::Apps || ctx.apps < st.tasks.len());
    if st.obsidian() && list.is_empty() {
        eprintln!("Layout {:?}, {} of {} app buttons visible", ctx.density, ctx.apps, st.tasks.len());
    }
    let (w, h) = match list.first() {
        None if st.obsidian() => (ctx.w, popup.map_or(64.0, |i| views::size(st, sh, ctx, &What::Widget(i)).1 + 96.0)),
        None => (ctx.w, 130.0),
        Some(x) => {
            let s = views::size(st, sh, ctx, x);
            (s.0 + 80.0, s.1 + 80.0)
        }
    };
    let (pw, ph) = ((w * scale) as u32, (h * scale) as u32);
    let px = gfx.offscreen(pw, ph, scale, |p| {
        match &st.wallpaper {
            Some(b) => p.image(b, p.area(), 0.0, 1.0),
            None if st.obsidian() => p.fill_gradient(p.area(), 0.0, &[(0.0, rgb(0x25170f)), (0.35, rgb(0x0c0c0d)), (1.0, rgb(0x030303))], true),
            None => p.fill_gradient(p.area(), 0.0, &[(0.0, rgb(0x3a4a7a)), (1.0, rgb(0xb0688c))], true),
        }
        match list.first() {
            None => {
                if st.cfg.bar.continuous {
                    let height = layout::strip_height(st);
                    let pal = st.glass_palette(true);
                    p.fill_gradient(rect(0.0, h - height, w, height), 0.0, &[(0.0, pal.tint.0), (1.0, pal.tint.1)], false);
                    p.fill(rect(0.0, h - height, w, 1.0), 0.0, pal.rim);
                }
                for (i, r) in all {
                    let r = r.offset(0.0, h - ctx.h);
                    let what = What::Island(i);
                    if !st.cfg.bar.continuous || r.h > layout::strip_height(st) {
                        glass(p, st, &what, r);
                    }
                    view(p, st, ctx, &what, r);
                    if popup == Some(i) {
                        let pop = What::Widget(i);
                        let anchor = if i == Island::Apps { rect(r.right() - 5.0 - views::bar::slot(ctx), r.y, views::bar::slot(ctx), r.h) } else { r };
                        let panel = layout::popover(st, ctx, anchor, views::size(st, sh, ctx, &pop)).offset(0.0, h - ctx.h);
                        glass(p, st, &pop, panel);
                        view(p, st, ctx, &pop, panel);
                    }
                }
            }
            Some(x) => {
                let r = rect(40.0, 40.0, w - 80.0, h - 80.0);
                glass(p, st, x, r);
                view(p, st, ctx, x, r);
            }
        }
    })?;
    Ok((pw, ph, px))
}

#[test]
fn codeburn_without_quota_obeys_claude_and_account_visibility() {
    use crate::jobs::Provider;
    use crate::views::widgets::spend_providers;
    use lunet_core::config::Seat;
    let mut st = demo(true, None, None);
    st.cfg.ai.claude = true;
    st.found.claude_sessions = true;
    st.cfg.ai.codex = false;
    assert_eq!(spend_providers(&st), [(Provider::Claude, true)]);
    st.accounts.clear();
    assert_eq!(spend_providers(&st), [(Provider::Claude, true)]);
    st.cfg.ai.accounts.insert("claude".into(), Seat::Hidden);
    assert!(spend_providers(&st).is_empty());
    st.cfg.ai.accounts.clear();
    st.cfg.ai.claude = false;
    assert!(spend_providers(&st).is_empty());
    st.cfg.ai.claude = true;
    st.found.claude_sessions = false;
    assert!(spend_providers(&st).is_empty());
}

#[test]
fn monitor_and_power_overrides_are_reversible_and_keep_settings_scale() {
    use lunet_core::tools::{Display,Feature as F};
    use lunet_core::config::Size;
    let mut st=demo(true,None,None);
    let m=os::util::Monitor{id:66,name:"panel".into(),x:0,y:0,w:1920,h:1080,scale:1.25,primary:true};
    st.extra.monitors.push(m);
    st.cfg.general.size = Size::Normal;
    let m = &st.extra.monitors[0];
    st.cfg.tools.displays.insert(m.name.clone(), Display { size: Some(Size::Tiny), opacity: Some(60), hidden: vec![Island::Pill] });
    st.cfg.tools.enable(F::Displays, true);
    assert_eq!(st.bar_factor(m), Size::Tiny.factor());
    assert!(st.hidden_widgets(m.id).contains(&Island::Pill));
    assert!(!st.hidden_widgets(77).contains(&Island::Pill));
    st.cfg.tools.enable(F::Battery, true);
    st.cfg.tools.battery_size = Size::Small;
    st.cfg.tools.battery_effects = false;
    let b = os::power::Battery { percent: 55, plugged: false, charging: false, saver: false, minutes: Some(90) };
    st.battery = Some(b);
    st.cfg.tools.on_battery_hide=vec![Island::Pill];
    assert_eq!(st.hidden_widgets(m.id).iter().filter(|i|**i==Island::Pill).count(),2);
    st.cfg.tools.displays.get_mut(&m.name).unwrap().hidden.clear();
    assert!(st.hidden_widgets(m.id).contains(&Island::Pill));
    st.cfg.tools.on_battery_hide.clear();
    assert!(!st.hidden_widgets(m.id).contains(&Island::Pill));
    assert_eq!(st.bar_factor(m), Size::Small.factor());
    assert!(st.reduced());
    st.battery = Some(os::power::Battery { plugged: true, ..b });
    assert_eq!(st.bar_factor(m), Size::Tiny.factor());
    assert!(!st.reduced());
    st.cfg.tools.enable(F::Displays, false);
    assert_eq!(st.bar_factor(m), Size::Normal.factor());
    assert_eq!(st.cfg.general.size, Size::Normal);
    st.extra.fullscreen = true;
    st.cfg.tools.enable(F::Game, true);
    assert!(st.reduced());
    st.cfg.tools.enable(F::Game, false);
    assert!(!st.reduced());
}

#[test]
fn settings_search_reaches_every_optional_feature_in_both_states() {
    use lunet_core::tools::Feature;
    use std::collections::BTreeMap;
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED).unwrap() };
    let _queue = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
    };
    let gfx = Gfx::new().unwrap();
    let mut st = demo(true, None, None);
    let ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 0, monitor: 1, w: 1536., h: 864. };
    for value in [false, true] {
        for f in Feature::ALL {
            st.cfg.tools.enable(f, value);
        }
        st.drafts.remove(&Field::SettingsQuery);
        let mut targets = BTreeMap::new();
        gfx.offscreen(640, 512, 1., |p| {
            p.inner(rect(0., 0., 640., 16000.), |p| {
                for page in Page::ALL {
                    let mut ui = Ui::new(p, &st, ctx);
                    views::body(&mut ui, &What::Settings(page));
                    // Opening a tool must not also turn its parent option off.
                    for s in &ui.out.spots {
                        if matches!(s.act, Act::Toggle(What::Deck(_))) {
                            assert!(value);
                            let hit = ui.out.spots.iter().rfind(|x| x.r.contains(s.r.cx(), s.r.cy())).unwrap();
                            assert!(std::ptr::eq(s, hit));
                        }
                    }
                    for s in &ui.out.spots {
                        if let Act::Tool(crate::tools::Action::Feature(f)) = s.act {
                            assert!(matches!(s.role,crate::ui::Role::Toggle(v) if v==value));
                            if matches!(f, Feature::Downloads | Feature::Sensors | Feature::Discord | Feature::Spaces) {
                                let controls = ui.out.spots.iter().filter(|x| s.r.contains(x.r.cx(), x.r.cy()) && matches!(x.act, Act::Toggle(What::Deck(_)))).count();
                                assert_eq!(controls, usize::from(value), "{f:?}");
                                let hit = ui.out.spots.iter().rfind(|x| x.r.contains(s.r.right() - 35., s.r.cy())).unwrap();
                                assert!(std::ptr::eq(hit, s));
                            }
                            assert!(s.r.h >= 32. && s.r.w >= 300.);
                            assert!(targets.insert(f, (page, s.label.clone(), s.r.y)).is_none(), "duplicate {f:?}");
                        }
                    }
                }
            })
        })
        .unwrap();
        assert_eq!(targets.len(), Feature::ALL.len(), "{targets:?}");
        st.drafts.insert(Field::SettingsQuery,TextBox::new(crate::extras::VERSION));
        gfx.offscreen(640,320,1.,|p|{
            p.inner(rect(0.,0.,640.,1300.),|p|{
                let mut ui=Ui::new(p,&st,ctx);
                views::body(&mut ui,&What::Settings(Page::General));
                let mut found=std::collections::BTreeSet::new();
                for spot in &ui.out.spots{
                    if let Act::Tool(crate::tools::Action::Feature(f))=spot.act{
                        assert!(matches!(spot.role,crate::ui::Role::Toggle(v) if v==value));
                        let top=ui.out.spots.iter().rfind(|x|x.r.contains(spot.r.cx(),spot.r.cy())).unwrap();
                        assert!(std::ptr::eq(top,spot));
                        assert!(found.insert(f));
                    }
                }
                assert_eq!(found,crate::extras::NEW.into_iter().collect());
            });
        }).unwrap();
        for (f, (page, title, y)) in targets {
            st.drafts.insert(Field::SettingsQuery, TextBox::new(&title));
            gfx.offscreen(640, 240, 1., |p| {
                let mut ui = Ui::new(p, &st, ctx);
                views::body(&mut ui, &What::Settings(Page::General));
                assert!(ui.out.spots.iter().any(|s| matches!(&s.act,Act::FindSetting(p,h,t) if *p==page&&(*h-y).abs()<4.1&&t==&title)), "not indexed {f:?} {title} at {y}");
            })
            .unwrap();
        }
    }
}

#[test]
fn weather_symbols_have_unique_transparent_silhouettes() {
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED).unwrap() };
    let _queue = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
    };
    let gfx = Gfx::new().unwrap();
    let st = demo(true, None, None);
    let ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 0, monitor: 1, w: 1536., h: 864. };
    for size in [17u32, 19, 48] {
        let mut seen = std::collections::HashSet::new();
        for (code, day) in [(0, true), (0, false), (2, true), (2, false), (3, true), (45, true), (63, true), (71, true), (95, true)] {
            let sky = lunet_core::feeds::sky(code);
            let pixels = gfx.offscreen(size, size, 1., |p| {
                let area = p.area();
                views::bar::sky_icon(&Ui::new(p, &st, ctx), area, sky, day, size as f32);
            }).unwrap();
            let filled = pixels.chunks_exact(4).filter(|p| p[3] > 128).count() as f32 / (size * size) as f32;
            assert!((0.10..0.82).contains(&filled), "{size}px {sky:?}: {filled}");
            assert!(seen.insert(pixels), "{size}px {sky:?} day={day}");
        }
    }
}

#[test]
fn weather_composites_only_when_animated_and_open() {
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED).unwrap() };
    let _queue = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
    };
    let gfx = Gfx::new().unwrap();
    let mut st = demo(true, None, None);
    let ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 0, monitor: 1, w: 1536., h: 864. };
    let feature = lunet_core::tools::Feature::Weather;
    for sky in [Sky::Rain, Sky::Snow, Sky::Cloudy, Sky::Storm, Sky::Partly, Sky::Fog, Sky::Clear] {
        st.weather.as_mut().unwrap().sky = sky;
        for (enable, motion, game) in [(true, true, false), (false, true, false), (true, false, false), (true, true, true)] {
            st.cfg.tools.enable(feature, enable);
            st.look.animations = motion;
            st.cfg.tools.enable(lunet_core::tools::Feature::Game, game);
            st.extra.fullscreen = game;
            gfx.offscreen(400, 376, 1., |p| {
                let out = view(p, &st, ctx, &What::Weather, rect(0., 0., 400., 376.));
                assert_eq!(!out.sprites.is_empty(), enable && motion && !game);
                assert!(out.sprites.len() <= 24);
                for s in out.sprites {
                    if let crate::ui::Drawn::Weather(m) = s.draw {
                        let v = gfx.compositor.CreateSpriteVisual().unwrap();
                        lunet_compose::parts::drift(&v, &m.frames(1.25), m.ms).unwrap();
                    }
                }
            })
            .unwrap();
        }
    }
}
#[test]
#[ignore = "writes reference frames into a specified QA directory"]
fn render_weather_motion_reference() {
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED).unwrap() };
    let _queue = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
    };
    let gfx = Gfx::new().unwrap();
    let dir = std::path::PathBuf::from(std::env::var_os("LUNET_SKY_FRAMES").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    lunet_core::i18n::set_language("uk");
    gfx.shared.set_locale(lunet_core::i18n::tag());
    for (sky, name, town, t) in [(Sky::Rain, "rain", "Львів", 7.), (Sky::Snow, "snow", "Яремче", -3.)] {
        let mut st = demo(true, None, None);
        st.cfg.weather.town.as_mut().unwrap().name = town.into();
        let w = st.weather.as_mut().unwrap();
        w.day = true;
        w.sky = sky;
        w.temp = t;
        w.feels = t - 2.;
        w.humidity = 84.;
        w.wind = 11.;
        for (i, h) in w.hours.iter_mut().enumerate() {
            h.1 = t - i as f32 * 0.22;
            h.2 = if i < 9 { sky } else { Sky::Cloudy };
            h.3 = (87. - 5. * i as f32).max(0.);
        }
        for (i, d) in w.days.iter_mut().enumerate() {
            d.1 = t - 4. + i as f32 * 0.6;
            d.2 = t + 1. + i as f32 * 0.7;
            d.3 = if i % 3 == 2 { Sky::Cloudy } else { sky };
        }
        for n in 0..300 {
            st.extra.render_time = n as f32 / 30.;
            let (w, h, px) = paint(&gfx, &st, &[What::Weather], 1.5, None).unwrap();
            os::image::save_png(&dir.join(format!("{name}{n:03}.png")), &Pixels { w, h, bgra: px }).unwrap();
        }
    }
}

#[test]
#[ignore = "saves the two surface and hourly forecast regression fixtures"]
fn render_tray_and_hour_rollover() {
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED).unwrap() };
    let _queue = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
    };
    let dir = std::path::PathBuf::from(std::env::var_os("LUNET_TRAY_QA").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    lunet_core::i18n::set_language("uk");
    let gfx = Gfx::new().unwrap();
    gfx.shared.set_locale(lunet_core::i18n::tag());
    let mut st = demo(true, None, None);
    st.now = st.day.at(21 * 60 + 13);
    st.code = None;
    let weather = st.weather.as_mut().unwrap();
    assert!(weather.advance(st.now, st.now));
    assert_eq!(weather.hours[0].0, st.day.at(21 * 60));
    st.cfg.bar.continuous = true;
    st.cfg.bar.obsidian = true;
    st.cfg.bar.show_charge = false;
    st.cfg.bar.show_bell = false;
    st.cfg.bar.show_bluetooth = false;
    st.cfg.general.show_date = false;
    st.cfg.bar.order = vec![Island::Apps, Island::Status, Island::Tray, Island::ShowDesktop];
    st.input_code = "UK".into();
    st.sound.volume = 0.24;
    for key in ["one", "two"] {
        let mut pin = os::tray::Icon::default();
        pin.pin_key = key.into();
        pin.tip = key.into();
        pin.image = Some(std::sync::Arc::new(os::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }));
        st.tray.push(pin);
        st.cfg.bar.tray_pins.push(key.into());
    }
    st.cfg.tools.icon_order = ["pin:one", "pin:two", "weather", "language", "network", "sound", "battery", "clock"].map(str::to_owned).into();
    for (name, views) in [("bar", vec![]), ("weather", vec![What::Weather])] {
        let (w, h, bgra) = paint(&gfx, &st, &views, 2., None).unwrap();
        os::image::save_png(&dir.join(format!("{name}.png")), &Pixels { w, h, bgra }).unwrap();
    }
}

#[test]
fn continuous_controls_keep_their_real_actions() {
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED).unwrap() };
    let _queue = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
    };
    let gfx = Gfx::new().unwrap();
    let mut video = demo(true, None, None);
    let preview = pick(&mut video, "video-preview").unwrap().remove(0);
    let screen = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 0, monitor: 1, w: 1536.0, h: 864.0 };
    gfx.offscreen(256, 240, 1.0, |p| {
        let out = view(p, &video, screen, &preview, rect(0.0,0.0,256.0,240.0));
        assert!(out.thumbs.iter().any(|(id,_)| *id == 401));
        for d in [-10,10] {
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::Media(os::media::Cmd::Preview(1, os::media::Button::Jump(n))) if n == d)));
        }
    }).unwrap();
    let mut st = demo(true, None, None);
    st.cfg.bar.continuous = true;
    st.cfg.bar.order = vec![Island::Cpu, Island::Memory, Island::Disk, Island::Network, Island::Apps, Island::Ai, Island::Pill, Island::Status, Island::ShowDesktop];
    st.cfg.ai.detail = lunet_core::config::Detail::Numbers;
    let media = st.track.take();
    st.code = None;
    st.events.clear();
    st.own.clear();
    assert_eq!(st.pill(), Pill::Idle);
    st.minimized_settings = Some((Page::Look, 0.0));
    let mut ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 0, monitor: 1, w: 1536.0, h: 864.0 };
    let items = layout::islands(&st, &gfx.shared, &mut ctx, None);
    assert_eq!(items.len(), st.cfg.bar.order.len());
    gfx.offscreen(1536, 64, 1.0, |p| {
        for (i, r) in &items {
            let out = view(p, &st, ctx, &What::Island(*i), r.offset(0.0, 64.0 - ctx.h));
            let has = |what: What| out.spots.iter().any(|s| matches!(&s.act, Act::Toggle(w) | Act::Open(w) if w == &what));
            match i {
                Island::Apps => {
                    assert!(has(What::Start));
                    let gear = out.sprites.iter().find(|s| s.key == "lunet:settings").unwrap();
                    assert!(gear.magnify && has(What::Settings(Page::Look)));
                    assert!(!out.spots.iter().any(|s| s.label == tr("Search")));
                    assert!(out.spots.iter().any(|s| matches!(&s.act, Act::App(_))));
                }
                Island::Status => {
                    assert!(has(What::Quick(Quick::Main)));
                    assert!(!has(What::Quick(Quick::Tray)));
                    assert!(has(What::Home));
                }
                Island::ShowDesktop => assert!(out.spots.iter().any(|s| matches!(&s.act, Act::ShowDesktop))),
                Island::Pill => {
                    assert!(has(What::Home));
                    let home = &out.spots[0];
                    assert_eq!(home.r.w, home.r.h);
                }
                _ => assert!(has(What::Widget(*i)), "{i:?}"),
            }
        }
    })
    .unwrap();

    let order = st.cfg.bar.order.clone();
    for continuous in [true, false] {
        let mut ctx = ctx;
        st.cfg.bar.continuous = continuous;
        st.cfg.bar.show_home = false;
        let idle = layout::islands(&st, &gfx.shared, &mut ctx, None);
        assert!(!idle.iter().any(|(i, _)| *i == Island::Pill));
        assert!(idle.iter().any(|(i, _)| *i == Island::Status));
        let expanded = layout::islands(&st, &gfx.shared, &mut ctx, Some((Island::Pill, (456., 480.))));
        assert!(expanded.iter().any(|(i, r)| *i == Island::Pill && r.h >= 480.));
        st.volume_until = Some(Instant::now() + Duration::from_secs(10));
        assert!(layout::islands(&st, &gfx.shared, &mut ctx, None).iter().any(|(i, _)| *i == Island::Pill));
        st.volume_until = None;
        st.cfg.bar.show_home = true;
        assert!(layout::islands(&st, &gfx.shared, &mut ctx, None).iter().any(|(i, _)| *i == Island::Pill));
        assert_eq!(st.cfg.bar.order, order);
    }
    st.cfg.bar.continuous = true;

    let mut custom = st.cfg.clone();
    custom.bar.show_home = false;
    custom.bar.show_sound = false;
    custom.bar.show_network = false;
    custom.bar.show_battery = false;
    custom.bar.show_mic = false;
    custom.bar.show_camera = false;
    custom.ai.codex_color = "#38dfc4".into();
    let original = std::mem::replace(&mut st.cfg,custom);
    assert_eq!(views::bar::codex_color(&st),rgb(0x38dfc4));
    let minimal = views::bar::size(&st,&gfx.shared,ctx,Island::Status).0;
    st.cfg.general.show_date = false;
    let time_only = views::bar::size(&st,&gfx.shared,ctx,Island::Status);
    assert!(time_only.0 < minimal);
    gfx.offscreen(time_only.0.ceil() as u32, time_only.1.ceil() as u32, 1.0, |p| {
        let out = view(p, &st, ctx, &What::Island(Island::Status), p.area());
        assert!(out.spots.iter().any(|spot| matches!(spot.act, Act::Toggle(What::Home))));
    }).unwrap();
    st.cfg.general.show_date = true;
    st.cfg.bar.show_bell = true;
    st.cfg.bar.show_bluetooth = true;
    assert!(views::bar::size(&st,&gfx.shared,ctx,Island::Status).0 > minimal + 20.0);
    st.cfg = original;
    {
        use lunet_core::tools::Feature as F;
        let cfg = st.cfg.clone();
        for visible in [true, false] {
            st.cfg.bar.show_sound = visible;
            for enabled in [false, true] {
                st.cfg.tools.enable(F::Output, enabled);
                let dim = views::bar::size(&st, &gfx.shared, ctx, Island::Status);
                gfx.offscreen(dim.0.ceil() as u32, dim.1.ceil() as u32, 1., |p| {
                    let row = view(p, &st, ctx, &What::Island(Island::Status), p.area());
                    let speaker = row.spots.iter().find(|s| matches!(s.act, Act::Tool(crate::tools::Action::Audio)));
                    assert_eq!(speaker.is_some(), visible);
                    if let Some(s) = speaker {
                        let tip = s.tip.as_deref().unwrap();
                        assert!(tip.contains(&views::bar::percent(st.sound.volume)));
                        assert_eq!(tip.contains(lunet_core::i18n::tr("Ctrl + wheel to switch audio output")), enabled);
                    }
                    if let Some(s) = speaker {
                        let hit = row.spots.iter().rfind(|x| x.r.contains(s.r.cx(), s.r.cy())).unwrap();
                        assert!(std::ptr::eq(hit, s));
                    }
                })
                .unwrap();
            }
        }
        st.cfg = cfg;
    }
    // Adjacent by default but always individually clickable and movable.
    {
        use crate::ui::Density;
        let saved = st.cfg.clone();
        st.cfg.bar.show_bell = true;
        st.cfg.bar.show_bluetooth = true;
        for (density, scale) in [(Density::Regular, 1.), (Density::Close, 1.25), (Density::Compact, 1.5), (Density::Minimal, 2.)] {
            let cx = Ctx { density, ..ctx };
            let cell = if density.compact() { 26. } else { 30. };
            for mask in 0u8..16 {
                st.cfg.bar.show_network = mask & 1 != 0;
                st.cfg.bar.show_sound = mask & 2 != 0;
                st.cfg.bar.show_battery = mask & 4 != 0;
                st.cfg.bar.show_charge = mask & 8 != 0;
                let dim = views::bar::size(&st, &gfx.shared, cx, Island::Status);
                gfx.offscreen((dim.0 * scale).ceil() as u32, (dim.1 * scale).ceil() as u32, scale, |p| {
                    let row = view(p, &st, cx, &What::Island(Island::Status), p.area());
                    let buttons: Vec<_> = row.spots.iter().filter(|s| matches!(s.unit.as_deref(), Some("network" | "sound" | "battery"))).collect();
                    assert_eq!(buttons.len(), (mask & 7).count_ones() as usize);
                    for (i, button) in buttons.iter().enumerate() {
                        assert_eq!(button.r.x, buttons[0].r.x + cell * i as f32);
                        let charge = button.unit.as_deref() == Some("battery") && st.cfg.bar.show_charge;
                        assert_eq!(button.r.w > cell, charge);
                        assert!(button.tip.is_some());
                        for x in [button.r.x + 0.1, button.r.right() - 0.1] {
                            let hit = row.spots.iter().rfind(|s| s.r.contains(x, button.r.cy())).unwrap();
                            assert_eq!(hit.unit, button.unit);
                        }
                    }
                }).unwrap();
            }
        }
        st.cfg = saved;
    }
    // Swapping a system control and a pin must preserve both hit actions.
    {
        let restored = st.cfg.clone();
        let index = st.tray.len();
        let mut pin = os::tray::Icon::default();
        pin.pin_key = "demo-pin".into();
        pin.tip = "Demo".into();
        pin.image = Some(std::sync::Arc::new(os::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }));
        st.tray.push(pin);
        st.cfg.bar.tray_pins = vec!["demo-pin".into()];
        st.cfg.bar.show_sound = true;
        st.cfg.bar.show_network = true;
        st.cfg.bar.show_bell = true;
        st.cfg.bar.show_battery = true;
        st.cfg.tools.icon_order = ["sound", "pin:demo-pin", "bell", "network", "clock", "battery"].map(str::to_owned).into();
        st.cfg.tools.repair();
        for continuous in [false, true] {
            st.cfg.bar.continuous = continuous;
            for tray_enabled in [true, false] {
                st.cfg.bar.order = if tray_enabled { vec![Island::Apps, Island::Tray, Island::Status] } else { vec![Island::Apps, Island::Status] };
                let mut keys = vec![];
                for lane in [Island::Tray, Island::Status] {
                    if lane == Island::Tray && !tray_enabled { continue; }
                    let size = views::bar::size(&st, &gfx.shared, ctx, lane);
                    // offscreen takes physical pixels, the layout uses DIPs.
                    gfx.offscreen((size.0 * 1.25).ceil() as u32, (size.1 * 1.25).ceil() as u32, 1.25, |p| {
                        let row = view(p, &st, ctx, &What::Island(lane), p.area());
                        for item in row.spots.iter().filter(|spot| spot.unit.is_some()) {
                            let key = item.unit.as_deref().unwrap();
                            if key == "sound" {
                                assert!(matches!(item.act, Act::Tool(crate::tools::Action::Audio)));
                                assert!(item.tip.as_ref().unwrap().contains('%'));
                            }
                            if matches!(key, "pin:demo-pin" | "sound" | "network") {
                                assert_eq!(item.r.w, if ctx.density.compact() { 26. } else { 30. });
                                assert_eq!(item.r.h, views::bar::H);
                            }
                            if key == "pin:demo-pin" { assert!(matches!(item.act, Act::Tray(i) if i == index)); }
                            keys.push(key.to_string());
                        }
                    }).unwrap();
                }
                for key in ["sound", "clock", "network"] {
                    assert_eq!(keys.iter().filter(|k| k.as_str() == key).count(), 1, "{keys:?}");
                }
                assert_eq!(keys.iter().any(|k| k == "pin:demo-pin"), tray_enabled);
                if tray_enabled {
                    let ordered: Vec<_> = keys.iter().map(String::as_str)
                        .filter(|k| matches!(*k, "sound" | "pin:demo-pin" | "bell" | "network" | "clock" | "battery")).collect();
                    assert_eq!(ordered, ["sound", "pin:demo-pin", "bell", "network", "clock", "battery"]);
                }
            }
        }
        // Reordering pins can put sound and battery on opposite surfaces.
        // Compare screen coordinates, not local coordinates within a surface.
        let input = std::mem::replace(&mut st.input_code, "UK".into());
        let weather = st.weather.take();
        let mut second = os::tray::Icon::default();
        second.pin_key = "other-pin".into();
        second.image = st.tray[index].image.clone();
        second.tip = "Second".into();
        st.tray.push(second);
        st.cfg.bar.tray_pins.push("other-pin".into());
        st.cfg.bar.show_charge = false;
        st.cfg.bar.show_bell = false;
        st.cfg.bar.show_bluetooth = false;
        st.cfg.general.show_date = false;
        st.cfg.bar.continuous = true;
        st.cfg.bar.obsidian = true;
        st.cfg.tools.speech_button = false;
        for reverse in [true, false] {
            let (first, last) = if reverse { (Island::Status, Island::Tray) } else { (Island::Tray, Island::Status) };
            st.cfg.bar.order = vec![Island::Pill, Island::Apps, first, last];
            st.cfg.tools.icon_order = if reverse {
                ["pin:demo-pin", "pin:other-pin", "language", "network", "sound", "battery", "clock"]
            } else {
                ["network", "sound", "battery", "language", "pin:other-pin", "pin:demo-pin", "clock"]
            }.map(str::to_owned).into();
            for (spacing, scale) in [(lunet_core::config::AppSpacing::Roomy, 1.4), (lunet_core::config::AppSpacing::Compact, 1.25)] {
                st.cfg.bar.app_spacing = spacing;
                for grown in [None, Some((Island::Pill, (320., 280.)))] {
                    let mut cx = ctx;
                    let placed = layout::islands(&st, &gfx.shared, &mut cx, grown);
                    let mut buttons = vec![];
                    for lane in [first, last] {
                        let bounds = placed.iter().find(|(i, _)| *i == lane).unwrap_or_else(|| panic!("missing {lane:?} in {placed:?}")).1;
                        gfx.offscreen((bounds.w * scale).ceil() as u32, (bounds.h * scale).ceil() as u32, scale, |p| {
                            let row = view(p, &st, cx, &What::Island(lane), p.area());
                            for s in row.spots.iter().filter(|s| matches!(s.unit.as_deref(), Some("network" | "sound" | "battery"))) {
                                buttons.push((lane, bounds.x + s.r.cx()));
                            }
                        }).unwrap();
                    }
                    assert_eq!(buttons.len(), 3);
                    assert_eq!((buttons[1].0, buttons[2].0), (first, last), "{buttons:?}");
                    let step = if cx.density.compact() { 26. } else { 30. };
                    for pair in buttons.windows(2) {
                        assert_eq!(pair[1].1 - pair[0].1, step, "{buttons:?}");
                    }
                }
            }
        }
        st.input_code = input;
        st.weather = weather;
        st.tray.truncate(index);
        st.cfg = restored;
    }
    {
        let cfg = st.cfg.clone();
        let input_code = st.input_code.clone();
        let exe = st.wins.last().unwrap().exe.clone();
        st.wins.last_mut().unwrap().exe = r"C:\Apps\Discord.exe".into();
        st.input_code = "UK".into();
        st.cfg.tools.enable(lunet_core::tools::Feature::Discord, true);
        st.cfg.bar.order = vec![Island::Ai, Island::Pill, Island::Apps, Island::Status, Island::ShowDesktop];
        st.cfg.tools.icon_order = ["language", "discord", "clock"].map(str::to_owned).into();
        st.cfg.tools.icon_anchors.insert("discord".into(), Island::Apps);
        st.cfg.tools.icon_anchors.insert("language".into(), Island::Pill);
        for continuous in [true, false] {
            st.cfg.bar.continuous = continuous;
            let mut cx = ctx;
            let places = layout::islands(&st, &gfx.shared, &mut cx, None);
            let mut ids = vec![];
            for (i, r) in places {
                if !matches!(i, Island::Controls(_) | Island::Status) { continue; }
                gfx.offscreen(r.w.ceil() as u32, r.h.ceil() as u32, 1.25, |p| {
                    let row = view(p, &st, cx, &What::Island(i), p.area());
                    for spot in &row.spots {
                        match spot.unit.as_deref() {
                            Some("language") => assert!(matches!(spot.act, Act::SwitchLayout)),
                            Some("discord" | "clock") => {}
                            _ => continue,
                        }
                        ids.push((i, spot.unit.clone().unwrap()));
                    }
                }).unwrap();
            }
            assert_eq!(ids, [
                (crate::icon_order::lane(Island::Pill), "language".into()),
                (crate::icon_order::lane(Island::Apps), "discord".into()),
                (Island::Status, "clock".into()),
            ]);
        }
        st.cfg = cfg;
        st.input_code = input_code;
        st.wins.last_mut().unwrap().exe = exe;
    }
    let battery = st.battery;
    let display = (st.cfg.bar.show_charge, st.cfg.bar.show_battery);
    st.cfg.bar.show_battery = true;
    for (charging, plugged, minutes) in [(false, false, Some(312)), (false, false, None), (true, true, Some(312)), (false, true, Some(312))] {
        let b = os::power::Battery { percent: 78, charging, plugged, saver: false, minutes };
        st.battery = Some(b);
        for show in [true, false] {
            st.cfg.bar.show_charge = show;
            let dim = views::bar::size(&st, &gfx.shared, ctx, Island::Status);
            gfx.offscreen(dim.0.ceil() as u32, dim.1.ceil() as u32, 1.0, |p| {
                let out = view(p, &st, ctx, &What::Island(Island::Status), p.area());
                let target = out.spots.iter().find(|s| s.label == tr("Battery")).unwrap();
                let tip = target.tip.as_ref().unwrap();
                assert!(tip.contains(&lunet_core::i18n::percent(b.percent)));
                assert_eq!(tip.contains(&lunet_core::i18n::span(312 * 60)), !charging && !plugged && minutes.is_some());
                assert!(matches!(target.act, Act::Toggle(What::Quick(Quick::Main))));
                let hit = out.spots.iter().rev().find(|s| s.r.contains(target.r.cx(), target.r.cy())).unwrap();
                assert_eq!(hit.label, tr("Battery"));
                assert_eq!(target.r.w > 30., show);
            }).unwrap();
        }
    }
    (st.cfg.bar.show_charge, st.cfg.bar.show_battery) = display;
    st.battery = battery;
    // Exercise the real compositor and its hit regions on a test surface
    // outside the desktop, without taking over the taskbar or keyboard.
    use crate::overlay::{Overlay, Panel, Shown, Side, Slot};
    crate::win::register().unwrap();
    st.cfg.bar.floating_panels = true;
    st.cfg.bar.obsidian = true;
    st.cfg.bar.order.retain(|i| *i != Island::Ai);
    st.cfg.bar.order.insert(0, Island::Ai);
    st.cfg.ai.detail = lunet_core::config::Detail::Names;
    assert_eq!(views::bar::featured_plan(&st).unwrap().0.id, "codex");
    assert_eq!(st.glass_palette(true).tint.0, rgb(0x050505));
    let monitor = os::util::Monitor { id: 1, name: "test".into(), x: -30000, y: -30000, w: 1920, h: 1080, scale: 1.25, primary: false };
    let motion = lunet_motion::Motion::default();
    let mut o = Overlay::new(&gfx, &st, &monitor).unwrap();
    o.exercise_backdrop(&mut st, motion);
    o.restyle(&st, motion, false, None).unwrap();
    for shade in [rgb(0x152846), rgb(0x402718)] {
        o.tint_bar(&st, shade);
        assert_eq!(o.bar_color, Some(shade));
    }
    let mut shown = Shown::default();
    // Exercise actual composition and input windows off-screen. A stale hide
    // timer after a rapid Alt+Tab must never hide the returned taskbar.
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    // Walk actual pixel centres across the row, including the former
    // gutters and both vertical edges of a continuous taskbar at 125% DPI.
    for i in [Island::Apps, Island::Status] {
        let surface = o.surface(Slot::Bar(i)).unwrap();
        let buttons = &surface.page.out.spots;
        assert!(buttons.len() >= 2);
        let r = surface.rect;
        for pair in buttons.windows(2) {
            assert!((pair[0].r.right() - pair[1].r.x).abs() < 0.01);
        }
        let first = buttons.first().unwrap().r.x;
        let last = buttons.last().unwrap().r.right();
        for pixel in 0..(r.w * monitor.scale).ceil() as i32 {
            let x = (pixel as f32 + 0.5) / monitor.scale;
            if x < first || x >= last { continue; }
            for y in [r.cy(), o.ctx.h - 0.2, o.ctx.h - layout::strip_height(&st) + 0.2] {
                let target = o.hit(&st, r.x + x, y);
                assert!(matches!(target, Some((Slot::Bar(k), Some(_))) if k == i), "{i:?} gap at {x}, {y}");
            }
        }
    }
    let visible = |h: isize| unsafe {
        use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsWindowVisible};
        IsWindowVisible(HWND(h as _)).as_bool()
    };
    for reduced in [true, false] {
        let m = lunet_motion::Motion { reduced, ..motion };
        for settle in [false, true, false, false, true, false] {
            o.keep_off(&st, true);
            o.vanish(true);
            o.step_aside(&st, m, Side::Gone, None);
            assert!(!visible(o.input));
            if settle {
                o.tick(Instant::now() + Duration::from_secs(3));
                assert!(!visible(o.show));
            }
            o.keep_off(&st, false);
            o.vanish(false);
            o.step_aside(&st, m, Side::Here, None);
            o.tick(Instant::now() + Duration::from_secs(4));
            assert!(visible(o.show) && visible(o.input));
            assert_eq!(o.side, Side::Here);
        }
    }
    for &style in lunet_core::config::StripStyle::ALL {
        st.cfg.bar.backgrounds[3].enabled = true;
        st.cfg.bar.backgrounds[3].style = style;
        shown.panel = Some(Panel { what: What::Start, monitor: 1, from: rect(700.0, 824.0, 36.0, 36.0) });
        o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
        assert!(!o.wants_tint(&shown));
        let menu = o.surface(Slot::Pop).unwrap();
        assert!((menu.rect.cx() - o.ctx.w * 0.5).abs() < 0.5);
        let actions = &menu.page.out.spots;
        for i in [Island::Cpu, Island::Memory, Island::Disk, Island::Network] {
            assert!(actions.iter().any(|a| matches!(a.act, Act::StartSystem(Some(w),0) if i == w)));
        }
        assert!(actions.iter().any(|a| matches!(&a.act, Act::Url(u) if u == "ms-settings:mobile-devices-addphone")));
    }
    let original = o.surface(Slot::Pop).unwrap().rect;
    for i in [Island::Cpu,Island::Memory,Island::Disk,Island::Network] {
        st.start_system = Some(i);
        o.refresh(&st,motion,&shown,views::topic::ALL).unwrap();
        let panel = o.surface(Slot::Pop).unwrap();
        assert_eq!(panel.what,What::Start);
        assert_eq!(panel.rect.w,original.w);
        assert_eq!(panel.rect.h,original.h);
        assert!(panel.page.out.spots.iter().any(|s| matches!(s.act,Act::StartSystem(None,0))));
        assert!(panel.page.out.spots.iter().any(|s| matches!(s.act,Act::Field(Field::Search))));
        assert!(panel.page.spot(crate::surface::Place::Body(0)).is_some());
    }
    st.start_system = None;
    let menu = o.surface(Slot::Pop).unwrap();
    assert!((0..40).filter_map(|i| menu.page.spot(crate::surface::Place::Body(i))).any(|s|
        matches!((&s.act,&s.alt),(Act::StartFolder(a),Act::Open(What::Menu(Menu::FolderTile(b)))) if a==b)));
    st.start_folder = Some(0);
    o.refresh(&st,motion,&shown,views::topic::ALL).unwrap();
    let pop = o.surface(Slot::Pop).unwrap();
    assert_eq!(pop.rect.h,original.h);
    assert!(matches!(pop.page.hit(25.0,25.0).and_then(|p|pop.page.spot(p)).map(|s| &s.act),Some(Act::StartAll(false))));
    assert!(pop.page.out.spots.iter().any(|s| matches!(s.act,Act::EditFolder(0))));
    st.editing_folder = Some(0);
    st.field = Some(Field::FolderName);
    o.refresh(&st,motion,&shown,views::topic::VIEW | views::topic::EDIT).unwrap();
    let editing = o.surface(Slot::Pop).unwrap();
    let (entry, _) = editing.page.edit(Field::FolderName).unwrap();
    let hit = editing.page.hit(entry.cx(), entry.cy()).and_then(|p| editing.page.spot(p));
    assert!(matches!(hit.map(|s| &s.act),Some(Act::Field(Field::FolderName))));
    assert!(editing.page.out.spots.iter().any(|s| matches!(s.act,Act::Submit(Field::FolderName))));
    st.editing_folder = None;
    st.field = None;
    st.start_folder = None;
    st.drag_at = (200.0,225.0);
    st.moving_tile = Some(0);
    o.refresh(&st,motion,&shown,views::topic::ALL).unwrap();
    st.moving_tile = None;
    st.moving_app = Some("MSEdge".into());
    o.refresh(&st,motion,&shown,views::topic::ALL).unwrap();
    let menu = o.surface(Slot::Pop).unwrap();
    let mut targets = (0..60).filter_map(|i| menu.page.spot(crate::surface::Place::Body(i)));
    assert!(targets.clone().any(|s| matches!(s.act, Act::StartFolder(0))));
    assert!(targets.any(|s| matches!(s.act, Act::FavoriteSlot(0))));
    st.drag_favorite = true;
    st.favorite_target = Some(0);
    o.refresh(&st,motion,&shown,views::topic::ALL).unwrap();
    assert!(o.surface(Slot::Pop).unwrap().page.out.spots.iter().any(|s| matches!(s.act,Act::UnfavoriteDrop)));
    st.drag_favorite = false;
    st.favorite_target = None;
    st.moving_app = None;
    st.cfg.bar.backgrounds[3] = Default::default();
    shown.panel = None;
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    assert_eq!(o.input_bounds, (0, 1022, 1920, 58));
    st.track = media;
    assert_eq!(st.pill(), Pill::Media);
    use lunet_core::config::MusicEffect;
    for fx in [MusicEffect::Glow, MusicEffect::Pulse, MusicEffect::Flow] {
        st.cfg.bar.music_effect = fx;
        o.exercise_lights(&st, motion);
    }
    st.cfg.bar.music_effect = MusicEffect::Off;
    shown.panel = Some(Panel { what: What::Quick(Quick::Power), monitor: 1, from: rect(1400., 824., 40., 40.) });
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    let power = &o.surface(Slot::Pop).unwrap().page;
    assert_eq!(power.order().iter().filter_map(|p| power.spot(*p)).filter(|s| matches!(s.act, Act::ToggleSaver(1))).count(), 1);
    shown.panel.as_mut().unwrap().what = What::Quick(Quick::Main);
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    let quick = &o.surface(Slot::Pop).unwrap().page;
    assert!(quick.out.spots.iter().any(|s| matches!(s.act, Act::ToggleSaver(1))));
    assert!(quick.out.spots.iter().any(|s| matches!(s.act, Act::Open(What::Quick(Quick::Power)))));
    shown.panel = None;
    let music_width = views::bar::size(&st,&gfx.shared,ctx,Island::Pill).0;
    st.toast = Some(Toast { note: st.notes[0].clone(), until: Instant::now() + Duration::from_secs(10), to: To::Sender });
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    let status = &o.surface(Slot::Bar(Island::Status)).unwrap().page.out;
    let notice = status.toast.unwrap();
    let clock = status.spots.iter().find(|s| matches!(s.act,Act::Toggle(What::Home))).unwrap();
    assert!(clock.r.right() <= notice.x);
    let status_rect = o.island(Island::Status).unwrap();
    assert!(notice.y < 0. && notice.h > status_rect.h);
    let (slot, spot) = o.hit(&st,status_rect.x+notice.cx(),status_rect.y+notice.y+6.).unwrap();
    assert_eq!(slot, Slot::Bar(Island::Status));
    assert!(spot.is_some());
    assert!(!status.spots.iter().any(|s| matches!(s.act, Act::NoteDismiss(1))));
    assert!(status.spots.iter().any(|s| matches!(s.act, Act::NoteOpen(1, _)) && s.r == notice));
    assert_eq!(o.surface(Slot::Bar(Island::Status)).unwrap().glass.anchor().0,0.0);
    st.toast.as_mut().unwrap().to = To::Update;
    o.refresh(&st,motion,&shown,views::topic::NOTES).unwrap();
    let status = &o.surface(Slot::Bar(Island::Status)).unwrap().page.out;
    assert!(status.spots.iter().any(|s| matches!(s.act,Act::Open(What::Update)) && s.r == notice));
    assert!(!status.spots.iter().any(|s| matches!(s.act,Act::NoteDismiss(_))));
    assert_eq!(st.pill(), Pill::Media);
    assert!(o.surface(Slot::Bar(Island::Pill)).unwrap().page.out.spots.iter().any(|s| matches!(s.act, Act::Toggle(What::Player))));
    st.toast = None;
    o.refresh(&st, motion, &shown, views::topic::NOTES).unwrap();
    assert!(o.surface(Slot::Bar(Island::Status)).unwrap().page.out.toast.is_none());
    st.cfg.bar.equalizer = false;
    o.refresh(&st,motion,&shown,views::topic::ALL).unwrap();
    assert!(!o.has_wave());
    assert!(views::bar::size(&st,&gfx.shared,ctx,Island::Pill).0 < music_width);
    st.cfg.bar.equalizer = true;
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    for i in [Island::Pill, Island::Ai, Island::Cpu] {
        let r = o.island(i).unwrap();
        let (slot, place) = o.hit(&st, r.cx(), r.cy()).unwrap();
        assert_eq!(slot, Slot::Bar(i));
        assert!(place.is_some());
        let root = o.surface(slot).unwrap().glass.root.clone();
        for up in [true, false] {
            o.with(&st, motion, slot, |cx, s| s.page.hover(cx, if up { place } else { None })).unwrap().unwrap();
            o.lift(&st, i, up, motion);
            assert_eq!(root.Offset().unwrap().Y, 0.0, "{i:?} moved vertically");
        }
    }
    st.cfg.home.media = true;
    st.month = true;
    st.day = st.today().add_months(1);
    shown.panel = Some(Panel { what: What::Home, monitor: 1, from: o.island(Island::Pill).unwrap() });
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    let calendar = o.surface(Slot::Pop).unwrap();
    let bounds = calendar.page.out.calendar.unwrap();
    let today = calendar.page.out.spots.iter().find(|s| s.label == tr("Today") && matches!(s.act,Act::Day(_))).unwrap();
    assert!(today.r.w >= gfx.shared.measure(tr("Today"),13.0,600,None).0 + 16.);
    let month = calendar.page.out.spots.iter().find(|s| matches!(s.act,Act::Month)).unwrap();
    assert!(month.r.right() <= today.r.x);
    assert!(calendar.page.out.spots.iter().filter(|s|matches!(s.act, Act::Day(_)))
        .all(|s| bounds.contains(s.r.cx(),s.r.cy())));
    assert!(calendar.page.out.body.is_none_or(|(r,_)| r.bottom() <= bounds.y));
    assert!(!calendar.page.out.spots.iter().any(|s| matches!(s.act, Act::Media(_) | Act::Slide(crate::state::Slide::Seek))));
    let pill = o.surface(Slot::Bar(Island::Pill)).unwrap();
    assert!(pill.page.out.spots.iter().any(|s| matches!(s.act, Act::Toggle(What::Player))));
    // Clicking artwork may animate an icon only. No full-screen thumbnail,
    // no delayed window activation, and no geometry change on repeated input.
    st.cfg.bar.show_home = false;
    for i in [Island::Pill, Island::Ai] {
        let before = o.island(i).unwrap();
        for reduced in [false, true] {
            let m = lunet_motion::Motion { reduced, ..motion };
            for action in [crate::surface::Poke::Raise, crate::surface::Poke::Dip] {
                o.launch_pending = Some((i, action));
                o.refresh(&st, m, &shown, views::topic::VIEW).unwrap();
                assert!(o.launch_pending.is_none() && o.no_window_previews());
                let widget = o.surface(Slot::Bar(i)).unwrap();
                assert!(widget.launch_rect().is_some());
                assert_eq!(widget.rect, before);
                assert!(o.no_window_previews());
            }
        }
    }
    st.cfg.bar.show_home = true;
    let sample = o.bar_color;
    o.restyle(&st, motion, false, None).unwrap();
    assert_eq!(o.bar_color, sample);
    shown.panel = Some(Panel { what: What::Player, monitor: 1, from: o.island(Island::Pill).unwrap() });
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    let mini = o.surface(Slot::Pop).unwrap();
    assert!(mini.rect.h <= 117.0 && mini.rect.w <= 385.0);
    let home = &mini.page.out.spots;
    assert!(!home.iter().any(|s| matches!(s.act, Act::Tab(_) | Act::Timer(_) | Act::Month | Act::Field(_))));
    assert!(home.iter().any(|s| matches!(s.act, Act::Slide(crate::state::Slide::Seek))));
    for cmd in [os::media::Cmd::Jump(-10),os::media::Cmd::Jump(10),os::media::Cmd::Next, os::media::Cmd::Prev, os::media::Cmd::Toggle] {
        assert!(home.iter().any(|s| matches!(s.act, Act::Media(c) if c == cmd)));
    }
    shown.panel = None;
    st.month = false;
    st.track = None;
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    for i in [Island::Cpu, Island::Memory, Island::Disk, Island::Network, Island::Ai] {
        let r = o.island(i).unwrap();
        assert!(matches!(o.hit(&st, r.cx(), r.cy()), Some((Slot::Bar(id), Some(_))) if id == i));
        shown.panel = Some(Panel { what: What::Widget(i), monitor: 1, from: r });
        o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
        let pop = o.surface(Slot::Pop).unwrap();
        assert_eq!(pop.what, What::Widget(i));
        assert!(pop.rect.bottom() <= r.y && pop.rect.x >= 0.0 && pop.rect.right() <= ctx.w);
        if i == Island::Ai {
            let height = pop.rect.h;
            let ids: Vec<_> = pop
                .page
                .order()
                .into_iter()
                .filter_map(|place| match &pop.page.spot(place)?.act {
                    Act::LimitDetails(id) => Some(id.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(ids, ["codex", "claude"]);
            st.expanded_limit = Some("codex".into());
            o.refresh(&st, motion, &shown, views::topic::LIMITS | views::topic::VIEW).unwrap();
            assert!(o.surface(Slot::Pop).unwrap().rect.h > height);
            st.expanded_limit = None;
        }
    }
    shown.panel = None;
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    o.step_aside(&st, motion, Side::Gone, None);
    assert!(o.input_bounds.3 <= 3);
    o.step_aside(&st, motion, Side::Pill, None);
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    assert!(o.hit(&st, o.island(Island::Cpu).unwrap().cx(), ctx.h - 20.0).is_none());
    o.step_aside(&st, motion, Side::Here, None);
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    assert_eq!(o.input_bounds, (0, 1022, 1920, 58));

    // Use the compositor's real hit targets. No desktop apps are launched.
    st.tasks = (1..=120).map(|i| Task { id: format!("A{i}"), windows: vec![i], pinned: i <= 5 }).collect();
    st.active = 120;
    o.refresh(&st, motion, &shown, views::topic::APPS).unwrap();
    assert_eq!(o.ctx.density, Density::Minimal);
    let bar = o.surface(Slot::Bar(Island::Apps)).unwrap();
    let spots = &bar.page.out.spots;
    assert!(spots.windows(2).all(|s| s[0].r.right() <= s[1].r.x));
    assert!(spots.iter().any(|s| matches!(&s.act, Act::App(id) if id == "A120")));
    let more = spots.iter().find(|s| matches!(s.act, Act::Toggle(What::Widget(Island::Apps)))).unwrap();
    let anchor = more.r.offset(bar.rect.x, bar.rect.y);
    let what = What::Widget(Island::Apps);
    shown.panel = Some(Panel { what: what.clone(), monitor: 1, from: anchor });
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    let panel = o.surface(Slot::Pop).unwrap();
    assert!(panel.rect.y >= 0.0 && panel.rect.bottom() < anchor.y && panel.rect.right() <= o.ctx.w);
    let cells = panel.page.order();
    assert_eq!(cells.len(), st.tasks.len() - o.ctx.apps);
    assert!(cells.iter().all(|p| matches!(panel.page.spot(*p).unwrap().act, Act::App(_))));
    let last = *cells.last().unwrap();
    assert!(!panel.page.in_view(panel.page.place(last).unwrap()));
    assert!(o.with(&st, motion, Slot::Pop, |cx, s| s.page.scroll(cx, &what, 10000.0)).unwrap().unwrap());
    let panel = o.surface(Slot::Pop).unwrap();
    let r = panel.page.place(last).unwrap();
    assert!(panel.page.in_view(r));
    assert_eq!(panel.page.hit(r.cx(), r.cy()), Some(last));
    let capacity = o.ctx.apps;
    st.tasks.truncate(capacity + 2);
    st.active = 1;
    o.refresh(&st, motion, &shown, views::topic::APPS).unwrap();
    let short = o.surface(Slot::Pop).unwrap();
    assert_eq!(short.page.order().len(), 2);
    assert!(short.rect.w <= 300.0);
    shown.panel = None;
    st.tasks.truncate(5);
    o.refresh(&st, motion, &shown, views::topic::APPS).unwrap();
    assert_eq!(o.ctx.density, Density::Regular);
    assert_eq!(o.ctx.apps, 5);
    assert_eq!(o.input_bounds, (0, 1022, 1920, 58));

    st.wins.clear();
    let mut size = None;
    for &style in lunet_core::config::StripStyle::ALL {
        st.cfg.bar.backgrounds[0].style = style;
        st.cfg.bar.backgrounds[0].peek = false;
        st.cfg.bar.backgrounds[0].color = Some([15, 40, 123, 127]);
        shown.menu = Some(Panel { what: What::Menu(Menu::SettingsBackdrop(0)), monitor: 1, from: rect(100., 210., 0., 0.) });
        o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
        let menu = o.surface(Slot::Menu).unwrap();
        assert_eq!(menu.rect, *size.get_or_insert(menu.rect));
        assert_eq!(menu.page.out.spots.iter().filter(|s| matches!(s.act, Act::Slide(_))).count(), 5);
        assert!(menu.page.out.spots.iter().any(|s| matches!(s.act, Act::CloseMenu)));
        assert!(o.island(Island::ShowDesktop).is_none());
    }
    // The same scene opened from the settings sheet is a single editor.
    // Back closes only the editor and leaves the sheet and its scroll position alive.
    shown.menu = None;
    shown.panel = Some(Panel { what: What::Settings(Page::General), monitor: 1, from: anchor });
    {
        use crate::install::startup::Startup;
        for selected in [Startup::Off, Startup::Normal, Startup::Immediate] {
            st.autostart = selected;
            o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
            let items = &o.surface(Slot::Sheet).unwrap().page;
            for mode in [Startup::Off, Startup::Normal, Startup::Immediate] {
                let choices = items.order().into_iter().filter_map(|place| items.spot(place)).filter(|s| matches!(s.act, Act::Autostart(m) if m == mode)).collect::<Vec<_>>();
                assert_eq!(choices.len(), 1);
                assert!(matches!(choices[0].role, crate::ui::Role::Radio(on) if on == (selected == mode)));
            }
        }
    }
    shown.panel = Some(Panel { what: What::Settings(Page::Background), monitor: 1, from: anchor });
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    let sheet_page = &o.surface(Slot::Sheet).unwrap().page;
    assert!(sheet_page.order().into_iter().filter_map(|p| sheet_page.spot(p))
        .any(|s| matches!(s.act, Act::Open(What::Menu(Menu::SettingsBackdrop(0))))));
    shown.menu = Some(Panel { what: What::Menu(Menu::SettingsBackdrop(0)), monitor: 1, from: rect(1100., 210., 0., 0.) });
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    let single = o.surface(Slot::Menu).unwrap();
    assert_eq!(single.rect.w, size.unwrap().w);
    assert_eq!(single.page.out.spots.iter().filter(|s| matches!(s.act, Act::Slide(_))).count(), 5);
    assert!(single.page.out.spots.iter().any(|s| matches!(s.act, Act::CloseMenu)));
    assert!(!single.page.out.spots.iter().any(|s| matches!(s.act, Act::Open(What::Menu(_)))));
    assert_eq!(o.surface(Slot::Sheet).unwrap().what, What::Settings(Page::Background));
    st.cfg.bar.backgrounds[0] = Default::default();
    shown.menu = None;
    let settings = What::Settings(Page::Bar);
    shown.panel = Some(Panel { what: settings.clone(), monitor: 1, from: anchor });
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    let sheet = o.surface(Slot::Sheet).unwrap().glass.root.clone();
    let palette = st.surface_palette(&settings);
    st.cfg.bar.order.rotate_right(1);
    for continuous in [false, true] {
        st.cfg.bar.continuous = continuous;
        o.switch_bar(&st).unwrap();
        o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
        assert_eq!(o.surface(Slot::Sheet).unwrap().glass.root, sheet);
        assert_eq!(st.surface_palette(&settings), palette);
        if !continuous {
            assert!(st.obsidian());
            st.cfg.bar.island_fill = true;
            // Simulate a reserved work area without registering an app bar on
            // the desktop of the person running this test.
            o.sync_gutter(&st, true).unwrap();
            assert!(o.full_width());
            assert!(o.tint_gutter(&st, rgb(0x372144)));
            assert!(!o.tint_gutter(&st, rgb(0x372145)));
            for &style in lunet_core::config::StripStyle::ALL {
                let scene = lunet_core::config::Strip {
                    style, color: Some([8, 37, 109, 146]), blur_radius: 18., border: false, ..Default::default()
                };
                st.cfg.bar.backgrounds[0] = scene;
                o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
                assert!(o.bar.iter().all(|(_, s)| s.island_bg == Some(scene)));
            }
            st.cfg.bar.backgrounds[0] = Default::default();
            o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
            o.tint_bar(&st, rgb(0x273859));
            assert_eq!(o.bar_color, Some(rgb(0x273859)));
            st.cfg.bar.island_fill = false;
            o.sync_gutter(&st, false).unwrap();
            assert!(!o.full_width());
            assert!(!o.tint_gutter(&st, rgb(0xfefefe)));
        } else {
            assert!(o.bar.iter().all(|(_, s)| s.island_bg.is_none()));
        }
        for y in [o.ctx.h - 0.1, o.ctx.h - layout::strip_height(&st) + 0.1] {
            let (slot, place) = o.hit(&st, o.ctx.w - 0.1, y).unwrap();
            assert_eq!(slot, Slot::Bar(Island::ShowDesktop));
            assert!(matches!(o.spot(slot, place.unwrap()).unwrap().0.act, Act::ShowDesktop));
        }
    }
    shown.panel = Some(Panel { what: What::Settings(Page::Alerts), monitor: 1, from: anchor });
    o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
    let notices = &o.surface(Slot::Sheet).unwrap().page;
    assert!(notices.order().iter().filter_map(|p| notices.spot(*p))
        .any(|s| matches!(s.act, Act::ToggleWindowsBanners)));
    // The sheet uses Windows DPI even when the bar is tiny or extra large.
    let sheet_rect = o.surface(Slot::Sheet).unwrap().rect;
    // A size change reuses the pair of HWNDs. Neither the desktop work
    // area nor the top of the bar can go up as the bar gets smaller.
    let handles = (o.show, o.input);
    let mut edge = 0;
    st.cfg.bar.edge = lunet_core::config::Edge::Bottom;
    for size in [lunet_core::config::Size::Normal, lunet_core::config::Size::Small, lunet_core::config::Size::Tiny] {
        st.cfg.general.size = size;
        o.rescale_bar(&st).unwrap();
        o.restyle(&st, motion, false, None).unwrap();
        o.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
        let h = layout::strip_px(&st, o.scale);
        let r = os::taskbar::strip_rect(&monitor, false, h);
        assert_eq!((o.show, o.input), handles);
        assert_eq!(o.surface(Slot::Sheet).unwrap().rect, sheet_rect);
        assert!(r.top - monitor.y > edge);
        assert_eq!(r.bottom, monitor.y + monitor.h);
        edge = r.top - monitor.y;
    }
    for size in [lunet_core::config::Size::Tiny, lunet_core::config::Size::Larger] {
        st.cfg.general.size = size;
        let mut other = Overlay::new(&gfx, &st, &monitor).unwrap();
        other.refresh(&st, motion, &shown, views::topic::ALL).unwrap();
        assert_eq!(other.surface(Slot::Sheet).unwrap().rect, sheet_rect);
        assert_eq!(other.surface_scale(Slot::Sheet), monitor.scale);
        st.settings_origin = Some((monitor.id, 23., 17.));
        other.refresh(&st, motion, &shown, views::topic::VIEW).unwrap();
        let sheet = other.surface(Slot::Sheet).unwrap();
        assert_eq!((sheet.rect.x,sheet.rect.y), (23.,17.));
        let field = sheet.page.order().into_iter().find(|p| sheet.page.spot(*p)
            .is_some_and(|s| matches!(s.act, Act::Field(Field::SettingsQuery)))).unwrap();
        let (_, r) = other.spot(Slot::Sheet, field).unwrap();
        assert_eq!(other.hit(&st,r.cx(),r.cy()),Some((Slot::Sheet,Some(field))));
        st.settings_origin = Some((monitor.id, -300., 99999.));
        other.refresh(&st, motion, &shown, views::topic::VIEW).unwrap();
        let clipped = other.surface(Slot::Sheet).unwrap().rect;
        assert_eq!(clipped.x,0.);
        assert!(clipped.bottom() * monitor.scale <= monitor.h as f32 + 0.5);
        st.settings_origin = None;
    }
    // Hand off the settings sheet via the actual compositor. Each target
    // has its own scale, independently of the size selected for the bar.
    shown.relocating_settings = true;
    st.settings_scroll = 47.;
    st.cfg.general.size = lunet_core::config::Size::Tiny;
    for scale in [1.125, 1.25, 1.5, 1.75, 2., 2.25, 2.5] {
        let dest = os::util::Monitor { id: 2, scale, w: 2560, h: 1440, x: -26000, ..monitor.clone() };
        let mut handoff = Overlay::new(&gfx, &st, &dest).unwrap();
        shown.panel = Some(Panel { what: What::Settings(Page::Look), monitor: dest.id, from: anchor });
        o.refresh(&st, motion, &shown, views::topic::VIEW).unwrap();
        assert!(o.surface(Slot::Sheet).is_none());
        handoff.refresh(&st, motion, &shown, views::topic::VIEW).unwrap();
        assert_eq!(handoff.surface_scale(Slot::Sheet), scale);
        for pos in [(35., 17.), (89., 107.)] {
            st.settings_origin = Some((dest.id, pos.0, pos.1));
            handoff.refresh(&st, motion, &shown, views::topic::SHEET_POSITION).unwrap();
            let sheet = handoff.surface(Slot::Sheet).unwrap();
            sheet.page.verify_text_layers(sheet.rect, scale);
            assert!(sheet.glass.visible());
            assert_eq!(sheet.page.scroll_position(), 47.);
            let field = sheet.page.order().into_iter().find(|p| sheet.page.spot(*p)
                .is_some_and(|s| matches!(s.act, Act::Field(Field::SettingsQuery)))).unwrap();
            let (_, r) = handoff.spot(Slot::Sheet, field).unwrap();
            assert_eq!(handoff.hit(&st,r.cx(),r.cy()),Some((Slot::Sheet,Some(field))));
        }
        shown.panel.as_mut().unwrap().monitor = monitor.id;
        handoff.refresh(&st, motion, &shown, views::topic::VIEW).unwrap();
        assert!(handoff.surface(Slot::Sheet).is_none());
        o.refresh(&st, motion, &shown, views::topic::VIEW).unwrap();
        let sheet = o.surface(Slot::Sheet).unwrap();
        sheet.page.verify_text_layers(sheet.rect, monitor.scale);
        // Exercise live shelf resizing through the compositor and input region,
        // including a negative-origin monitor with a scaled taskbar.
        st.cfg.tools.enable(lunet_core::tools::Feature::FileShelf,true);
        shown.shelf=Some(Panel{what:What::Deck(crate::views::deck::Deck::Shelf),monitor:dest.id,from:anchor});
        for (i,r) in [rect(24.,30.,380.,160.),rect(44.,78.,525.,301.),rect(16.,24.,348.,185.)].into_iter().enumerate(){
            st.extra.more.shelf.frame=Some((dest.id,r));
            handoff.refresh(&st,motion,&shown,if i==0{views::topic::VIEW}else{views::topic::SHEET_POSITION}).unwrap();
            let pop=handoff.surface(Slot::Shelf).unwrap();
            assert_eq!(pop.rect,r);
            for (x,y) in [(r.cx(),r.y+25.),(r.right()-4.,r.cy()),(r.right()-13.,r.bottom()-13.)]{
                assert!(matches!(handoff.hit(&st,x,y),Some((Slot::Shelf,_))),"{r:?} {scale} {x} {y}");
                assert!(crate::extras::shelf::grip(r,x,y).is_some());
            }
        }
        shown.panel=Some(Panel{what:What::Quick(crate::state::Quick::Main),monitor:dest.id,from:anchor});
        handoff.refresh(&st,motion,&shown,views::topic::VIEW).unwrap();
        assert!(handoff.surface(Slot::Shelf).is_some());
        shown.panel=None;
        handoff.refresh(&st,motion,&shown,views::topic::VIEW).unwrap();
        assert!(handoff.surface(Slot::Shelf).is_some());
        let extra=rect(26.,30.,190.,175.);
        st.extra.more.shelf.frame=Some((dest.id,extra));
        st.extra.more.shelf.add_text("separate".into());
        st.extra.more.shelf.new_stack();
        st.extra.more.shelf.frame=Some((dest.id,rect(260.,30.,210.,180.)));
        st.extra.more.shelf.add_text("primary".into());
        handoff.refresh(&st,motion,&shown,views::topic::VIEW).unwrap();
        assert!(matches!(handoff.hit(&st,extra.cx(),extra.cy()),Some((Slot::Stack(0),_))));
        let key=crate::extras::shelf::OPTIONS[crate::extras::shelf::MULTI];
        st.cfg.tools.extras.shelf_options.insert(key.into());
        handoff.refresh(&st,motion,&shown,views::topic::VIEW).unwrap();
        assert!(handoff.surface(Slot::Stack(0)).is_none());
        st.cfg.tools.extras.shelf_options.remove(key);
        st.extra.more.shelf=Default::default();
        shown.shelf=None;
        handoff.refresh(&st,motion,&shown,views::topic::VIEW).unwrap();
        assert!(handoff.surface(Slot::Shelf).is_none());
        shown.panel=Some(Panel{what:What::Settings(Page::Look),monitor:monitor.id,from:anchor});
    }
}

/// A made-up day, so that every view has something to show.
fn demo(dark: bool, wall: Option<&str>, accent: Option<Color>) -> State {
    let mut cfg = Config::default();
    cfg.general.name = "Ada".into();
    cfg.bar.order = vec![Island::Wallpaper, Island::Github, Island::Cpu, Island::Memory, Island::Status, Island::Pill, Island::Apps, Island::Ai, Island::Disk, Island::ShowDesktop];
    cfg.weather.town = Some(Town { name: "Kraków".into(), region: "Małopolskie, Polska".into(), lat: 50.0, lon: 20.0 });
    cfg.feeds.github = "ada".into();
    let uk = lunet_core::i18n::language_code() == "uk";
    cfg.bar.hidden_apps = vec![if uk { "Калькулятор" } else { "Hidden" }.into()];
    let mut st = State::new(cfg, os::util::SystemLook { dark, transparency: true, animations: true, h24: true, language: "en", accent: None });
    let day = Date::new(2026, 5, 14);
    (st.now, st.day) = (day.at(16 * 60 + 29), day);
    st.user = "Ada Nowak".into();
    let picture = match wall {
        Some(f) => os::image::load(f, if accent.is_some() { 4096 } else { 480 }).ok(),
        None => None,
    };
    if let (None, Some(a)) = (&picture, accent) {
        st.accent = a;
        st.cfg.bar.order.retain(|i| *i != Island::Wallpaper);
    }
    if let Some(mut p) = picture {
        match accent {
            Some(a) => {
                st.accent = a;
                st.cfg.bar.order.retain(|i| *i != Island::Wallpaper);
            }
            None => {
                st.accent = lunet_core::color::accent(&p.rgba()).unwrap_or(st.accent);
                p.blur(9);
            }
        }
        st.wallpaper = Some(Bitmap::new(p.w, p.h, p.bgra));
    }
    st.pal = Palette::new(dark, st.accent, st.cfg.look.tint);
    let app = |id: &str, name: &str, t: &str| os::apps::App { id: id.into(), name: name.into(), target: t.into(), ..Default::default() };
    st.apps = vec![
        app("Microsoft.Windows.Explorer", "Explorer", ""),
        app("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "Notepad", ""),
        app("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", "Calculator", ""),
        app("Microsoft.Paint_8wekyb3d8bbwe!App", "Paint", ""),
        app("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", "Terminal", ""),
        app("MSEdge", "Microsoft Edge", ""),
        app("Notes", "Notes", ""),
        app("windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel", "Settings", ""),
    ];
    let notes = &mut st.apps[6];
    (notes.target, notes.remove) = (r"C:\Program Files\Notes\notes.exe".into(), Remove::Entry(Entry { name: "Notes".into(), ..Default::default() }));
    let ids: Vec<String> = st.apps.iter().map(|a| a.id.clone()).collect();
    st.taskbar_pins = ids[..5].to_vec();
    st.tasks = ids
        .iter()
        .enumerate()
        .map(|(i, id)| Task { id: id.clone(), windows: if i % 2 == 0 { (0..1 + i as isize / 3).map(|k| (i * 10) as isize + k + 1).collect() } else { vec![] }, pinned: i < 5 })
        .collect();
    for t in &st.tasks {
        for w in &t.windows {
            st.owner.insert(*w, t.id.clone());
            let title = match w {
                1 => "Pictures",
                21 => "Calculator",
                41 => "cargo build",
                42 => "~/projects",
                61 => "Packing list",
                62 => "Recipes",
                _ => "Ideas for the garden",
            };
            st.wins.push(os::wins::Win { hwnd: *w, title: title.into(), aumid: t.id.clone(), exe: String::new(), pid: 1, minimized: w % 4 == 3, monitor: 1 });
        }
    }
    st.active = 21;
    st.attention.insert(61);
    st.switch = st.wins.iter().map(|w| w.hwnd).collect();
    st.selected = 1;
    let mut cover = vec![];
    for y in 0..96u32 {
        for x in 0..96u32 {
            let d = ((x as f32 - 60.0).hypot(y as f32 - 38.0) / 26.0).min(1.0);
            cover.extend_from_slice(&[(150.0 - 70.0 * d) as u8, (120.0 + 60.0 * (1.0 - d)) as u8, (240.0 - 60.0 * d - y as f32 * 0.6) as u8, 255]);
        }
    }
    let cover = Arc::new(Pixels { w: 96, h: 96, bgra: cover });
    let tint = lunet_core::color::accent(&cover.rgba());
    st.cover = Some((cover.clone(), Bitmap::new(96, 96, cover.bgra.clone()), tint));
    st.track = Some(os::media::Track {
        app: "MSEdge".into(),
        title: "Northern Lights".into(),
        artist: "The Quiet Hours".into(),
        cover: Some(cover),
        playing: true,
        position: 83.0,
        duration: 214.0,
        at: Instant::now(),
        can_next: true,
        can_prev: true,
        can_seek: true,
        sources: 2,
    });
    let dev = |id: &str, name: &str, h| os::audio::Device { id: id.into(), name: name.into(), headphones: h };
    let ses = |exe: &str, volume, muted| os::audio::Session { exe: exe.into(), volume, muted, playing: true };
    st.sound = os::audio::Sound {
        active_mix: String::new(),
        volume: 0.62,
        muted: false,
        device: "a".into(),
        devices: vec![dev("a", if uk { "Навушники" } else { "Headphones" }, true), dev("b", if uk { "Динаміки" } else { "Desk speakers" }, false)],
        sessions: vec![ses(r"C:\Windows\explorer.exe", 0.8, false), ses(r"C:\Windows\notepad.exe", 0.4, true), ses("", 0.5, false)],
    };
    let wifi = |s: &str, signal, secure, known, connected| os::net::Wifi { ssid: s.into(), signal, secure, known, connected, profile: String::new(),automatic:Some(true) };
    let bt = |n: &str, connected, battery| os::net::Bluetooth { name: n.into(), connected, battery };
    st.net = os::net::Net {
        online: true,
        name: "Lighthouse".into(),
        wireless: true,
        bars: 3,
        wifi: Some(true),
        scanning: false,
        bluetooth: Some(true),
        networks: vec![wifi("Lighthouse", 90, true, true, true), wifi("Harbour Guest", 70, false, false, false), wifi("Library", 40, true, false, false)],
        blocked: false,
        failed: Some("Harbour Guest".into()),
        devices: vec![bt(if uk { "Навушники" } else { "Headphones" }, true, Some(80)), bt(if uk { "Клавіатура" } else { "Keyboard" }, false, None)],
    };
    st.wifi_ask = Some("Library".into());
    st.battery = Some(os::power::Battery { percent: 78, charging: false, plugged: false, saver: false, minutes: Some(312) });
    st.screens = vec![os::power::Screen { monitor: 1, level: 0.7 }];
    st.saver = Some(os::power::Saver { plan: 1, threshold: 30, aggressive: Some(false) });
    st.mode = Some(os::power::Mode::Balanced);
    st.plans = ["Balanced", "Ultimate Performance", "High performance", "Power saver"].into_iter().enumerate()
        .map(|(i, key)| os::power::Plan { id: i as u128 + 1, name: key.to_owned(), builtin: Some(key), active: i == 0 }).collect();
    const GB: u64 = 1 << 30;
    let disk = |letter, label: &str, free, total, busy| os::stats::Disk { letter, label: label.into(), free: free * GB, total: total * GB, busy };
    st.stats = os::stats::Stats { cpu: 0.41, mem_used: 27 * GB, mem_total: 32 * GB, disks: vec![disk('C', "", 296, 953, 0.23), disk('D', "Games", 120, 1862, 0.04)], down: 1.4e6, up: 9.2e4 };
    st.ram_history = (0..60).map(|k| 0.81 + 0.03 * (k as f32 / 5.0).sin()).collect();
    st.cpu = (0..60).map(|i| 0.25 + 0.2 * (i as f32 * 0.35).sin().abs() + if i % 13 == 0 { 0.25 } else { 0.0 }).collect();
    st.traffic = (0..60).map(|i| (6e5 + 5e5 * (i as f32 * 0.3).sin(), 1e5 + 8e4 * (i as f32 * 0.5).cos())).collect();
    st.top = [("explorer", 0.12, 900), ("notepad", 0.06, 420), ("regedit", 0.02, 300), ("write", 0.01, 210), ("hh", 0.01, 120), ("splwow64", 0.0, 80)]
        .iter()
        .map(|p| os::stats::Process { exe: format!(r"C:\Windows\{}.exe", p.0), cpu: p.1, memory: p.2 << 20 })
        .collect();
    let utc = os::util::now();
    let note = |id, app: &str, aumid: &str, title: &str, body: &str, ago| os::notify::Note {
        fraction: 0,
        id,
        app: app.into(),
        aumid: aumid.into(),
        title: title.into(),
        body: body.into(),
        at: utc - ago,
        reply:None,
        face: None,
        link: None,
    };
    st.notes = vec![
        note(1, "Mail", "MSEdge", "Olek Kowal", "Are we still on for tomorrow? I can bring the prints.", 240),
        note(2, "Calendar", "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "Design review", "Starts in 15 minutes in the small room", 3000),
    ];
    st.code = Some(Code { digits: "482913".into(), from: "Messages".into(), copied: false, until: Instant::now() + Duration::from_secs(60) });
    for (t, k) in [
        (500, StashKind::Text("https://www.rust-lang.org/learn".into())),
        (90, StashKind::Files(vec![r"C:\Windows\notepad.exe".into(), "b".into()])),
        (40, StashKind::Text("Meet at the north entrance, 13:00".into())),
        (5, StashKind::Code { code: "482913".into(), from: "Messages".into() }),
    ] {
        st.stash.push(k, utc - t, None);
    }
    st.stash.items[1].pinned = true;
    st.todos = [("Send the invoice", false), ("Water the plants", false), ("Book train tickets", true)].iter().map(|t| Todo { text: t.0.into(), done: t.1, day }).collect();
    let ev = |t: &str, place: &str, d: i64, m: i64, len: i64| Event { title: t.into(), place: place.into(), start: day.add(d).at(m), end: day.add(d).at(m + len), all_day: false };
    st.events = vec![ev("Design review", "Small room", 0, 990, 45), ev("Dinner with Ola", "", 0, 1140, 90), ev("Dentist", "", 2, 600, 30), ev("Release day", "", 4, 540, 60)];
    st.own = vec![OwnEvent { title: "Call the bank".into(), start: day.at(17 * 60 + 30) }];
    st.weather = Some(Weather {
        utc_offset: None,
        temp: 17.0,
        feels: 15.4,
        wind: 14.0,
        humidity: 62.0,
        sky: Sky::Partly,
        day: true,
        hours: (0..24).map(|i| (day.at((16 + i) * 60), 17.0 - i as f32 * 0.4, if i % 5 == 3 { Sky::Rain } else { Sky::Partly }, i as f32 * 7.0 % 60.0)).collect(),
        days: (0..7).map(|i| (day.add(i), 6.0 + i as f32, 15.0 + (i % 3) as f32 * 2.0, [Sky::Partly, Sky::Rain, Sky::Clear][i as usize % 3])).collect(),
    });
    let win = |label: &str, used, left, length| Window { label: label.into(), used, resets_at: utc + left, length };
    let plan = |id: &str, name: &str, maker: &str, windows, ago| Plan { id: id.into(), name: name.into(), maker: maker.into(), windows, seen: utc - ago, spare: 0 };
    st.accounts = vec![
        plan("claude", "Claude", "Claude", vec![win("", 58.0, 7200, 18000), win("", 34.0, 4 * 86400, 7 * 86400)], 0),
        plan("codex", "Codex", "Codex", vec![win("", 81.0, 9000, 18000), win("", 61.0, 2 * 86400, 7 * 86400)], 4000),
    ];
    st.found = crate::jobs::Found { t3: Some(2), claude: true, ..Default::default() };
    st.github = (0..200).map(|i| (day.add(i - 199), [0, 2, 1, 3, 4, 0, 1][(i * i) as usize % 7], (i * i) as u32 % 7 * 2)).map(|(d, l, n)| (d, l, if l == 0 { 0 } else { n.max(1) })).collect();
    for d in 0..7 {
        for (i, a) in ids.iter().enumerate().take(5) {
            st.screen.add(day.add(-d), a, 900 * (5 - i as i64) + d * 700);
        }
    }

    st.wallpapers = os::wallpaper::choices(12);
    st.towns = vec![];
    st
}
