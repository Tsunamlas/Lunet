//! Local, mixed Ukrainian and English OCR. Recognition has its own short-lived
//! process so the idle shell doesn't hold neural networks or decoded screenshots.
use super::{image, Pixels};
use crate::util;
use flate2::read::ZlibDecoder;
use std::fs;
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use windows::{
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::{Storage::FileSystem::FILE_SHARE_READ, System::Threading::CREATE_NO_WINDOW},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub line: u32,
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub text: String,
}

fn windows_words(path: &str) -> windows::core::Result<Vec<Word>> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let p = image::load(path, OcrEngine::MaxImageDimension()?.clamp(1, 4096))?;
    let writer = DataWriter::new()?;
    writer.WriteBytes(&p.bgra)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, p.w as i32, p.h as i32)?;
    let result = engine.RecognizeAsync(&bitmap)?.join()?;
    let lines = result.Lines()?;
    let mut words = Vec::new();
    for line in 0..lines.Size()? {
        let row = lines.GetAt(line)?.Words()?;
        for i in 0..row.Size()? {
            let word = row.GetAt(i)?;
            let r = word.BoundingRect()?;
            words.push(Word { line, from: [r.X / p.w as f32, r.Y / p.h as f32], to: [(r.X + r.Width) / p.w as f32, (r.Y + r.Height) / p.h as f32], text: word.Text()?.to_string() });
            if words.len() >= 24_000 {
                return Ok(words);
            }
        }
    }
    Ok(words)
}

const PAD: u32 = 14;
const UK: &[u8] = include_bytes!("../../vendor/ocr/ukr.bin");
const EN: &[u8] = include_bytes!("../../vendor/ocr/eng.bin");
const WORKER: &[u8] = include_bytes!("../../vendor/ocr/worker.bin");
const UK_LEN: u32 = 3825102;
const EN_LEN: u32 = 4113088;

fn unpack(data: &[u8], cap: usize) -> Option<Vec<u8>> {
    let mut v = Vec::with_capacity(cap);
    ZlibDecoder::new(data).take(cap as u64 + 1).read_to_end(&mut v).ok()?;
    (v.len() <= cap && !v.is_empty()).then_some(v)
}

// Keep the verified executable open without write or delete sharing until CreateProcess returns.
fn start() -> Option<std::process::Child> {
    let bin = unpack(WORKER, 3_000_000)?;
    let dir = util::data_dir().join("OCR");
    fs::create_dir_all(&dir).ok()?;
    let path = dir.join("Lunet-OCR-5.5.6-1.exe");
    if !path.exists() {
        let mut file = fs::File::create_new(&path).ok()?;
        file.write_all(&bin).ok()?;
        file.sync_all().ok()?;
    }
    let mut pinned = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(&path).ok()?;
    if pinned.metadata().ok()?.len() != bin.len() as u64 {
        return None;
    }
    let mut block = [0u8; 8192];
    for bytes in bin.chunks(block.len()) {
        pinned.read_exact(&mut block[..bytes.len()]).ok()?;
        if &block[..bytes.len()] != bytes {
            return None;
        }
    }
    Command::new(&path).creation_flags(CREATE_NO_WINDOW.0).current_dir(&dir).env_remove("TESSDATA_PREFIX").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()
}

fn prepare(p: &Pixels) -> Option<(u32, u32, Vec<u8>)> {
    let scale = (1..=3).rev().find(|s| p.w.max(p.h) * s + PAD * 2 <= 16_384 && p.w as u64 * p.h as u64 * (*s as u64).pow(2) <= 14_000_000)?;
    let (w, h) = (p.w * scale + 2 * PAD, p.h * scale + 2 * PAD);
    let gray: Vec<u8> = p.bgra.as_chunks::<4>().0.iter().map(|&[b, g, r, a]| (((u32::from(r) * 77 + u32::from(g) * 150 + u32::from(b) * 29) >> 8) as u8).saturating_add(255 - a)).collect();
    let dark = gray.iter().filter(|&&v| v < 128).count() > gray.len() / 2;
    let axis = |len: u32| {
        (0..len * scale)
            .map(|i| {
                let t = ((i as f32 + 0.5) / scale as f32 - 0.5).clamp(0., (len - 1) as f32);
                let base = t as usize;
                (base, (base + 1).min(len as usize - 1), t.fract())
            })
            .collect::<Vec<_>>()
    };
    let mut out = vec![255; w as usize * h as usize];
    let xs = axis(p.w);
    for (y, (j, k, fy)) in axis(p.h).into_iter().enumerate() {
        let row = &mut out[(y + PAD as usize) * w as usize + PAD as usize..];
        for (dst, &(i, l, fx)) in row.iter_mut().zip(&xs) {
            let sample = |r: usize| {
                let pos = r * p.w as usize;
                gray[pos + i] as f32 * (1. - fx) + gray[pos + l] as f32 * fx
            };
            let val = sample(j) * (1. - fy) + sample(k) * fy;
            let shade = if dark { 255. - val } else { val };
            *dst = ((shade - 106.) * 1.45 + 128.).clamp(0., 255.) as u8;
        }
    }
    Some((w, h, out))
}

fn decode(data: &[u8], width: u32, height: u32) -> Option<Vec<Word>> {
    let mut words = vec![];
    for line in std::str::from_utf8(data).ok()?.lines().take(24_000) {
        let mut parts = line.splitn(7, '\t');
        let mut field = || parts.next()?.parse::<u32>().ok();
        let line = field()?;
        let [x, y, r, b] = [field()?, field()?, field()?, field()?];
        let score = field()?;
        let text = parts.next()?.trim();
        if r <= x || b <= y || r > width || b > height || text.is_empty() || score < 20 || !text.chars().any(char::is_alphanumeric) && score < 75 {
            continue;
        }
        let pos = |v: u32, n: u32| (v.saturating_sub(PAD) as f32 / (n - PAD * 2) as f32).min(1.);
        words.push(Word { line, from: [pos(x, width), pos(y, height)], to: [pos(r, width), pos(b, height)], text: text.to_owned() });
    }
    Some(words)
}

fn mixed(path: &str) -> Option<Vec<Word>> {
    let (w, h, pixels) = prepare(&image::load(path, 3600).ok()?)?;
    let mut child = start()?;
    let mut send = || -> Option<()> {
        let mut input = child.stdin.take()?;
        for n in [0x3152434fu32, w, h, UK_LEN, EN_LEN, 11] {
            input.write_all(&n.to_le_bytes()).ok()?;
        }
        for (stream, size) in [(UK, UK_LEN), (EN, EN_LEN)] {
            let len = std::io::copy(&mut ZlibDecoder::new(stream).take(u64::from(size) + 1), &mut input).ok()?;
            if len != u64::from(size) {
                return None;
            }
        }
        input.write_all(&pixels).ok()
    };
    if send().is_none() {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    drop(pixels);
    let result = child.wait_with_output().ok()?;
    if !result.status.success() {
        return None;
    }
    decode(&result.stdout, w, h)
}

pub fn recognize(path: &str, bilingual: bool) -> Option<Vec<Word>> {
    let native = || windows_words(path).ok();
    let local = || mixed(path);
    let (first, fallback) = if bilingual { (local(), &native as &dyn Fn() -> Option<Vec<Word>>) } else { (native(), &local as &dyn Fn() -> Option<Vec<Word>>) };
    if first.as_ref().is_some_and(|v| !v.is_empty()) {
        first
    } else {
        fallback().or(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_bounds_and_low_confidence_noise() {
        let got = decode("12\t14\t14\t64\t34\t94\tМісто\n12\t58\t15\t70\t22\t8\t?\n".as_bytes(), 128, 68).unwrap();
        assert_eq!(got, vec![Word { line: 12, from: [0., 0.], to: [0.5, 0.5], text: "Місто".into() }]);
    }
    #[test]
    #[ignore = "requires a local bilingual screenshot"]
    fn local_recognizer_fixture() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let path = std::env::var("LUNET_TEST_OCR").unwrap();
        let got = mixed(&path).expect("bundled worker did not run");
        let words = got.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
        println!("{words}");
        for required in std::env::var("LUNET_TEST_WORDS").unwrap().split('|') {
            assert!(words.contains(required), "missing {required}");
        }
    }
}
