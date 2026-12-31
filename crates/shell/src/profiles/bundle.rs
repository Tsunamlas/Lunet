//! Local transfer envelope. The JSON manifest contains no source image
//! paths. PNGs are length-delimited and never extract to user-supplied names.
use super::*;
use lunet_core::stash::{Picture, Stash, StashItem, StashKind};
use lunet_core::tools::Parts;
use lunet_platform::util::sha256;
const MAGIC: &[u8; 12] = b"Lunet-00706\n";
const MEDIA: u64 = 512 * 1024 * 1024;
const MAX_HEADER: usize = 16 * 1024 * 1024;
const COUNT: usize = 2048;

pub(super) fn select(src: &Config, local: &Config, parts: Parts) -> Config {
    let mut out = if parts.settings { src.clone() } else { local.clone() };
    let f = if parts.folders { src } else { local };
    let p = if parts.pins { src } else { local };
    let t = if parts.themes { src } else { local };
    out.tools.groups.clone_from(&f.tools.groups);
    out.search.folder_names.clone_from(&f.search.folder_names);
    out.search.folder_order.clone_from(&f.search.folder_order);
    out.search.app_folders.clone_from(&f.search.app_folders);
    out.search.removed_folders.clone_from(&f.search.removed_folders);
    out.search.folder_style = f.search.folder_style;
    out.bar.tray_groups.clone_from(&f.bar.tray_groups);
    out.search.favorite_folders.clone_from(&p.search.favorite_folders);
    out.search.favorite_order.clone_from(&p.search.favorite_order);
    out.bar.pins.clone_from(&p.bar.pins);
    out.bar.start_pins.clone_from(&p.bar.start_pins);
    out.bar.tray_pins.clone_from(&p.bar.tray_pins);
    out.bar.tray_order.clone_from(&p.bar.tray_order);
    out.bar.icons.clone_from(&p.bar.icons);
    out.tools.themes.clone_from(&t.tools.themes);
    out
}
fn labels(p: Parts) -> Vec<&'static str> {
    [("settings", p.settings), ("folders", p.folders), ("themes", p.themes), ("pins", p.pins), ("clipboard", p.clipboard)].into_iter().filter_map(|(k, v)| v.then_some(k)).collect()
}
fn intersection(selected: Parts, items: &[Value]) -> Parts {
    let has = |s: &str| items.iter().any(|v| v.as_str() == Some(s));
    Parts {
        settings: selected.settings && has("settings"),
        folders: selected.folders && has("folders"),
        themes: selected.themes && has("themes"),
        pins: selected.pins && has("pins"),
        clipboard: selected.clipboard && has("clipboard"),
    }
}
fn safe_refs(paths: &[String]) -> bool {
    !paths.is_empty()
        && paths.len() <= 1000
        && paths
            .iter()
            .all(|s| s.len() < 32768 && !s.chars().any(char::is_control) && s.as_bytes().first().is_some_and(|b| b.is_ascii_alphabetic()) && s.get(1..3) == Some(":\\") && !s[2..].contains(':'))
}
pub(super) fn write_bundle(path: &Path, cfg: &Config, parts: Parts, history: Option<&Stash>, root: &Path) -> Option<()> {
    if !parts.any() {
        return None;
    }
    let mut clips = vec![];
    let mut media = vec![];
    let mut size = 0u64;
    if parts.clipboard {
        for i in &history?.items {
            if clips.len() >= COUNT {
                return None;
            }
            let mut row = json!({"time":i.at,"pin":i.pinned});
            match &i.kind {
                StashKind::Code { .. } => continue,
                StashKind::Text(t) => row["text"] = json!(t),
                StashKind::Files(paths) if safe_refs(paths) => row["links"] = json!(paths),
                StashKind::Files(_) => continue,
                StashKind::Image(name) => {
                    let from = Path::new(name).canonicalize().ok()?;
                    if !from.starts_with(root.join("stash").canonicalize().ok()?) || !from.extension().is_some_and(|x| x.eq_ignore_ascii_case("png")) {
                        return None;
                    }
                    let n = from.metadata().ok()?.len();
                    size = size.checked_add(n)?;
                    if !(8..=128 * 1024 * 1024).contains(&n) || size > MEDIA {
                        return None;
                    }
                    row["png"] = json!(n);
                    row["shot"] = json!(i.shot());
                    media.push((from, n));
                }
            }
            clips.push(row);
        }
    }
    let stripped = select(cfg, &Config::default(), parts);
    let header = serde_json::to_vec(&json!({"format":"Lunet.Transfer","version":2,"contents":labels(parts),
        "profile":transferable(&stripped)?,"clips":clips}))
    .ok()?;
    if header.len() > MAX_HEADER {
        return None;
    }
    let tmp = path.with_file_name(format!(".lunet-transfer-{}-{}.tmp", std::process::id(), lunet_platform::util::now()));
    let mut file = fs::File::create_new(&tmp).ok()?;
    let ok = (|| {
        file.write_all(MAGIC).ok()?;
        file.write_all(&(header.len() as u32).to_le_bytes()).ok()?;
        let sum = sha256(&header);
        if sum.len() != 64 {
            return None;
        }
        file.write_all(sum.as_bytes()).ok()?;
        file.write_all(&header).ok()?;
        for (path, n) in media {
            let mut data = Vec::new();
            fs::File::open(path).ok()?.take(n + 1).read_to_end(&mut data).ok()?;
            if data.len() as u64 != n || !data.starts_with(b"\x89PNG\r\n\x1a\n") {
                return None;
            }
            let sum = sha256(&data);
            if sum.len() != 64 {
                return None;
            }
            file.write_all(sum.as_bytes()).ok()?;
            file.write_all(&data).ok()?;
        }
        file.sync_all().ok()?;
        Some(())
    })();
    drop(file);
    if ok.is_none() || fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(tmp);
        return None;
    }
    Some(())
}
pub struct Bundle {
    pub(super) settings: Config,
    pub(super) fields: Parts,
    items: Vec<StashItem>,
    files: Vec<PathBuf>,
    pub(super) incomplete: bool,
}
impl Drop for Bundle {
    fn drop(&mut self) {
        for p in &self.files {
            let _ = fs::remove_file(p);
        }
    }
}
fn block(f: &mut fs::File, n: usize) -> Option<Vec<u8>> {
    let mut digest = [0u8; 64];
    f.read_exact(&mut digest).ok()?;
    let mut v = vec![0; n];
    f.read_exact(&mut v).ok()?;
    (sha256(&v).as_bytes() == digest).then_some(v)
}
pub(super) fn read_bundle(path: &Path, parts: Parts, root: &Path) -> Option<Bundle> {
    use std::io::{Seek, SeekFrom};
    let mut file = fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MEDIA + MAX_HEADER as u64 + COUNT as u64 * 64 + 100 {
        return None;
    }
    let mut magic = [0u8; 12];
    file.read_exact(&mut magic).ok()?;
    if &magic != MAGIC && &magic != b"Smooth-0700\n" {
        return None;
    }
    let mut length = [0u8; 4];
    file.read_exact(&mut length).ok()?;
    let n = u32::from_le_bytes(length) as usize;
    if n > MAX_HEADER {
        return None;
    }
    let mut v: Value = serde_json::from_slice(&block(&mut file, n)?).ok()?;
    if (v["format"] != "Lunet.Transfer" && v["format"] != "Smooth.Transfer") || v["version"] != 2 {
        return None;
    }
    let fields = intersection(parts, v["contents"].as_array()?);
    if !fields.any() {
        return None;
    }
    let config = decode(&serde_json::to_vec(&json!({"format":FORMAT,"version":VERSION,"settings":v["profile"].take()})).ok()?)?;
    let rows = v["clips"].as_array()?;
    if rows.len() > COUNT || (!v["contents"].as_array()?.iter().any(|c| c == "clipboard") && !rows.is_empty()) {
        return None;
    }
    let mut out = Bundle { settings: config, fields, items: vec![], files: vec![], incomplete: false };
    let stash = root.join("stash");
    let mut total = 0u64;
    for (index, row) in rows.iter().enumerate() {
        let at = row["time"].as_i64().filter(|n| (0..=253_402_300_799).contains(n))?;
        let pinned = row["pin"].as_bool()?;
        let mut picture = None;
        let kind = if let Some(t) = row["text"].as_str().filter(|t| t.len() <= 1_500_000) {
            StashKind::Text(t.into())
        } else if row["links"].is_array() {
            let links: Vec<String> = serde_json::from_value(row["links"].clone()).ok()?;
            if !safe_refs(&links) {
                return None;
            }
            StashKind::Files(links)
        } else {
            let len = row["png"].as_u64().filter(|n| (8..=134_217_728).contains(n))?;
            total = total.checked_add(len)?;
            if total > MEDIA {
                return None;
            }
            if !fields.clipboard {
                file.seek(SeekFrom::Current((len + 64) as i64)).ok()?;
                continue;
            }
            let png = block(&mut file, len as usize)?;
            if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
                return None;
            }
            fs::create_dir_all(&stash).ok()?;
            if !stash.canonicalize().ok()?.starts_with(root.canonicalize().ok()?) {
                return None;
            }
            let key = sha256(&png);
            let path = stash.join(format!("import-{key}.png"));
            if path.exists() {
                if !path.canonicalize().ok()?.starts_with(stash.canonicalize().ok()?) || path.metadata().ok()?.len() != len || sha256(&fs::read(&path).ok()?) != key {
                    return None;
                }
            } else {
                let mut dest = fs::File::create_new(&path).ok()?;
                out.files.push(path.clone());
                dest.write_all(&png).ok()?;
                dest.sync_all().ok()?;
            }
            let name = path.to_str()?.to_string();
            let (w, h) = lunet_platform::image::dimensions(&name).ok()?;
            if u64::from(w) * u64::from(h) > 64 * 1024 * 1024 || w.max(h) > 65536 {
                return None;
            }
            lunet_platform::image::load(&name, 32).ok()?;
            picture = Some(Picture { w, h, bytes: len, shot: row["shot"].as_bool()? });
            StashKind::Image(name)
        };
        if fields.clipboard {
            out.items.push(StashItem { id: index as u64, at, pinned, kind, picture });
        }
    }
    if file.stream_position().ok()? != meta.len() {
        return None;
    }
    Some(out)
}

impl Bundle {
    pub(super) fn merge_clips(&mut self, st: &Stash) -> Stash {
        let mut updated = st.clone();
        if !self.fields.clipboard {
            return updated;
        }
        // Never evict a local item just because it predates an import.
        for i in self.items.iter().rev() {
            if updated.items.iter().any(|a| a.kind == i.kind) {
                continue;
            }
            let mut candidate = updated.clone();
            candidate.push(i.kind.clone(), i.at, i.picture);
            if candidate.items.len() <= updated.items.len() {
                self.incomplete = true;
                continue;
            }
            candidate.items[0].pinned = i.pinned;
            updated = candidate;
        }
        updated.items.sort_by_key(|i| std::cmp::Reverse(i.at));
        updated
    }
    pub(super) fn commit(&mut self, updated: &Stash) {
        self.files.retain(|p| !updated.items.iter().any(|i| matches!(&i.kind,StashKind::Image(s) if Path::new(s)==p)));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sandbox() -> PathBuf {
        let root = std::env::temp_dir().join(format!("lunet-parts-{}-{:?}", std::process::id(), std::thread::current().id()));
        fs::create_dir(&root).unwrap();
        root
    }
    #[test]
    fn export_contains_only_requested_parts_and_never_codes() {
        let dir = sandbox();
        let mut cfg = Config::default();
        cfg.general.name = "not-exported".into();
        cfg.bar.pins = Some(vec!["only-pins".into()]);
        cfg.search.folder_names = vec!["not-exported".into()];
        cfg.ai.sources = vec!["mock-secret-source-30d8a4".into()];
        let parts = Parts { settings: false, pins: true, folders: false, themes: false, clipboard: true };
        let path = dir.join("portable.lunet");
        let mut st = Stash::default();
        st.push(StashKind::Code { code: "556677".into(), from: "dummy".into() }, 1, None);
        st.items[0].pinned = true;
        st.push(StashKind::Text("take me".into()), 2, None);
        write_bundle(&path, &cfg, parts, Some(&st), &dir).unwrap();
        let raw = fs::read(&path).unwrap();
        let txt = String::from_utf8_lossy(&raw);
        for s in ["not-exported", "556677", "mock-secret-source-30d8a4"] {
            assert!(!txt.contains(s));
        }
        assert!(txt.contains("take me") && txt.contains("only-pins"));
        let mut loaded = read_bundle(&path, parts, &dir).unwrap();
        assert_eq!(loaded.merge_clips(&Stash::default()).items.len(), 1);
        assert_eq!(loaded.merge_clips(&st).items.len(), st.items.len());
        let mut settings = Config::default();
        settings.general.name = "local".into();
        let c = select(&loaded.settings, &settings, loaded.fields);
        assert_eq!(c.general.name, "local");
        assert_eq!(c.bar.pins, cfg.bar.pins);
        let mut no = parts;
        no.clipboard = false;
        assert_eq!(read_bundle(&path, no, &dir).unwrap().items.len(), 0);
        fs::write(&path, &raw[..raw.len() - 1]).unwrap();
        assert!(read_bundle(&path, parts, &dir).is_none());
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn png_is_recreated_inside_stash_and_removed_if_import_fails() {
        use lunet_platform::image::{save_png, Pixels};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let dir = sandbox();
        fs::create_dir(dir.join("stash")).unwrap();
        let original = dir.join("stash").join("source.png");
        save_png(&original, &Pixels { w: 5, h: 4, bgra: vec![133; 80] }).unwrap();
        let mut st = Stash::default();
        st.push(StashKind::Image(original.to_str().unwrap().into()), 100, Some(Picture { shot: true, ..Picture::default() }));
        let parts = Parts { clipboard: true, ..Parts::default() };
        let path = dir.join("backup.lunet");
        write_bundle(&path, &Config::default(), parts, Some(&st), &dir).unwrap();
        let loaded = read_bundle(&path, parts, &dir).unwrap();
        assert_eq!(loaded.files.len(), 1);
        let copy = loaded.files[0].clone();
        assert_eq!(fs::read(&original).unwrap(), fs::read(&copy).unwrap());
        assert_eq!(loaded.items[0].picture.unwrap().w, 5);
        drop(loaded);
        assert!(!copy.exists() && original.exists());
        let mut raw = fs::read(&path).unwrap();
        *raw.last_mut().unwrap() ^= 1;
        fs::write(&path, &raw).unwrap();
        assert!(read_bundle(&path, parts, &dir).is_none());
        fs::remove_file(path).unwrap();
        fs::remove_file(original).unwrap();
        fs::remove_dir(dir.join("stash")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
