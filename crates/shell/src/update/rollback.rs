//! Local, opt-out backup of the single signed predecessor of this channel.
//! The old executable beside Lunet may be untrusted. Never launch it to identify it.
use super::*;
use crate::tools::ResultMsg;
use lunet_core::{config::Config, tools::Tools};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};
static GENERATION: AtomicU64 = AtomicU64::new(0);
static LOCK: Mutex<()> = Mutex::new(());
const RECORD: &str = if lunet_platform::util::PORTABLE { include_str!("previous-portable.txt") } else { include_str!("previous-desktop.txt") };
fn record() -> Option<Release> {
    manifest(RECORD).filter(|r| r.version < release::Version::own())
}
fn location() -> PathBuf {
    crate::app::file(&format!("rollback/{CHANNEL}.bin"))
}
fn read(path: &Path, r: &Release) -> Option<Vec<u8>> {
    use std::io::Read;
    let f = std::fs::File::open(path).ok()?;
    if f.metadata().ok()?.len() != r.size {
        return None;
    }
    let mut bytes = Vec::with_capacity(r.size as usize);
    f.take(r.size + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == r.size && sha256(&bytes) == r.sum).then_some(bytes)
}
fn retain(backup: &Path, previous: &Path, r: &Release) -> bool {
    if read(backup, r).is_some() {
        return true;
    }
    let Some(bytes) = read(previous, r) else { return false };
    store::write_atomic(backup, &bytes).is_ok()
}
pub fn refresh(link: &Link, on: bool) {
    let epoch = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    let link = link.clone();
    thread("rollback", move || {
        let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if GENERATION.load(Ordering::Acquire) != epoch {
            return;
        }
        let backup = location();
        let v = if on {
            record().filter(|r| retain(&backup, &old(&exe()), r)).map(|r| r.version.to_string())
        } else {
            let _ = std::fs::remove_file(backup);
            None
        };
        if GENERATION.load(Ordering::Acquire) == epoch {
            link.send(Msg::Tool(ResultMsg::Backup(v)));
        }
    });
}
pub fn restore(link: &Link, trial: bool) {
    let link = link.clone();
    thread("rollback", move || {
        let done = record().and_then(|r| read(&location(), &r).map(|b| (r, b))).ok_or_else(|| tr("Could not verify the signed release").to_owned()).and_then(|(r, b)| prepare(&exe(), &b, &r, trial));
        link.send(Msg::Updated(done));
    });
}
// The previous build ignores the new settings table and can discard it on exit.
// Preserve just that table, never overwrite any of the user's later changes.
fn pending() -> PathBuf {
    crate::app::file(&format!("rollback/{CHANNEL}-options.json"))
}
pub fn checkpoint(c: &Config) -> Result<(), String> {
    store::save(&pending(), &c.tools).map_err(|e| e.to_string())
}
pub fn recover(c: &mut Config) {
    let path = pending();
    if !path.is_file() {
        return;
    }
    let cfg = crate::app::file("config.toml");
    let Some(t) = store::read(&cfg) else { return };
    if t.lines().any(|line| line.trim() == "[tools]") {
        let _ = std::fs::remove_file(path);
        return;
    }
    if let Some(mut tools) = store::read(&path).and_then(|s| serde_json::from_str::<Tools>(&s).ok()) {
        if cfg.with_extension("broken.toml").is_file() {
            return;
        }
        tools.repair();
        c.tools = tools;
        if c.save(&cfg).is_ok() {
            let _ = std::fs::remove_file(path);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_signed_predecessor_of_this_edition_can_run() {
        let r = record().unwrap();
        assert_eq!(r.version.to_string(), "0.7.11");
        assert_eq!(r.page, format!("{RELEASES}/tag/v0.7.11"));
        assert_eq!(r.url, format!("{RELEASES}/download/v0.7.11/{ASSET}"));
        let other = if CHANNEL == "desktop" { include_str!("previous-portable.txt") } else { include_str!("previous-desktop.txt") };
        assert!(manifest(other).is_none());
        assert!(manifest(&RECORD.replace("0.7.11", "0.7.12")).is_none());
        assert!(manifest(&format!("{}\nextra", RECORD.trim_end())).is_none());
        assert!(manifest(&format!("{}{}", RECORD, " ".repeat(MANIFEST_LIMIT))).is_none());
        assert!(manifest(&RECORD.lines().collect::<Vec<_>>().join("\r\n")).is_some());
    }
    #[test]
    fn download_rejects_mismatched_tag_or_size_before_network_access() {
        let mut r = record().unwrap();
        r.url = format!("{RELEASES}/latest/download/{ASSET}");
        assert!(download(&r, |_| panic!("unexpected transfer")).is_err());
        r.url = asset_url(r.version);
        for size in [0, LARGEST + 1] {
            r.size = size;
            assert!(download(&r, |_| panic!("unexpected transfer")).is_err());
        }
    }
    #[test]
    fn rejects_a_changed_backup_and_keeps_a_known_good_one() {
        let dir = std::env::temp_dir().join(format!("sg-rollback-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("copy.bin");
        let previous = dir.join("prev.bin");
        let mut r = record().unwrap();
        r.size = 4;
        r.sum = sha256(b"good");
        std::fs::write(&previous, b"fake").unwrap();
        assert!(!retain(&copy, &previous, &r));
        assert!(!copy.exists());
        std::fs::write(&previous, b"good").unwrap();
        assert!(retain(&copy, &previous, &r));
        std::fs::write(&previous, b"fake").unwrap();
        assert!(retain(&copy, &previous, &r));
        std::fs::write(&copy, b"fake").unwrap();
        assert!(read(&copy, &r).is_none());
        std::fs::remove_file(&previous).unwrap();
        std::fs::remove_file(&copy).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
    #[test]
    #[ignore = "read-only release test with the previous EXE"]
    fn actual_backup() {
        let r = record().unwrap();
        let path = PathBuf::from(std::env::var_os("LUNET_PREVIOUS").unwrap());
        let bytes = read(&path, &r).unwrap();
        let dest = std::env::temp_dir().join(format!("sg-restore-{}.exe", std::process::id()));
        let staged = prepare(&dest, &bytes, &r, false).unwrap();
        assert!(staged.downgrade());
        drop(staged);
        assert!(!new(&dest).exists());
    }
}
