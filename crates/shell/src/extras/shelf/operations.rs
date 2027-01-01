use super::*;
use lunet_platform::{
    clipboard::{self, Clip},
    util,
};
use std::{fs, io, path::PathBuf};
use windows::{
    core::{HSTRING, PCWSTR},
    Win32::{System::Com::*, UI::Shell::*},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Op {
    Preview,
    Paste,
    CopyText,
    Copy,
    Move,
    Link,
    Zip,
}
impl App {
    pub fn shelf_op(&mut self, op: Op, key: Option<String>) {
        if !self.st.can_shelve() || self.run.hands_off {
            return;
        }
        self.close_menu();
        match op {
            Op::Paste if self.st.shelf_on(PASTE) => {
                if let Some(clip) = clipboard::read(self.link_host()) {
                    self.shelf_clip(clip);
                }
            }
            Op::CopyText => {
                if let Some(t) = key.as_deref().and_then(|k| k.strip_prefix('\0')) {
                    clipboard::write(self.link_host(), &Clip::Text(t.into()));
                }
            }
            Op::Preview if self.st.shelf_on(PREVIEW) => {
                let s = &mut self.st.extra.more.shelf;
                if s.preview.take().is_none() {
                    s.preview = key.or_else(|| s.current().map(str::to_owned));
                }
                self.dirty |= topic::VIEW;
            }
            Op::Copy | Op::Move | Op::Link | Op::Zip if self.st.shelf_on(if op == Op::Zip { ZIP } else { OPS }) => {
                let paths = self.st.extra.more.shelf.payload(key.as_deref());
                if paths.is_empty() || paths.iter().any(|p| p.starts_with('\0')) {
                    self.say(tr("File shelf"), tr("Local files only"));
                    return;
                }
                let host = self.link_host();
                util::picker_thread("shelf-files", move || {
                    let result = run(op, &paths);
                    unsafe {
                        use windows::Win32::{
                            Foundation::{LPARAM, WPARAM},
                            UI::WindowsAndMessaging::PostMessageW,
                        };
                        let _ = PostMessageW(Some(util::hwnd(host)), crate::win::SHELF_RESULT, WPARAM(result.is_err() as usize), LPARAM(0));
                    }
                });
            }
            _ => (),
        }
    }
    pub fn shelf_clip(&mut self, c: Clip) {
        if !self.st.can_shelve() {
            return;
        }
        match c {
            Clip::Files(paths) => self.shelve(paths),
            Clip::Text(text) => self.shelve_text(text),
            clip => {
                let pic = match clip {
                    Clip::Image(p) => Some(p),
                    Clip::Png(b) => lunet_platform::image::decode(&b, 8192).ok(),
                    _ => None,
                };
                let path = pic.and_then(|p| {
                    let dir = util::data_dir().join("ShelfImages");
                    fs::create_dir_all(&dir).ok()?;
                    let id = unsafe { CoCreateGuid().ok()? };
                    let path = dir.join(format!("{id:?}.png"));
                    lunet_platform::image::save_png(&path, &p).ok()?;
                    Some(path.to_string_lossy().into_owned())
                });
                if let Some(p) = path {
                    self.st.extra.more.captured.push(p.clone());
                    self.shelve(vec![p]);
                } else {
                    self.say(tr("File shelf"), tr("Error"));
                }
            }
        }
    }
    pub fn clean_shelf_images(&mut self) {
        let keep = self.st.shelf_on(STORE);
        let s = &self.st.extra.more.shelf;
        for path in self.st.extra.more.captured.drain(..) {
            if !keep || !std::iter::once(s).chain(&s.others).any(|a| a.entries.iter().any(|e| e.path == path)) {
                let _ = fs::remove_file(path);
            }
        }
    }
}
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn run(op: Op, paths: &[String]) -> Result<()> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        d.SetOptions(d.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR)?;
        d.SetTitle(&HSTRING::from(tr(match op {
            Op::Move => "Move to folder",
            Op::Copy => "Copy to folder",
            Op::Zip => OPTIONS[ZIP],
            _ => "Create shortcut",
        })))?;
        if d.Show(None).is_err() {
            return Ok(());
        }
        let folder = d.GetResult()?;
        let dest = PathBuf::from(util::take(folder.GetDisplayName(SIGDN_FILESYSPATH)?));
        if op == Op::Zip {
            let file = archive(&dest, paths)?;
            util::reveal(&file.to_string_lossy());
        } else if op == Op::Link {
            for p in paths {
                let to = dest.join(format!("{}.lnk", title(p)));
                if to.try_exists()? {
                    return Err("exists".into());
                }
                lunet_platform::apps::write_link(&to, p, "", "")?;
            }
        } else {
            let job: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
            job.SetOperationFlags(FOF_ALLOWUNDO)?;
            for p in paths {
                let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(p.as_str()), None)?;
                if op == Op::Copy {
                    job.CopyItem(&item, &folder, PCWSTR::null(), None)?;
                } else {
                    job.MoveItem(&item, &folder, PCWSTR::null(), None)?;
                }
            }
            job.PerformOperations()?;
        }
    }
    Ok(())
}
fn archive(dest: &Path, files: &[String]) -> Result<PathBuf> {
    let out = (1..=9999).map(|i| dest.join(if i == 1 { "Lunet.zip".into() } else { format!("Lunet ({i}).zip") })).find(|p| !p.exists()).ok_or("name")?;
    let file = fs::File::create_new(&out)?;
    let result = (|| -> Result<()> {
        let mut zip = zip::ZipWriter::new(file);
        let mut pending = Vec::new();
        let mut names = std::collections::HashSet::new();
        for p in files {
            let mut name = title(p).to_owned();
            let mut i = 1;
            while !names.insert(name.to_lowercase()) {
                i += 1;
                name = format!("{i}-{}", title(p));
            }
            pending.push((PathBuf::from(p), name));
        }
        let dest = dest.canonicalize()?;
        while let Some((path, name)) = pending.pop() {
            use std::os::windows::fs::MetadataExt;
            let meta = fs::symlink_metadata(&path)?;
            if meta.file_attributes() & 0x400 != 0 || name.contains(['\\', ':']) || name.split('/').any(|s| matches!(s, ".." | "." | "")) {
                return Err("unsupported entry".into());
            }
            let opts = zip::write::SimpleFileOptions::default().large_file(meta.len() >= u32::MAX as u64);
            if meta.is_dir() {
                if dest.starts_with(path.canonicalize()?) {
                    return Err("destination inside source".into());
                }
                zip.add_directory(format!("{name}/"), opts)?;
                for child in fs::read_dir(path)? {
                    let child = child?;
                    pending.push((child.path(), format!("{name}/{}", child.file_name().to_str().ok_or("name")?)));
                }
            } else {
                zip.start_file(name, opts)?;
                io::copy(&mut fs::File::open(path)?, &mut zip)?;
            }
        }
        zip.finish()?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&out);
    }
    result.map(|_| out)
}
#[test]
fn zip_round_trip() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("lunet-zip-{:?}", unsafe { CoCreateGuid()? }));
    fs::create_dir(&dir)?;
    let p = dir.join("тест.txt");
    fs::write(&p, "sample")?;
    let out = archive(&dir, &[p.to_string_lossy().into_owned()])?;
    let mut z = zip::ZipArchive::new(fs::File::open(&out)?)?;
    assert_eq!(io::read_to_string(z.by_name("тест.txt")?)?, "sample");
    drop(z);
    fs::remove_file(p)?;
    fs::remove_file(out)?;
    fs::remove_dir(dir)?;
    Ok(())
}
