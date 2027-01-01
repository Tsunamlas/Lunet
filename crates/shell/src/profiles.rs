//! A settings transfer is independent of the clipboard, local credentials,
//! Windows sign-in registration and the updater's full-profile checkpoint.
mod bundle;
use crate::app::{file, App};
use lunet_core::tools::{Parts,Feature as F};
use lunet_core::stash::Stash;
use crate::jobs::Msg;
use crate::views::topic;
use serde_json::{json, Value};
use lunet_core::config::Config;
use lunet_core::i18n::tr;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use windows::core::{w, HSTRING, HRESULT};
use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::{Common::COMDLG_FILTERSPEC, *};

const UNDO: &str = "settings-before-import.json";
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const FORMAT: &str = "Lunet.Settings";
const VERSION: u64 = 1;

pub fn has_backup() -> bool { file(UNDO).is_file() }

#[derive(Clone, Copy, PartialEq)]
pub enum Task { Export, Import, Restore }

#[derive(Default)]
pub struct Transfer {
    pub busy: bool,
    pub can_restore: bool,
    pub status: Option<&'static str>,
}

pub enum Outcome {
    Cancel,
    Saved,
    Loaded(Box<Config>, bool, Parts),
    Bundle(Box<bundle::Bundle>),
    Invalid,
    NotSaved,
}

// These settings belong to the destination computer or may identify a
// linked account. Never copy a remote feed address, even in the undo file.
const LOCAL: &[(&str, &[&str])] = &[
    ("general", &["welcomed"]),
    ("feeds", &["calendars", "github"]),
    ("ai", &["accounts", "sources"]),
    ("bar", &["saver_restore"]),
    ("tools", &["fps_file", "sensors_http"]),
];

fn transferable(cfg: &Config) -> Option<Value> {
    let mut value = serde_json::to_value(cfg).ok()?;
    for &(area, keys) in LOCAL {
        let obj = value.get_mut(area)?.as_object_mut()?;
        for key in keys { obj.remove(*key); }
    }
    // Preserve only the window rules Lunet knows how to interpret.
    value["bar"]["window_rules"].as_object_mut()?.remove("host");
    Some(value)
}

fn encode(cfg: &Config) -> Option<Vec<u8>> {
    let mut packet = json!({"format": FORMAT, "version": VERSION, "settings": transferable(cfg)?});
    // Dropping device-only fields can otherwise swap the last map entry.
    packet.sort_all_objects();
    serde_json::to_vec_pretty(&packet).ok().filter(|v| v.len() as u64 <= MAX_BYTES)
}

fn decode(bytes: &[u8]) -> Option<Config> {
    if bytes.len() as u64 > MAX_BYTES { return None; }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let mut packet: Value = serde_json::from_slice(bytes).ok()?;
    if !matches!(packet.get("format")?.as_str()?, FORMAT | "Smooth.Settings") || packet.get("version")?.as_u64()? != VERSION { return None; }
    let mut settings = packet.get_mut("settings")?.take();
    // Canonicalise previous exports before checking exact field equality.
    if let Some(alerts) = settings.get_mut("alerts").and_then(Value::as_object_mut) {
        if let Some(value) = alerts.remove("move_to_smooth") {
            alerts.insert("move_to_lunet".into(), value).is_none().then_some(())?;
        }
    }
    // Unlike forgiving startup TOML, an incomplete import must never silently
    // replace sections with defaults. Reject foreign fields and secrets too.
    let cfg: Config = serde_json::from_value(settings.clone()).ok()?;
    let mut expected = transferable(&cfg)?;
    if settings.get("tools").is_none() {
        expected.as_object_mut()?.remove("tools");
    }
    if expected != settings {
        return None;
    }
    Some(cfg)
}

fn merge(mut new: Config, old: &Config) -> Config {
    new.general.welcomed = old.general.welcomed;
    new.tools.fps_file.clone_from(&old.tools.fps_file);
    new.tools.sensors_http = old.tools.sensors_http;
    new.feeds.calendars.clone_from(&old.feeds.calendars);
    new.feeds.github.clone_from(&old.feeds.github);
    new.ai.sources.clone_from(&old.ai.sources);
    new.ai.accounts.clone_from(&old.ai.accounts);
    new.bar.saver_restore.clone_from(&old.bar.saver_restore);
    new.bar.window_rules.host.clone_from(&old.bar.window_rules.host);
    new.repair();
    new
}

fn read(path: &Path) -> Option<Config> {
    let f = fs::File::open(path).ok()?;
    let meta = f.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES { return None; }
    let mut bytes = vec![];
    f.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    decode(&bytes)
}

// Do not use config.toml's fixed temporary filename next to a user-selected
// path. A different application may already own that file.
fn write(path: &Path, cfg: &Config) -> std::io::Result<()> {
    let data = encode(cfg).ok_or_else(|| std::io::Error::other("settings export"))?;
    if decode(&data).is_none() { return Err(std::io::Error::other("invalid settings")); }
    let tmp = path.with_file_name(format!(".lunet-{}-{}.tmp", std::process::id(), lunet_platform::util::now()));
    let mut out = fs::OpenOptions::new().create_new(true).write(true).open(&tmp)?;
    let result = out.write_all(&data).and_then(|_| out.sync_all());
    drop(out);
    let result = result.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() { let _ = fs::remove_file(&tmp); }
    result
}

fn apply(cfg: Config, old: &Config, undo: bool, dir: &Path) -> Option<Config> {
    let next = merge(cfg, old);
    if next == *old { return Some(next); }
    if !undo { write(&dir.join(UNDO), old).ok()?; }
    next.save(&dir.join("config.toml")).ok()?;
    if undo { let _ = fs::remove_file(dir.join(UNDO)); }
    Some(next)
}

pub fn dialog(export: bool, parent: isize, theme: bool) -> windows::core::Result<Option<PathBuf>> {
    select_file(export, parent, theme, false, false, false)
}
pub fn diagnostics_file(parent:isize)->windows::core::Result<Option<PathBuf>> {
    unsafe {
        CoInitializeEx(None,COINIT_APARTMENTTHREADED).ok()?;
        let r=select_file(true,parent,false,false,true,false);
        CoUninitialize();
        r
    }
}
pub fn card_file(parent:isize)->windows::core::Result<Option<PathBuf>> {
    select_file(true,parent,false,false,false,true)
}
fn select_file(export: bool, parent: isize, theme: bool, extended: bool, diagnostics:bool, png:bool) -> windows::core::Result<Option<PathBuf>> {
    unsafe {
        let class = if export { FileSaveDialog } else { FileOpenDialog };
        let d: IFileDialog = CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER)?;
        let caption = if png {tr("Save preview")} else if diagnostics {tr("Export diagnostics")} else if theme {tr("Theme")} else if export { tr("Export settings") } else { tr("Import settings") };
        d.SetTitle(&HSTRING::from(caption))?;
        d.SetOkButtonLabel(&HSTRING::from(if export { tr("Export") } else { tr("Import") }))?;
        let flags = if export { FOS_OVERWRITEPROMPT | FOS_STRICTFILETYPES } else { FOS_FILEMUSTEXIST };
        d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST | FOS_DONTADDTORECENT | flags)?;
        let json = COMDLG_FILTERSPEC { pszName: w!("Lunet (*.json)"), pszSpec: w!("*.json") };
        let archive = COMDLG_FILTERSPEC { pszName: w!("Lunet (*.lunet)"), pszSpec: w!("*.lunet") };
        if png {
            d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("PNG (*.png)"), pszSpec: w!("*.png") }])?;
        } else if extended && export {
            d.SetFileTypes(&[archive])?;
        } else if extended {
            let imports = COMDLG_FILTERSPEC { pszName: w!("Lunet"), pszSpec: w!("*.lunet;*.smooth") };
            d.SetFileTypes(&[imports, json])?;
        } else {
            d.SetFileTypes(&[json])?;
        }
        d.SetDefaultExtension(if png { w!("png") } else if extended { w!("lunet") } else { w!("json") })?;
        if export {
            d.SetFileName(if png {
                w!("Lunet.png")
            } else if diagnostics {
                w!("Lunet-Diagnostics.json")
            } else if extended {
                w!("Lunet-Backup.lunet")
            } else if theme {
                w!("Lunet-Theme.json")
            } else {
                w!("Lunet-Settings.json")
            })?;
        }
        if let Err(e) = d.Show(crate::pick::owner(parent)) {
            if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) { return Ok(None); }
            return Err(e);
        }
        Ok(Some(PathBuf::from(lunet_platform::util::take(d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?))))
    }
}

fn run(task: Task, cfg: Option<Config>, parent: isize,fields:Option<Parts>,history:Option<Stash>) -> Outcome {
    let extended=fields.is_some();
    let parts=fields.unwrap_or_default();
    if extended&&!parts.any(){return Outcome::Invalid}
    let export = task == Task::Export;
    let path = if task == Task::Restore {
        file(UNDO)
    } else {
        let picked = unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() { return Outcome::NotSaved; }
            let result = select_file(export,parent,false,extended,false,false);
            CoUninitialize();
            result
        };
        match picked {
            Ok(Some(path)) => path,
            Ok(None) => return Outcome::Cancel,
            Err(_) if export => return Outcome::NotSaved,
            Err(_) => return Outcome::Invalid,
        }
    };
    if let Some(cfg) = cfg {
        // Do not overwrite any active profile file, particularly stash.json.
        let parent = path.parent().and_then(|p| p.canonicalize().ok());
        let root = lunet_platform::util::data_dir().canonicalize().ok();
        if !path.extension().is_some_and(|e|e.eq_ignore_ascii_case(if extended{"lunet"}else{"json"})) ||
           parent.zip(root).is_none_or(|(p, r)| p.starts_with(r)) {
            return Outcome::NotSaved;
        }
        let ok=if extended {bundle::write_bundle(&path,&cfg,parts,history.as_ref(),&lunet_platform::util::data_dir()).is_some()}
            else {write(&path,&cfg).is_ok()};
        if ok { Outcome::Saved } else { Outcome::NotSaved }
    } else if extended&&path.extension().is_some_and(|e|e.eq_ignore_ascii_case("lunet") || e.eq_ignore_ascii_case("smooth")){
        unsafe{
            if CoInitializeEx(None,COINIT_MULTITHREADED).is_err(){return Outcome::Invalid}
            let result=bundle::read_bundle(&path,parts,&lunet_platform::util::data_dir());
            CoUninitialize();
            result.map_or(Outcome::Invalid, |value| Outcome::Bundle(Box::new(value)))
        }
    } else {
        if !parts.settings&&!parts.pins&&!parts.folders&&!parts.themes{return Outcome::Invalid}
        read(&path).map_or(Outcome::Invalid, |cfg| Outcome::Loaded(Box::new(cfg), task == Task::Restore,parts))
    }
}

impl App {
    fn persistent_settings(&self) -> Config {
        let mut cfg = self.st.cfg.clone();
        if let Some(saved) = &self.st.preview_background { saved.apply(&mut cfg); }
        cfg
    }

    pub fn transfer_settings(&mut self, task: Task) {
        if self.st.transfer.busy { return; }
        self.st.transfer.busy = true;
        self.st.transfer.status = None;
        self.dirty |= topic::VIEW;
        let cfg = (task == Task::Export).then(|| self.persistent_settings());
        let fields=(task!=Task::Restore&&self.st.on(F::Transfer)).then_some(self.st.extra.parts);
        let history=(task==Task::Export&&fields.is_some_and(|p|p.clipboard)).then(||self.st.stash.clone());
        if fields.is_some_and(|p|p.clipboard)&&self.st.private_mode(){self.finish_transfer(Outcome::Invalid);return}
        let parent = self.settings_owner();
        let link = self.link.clone();
        if std::thread::Builder::new().name("Lunet settings".into()).spawn(move || {
            link.send(Msg::SettingsFile(run(task, cfg, parent,fields,history)));
        }).is_err() {
            self.finish_transfer(Outcome::NotSaved);
        }
    }

    pub fn finish_transfer(&mut self, result: Outcome) {
        self.st.transfer.busy = false;
        self.dirty |= topic::VIEW;
        self.st.extra.parts.clipboard = false;
        let mut bundle = None;
        let result = match result {
            Outcome::Bundle(b) => {
                let cfg = Box::new(b.settings.clone());
                let fields = b.fields;
                bundle = Some(b);
                Outcome::Loaded(cfg, false, fields)
            }
            r => r,
        };
        let status = match result {
            Outcome::Cancel => return,
            Outcome::Invalid => "Invalid or incompatible settings file",
            Outcome::NotSaved => "Could not save settings",
            Outcome::Saved => "Settings exported",
            Outcome::Bundle(_) => unreachable!(),
            Outcome::Loaded(cfg, undo, parts) => {
                let old = self.persistent_settings();
                let cfg = bundle::select(&cfg, &old, parts);
                let history = bundle.as_mut().filter(|_| parts.clipboard).map(|b| b.merge_clips(&self.st.stash));
                let root = lunet_platform::util::data_dir();
                if let Some(next) = apply(cfg, &old, undo, &root) {
                    if let (Some(stash), Some(b)) = (history, bundle.as_mut()) {
                        if lunet_core::store::save(&file("stash.json"), &stash).is_err() {
                            if next != old {
                                let _ = old.save(&file("config.toml"));
                                self.unsaved.config = true;
                            }
                            self.finish_transfer(Outcome::NotSaved);
                            return;
                        }
                        b.commit(&stash);
                        self.st.stash = stash;
                        self.unsaved.stash = false;
                        self.st.marked.clear();
                        self.st.open_shots.clear();
                        self.list_clips();
                        self.dirty |= topic::LISTS;
                    }
                    self.st.preview_background = None;
                    self.st.previous_background = None;
                    self.st.start_folder = None;
                    self.st.editing_folder = None;
                    self.st.tray_group = None;
                    self.set(move |c| *c = next);
                    if bundle.as_ref().is_some_and(|b|b.incomplete) {"Some items did not fit"}else if undo { "Previous settings restored" } else { "Settings imported" }
                } else { "Could not save settings" }
            }
        };
        self.st.transfer.can_restore = file(UNDO).is_file();
        self.st.transfer.status = Some(status);
        self.say(lunet_core::APP, tr(status));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lunet_core::config::Size;

    fn sample() -> Config {
        let mut c = Config::default();
        c.general.language = "uk".into();
        c.general.size = Size::Small;
        c.general.welcomed = true;
        c.bar.continuous = false;
        c.bar.set_app_space(r"C:\Тест\Notes.exe", true);
        c.bar.set_app_space("Pkg!Reader", true);
        c.bar.show_charge = false;
        c.look.tint = 0.72;
        c.search.folder_names = vec!["Ігри".into(), "Apps".into()];
        c.search.app_folders.insert("Pkg!Reader".into(), 1);
        c.bar.tray_groups = vec![vec!["one".into(), "two".into()]];
        c.ai.sources = vec!["private-AI".into()];
        c.feeds.github = "private-GitHub".into();
        c.feeds.calendars = vec!["private-calendar".into()];
        c.bar.window_rules.host = "private-host".into();
        c.bar.saver_restore.insert("private-device".into(), 20);
        c.repair();
        c
    }

    #[test]
    fn upgrade_pre_anchor_profile_and_write_new_names() {
        let mut cfg = sample();
        cfg.alerts.move_to_lunet = false;
        let mut old: Value = serde_json::from_slice(&encode(&cfg).unwrap()).unwrap();
        old["format"] = json!("Smooth.Settings");
        let settings = &mut old["settings"];
        settings["tools"].as_object_mut().unwrap().remove("icon_anchors");
        settings["ai"].as_object_mut().unwrap().remove("currency");
        let a = settings["alerts"].as_object_mut().unwrap();
        let flag = a.remove("move_to_lunet").unwrap();
        a.insert("move_to_smooth".into(), flag);
        let upgraded = decode(&serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(!upgraded.alerts.move_to_lunet);
        assert_eq!(upgraded.general.language, "uk");
        assert_eq!(upgraded.ai.currency, "UAH");
        let packet = String::from_utf8(encode(&upgraded).unwrap()).unwrap();
        assert!(!packet.to_lowercase().contains("smooth"));
        assert!(packet.contains("Lunet.Settings"));
    }

    #[test]
    fn settings_round_trip_includes_apps_and_never_transfers_accounts() {
        let from = sample();
        let data = encode(&from).unwrap();
        assert!(!std::str::from_utf8(&data).unwrap().contains("private-"));
        let mut dest = Config::default();
        dest.feeds.calendars = vec!["another-calendar".into()];
        dest.feeds.github = "other-account".into();
        let loaded = merge(decode(&data).unwrap(), &dest);
        assert_eq!(loaded.feeds.calendars, dest.feeds.calendars);
        assert_eq!(loaded.feeds.github, dest.feeds.github);
        assert_eq!(loaded.general.welcomed, dest.general.welcomed);
        assert_eq!(loaded.bar.fill_apps, from.bar.fill_apps);
        assert_eq!(loaded.bar.tray_groups, from.bar.tray_groups);
        assert_eq!(loaded.search, from.search);
        assert_eq!(loaded.look, from.look);
        assert_eq!(loaded.general.size, Size::Small);
        assert!(loaded.ai.sources.is_empty());
        assert_eq!(encode(&loaded).unwrap(), data);
    }

    #[test]
    fn rejects_damaged_foreign_or_sensitive_imports_before_applying_them() {
        let bytes = encode(&sample()).unwrap();
        let packet: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(decode(b"{}").is_none());
        assert!(decode(&bytes[..bytes.len()/2]).is_none());
        assert!(decode(&vec![0u8; MAX_BYTES as usize + 1]).is_none());
        let invalid = |f: fn(&mut Value)| {
            let mut copy = packet.clone();
            f(&mut copy);
            assert!(decode(&serde_json::to_vec(&copy).unwrap()).is_none());
        };
        invalid(|p| p["version"] = json!(42));
        invalid(|p| p["settings"]["bar"] = json!({}));
        invalid(|p| p["settings"]["home"]["notifications"] = json!(2));
        invalid(|p| p["settings"]["ai"]["sources"] = json!(["private-address"]));
        invalid(|p| p["settings"]["feeds"]["calendars"] = json!(["private-address"]));
    }

    #[test]
    #[ignore = "read-only round trip of the config supplied in LUNET_SETTINGS_CHECK"]
    fn supplied_settings_round_trip_in_memory() {
        let path = std::env::var_os("LUNET_SETTINGS_CHECK").unwrap();
        let cfg = Config::parse(&fs::read_to_string(path).unwrap());
        let bytes = encode(&cfg).unwrap();
        let read_back = merge(decode(&bytes).unwrap(), &cfg);
        assert!(read_back == cfg);
        assert!(encode(&read_back).unwrap() == bytes);
    }

    #[test]
    fn disk_transfer_undo_and_failed_checkpoint_preserve_the_profile() {
        let dir = std::env::temp_dir().join(format!("lunet-transfer-{}-{}", std::process::id(), lunet_platform::util::now()));
        fs::create_dir(&dir).unwrap();
        let current = dir.join("config.toml");
        let undo = dir.join(UNDO);
        let export = dir.join("Тест налаштувань.json");
        let old = Config::default();
        old.save(&current).unwrap();
        let previous = fs::read(&current).unwrap();
        let stash = dir.join("stash.json");
        fs::write(&stash, b"untouched").unwrap();
        let cfg = sample();
        write(&export, &cfg).unwrap();
        // A directory in the way of the backup must cause the import to fail safely.
        fs::create_dir(&undo).unwrap();
        assert!(apply(read(&export).unwrap(), &old, false, &dir).is_none());
        assert_eq!(fs::read(&current).unwrap(), previous);
        fs::remove_dir(&undo).unwrap();
        let next = apply(read(&export).unwrap(), &old, false, &dir).unwrap();
        assert_eq!(Config::load(&current), next);
        assert!(undo.exists());
        let back = apply(read(&undo).unwrap(), &next, true, &dir).unwrap();
        assert_eq!(back, old);
        assert_eq!(Config::load(&current), old);
        assert_eq!(fs::read(&stash).unwrap(), b"untouched");
        assert!(!undo.exists());
        for path in [export, current, stash] { fs::remove_file(path).unwrap(); }
        fs::remove_dir(dir).unwrap();
    }
}
