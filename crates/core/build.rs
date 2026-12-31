use flate2::{write::ZlibEncoder, Compression};
use std::{env, fs, io::Write, path::PathBuf};

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=src/lang");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for file in fs::read_dir("src/lang")? {
        let path = file?.path();
        if path.extension().is_none_or(|ext| ext != "txt") { continue; }
        let text = fs::read_to_string(&path)?;
        let name = out.join(path.file_stem().unwrap());
        // Readable without inflating any dictionary during startup/language detection.
        let split = text.split_inclusive('\n').take_while(|line| line.starts_with('@')).map(str::len).sum();
        let (head, body) = text.split_at(split);
        fs::write(name.with_extension("head"), head)?;
        let mut writer = ZlibEncoder::new(Vec::new(), Compression::best());
        writer.write_all(body.as_bytes())?;
        fs::write(name.with_extension("z"), writer.finish()?)?;
    }
    Ok(())
}
