#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use lunet_core::i18n::tr;
mod acts;
mod app;
mod clips;
mod drop;
mod guard;
mod icons;
mod input;
mod install;
mod gap;
mod jobs;
mod layout;
mod overlay;
mod pick;
mod profiles;
mod render;
mod search;
mod state;
mod surface;
mod take;
mod ui;
mod uia;
mod tools;
mod telemetry;
mod voice;
mod speech;
mod workspace;
mod picture_editor;
mod icon_order;
mod diagnostics;
mod translucent;
mod update;
mod views;
mod win;
mod extras;

use lunet_platform::{taskbar, util};
use std::time::{Duration, Instant};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::UI::HiDpi::*;

const HELP: &str = "Lunet [option]
  (nothing)     start, or open the settings of the running copy
  --try         start beside the Windows taskbar: nothing is hidden, no keys are taken
  --quit        end the running copy
  --restore     bring the Windows taskbar back
  --startup     status, normal, immediate or off for this Windows account
  --install     copy to your programs, with a shortcut
  --uninstall   remove that copy
  --version";

/// How long to wait for Explorer where there is nothing else to do.
const PATIENCE: Duration = Duration::from_secs(2);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map_or("", |s| s.as_str());
    let first = arg(0);
    if matches!(first, "--render" | "--startup" | "--help" | "-h" | "/?" | "--version") {
        // A program without a console can still write to the one it was started from.
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
    let end = |r: windows::core::Result<()>| {
        if let Err(e) = r {
            install::failed(&e);
            std::process::exit(1);
        }
    };
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let system_language = util::system_look().language;
    // Installer shortcuts and uninstall prompts run without the normal UI.
    let language = if matches!(first, "--install" | "--uninstall") {
        let cfg = lunet_core::config::Config::load(&util::data_dir().join("config.toml"));
        lunet_core::i18n::resolve(&cfg.general.language, system_language)
    } else {
        system_language
    };
    lunet_core::i18n::set_language(language);
    match first {
        "" | "--try" | "--logon" => run(first == "--try", first == "--logon"),
        "--startup" => {
            if let Err(error) = install::configure_startup(arg(1)) {
                eprintln!("{}", error.message());
                std::process::exit(1);
            }
        }
        "--render" => {
            if let Err(e) = render::run(&args[1..]) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        "--guard" => guard::detach(arg(1).parse().unwrap_or(0)),
        "--watch" => guard::watch(arg(1).parse().unwrap_or(0)),
        "--handover" => update::hand_over(arg(1).parse().unwrap_or(0), arg(2), &args[3.min(args.len())..]),
        "--restore" => taskbar::restore(),
        "--quit" => {
            // Come back only when it is gone, so that whatever follows can start a new one.
            if let Some(pid) = win::call(win::Call::Quit) {
                guard::ended(pid, Duration::from_secs(10));
            }
        }
        "--install" => end(install::install()),
        "--uninstall" => end(install::uninstall()),
        "--claude-statusline" => install::claude_line(),
        "--version" => println!("{} {}", update::probe_name(), env!("CARGO_PKG_VERSION")),
        "--help" | "-h" | "/?" => println!("{HELP}"),
        other => {
            eprintln!("unknown option: {other}\n{HELP}");
            std::process::exit(2);
        }
    }
}

fn run(trial: bool, at_sign_in: bool) {
    let since = Instant::now();
    while !guard::alone() {
        // A sign-in arriving after a manual launch must not pop open Settings.
        if at_sign_in { return; }
        // The other copy may be about to end. Then this one takes its place.
        match win::call(win::Call::Show) {
            Some(pid) if !guard::ended(pid, Duration::from_millis(1500)) => return,
            _ if since.elapsed() > Duration::from_secs(5) => return,
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    if util::PORTABLE {
        if let Err(e) = portable_profile(&util::data_dir()) {
            install::failed(&windows::core::Error::new(windows::Win32::Foundation::E_FAIL,
                tr("Cannot write to Lunet-Data. Move Lunet to a writable folder. {}").replace("{}", &e.to_string())));
            return;
        }
    }
    let var = |k: &str| std::env::var(k).ok();
    let screens = var("LUNET_SCREEN").map_or(0, |s| s.split(',').filter_map(|n| n.trim().parse::<u32>().ok()).filter(|n| *n < 32).fold(0, |bits, n| bits | 1 << n));
    let hands_off=var("LUNET_TEST").is_some();
    let trial = trial || (!at_sign_in && !hands_off &&
        offer_trial(&lunet_core::config::Config::load(&util::data_dir().join("config.toml"))));
    let how = app::Run { trial, at_sign_in, hands_off, screens };
    if !trial {
        // During sign-in keep the previous restore record until Explorer
        // arrives. Giving the bar back here can delay or flash the shell.
        if !at_sign_in && taskbar::hidden() { taskbar::give_back(PATIENCE); }
        guard::start();
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let text = format!("{} {}\n{p}\n{}\n", lunet_core::APP, env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
        let _ = std::fs::write(util::data_dir().join("crash.txt"), text);
        before(p);
    }));
    match std::panic::catch_unwind(|| app::start(how)) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            taskbar::give_back(PATIENCE);
            install::failed(&e);
            std::process::exit(1);
        }
        Err(_) => {
            taskbar::give_back(PATIENCE);
            std::process::exit(guard::PANIC as i32);
        }
    }
}

fn offer_trial(cfg:&lunet_core::config::Config)->bool{
    !cfg.general.welcomed && cfg.on(lunet_core::tools::Feature::TryFirst)
}
#[test]
fn only_fresh_profiles_offer_a_trial(){
    let mut c=lunet_core::config::Config::default();
    assert!(offer_trial(&c));
    c.general.welcomed=true;
    assert!(!offer_trial(&c));
    c.general.welcomed=false;
    c.tools.enable(lunet_core::tools::Feature::TryFirst,false);
    assert!(!offer_trial(&c));
}
fn portable_profile(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join("config.toml");
    if !path.try_exists()? {
        lunet_core::config::Config::parse(r##"
[general]
welcomed = false
updates = true
language = "en"
clock = "h24"
[look]
theme = "dark"
glass = "live"
tint = 0.66
[bar]
continuous = true
obsidian = true
middle_click_closes = true
app_spacing = "auto"
order = ["ai", "pill", "apps", "tray", "status", "show-desktop"]
edge = "bottom"
hide = "never"
floating_panels = true
reserve_space = true
icon_size = 23.0
magnify = false
equalizer = false
show_mic = false
show_camera = false
show_bluetooth = false
show_sound = true
show_network = true
show_battery = true
show_charge = true
show_bell = false
[home]
media = true
clips_height = 680
list_height = 302
[search]
folder_style = 0
show_recent_files = true
[ai]
currency = "USD"
codex_color = "#ffffff"
count = "left"
detail = "names"
"##).save(&path)?;
    }
    Ok(())
}

#[test]
fn portable_defaults_preserve_changes() {
    let dir = std::env::temp_dir().join(format!("lunet-portable-check-{}",std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    portable_profile(&dir).unwrap();
    let file = dir.join("config.toml");
    let mut c = lunet_core::config::Config::load(&file);
    assert!(c.bar.obsidian && c.bar.continuous && c.general.updates);
    assert_eq!(c.general.language, "en");
    assert_eq!(c.ai.currency, "USD");
    assert_eq!(c.search.folder_style,0);
    assert!(c.bar.player_left());
    assert_eq!(c.bar.order[..2], [lunet_core::config::Island::Ai, lunet_core::config::Island::Pill]);
    c.general.language = "uk".into();
    c.ai.currency = "UAH".into();
    c.search.folder_style=1;
    c.save(&file).unwrap();
    let stash_file = dir.join("stash.json");
    let image_dir = dir.join("stash");
    std::fs::create_dir(&image_dir).unwrap();
    let picture = image_dir.join("Тест.png");
    std::fs::write(&picture, b"image fixture").unwrap();
    let mut stash = lunet_core::stash::Stash::default();
    stash.push(lunet_core::stash::StashKind::Text("збережено".into()), 1, None);
    stash.items[0].pinned = true;
    stash.push(lunet_core::stash::StashKind::Image(picture.to_string_lossy().into_owned()), 2, None);
    lunet_core::store::save(&stash_file, &stash).unwrap();
    portable_profile(&dir).unwrap();
    assert_eq!(lunet_core::config::Config::load(&file),c);
    let restored: lunet_core::stash::Stash = lunet_core::store::load(&stash_file);
    assert_eq!(restored.items, stash.items);
    assert_eq!(std::fs::read(&picture).unwrap(), b"image fixture");
    std::fs::remove_file(picture).unwrap();
    std::fs::remove_dir(image_dir).unwrap();
    std::fs::remove_file(stash_file).unwrap();
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
