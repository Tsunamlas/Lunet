//! Updating. The new version is fetched, checked and tried before anything is replaced. The old file
//! stays next to it, and that old program watches over the first seconds of the new one: if it does not
//! start, everything goes back to how it was.
pub mod rollback;
use crate::jobs::{Link, Msg};
use crate::{guard, win};
use lunet_core::i18n::tr;
use lunet_core::release::{self, Memory, Release, LARGEST};
use lunet_core::store;
use lunet_platform::util::{sha256, thread};
use lunet_platform::web;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS};

/// What came of looking for a new version.
pub enum Answer {
    Newest(Release),
    Silence,
}

/// What is remembered between two runs.
pub fn memory_file() -> PathBuf {
    crate::app::file("update.json")
}
fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}
/// The files next to the program that updating needs: the one to come and the one before.
// Through 0.7.5 the updater checks a fixed product ID when it runs
// <installed>.new.exe next to the old binary with stdout redirected.
// Ordinary CLI calls and all current updaters use the public product name.
const LEGACY_ID: &str = "Smooth";

pub fn probe_name() -> &'static str {
    use std::io::IsTerminal;
    let path = exe();
    if std::env::var_os("LUNET_UPDATE_PROBE").is_none()
        && !std::io::stdout().is_terminal()
        && path.file_stem().and_then(|s| s.to_str()).is_some_and(|name| name.ends_with(".new"))
        && path.with_extension("").with_extension("exe").is_file()
    { LEGACY_ID } else { lunet_core::APP }
}

fn new(exe: &Path) -> PathBuf {
    exe.with_extension("new.exe")
}
fn old(exe: &Path) -> PathBuf {
    exe.with_extension("old.exe")
}
/// Once nobody needs them any more.
pub fn clean() {
    clean_beside(&exe());
}
pub fn clean_beside(exe: &Path) {
    for f in [new(exe), old(exe)] {
        let _ = std::fs::remove_file(f);
    }
}

const RELEASES: &str = "https://github.com/Tsunamlas/Lunet/releases";
const CHANNEL: &str = if lunet_platform::util::PORTABLE { "portable" } else { "desktop" };
const ASSET: &str = if lunet_platform::util::PORTABLE { "Lunet-Portable.exe" } else { "Lunet.exe" };
const MANIFEST_LIMIT: usize = 1024;

fn manifest_url() -> String {
    format!("{RELEASES}/latest/download/check-{CHANNEL}.txt")
}

// Only the manifest follows "latest". A newer release may have gone live
// between the notification and the user's confirmation.
fn asset_url(version: release::Version) -> String {
    format!("{RELEASES}/download/v{version}/{ASSET}")
}
fn unhex(text:&str)->Option<Vec<u8>> {
    if !text.is_ascii() || !text.len().is_multiple_of(2){return None}
    (0..text.len()).step_by(2).map(|i|u8::from_str_radix(&text[i..i+2],16).ok()).collect()
}
fn signed(message:&str,signature:&str)->bool {
    use windows::Win32::Security::Cryptography::*;
    let public=unhex("4543533120000000CB69FC08D6292C10612B6AE48B6FE828FC28CE6EE8F59079261B4AC48E45429840E3530DCAE049C86921D4A0EF2E298702B3B1E2A0FC6C9AA7FAF4745980F237").unwrap();
    let Some(sig)=unhex(signature).filter(|s|s.len()==64) else{return false};
    let Some(hash)=unhex(&sha256(message.as_bytes())).filter(|s|s.len()==32) else{return false};
    unsafe {
        let mut key=BCRYPT_KEY_HANDLE::default();
        if BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE,None,BCRYPT_ECCPUBLIC_BLOB,&mut key,&public,0).is_err(){return false}
        let valid=BCryptVerifySignature(key,None,&hash,&sig,BCRYPT_FLAGS(0)).is_ok();
        let _=BCryptDestroyKey(key);
        valid
    }
}
#[test]
fn channel_signature(){
    let sig="A1F0FEEEA815D71F55A0C697C2686CA449F47DF933378DC5BB1F8F0765668083C8909CB6CA9524A950E8C814BB8181C3CEBC95CD540D0C6D8DD18C11B36D90AC";
    assert!(signed("test:0.0.0",sig));
    assert!(!signed("test:0.0.1",sig));
}
fn manifest(body: &str) -> Option<Release> {
    if body.len() > MANIFEST_LIMIT || !body.is_ascii() {
        return None;
    }
    let mut lines = body.lines();
    let message = lines.next()?;
    let signature = lines.next()?;
    if lines.next().is_some() || !signed(message, signature) {
        return None;
    }
    let mut fields = message.split_ascii_whitespace();
    if fields.next()? != CHANNEL {
        return None;
    }
    let version = release::Version::parse(fields.next()?)?;
    let size = fields.next()?.parse().ok()?;
    let sum = fields.next()?;
    if fields.next().is_some() || !(1..=LARGEST).contains(&size) || sum.len() != 64 || unhex(sum).is_none() {
        return None;
    }
    Some(Release {
        version,
        size,
        sum: sum.to_ascii_lowercase(),
        url: asset_url(version),
        api: String::new(),
        page: format!("{RELEASES}/tag/v{version}"),
        notes: vec![release::Note::Text(tr("Signature verified. Lunet will restart after installation and keep your settings.").into())],
    })
}

fn latest_release() -> Option<Release> {
    let start = Instant::now();
    let data = web::fetch_while(&manifest_url(), MANIFEST_LIMIT, |_| {}, || start.elapsed() < Duration::from_secs(30)).ok()?;
    manifest(std::str::from_utf8(&data).ok()?)
}
pub fn look(link:&Link) {
    let link=link.clone();
    thread("update",move || {
        let latest = latest_release();
        link.send(Msg::Release(latest.map_or(Answer::Silence,Answer::Newest)));
    });
}

/// The worker may take a long time. Settings and clipboard changes remain live
/// until the UI has drained pending copies and committed the profile.
pub struct Staged {
    exe: PathBuf,
    version: String,
    sum: String,
    trial: bool,
}

impl Staged {
    pub fn downgrade(&self) -> bool {
        release::Version::parse(&self.version).is_some_and(|v| v < release::Version::own())
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(new(&self.exe));
    }
}

pub fn fetch(link: &Link, r: Release, trial: bool) {
    let link = link.clone();
    thread("update", move || {
        let done = bytes(&link, &r).and_then(|b| prepare(&exe(), &b, &r, trial));
        link.send(Msg::Updated(done));
    });
}
fn bytes(link: &Link, r: &Release) -> Result<Vec<u8>, String> {
    if r.version <= release::Version::own() {
        // Rollbacks only use the embedded predecessor and local backup.
        return Err(tr("Could not verify the signed release").into());
    }
    let mut told = 0;
    download(r, |received| {
        let p = (received as u64 * 100 / r.size).min(100);
        if p >= told + 2 || (p == 100 && told != 100) {
            told = p;
            link.send(Msg::Fetched(p as f32 / 100.));
        }
    })
}

fn download(r: &Release, progress: impl FnMut(usize)) -> Result<Vec<u8>, String> {
    if !(1..=LARGEST).contains(&r.size) || r.url != asset_url(r.version) {
        return Err(tr("Could not verify the signed release").into());
    }
    let start = Instant::now();
    let data = web::fetch_while(&r.url, r.size as usize, progress, || start.elapsed() < Duration::from_secs(600))
        .map_err(|e| e.message())?;
    if data.len() as u64 != r.size {
        return Err(tr("Incomplete update file").into());
    }
    if sha256(&data) != r.sum {
        return Err(tr("What arrived is not what was published").into());
    }
    Ok(data)
}

fn prepare(exe: &Path, bytes: &[u8], r: &Release, trial: bool) -> Result<Staged, String> {
    let (new, old) = (new(exe), old(exe));
    let write = || {
        use std::io::Write;
        let mut f = std::fs::File::create(&new)?;
        f.write_all(bytes)?;
        f.sync_all()
    };
    // A folder that belongs to administrators, for example.
    write().map_err(|e| format!("{} {e}", tr("Lunet cannot change its own file:")))?;
    if !std::fs::read(&new).is_ok_and(|b| b.len() as u64 == r.size && sha256(&b) == r.sum) {
        let _ = std::fs::remove_file(&new);
        return Err(tr("What arrived is not what was published").into());
    }
    let product = if r.version <= release::Version(0, 7, 5) { LEGACY_ID } else { lunet_core::APP };
    if says(&new).as_deref() != Some(&format!("{} {}", product, r.version)) {
        let _ = std::fs::remove_file(&new);
        return Err(tr("The new version does not start on this computer").into());
    }
    make_room(&old, Duration::from_secs(30));
    Ok(Staged { exe: exe.to_owned(), version: r.version.to_string(), sum: r.sum.clone(), trial })
}

/// This is the only point where the running executable is replaced. A failed
/// checkpoint leaves the old binary, its profile and the running UI in place.
pub fn activate(staged: Staged, checkpoint: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let exe = &staged.exe;
    let (new, old) = (new(exe), old(exe));
    if !std::fs::read(&new).is_ok_and(|bytes| sha256(&bytes) == staged.sum) {
        return Err(tr("What arrived is not what was published").into());
    }
    checkpoint()?;
    // Windows lets a program that is running be renamed, but not overwritten.
    let swapped = std::fs::rename(exe, &old).and_then(|_| std::fs::rename(&new, exe).inspect_err(|_| drop(std::fs::rename(&old, exe))));
    swapped.map_err(|e| format!("{} {e}", tr("Lunet cannot change its own file:")))?;
    let mut c = Command::new(&old);
    c.args(["--handover", &std::process::id().to_string(), &staged.version]).args(staged.trial.then_some("--try"));
    c.creation_flags(CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0).spawn().map(drop).map_err(|e| {
        let _ = std::fs::rename(exe, &new);
        let _ = std::fs::rename(&old, exe);
        e.to_string()
    })
}
/// Right after an update the program before it still watches over this one, and Windows keeps the file of whatever is running.
fn make_room(old: &Path, time: Duration) {
    let since = Instant::now();
    while std::fs::remove_file(old).is_err() && old.exists() && since.elapsed() < time {
        std::thread::sleep(Duration::from_millis(200));
    }
}
/// What a program answers to `--version`, if it does so within a moment.
fn says(exe: &Path) -> Option<String> {
    let mut p = Command::new(exe).env("LUNET_UPDATE_PROBE", "1").arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn().ok()?;
    // Whoever looks for viruses wants to see a new program first, and may take a while.
    let end = wait(&mut p, Duration::from_secs(20));
    if end.is_none() {
        let _ = p.kill();
    }
    let out = p.wait_with_output().ok()?;
    end.filter(|ok| *ok).map(|_| String::from_utf8_lossy(&out.stdout).trim().to_string())
}
/// `Some(true)`: it has ended well. `None`: it is still running after that time.
fn wait(p: &mut Child, time: Duration) -> Option<bool> {
    let since = Instant::now();
    loop {
        if let Ok(Some(s)) = p.try_wait() {
            return Some(s.success());
        }
        if since.elapsed() > time {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The old program, started under its new name: wait for the running copy to end, start the new one,
/// and take its place again if it ends badly or never gets anywhere.
pub fn hand_over(pid: u32, version: &str, args: &[String]) {
    if !guard::ended(pid, Duration::from_secs(90)) {
        // Never kill a process that may still be finishing a disk write.
        // The verified executable is already installed for the next launch.
        return;
    }
    let me = exe();
    // smooth.old.exe → lunet.exe
    let exe = me.with_extension("").with_extension("exe");
    if exe == me {
        return;
    }
    let start = || Command::new(&exe).args(args).creation_flags(CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0).spawn();
    let ok = start().is_ok_and(|mut p| match wait(&mut p, Duration::from_secs(20)) {
        // Somebody may have closed it already.
        Some(ok) => ok,
        None if win::there() => true,
        None => {
            let _ = p.kill();
            false
        }
    });
    if ok {
        return;
    }
    // Its guard may still be busy with the taskbar, so the file can be renamed but not deleted.
    let _ = std::fs::remove_file(new(&exe));
    if std::fs::rename(&exe, new(&exe)).and_then(|_| std::fs::rename(&me, &exe)).is_ok() {
        let mut m: Memory = store::load(&memory_file());
        m.failed = version.into();
        let _ = store::save(&memory_file(), &m);
    }
    let _ = start();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn github_release_follows_latest_only_for_the_edition_manifest() {
        assert!(RELEASES.starts_with("https://github.com/") && RELEASES.ends_with("/Lunet/releases"));
        let (kind, exe) = if lunet_platform::util::PORTABLE { ("portable", "Lunet-Portable.exe") } else { ("desktop", "Lunet.exe") };
        assert_eq!(manifest_url(), format!("{RELEASES}/latest/download/check-{kind}.txt"));
        assert_eq!(asset_url(release::Version(1, 2, 3)), format!("{RELEASES}/download/v1.2.3/{exe}"));
    }
    #[test]
    #[ignore = "read-only network check against the published GitHub release"]
    fn published_github_release_matches_this_build() {
        let release = latest_release().expect("signed GitHub manifest");
        assert_eq!(release.version, release::Version::own());
        let mut total = 0;
        let data = download(&release, |n| {
            assert!(n > total);
            total = n;
        }).expect("signed GitHub asset");
        assert_eq!(total, data.len());
        assert!(data.starts_with(b"MZ"));
    }
    #[test]
    fn names_of_the_files() {
        let exe = Path::new(r"C:\Some.folder\lunet.exe");
        assert_eq!(new(exe), Path::new(r"C:\Some.folder\lunet.new.exe"));
        assert_eq!(old(exe).with_extension("").with_extension("exe"), exe);
    }
    /// Two updates in a row: the second one waits for the watch of the first to end.
    #[test]
    fn waits_for_a_file_in_use() {
        use std::os::windows::fs::OpenOptionsExt;
        let old = std::env::temp_dir().join(format!("lunet-room-{}.exe", std::process::id()));
        std::fs::write(&old, "the one before").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&old).unwrap();
        make_room(&old, Duration::from_millis(100));
        assert!(old.exists());
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        make_room(&old, Duration::from_secs(20));
        assert!(!old.exists());
        t.join().unwrap();
    }
    /// Something that is not the program must leave the running one alone.
    #[test]
    fn a_wrong_file_changes_nothing() {
        let dir = std::env::temp_dir().join(format!("lunet-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("lunet.exe");
        std::fs::write(&exe, "the old one").unwrap();
        let r = Release { version: release::Version(9, 9, 9), notes: vec![], url: String::new(), api: String::new(), size: 0, sum: String::new(), page: String::new() };
        assert!(prepare(&exe, b"not a program", &r, false).is_err());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "the old one");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_checkpoint_leaves_running_version_in_place() {
        let dir = std::env::temp_dir().join(format!("lunet-checkpoint-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let exe = dir.join("Lunet.exe");
        std::fs::write(&exe, b"running").unwrap();
        std::fs::write(new(&exe), b"next").unwrap();
        let staged = Staged { exe: exe.clone(), version: "9.9.9".into(), sum: sha256(b"next"), trial: true };
        assert_eq!(activate(staged, || Err("disk full".into())), Err("disk full".into()));
        assert_eq!(std::fs::read(&exe).unwrap(), b"running");
        assert!(!old(&exe).exists() && !new(&exe).exists());
        std::fs::remove_file(&exe).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
}
