//! The portable build carries Node, the CodeBurn CLI and their notices in one
//! x86 BCJ + LZMA2 archive. Expand it only on a user-requested limits refresh.
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Read;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

static TOOLS: &[u8] = include_bytes!(env!("LUNET_CODEBURN_ZIP"));

const DIRS: [(&str, usize); 3] = [("", 7), ("src", 2), ("src/plugins", 3)];
const FILES: [&str; 10] = [
    "LICENSE", "THIRD_PARTY_NOTICES.md", "dependencies.txt", "node-LICENSE.txt", "node.exe", "package.json",
    "src/package.json", "src/plugins/cli.js", "src/plugins/main.js", "src/plugins/parse-worker.js",
];
// SHA-256 over the ordered entries, each prefixed with its little-endian u64 length.
const CONTENTS: [u8; 32] = [0x62, 0x18, 0xe8, 0x56, 0xec, 0x96, 0xe6, 0x78, 0x02, 0xbb, 0xe7, 0x72, 0x12, 0x23, 0x27, 0xa3, 0xbe, 0xd0, 0x84, 0x69, 0xfc, 0xd1, 0xee, 0x1f, 0xa4, 0xda, 0x48, 0x3d, 0x63, 0x59, 0xa4, 0xf5];

pub(super) struct Bundle {
    dir: PathBuf,
    locks: Vec<File>,
}

impl Bundle {
    pub(super) fn cached(cache: &OnceLock<Self>) -> Option<&Self> {
        if cache.get().is_none() {
            let _ = cache.set(Self::unpack()?);
        }
        let bundle = cache.get()?;
        // Reject any additional files, including modules alongside the CLI.
        for (name, count) in DIRS {
            if fs::read_dir(bundle.dir.join(name)).ok()?.count() != count {
                return None;
            }
        }
        Some(bundle)
    }

    fn unpack() -> Option<Self> {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_nanos();
        let dir = std::env::temp_dir().join(format!("lunet-codeburn-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).ok()?;
        let mut bundle = Self { dir, locks: Vec::new() };
        // Some Windows 11 builds ship tar without liblzma. Stream a plain tar
        // into all versions, without writing a second copy of the archive.
        let tar = PathBuf::from(std::env::var_os("SystemRoot")?).join(r"System32\tar.exe");
        let mut child = Command::new(tar)
            .current_dir(&bundle.dir)
            .args(["-xf", "-"])
            .stdin(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn().ok()?;
        let mut decoder = lzma_rust2::XzReader::new(TOOLS, false);
        let copy = child.stdin.take().map(|mut pipe| std::io::copy(&mut decoder, &mut pipe));
        let status = child.wait().ok()?;
        copy?.ok()?;
        if !status.success() {
            return None;
        }
        // Lock against writes, moves and deletes before checking contents.
        // Keep the handles alive until the last limits worker and UI exit.
        let mut digest = Sha256::new();
        let mut block = [0u8; 32 * 1024];
        for name in DIRS.map(|d| d.0).into_iter().chain(FILES) {
            let mut file = File::options()
                .read(true)
                .share_mode(FILE_SHARE_READ.0)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
                .open(bundle.dir.join(name)).ok()?;
            let meta = file.metadata().ok()?;
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                return None;
            }
            if meta.is_file() {
                digest.update(meta.len().to_le_bytes());
                loop {
                    let n = file.read(&mut block).ok()?;
                    if n == 0 {
                        break;
                    }
                    digest.update(&block[..n]);
                }
            }
            bundle.locks.push(file);
        }
        (digest.finalize().as_slice() == CONTENTS).then_some(bundle)
    }

    fn command(&self) -> Command {
        let mut node = Command::new(self.dir.join("node.exe"));
        node.current_dir(&self.dir)
            .env_remove("NODE_OPTIONS")
            .env_remove("NODE_PATH")
            .env("NODE_ENV", "production")
            .arg("src/plugins/cli.js")
            .creation_flags(CREATE_NO_WINDOW.0);
        node
    }

    pub(super) fn query(&self, provider: super::Provider, op: &str) -> Option<Vec<u8>> {
        let out = self.command().args(super::spend_args(provider, op)).output().ok()?;
        out.status.success().then_some(out.stdout)
    }
}

impl Drop for Bundle {
    fn drop(&mut self) {
        self.locks.clear();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn bundled_runtime_works_without_system_node_and_cleans_up() {
    let cache = OnceLock::new();
    let tools = Bundle::cached(&cache).expect("unpack portable CodeBurn");
    let dir = tools.dir.clone();
    assert!(dir.join("node-LICENSE.txt").is_file());
    let version = tools.command().arg("--version").output().unwrap();
    assert!(version.status.success());
    assert!(!version.stdout.is_empty());
    assert!(File::options().write(true).open(dir.join("src/plugins/cli.js")).is_err());
    assert_eq!(Bundle::cached(&cache).unwrap().dir, dir);
    drop(cache);
    assert!(!dir.exists());
}
