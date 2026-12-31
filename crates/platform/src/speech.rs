//! On-demand offline transcription. Only Download may open a network connection.
//! Capture is started by a separate explicit command and audio never goes to disk.
use crate::{util, web, Post};
use lunet_core::config::SpeechLanguage;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU8, Ordering::Relaxed},
    Arc,
};
use std::time::{Duration, Instant};
use std::{fs, thread};
use tinyasr::{Files, Models, Transcription};
use windows::Win32::System::Com::*;

mod audio;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issue {
    Download,
    Model,
    Write,
    Microphone,
    Format,
    Empty,
    Limit,
    Busy,
    Cancelled,
}
type Outcome<T> = Result<T, Issue>;
pub const MAX_RECORD_SECS: u32 = 180;
const MAX_FILE_SECS: usize = 7200;
const RATE: usize = 16_000;
const REV: &str = "c2e03f26442ab2e4b9e14c3919a85eede2f86d84";
#[derive(Clone,Copy)]
struct Asset {
    file: &'static str,
    bytes: usize,
    digest: &'static str,
    limit: usize,
}
const ASSETS: [Asset; 3] = [
    Asset { file: "en-ru-uk.tzf.gz", bytes: 33_400_935, digest: "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53", limit: 112 << 20 },
    Asset { file: "silero_vad.onnx.gz", bytes: 1_936_861, digest: "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13", limit: 5 << 20 },
    Asset { file: "tinypar.tpar.gz", bytes: 714_848, digest: "e8b35212b43fd673de7fd86ced813fe44a2b126132a52b1c394d227e04917f4c", limit: 4 << 20 },
];

#[derive(Debug)]
pub enum Command {
    Download(SpeechLanguage),
    Remove(SpeechLanguage),
    Record(SpeechLanguage),
    File(SpeechLanguage, PathBuf),
}
#[derive(Clone, Debug)]
pub enum Event {
    Downloading(u8),
    Installed,
    Removed,
    Recording(u32, u8),
    Live(String),
    Processing(u32),
    Text(String),
    Failure(Issue),
}

/// Cancelling also invalidates any pending result. A graceful stop keeps speech
/// already recorded. Neither path keeps a handle to the capture device alive.
pub struct Job(Arc<AtomicU8>);
const RUN: u8 = 0;
const STOP: u8 = 1;
const CANCEL: u8 = 2;
impl Job {
    pub fn stop(&self) {
        let _ = self.0.compare_exchange(RUN, STOP, Relaxed, Relaxed);
    }
    pub fn cancel(&self) {
        self.0.store(CANCEL, Relaxed);
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn models_path() -> PathBuf {
    util::data_dir().join("TinyASR").join(&REV[..12])
}

fn assets(lang: SpeechLanguage) -> [Asset;3] {
    let mut all = ASSETS;
    all[0] = match lang.code() {
        "am" => Asset { file: "am.tzf.gz", bytes: 36730123, digest: "51a75b6df8bdc1b1d220015c5a9849499dfe63b8e1c59b7e9d4fa5777f6bb827", limit: 112 << 20 },
        "ar" => Asset { file: "ar.tzf.gz", bytes: 31288207, digest: "5fe1ead077de58c3ad899b9ca8f25bf64797872ca8f8a380d41a8ed927e8cbb4", limit: 112 << 20 },
        "be" => Asset { file: "be.tzf.gz", bytes: 36771925, digest: "550c75a2e67f7d9a8f9a294a30d174ea3d4e6823035ce7905581f034c406f744", limit: 112 << 20 },
        "bs" | "bg" | "hr" | "mk" | "sr" | "sl" => Asset { file: "bg-sr-hr-bs-sl-mk.tzf.gz", bytes: 36792926, digest: "633afa5ce0d5f8395bf340c40d74135e8c688e9039d7a29b2f3793ceb1fe55a9", limit: 112 << 20 },
        "bn" => Asset { file: "bn.tzf.gz", bytes: 35834382, digest: "acf676cdf33b97072f83224a5af7af105f1a4d86d7e448b6a4afc5d387cba791", limit: 112 << 20 },
        "el" => Asset { file: "el.tzf.gz", bytes: 35845004, digest: "d3f8672c1908d2bcc34c92ee33b32ea89deea0c0e94559b923d5b4a7f3cc2361", limit: 112 << 20 },
        "it" | "pt" | "es" => Asset { file: "en-es-it-pt.tzf.gz", bytes: 32201841, digest: "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20", limit: 112 << 20 },
        "km" => Asset { file: "en-km.tzf.gz", bytes: 30127841, digest: "3c967ecf85208ef859f8610084df306b844f01a82f072aeda1413f960774d590", limit: 112 << 20 },
        "fa" => Asset { file: "fa.tzf.gz", bytes: 35815700, digest: "aaec798b1752cac92070a21f76ade1eb5773d118990345006f92891978a81514", limit: 112 << 20 },
        "fr" | "de" => Asset { file: "fr-de.tzf.gz", bytes: 32274593, digest: "bad824503ae2250abab9004e36e863746e540209e01200a2294314e185a6b226", limit: 112 << 20 },
        "as" | "gu" | "or" | "pa" | "si" => Asset { file: "gu-bn-pa-si-or-as.tzf.gz", bytes: 38290793, digest: "5199fb8981ed019731d7baa1b078043607814b9c10ee76f0ef741a4583d9c83d", limit: 112 << 20 },
        "he" => Asset { file: "he.tzf.gz", bytes: 37799563, digest: "dcda824d137c690816796803af6dfccaab82beb3a1d9387e446803b12aa2d365", limit: 112 << 20 },
        "hi" | "mr" | "ur" => Asset { file: "hi-mr-ur.tzf.gz", bytes: 31845599, digest: "5f537351717b1770462a9d5b5c073e02a8f861b7610afcf517f7b7127cff3840", limit: 112 << 20 },
        "et" | "fi" | "hu" => Asset { file: "hu-fi-et.tzf.gz", bytes: 37774766, digest: "1a9748a89206e1dd0d34111d36e9c26e6ce81118da9258287601adcaaebca353", limit: 112 << 20 },
        "id" | "ms" => Asset { file: "id-ms.tzf.gz", bytes: 31307751, digest: "6182c427226c7ac59e92690fb86cde8414eba8ecb41af1d048bfb19d0e552756", limit: 112 << 20 },
        "ja" => Asset { file: "ja.tzf.gz", bytes: 38764152, digest: "a45ae9ceefd835f445129186d305162ee40a2c7603b2c8bd762e4a51cbb303d7", limit: 112 << 20 },
        "hy" | "ka" => Asset { file: "ka-hy.tzf.gz", bytes: 36813389, digest: "28977ea8f4dae34968e1bc8f717dc8c34773fdbad97e5991c4fa369e22e5d73b", limit: 112 << 20 },
        "kk" | "ky" => Asset { file: "kk-ky.tzf.gz", bytes: 37766871, digest: "8cebf29c2f128fbbeed46a93681f47303dc80d0418a723671ba56fe2c2da1f06", limit: 112 << 20 },
        "ko" => Asset { file: "ko.tzf.gz", bytes: 37771646, digest: "90628502ceb88b0d06f7d47a0d01f2a2c5be7ff5df940050c8a58837396a24f0", limit: 112 << 20 },
        "ku" => Asset { file: "ku.tzf.gz", bytes: 36787172, digest: "9036cad19914bbdef6e57e75632c397bfea8a38fa2c247ac07098deb73e4b04a", limit: 112 << 20 },
        "lv" | "lt" => Asset { file: "lt-lv.tzf.gz", bytes: 36807639, digest: "908d833e27a77289c20ff114b9567e45836d33eb7b79af037df649906b7d6991", limit: 112 << 20 },
        "mn" => Asset { file: "mn.tzf.gz", bytes: 36715471, digest: "4ad0c074a4996f2e7de27a96504b5967fb53dc218b1c701c7c7b34d87f50f295", limit: 112 << 20 },
        "my" => Asset { file: "my.tzf.gz", bytes: 35838550, digest: "d0deec7b8c745e5f66424c3b98e745d300b0c5f881372a040216dfcbdffda7ce", limit: 112 << 20 },
        "af" | "da" | "nl" | "is" | "no" | "sv" => Asset { file: "nl-sv-no-da-is-af.tzf.gz", bytes: 38278216, digest: "f3953e13b986071c11fc333ae6d9ca973fc0a67e9364fb5203e4ac7082e8d234", limit: 112 << 20 },
        "cs" | "pl" | "sk" => Asset { file: "pl-cs-sk.tzf.gz", bytes: 31813790, digest: "571550b959e5214de3d8426db75cf108eda63bb532795200c32f0838fbb91849", limit: 112 << 20 },
        "sq" | "ro" => Asset { file: "ro-sq.tzf.gz", bytes: 36809390, digest: "3ded1e7a2330cf38ebabbf1521d90f91ab6f3c32fbf01be009910fc190546d91", limit: 112 << 20 },
        "kn" | "ml" | "ta" | "te" => Asset { file: "ta-te-kn-ml.tzf.gz", bytes: 38749394, digest: "650a602c38c3472f0edc7aed79419fa059dc1b8887dc2e49e2333503add04853", limit: 112 << 20 },
        "tg" => Asset { file: "tg.tzf.gz", bytes: 36742404, digest: "33eaf337b15c98673606e8865be06aa5847c329aed16fd623ac80cdf46592785", limit: 112 << 20 },
        "lo" | "th" => Asset { file: "th-lo.tzf.gz", bytes: 36804890, digest: "eb8454822468b5d6b84846cd51ad92b1714278d435cefb818f8b43de68916e5c", limit: 112 << 20 },
        "tk" => Asset { file: "tk.tzf.gz", bytes: 36778359, digest: "17c8a03f92f6a80f3d20536fea81b685b8fe801f7b2226c767cf0f27fb27c967", limit: 112 << 20 },
        "az" | "tr" => Asset { file: "tr-az.tzf.gz", bytes: 31313514, digest: "84120b4649fa4d0d44888ef149d03cac9e4cdfd895d3dd17739f07cc63c85f67", limit: 112 << 20 },
        "ba" | "tt" => Asset { file: "tt-ba.tzf.gz", bytes: 37754690, digest: "ef115fb5378a2dfed47504c39383fb64a57561fdc417044e1732a2959b7feb7c", limit: 112 << 20 },
        "uz" => Asset { file: "uz.tzf.gz", bytes: 34192850, digest: "525696fb30a35ca5adb5615faec55553f451b9c2aa5401b33fa15bec2ae833b6", limit: 112 << 20 },
        "vi" => Asset { file: "vi.tzf.gz", bytes: 36794081, digest: "3181dd5e2382c447fb09e204b90dd43f5cf93d44dab32ee20bb2b162cee139bb", limit: 112 << 20 },
        "yue" => Asset { file: "yue.tzf.gz", bytes: 39728127, digest: "8e7cce5aed5c546930259bb7f0eb5073b72194c2a403775b5b30e00c32fec29e", limit: 112 << 20 },
        "zh" => Asset { file: "zh.tzf.gz", bytes: 37248441, digest: "5c381dab6ed388ac485c957835e3fe0d67edaebf00c98163b0666dabab478eea", limit: 112 << 20 },
        "uk" | "en" => ASSETS[0],
        _ => unreachable!(),
    };
    all
}
pub fn size_mb(lang: SpeechLanguage) -> f32 {
    assets(lang).iter().map(|a|a.bytes).sum::<usize>() as f32 / 1048576.
}
#[test]
fn language_catalog() {
    for &lang in SpeechLanguage::ALL {
        let a = assets(lang);
        assert!(a[0].file.split('.').next().unwrap().split('-').any(|k|k==lang.code()));
        assert_eq!(a[0].digest.len(),64);
    }
}
pub fn ready(lang: SpeechLanguage) -> bool {
    let path = models_path();
    assets(lang).iter().all(|a| fs::symlink_metadata(path.join(a.file)).is_ok_and(|m| m.is_file() && m.len() == a.bytes as u64))
}

fn check(flag: &AtomicU8) -> Outcome<()> {
    if flag.load(Relaxed) == CANCEL {
        Err(Issue::Cancelled)
    } else {
        Ok(())
    }
}

pub fn start(command: Command, post: Post<Event>) -> Outcome<Job> {
    let job = Job(Arc::new(AtomicU8::new(RUN)));
    let flag = job.0.clone();
    thread::Builder::new()
        .name("tinyasr".into())
        .stack_size(8 << 20)
        .spawn(move || {
            let _cpu = crate::metrics::workers::register("speech");
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() };
            let result = if com.is_err() {
                Err(Issue::Busy)
            } else {
                let result = perform(command, &models_path(), &flag, &post);
                unsafe {
                    CoUninitialize();
                }
                result
            };
            if flag.load(Relaxed) == CANCEL {
                post(Event::Failure(Issue::Cancelled));
            } else {
                post(result.unwrap_or_else(Event::Failure));
            }
        })
        .map_err(|_| Issue::Busy)?;
    Ok(job)
}

fn perform(task: Command, dir: &Path, flag: &AtomicU8, post: &Post<Event>) -> Outcome<Event> {
    check(flag)?;
    match task {
        Command::Download(lang) => {
            install(dir, flag, post,lang)?;
            Ok(Event::Installed)
        }
        Command::Remove(lang) => {
            let selected=assets(lang);
            let shared=SpeechLanguage::ALL.iter().any(|&l| {let other=assets(l)[0];other.file!=selected[0].file && dir.join(other.file).exists()});
            for a in &selected[..if shared {1}else{3}] {
                match fs::remove_file(dir.join(a.file)) {
                    Ok(_) => (),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                    Err(_) => return Err(Issue::Write),
                }
            }
            let _ = fs::remove_dir(dir);
            Ok(Event::Removed)
        }
        Command::Record(lang) => {
            let model=models(dir,flag,lang)?;
            let code=lang.code();
            let mut session=tinyasr::Session::new(&model,code,Default::default()).map_err(|_|Issue::Model)?;
            let (tx,rx)=std::sync::mpsc::channel();
            let mut text=String::new();
            let mut partial=String::new();
            let mut apply=|events:Vec<tinyasr::Event>| {
                for e in events {
                    use tinyasr::Event::*;
                    let (dst,words)=match e {
                        Commit(v)=>{partial.clear();(&mut text,v)},
                        Replace(v)=>{partial.clear();text.clear();(&mut text,v)},
                        Partial{mut open,tail}=>{partial.clear();open.extend(tail);(&mut partial,open)},
                        Eou{..}=>continue,
                    };
                    for w in words {
                        if !w.join && !dst.is_empty() && !w.text.starts_with(char::is_whitespace){dst.push(' ')}
                        dst.push_str(&w.text);
                    }
                }
                post(Event::Live(format!("{text} {partial}").chars().rev().take(85).collect::<Vec<_>>().into_iter().rev().collect()));
            };
            std::thread::scope(|scope| -> Outcome<()> {
                let reader=scope.spawn(move || {
                    unsafe {CoInitializeEx(None,COINIT_MULTITHREADED).ok().map_err(|_|Issue::Busy)?;}
                    let result=audio::record(flag,post,tx);
                    unsafe {CoUninitialize();}
                    result
                });
                for pcm in rx {check(flag)?;let events=session.push(&pcm);if !events.is_empty(){apply(events)}}
                reader.join().map_err(|_|Issue::Microphone)??;
                Ok(())
            })?;
            check(flag)?;
            apply(session.finish());
            if text.trim().is_empty(){Err(Issue::Empty)}else{Ok(Event::Text(text))}
        }
        Command::File(lang, path) => {
            post(Event::Processing(0));
            let model = models(dir, flag,lang)?;
            let mut words = Words::new(&model, lang, flag, post)?;
            audio::file(&path, |part| words.feed(part))?;
            words.finish()
        }
    }
}
fn authentic(asset: &Asset, b: &[u8]) -> bool {
    b.len() == asset.bytes && util::sha256(b) == asset.digest
}
fn verified(dir: &Path, a: &Asset) -> Outcome<Vec<u8>> {
    let path = dir.join(a.file);
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == a.bytes as u64) {
        return Err(Issue::Model);
    }
    let mut bytes = Vec::with_capacity(a.bytes);
    fs::File::open(path).and_then(|f| f.take(a.bytes as u64 + 1).read_to_end(&mut bytes)).map_err(|_| Issue::Model)?;
    if !authentic(a, &bytes) {
        return Err(Issue::Model);
    }
    Ok(bytes)
}

fn install(dir: &Path, flag: &AtomicU8, post: &Post<Event>, lang:SpeechLanguage) -> Outcome<()> {
    let selected=assets(lang);
    let total: usize = selected.iter().map(|a| a.bytes).sum();
    let mut done = 0usize;
    let mut percent = 0;
    fs::create_dir_all(dir).map_err(|_| Issue::Write)?;
    for a in &selected {
        check(flag)?;
        if verified(dir, a).is_err() {
            let url = format!("https://raw.githubusercontent.com/dkaraush/tinyasr/{REV}/models/{}", a.file);
            let b = web::fetch_while(
                &url,
                a.bytes,
                |n| {
                    let p = (((done + n) * 100 / total).min(99)) as u8;
                    if p > percent && flag.load(Relaxed) == RUN {
                        percent = p;
                        post(Event::Downloading(p));
                    }
                },
                || flag.load(Relaxed) == RUN,
            )
            .map_err(|_| if flag.load(Relaxed) == CANCEL { Issue::Cancelled } else { Issue::Download })?;
            check(flag)?;
            if !authentic(a, &b) {
                return Err(Issue::Download);
            }
            let tmp = dir.join(format!("{}.{}.part", a.file, std::process::id()));
            let mut f = fs::File::create_new(&tmp).map_err(|_| Issue::Write)?;
            let wrote = f.write_all(&b).and_then(|_| f.sync_all());
            drop(f);
            if flag.load(Relaxed) == CANCEL {
                let _ = fs::remove_file(tmp);
                return Err(Issue::Cancelled);
            }
            if wrote.and_then(|_| fs::rename(&tmp, dir.join(a.file))).is_err() {
                let _ = fs::remove_file(tmp);
                return Err(Issue::Write);
            }
        }
        done += a.bytes;
    }
    Ok(())
}

fn unpack(dir: &Path, a: &Asset) -> Outcome<Vec<u8>> {
    let bytes = verified(dir, a)?;
    let mut out = Vec::with_capacity(a.bytes + a.bytes / 2);
    flate2::read::GzDecoder::new(bytes.as_slice()).take(a.limit as u64 + 1).read_to_end(&mut out).map_err(|_| Issue::Model)?;
    if out.len() > a.limit || out.is_empty() {
        return Err(Issue::Model);
    }
    Ok(out)
}
fn models(dir: &Path, flag: &AtomicU8, lang:SpeechLanguage) -> Outcome<Models> {
    let mut models = Models::load(Files { asr: &unpack(dir, &assets(lang)[0])?, vad: &unpack(dir, &ASSETS[1])? }).map_err(|_| Issue::Model)?;
    check(flag)?;
    models.set_para(Some(&unpack(dir, &ASSETS[2])?)).map_err(|_| Issue::Model)?;
    models.set_threads(thread::available_parallelism().map_or(1, usize::from).clamp(1, 4));
    Ok(models)
}

struct Words<'a> {
    stream: Transcription<'a>,
    flag: &'a AtomicU8,
    post: &'a Post<Event>,
    seen: usize,
    text: String,
    update: Instant,
}
impl<'a> Words<'a> {
    fn new(model: &'a Models, lang: SpeechLanguage, flag: &'a AtomicU8, post: &'a Post<Event>) -> Outcome<Self> {
        let code = lang.code();
        let stream = Transcription::new(model, code, 3).map_err(|_| Issue::Model)?;
        Ok(Self { stream, flag, post, seen: 0, text: String::new(), update: Instant::now() })
    }
    fn feed(&mut self, pcm: &[f32]) -> Outcome<()> {
        check(self.flag)?;
        self.seen += pcm.len();
        if self.seen > RATE * MAX_FILE_SECS {
            return Err(Issue::Limit);
        }
        self.stream.push(pcm);
        self.collect()
    }
    fn collect(&mut self) -> Outcome<()> {
        for words in self.stream.by_ref() {
            check(self.flag)?;
            for word in words {
                if !word.join && !self.text.is_empty() && !self.text.ends_with(char::is_whitespace) && !word.text.starts_with(char::is_whitespace) {
                    self.text.push(' ');
                }
                self.text.push_str(&word.text);
            }
            if self.text.len() > 2 * 1024 * 1024 {
                return Err(Issue::Limit);
            }
        }
        if self.update.elapsed() > Duration::from_millis(350) {
            (self.post)(Event::Processing((self.seen / RATE) as u32));
            self.update = Instant::now();
        }
        Ok(())
    }
    fn finish(mut self) -> Outcome<Event> {
        check(self.flag)?;
        if self.seen < RATE / 5 {
            return Err(Issue::Empty);
        }
        self.stream.finish();
        self.collect()?;
        let text = self.text.trim();
        if text.is_empty() {
            Err(Issue::Empty)
        } else {
            Ok(Event::Text(text.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_wins_over_stop_and_never_downloads() {
        let job = Job(Arc::new(AtomicU8::new(RUN)));
        job.cancel();
        job.stop();
        let post: Post<Event> = Arc::new(|_| panic!("cancelled"));
        assert!(matches!(perform(Command::Download(SpeechLanguage::English), Path::new(""), &job.0, &post), Err(Issue::Cancelled)));
        assert!(matches!(perform(Command::Record(SpeechLanguage::English), Path::new(""), &job.0, &post), Err(Issue::Cancelled)));
        assert!(!authentic(&ASSETS[0], b"not a model"));
    }
    #[test]
    fn removing_one_pack_keeps_shared_models() {
        let dir=std::env::temp_dir().join(format!("lunet-shared-{}",std::process::id()));
        fs::create_dir(&dir).unwrap();
        for a in assets(SpeechLanguage::French).into_iter().chain(ASSETS) {
            fs::write(dir.join(a.file),b"test").unwrap();
        }
        let post:Post<Event>=Arc::new(|_|());
        let flag=AtomicU8::new(RUN);
        perform(Command::Remove(SpeechLanguage::French),&dir,&flag,&post).unwrap();
        for a in ASSETS {assert!(dir.join(a.file).is_file())}
        perform(Command::Remove(SpeechLanguage::English),&dir,&flag,&post).unwrap();
        assert!(!dir.exists());
    }
    #[test]
    fn uninstall_preserves_user_files() {
        let dir = std::env::temp_dir().join(format!("lunet-asr-test-{}-{:?}", std::process::id(), thread::current().id()));
        fs::create_dir(&dir).unwrap();
        let extra = dir.join("keep.txt");
        fs::write(&extra, b"data").unwrap();
        fs::write(dir.join(ASSETS[0].file), b"corrupt").unwrap();
        assert_eq!(verified(&dir, &ASSETS[0]), Err(Issue::Model));
        let post: Post<Event> = Arc::new(|_| ());
        assert!(matches!(perform(Command::Remove(SpeechLanguage::English), &dir, &AtomicU8::new(RUN), &post), Ok(Event::Removed)));
        assert_eq!(fs::read(&extra).unwrap(), b"data");
        fs::remove_file(extra).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    /// A developer-supplied local model and an English speech sample. No mic or network.
    #[test]
    #[ignore]
    fn local_audio_round_trip() {
        let dir = PathBuf::from(std::env::var_os("LUNET_TEST_MODELS").unwrap());
        let file = PathBuf::from(std::env::var_os("LUNET_TEST_AUDIO").unwrap());
        let flag = AtomicU8::new(RUN);
        let post: Post<Event> = Arc::new(|_| ());
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        }
        let result = perform(Command::File(SpeechLanguage::English, file), &dir, &flag, &post);
        unsafe {
            CoUninitialize();
        }
        let Event::Text(value) = result.unwrap() else { panic!("missing text") };
        eprintln!("Test transcript: {value}");
        assert!(value.to_lowercase().contains("hello"));
        let model = models(&dir, &flag,SpeechLanguage::English).unwrap();
        let mut silent = Words::new(&model, SpeechLanguage::Ukrainian, &flag, &post).unwrap();
        silent.feed(&vec![0.; RATE * 2]).unwrap();
        assert!(matches!(silent.finish(), Err(Issue::Empty)));
    }
}
