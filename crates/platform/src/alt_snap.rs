//! AltSnap is an optional, unmodified portable application. Lunet owns only
//! the child it starts. Existing copies and their settings are left alone.
use crate::{util, Post};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

macro_rules! resources {
    ($($name:literal),+) => {
        &[$(($name, include_bytes!(concat!("../vendor/altsnap/", $name)) as &[u8])),+]
    }
}

const BUNDLE: &[(&str, &[u8])] = resources!(
    "AltSnap.exe",
    "hooks.dll",
    "AltSnap.txt",
    "License.txt",
    "AltSnap.xml",
    "Lang/uk_UA.ini",
    "Lang/de_DE.ini",
    "Lang/es_ES.ini",
    "Lang/fr_FR.ini",
    "Lang/it_IT.ini",
    "Lang/ja_JP.ini",
    "Lang/ko_KR.ini",
    "Lang/pl_PL.ini",
    "Lang/pt_PR.ini",
    "Lang/tr_TR.ini",
    "Lang/zh_CN.ini",
    "Lang/zh_TW.ini"
);
const DEFAULT_INI: &[u8] = include_bytes!("../vendor/altsnap/AltSnap.ini");

fn defaults(locale: &str) -> Vec<u8> {
    let lang = match locale {
        "uk" => "uk-UA",
        "de" => "de-DE",
        "es" => "es-ES",
        "fr" => "fr-FR",
        "it" => "it-IT",
        "ja" => "ja-JP",
        "ko" => "ko-KR",
        "pl" => "pl-PL",
        "pt" => "pt-BR",
        "tr" => "tr-TR",
        "zh-cn" => "zh-CN",
        "zh-tw" => "zh-TW",
        _ => "en-US",
    };
    let data: Vec<u16> = DEFAULT_INI.as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes).collect();
    String::from_utf16_lossy(&data)
        .replacen("Language=Auto", &format!("Language={lang}"), 1)
        .replacen("Windows=Program Manager|Progman", "Windows=*|LunetShell,*|SmoothShellHost,Program Manager|Progman", 1)
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn install_at(root: &Path, lang: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(root.join("Lang"))?;
    let exe = root.join("AltSnap.exe");
    if exe.as_os_str().len() > 235 {
        return Err(io::Error::other("AltSnap path too long"));
    }
    for (name, data) in BUNDLE {
        let path = root.join(name);
        if !path.try_exists()? {
            let mut file = fs::File::create_new(&path)?;
            file.write_all(data)?;
            file.sync_all()?;
        }
        let m = fs::symlink_metadata(&path)?;
        if !m.is_file() || m.len() != data.len() as u64 || fs::read(&path)? != *data {
            return Err(io::Error::other("AltSnap package differs from embedded version"));
        }
    }
    let ini = root.join("AltSnap.ini");
    if !ini.try_exists()? {
        let mut file = fs::File::create_new(&ini)?;
        file.write_all(&defaults(lang))?;
        file.sync_all()?;
    }
    if !fs::symlink_metadata(ini)?.is_file() {
        return Err(io::Error::other("Invalid AltSnap profile"));
    }
    Ok(exe)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Off,
    Starting,
    Running,
    External,
    Exited,
    Error,
}

enum Request {
    Settings,
    Stop,
}

pub struct Instance {
    tx: Sender<Request>,
    worker: Option<JoinHandle<()>>,
}

impl Instance {
    pub fn start(lang: &'static str, post: Post<Status>) -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("AltSnap".into())
            .spawn(move || {
                let _cpu = crate::metrics::workers::register("AltSnap");
                if supervise(lang, rx, &post).is_err() {
                    post(Status::Error);
                }
            })
            .ok()?;
        Some(Self { tx, worker: Some(worker) })
    }
    pub fn settings(&self) -> bool {
        self.tx.send(Request::Settings).is_ok()
    }
    pub fn shutdown(&mut self) {
        let _ = self.tx.send(Request::Stop);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn window(owner: Option<u32>) -> Option<(HWND, u32)> {
    let mut last = None;
    for _ in 0..32 {
        let h = unsafe { FindWindowExW(None, last, w!("AltSnap"), w!("")).ok()? };
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
        }
        if pid != 0 && owner.is_none_or(|id| id == pid) {
            return Some((h, pid));
        }
        last = Some(h);
    }
    None
}
fn signal(pid: u32, msg: u32) -> bool {
    let Some((h, _)) = window(Some(pid)) else {
        return false;
    };
    // Upstream hooks.h defines WM_OPENCONFIG = WM_USER + 6. A non-zero
    // lParam also works if the user has hidden AltSnap's own tray icon.
    unsafe { PostMessageW(Some(h), msg, WPARAM(0), LPARAM(isize::from(msg == WM_USER + 6))).is_ok() }
}
fn stop(child: &mut Child) {
    if child.try_wait().ok().flatten().is_some() {
        return;
    }
    let _ = signal(child.id(), WM_CLOSE);
    for _ in 0..30 {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(15));
    }
    // Only ever reap our own child, including a startup failure without a window.
    if child.kill().is_ok() {
        let _ = child.wait();
    }
}

fn supervise(lang: &str, rx: Receiver<Request>, post: &Post<Status>) -> io::Result<()> {
    let mut child = None;
    let pid = if let Some((_, pid)) = window(None) {
        post(Status::External);
        pid
    } else {
        let root = util::data_dir().join("AltSnap").join("1.68");
        let exe = install_at(&root, lang)?;
        if matches!(rx.try_recv(), Ok(Request::Stop) | Err(mpsc::TryRecvError::Disconnected)) {
            return Ok(());
        }
        let mut process = Command::new(exe).current_dir(&root).spawn()?;
        let begin = Instant::now();
        while window(Some(process.id())).is_none() {
            if process.try_wait()?.is_some() {
                return Err(io::Error::other("AltSnap exited"));
            }
            if begin.elapsed() > Duration::from_secs(8) || matches!(rx.try_recv(), Ok(Request::Stop) | Err(mpsc::TryRecvError::Disconnected)) {
                stop(&mut process);
                return Err(io::Error::other("AltSnap did not start"));
            }
            thread::sleep(Duration::from_millis(25));
        }
        let pid = process.id();
        child = Some(process);
        post(Status::Running);
        pid
    };
    loop {
        match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Request::Stop) | Err(RecvTimeoutError::Disconnected) => {
                if let Some(mut c) = child {
                    stop(&mut c);
                }
                break;
            }
            Ok(Request::Settings) => {
                if !signal(pid, WM_USER + 6) {
                    post(Status::Error);
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                let ended = match &mut child {
                    Some(c) => c.try_wait()?.is_some(),
                    None => window(Some(pid)).is_none(),
                };
                if ended {
                    post(Status::Exited);
                    break;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optional_alt_drag_does_not_replace_a_user_profile() {
        let base = std::env::temp_dir().join(format!("lunet-move-{}-{:?}", std::process::id(), thread::current().id()));
        fs::create_dir(&base).unwrap();
        let exe = install_at(&base, "uk").unwrap();
        let ini = base.join("AltSnap.ini");
        let data = fs::read(&ini).unwrap();
        assert!(data.starts_with(&[255, 254]));
        let contents = String::from_utf16_lossy(&data.as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes).collect::<Vec<_>>());
        for line in ["Language=uk-UA", "*|LunetShell", "LMB=Move", "RMB=Resize", "AlwaysElevate=0"] {
            assert!(contents.contains(line));
        }
        fs::write(&ini, b"custom").unwrap();
        install_at(&base, "en").unwrap();
        assert_eq!(fs::read(&ini).unwrap(), b"custom");
        fs::write(&exe, b"damaged").unwrap();
        assert!(install_at(&base, "uk").is_err());
        for (name, _) in BUNDLE {
            fs::remove_file(base.join(name)).unwrap();
        }
        fs::remove_file(ini).unwrap();
        fs::remove_dir(base.join("Lang")).unwrap();
        fs::remove_dir(base).unwrap();
    }
}
