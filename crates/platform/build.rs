use flate2::{write::ZlibEncoder, Compression};
use std::{env, fs, io::Write, path::PathBuf};

// Reversible stereo PCM prediction. Choose the smallest residual stream per sound.
fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=sounds");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for i in 1..=15 {
        let wav = fs::read(format!("sounds/{i:02}.wav"))?;
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(&wav[20..24], &[1, 0, 2, 0]);
        assert_eq!(&wav[34..36], &[16, 0]);
        assert_eq!(wav.len() % 4, 0);
        let mut samples: Vec<_> = wav[44..].as_chunks::<2>().0.iter().map(|v| i16::from_le_bytes(*v)).collect();
        let mut best = Vec::new();
        for order in 1..=3 {
            for j in (2..samples.len()).rev() {
                samples[j] = samples[j].wrapping_sub(samples[j-2]);
            }
            let zigzag = samples.iter().map(|&s| ((s << 1) ^ (s >> 15)) as u16);
            let mut writer = ZlibEncoder::new(vec![order], Compression::best());
            writer.write_all(&wav[..44])?;
            writer.write_all(&zigzag.clone().map(|v| v as u8).collect::<Vec<_>>())?;
            writer.write_all(&zigzag.map(|v| (v >> 8) as u8).collect::<Vec<_>>())?;
            let packed = writer.finish()?;
            if best.is_empty() || packed.len() < best.len() { best = packed; }
        }
        fs::write(out.join(format!("{i:02}.z")), best)?;
    }
    Ok(())
}
