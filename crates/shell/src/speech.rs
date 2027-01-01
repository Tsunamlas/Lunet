//! TinyASR is independent of the privacy indicator for other apps' microphones.
use crate::app::App;
use crate::jobs::Msg;
use crate::state::{Act, What,Field};
use lunet_core::tools::Feature;
use lunet_core::extras::{Replacement,substitute};
use crate::tools::{action, Action, ResultMsg};
use crate::ui::*;
use crate::views::{deck::Deck, topic};
use lunet_core::{
    config::SpeechLanguage,
    i18n::{percent, tr},
    rect, Rect,
};
use lunet_platform::speech::{self, Command, Event, Issue};
use std::{path::PathBuf, sync::Arc};

#[derive(Default, Debug, Clone, Copy, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Download(u8),
    Record(u32, u8),
    Processing(u32),
    Choosing,
    Removing,
    Confirm,
    Languages(usize),
}
#[derive(Default)]
pub struct Status {
    generation: u64,
    job: Option<speech::Job>,
    ready: bool,
    phase: Phase,
    error: Option<Issue>,
    text: String,
    alternative: Option<String>,
    original:bool,
    editing: Option<usize>,
    live:String,
    copied: bool,
    // Byte offsets of pages reached by the user, starting after the first page.
    trail: Vec<usize>,
}

pub enum Signal {
    Event(Event),
    Corrected(String,String),
    Picked(Option<PathBuf>),
}

#[derive(Clone, Copy)]
pub enum Button {
    Download,
    Confirm,
    Remove,
    Back,
    File,
    Record,
    Stop,
    Cancel,
    Copy,
    Clear,
    Paste,
    Original,
    Learn(usize),
    Choose(usize,usize),
    Done,
    Page(usize),
    Languages(usize),
    Select(SpeechLanguage),
}

fn button(b: Button) -> Act {
    action(Action::Speech(b))
}

impl Status {
    pub fn disable_dictionary(&mut self){
        if let Some(raw)=self.alternative.take().filter(|_|!self.original){self.text=raw}
        self.trail.clear(); self.editing=None; self.original=false; self.copied=false;
    }
    pub fn check(&mut self,lang:SpeechLanguage) {
        if self.phase == Phase::Idle && self.error != Some(Issue::Model) {
            self.ready = speech::ready(lang);
        }
    }
    pub fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.job = None;
        self.phase = Phase::Idle;
        self.text = String::new(); self.live.clear();
        self.alternative=None; self.original=false; self.editing=None;
        self.trail.clear();
        self.copied = false;
        self.error = None;
    }
    pub fn leave(&mut self) {
        if matches!(self.phase, Phase::Record(..) | Phase::Confirm) {
            self.clear();
        }
    }
    pub fn label(&self) -> String {
        match self.phase {
            Phase::Record(t, _) => format!("{} · {}:{:02}", tr("Recording"), t / 60, t % 60),
            Phase::Processing(t) => format!("{} · {}:{:02}", tr("Transcribing"), t / 60, t % 60),
            Phase::Download(p) => format!("{} · {}", tr("Download model"), percent(p)),
            Phase::Choosing => tr("Open file").to_owned(),
            Phase::Removing | Phase::Confirm => tr("Remove model").to_owned(),
            _ if !self.text.is_empty() => tr("Transcript").to_owned(),
            _ => tr("Voice typing").to_owned(),
        }
    }
    pub fn fixture(&mut self, name: &str) {
        self.ready = !matches!(name, "new" | "download");
        self.phase = match name {
            "languages"=> Phase::Languages(0),
            "record" => Phase::Record(18, 72),
            "download" => Phase::Download(46),
            "text" => {
                self.text = tr("Local speech recognition").to_string();
                Phase::Idle
            }
            "confirm" => Phase::Confirm,
            _ => Phase::Idle,
        };
    }
}

impl App {
    pub fn save_replacement(&mut self){
        let lang=self.st.cfg.tools.speech_language.code();
        let from=self.st.draft(Field::WordFrom).trim().to_owned();
        let to=self.st.draft(Field::WordTo).trim().to_owned();
        if from.is_empty()||to.is_empty()||from==to||from.len()>256||to.len()>512||from.chars().chain(to.chars()).any(char::is_control){
            self.say(tr("Voice typing"),tr("That did not work"));return
        }
        let key=from.to_lowercase();
        let entry=Replacement{lang:lang.into(),from,to};
        self.set(|c|{
            let words=&mut c.tools.extras.words;
            words.retain(|w| w.lang!=lang || w.from.to_lowercase()!=key);
            words.insert(0,entry);
        });
        self.st.drafts.remove(&Field::WordFrom);
        self.st.drafts.remove(&Field::WordTo);
        self.set_field(None);
        let s=&mut self.st.extra.speech;
        if s.editing.take().is_some(){
            s.disable_dictionary();
            let text=substitute(&self.st.cfg.tools.extras.words,lang,&s.text);
            if text!=s.text{s.alternative=Some(std::mem::replace(&mut s.text,text));}
        }
    }
    fn speech_begin(&mut self, job: Command) {
        let s = &mut self.st.extra.speech;
        if s.job.is_some() {
            return;
        }
        s.clear();
        s.phase = match job {
            Command::Download(_) => Phase::Download(0),
            Command::Remove(_) => Phase::Removing,
            Command::Record(_) => Phase::Record(0, 0),
            Command::File(..) => Phase::Processing(0),
        };
        let id = s.generation;
        let post = self.link.post(Msg::Tool);
        let lang=self.st.cfg.tools.speech_language.code();
        let rules=if self.st.cfg.on(Feature::Vocabulary){self.st.cfg.tools.extras.words.clone()}else{vec![]};
        match speech::start(job, Arc::new(move |e| {
            let msg=match e {
                Event::Text(raw) if !rules.is_empty() => {
                    let text=substitute(&rules,lang,&raw);
                    if raw==text { Signal::Event(Event::Text(raw)) }else{ Signal::Corrected(raw,text) }
                }
                other=>Signal::Event(other),
            };
            post(ResultMsg::Speech(id,msg))
        })) {
            Ok(j) => s.job = Some(j),
            Err(e) => {
                s.phase = Phase::Idle;
                s.error = Some(e);
            }
        }
    }
    pub fn speech_signal(&mut self, id: u64, signal: Signal) {
        if id != self.st.extra.speech.generation || self.st.private_mode() {
            return;
        }
        let s = &mut self.st.extra.speech;
        let mut changed = true;
        match signal {
            Signal::Corrected(raw,text)=>{
                s.job=None;s.live.clear();s.phase=Phase::Idle;
                if self.st.cfg.on(Feature::Vocabulary){s.text=text;s.alternative=Some(raw)}else{s.text=raw}
            }
            Signal::Picked(path) => {
                if s.phase != Phase::Choosing {
                    return;
                }
                s.phase = Phase::Idle;
                if let Some(p) = path {
                    self.speech_begin(Command::File(self.st.cfg.tools.speech_language, p));
                }
            }
            Signal::Event(Event::Live(t)) => {s.live=t;},
            Signal::Event(Event::Recording(t, peak)) => {
                if !matches!(s.phase, Phase::Record(..)) {
                    return;
                }
                changed = !matches!(s.phase, Phase::Record(before,_) if before==t);
                s.phase = Phase::Record(t, peak);
            }
            Signal::Event(Event::Downloading(p)) => s.phase = Phase::Download(p),
            Signal::Event(Event::Processing(t)) => {
                if s.phase == Phase::Processing(t) {
                    return;
                }
                s.phase = Phase::Processing(t);
            }
            Signal::Event(result) => {
                s.job = None; s.live.clear();
                s.phase = Phase::Idle;
                match result {
                    Event::Text(t) => s.text = t,
                    Event::Failure(Issue::Cancelled) => {}
                    Event::Failure(e) => {
                        s.error = Some(e);
                        if e == Issue::Model {
                            s.ready = false;
                        }
                    }
                    Event::Installed => s.ready = true,
                    Event::Removed => s.ready = false,
                    _ => {}
                }
            }
        }
        self.dirty |= topic::VIEW;
        if changed {
            self.dirty |= topic::SOUND;
        }
    }

    pub fn speech_action(&mut self, b: Button) {
        if self.st.private_mode() || self.panel() != Some(&What::Deck(Deck::Speech)) {
            return;
        }
        let s = &mut self.st.extra.speech;
        if s.job.is_some() && !matches!(b, Button::Stop | Button::Cancel) {
            return;
        }
        match b {
            Button::Original => {
                if let Some(other)=s.alternative.as_mut(){std::mem::swap(&mut s.text,other);s.original=!s.original;s.copied=false;s.trail.clear();}
            }
            Button::Learn(n) if self.st.cfg.on(Feature::Vocabulary)=>{
                if s.editing.is_none(){
                    self.st.drafts.remove(&Field::WordFrom);self.st.drafts.remove(&Field::WordTo);
                }
                s.editing=Some(n);
            }
            Button::Choose(a,b)=>{
                let original=if s.original{&s.text}else{s.alternative.as_ref().unwrap_or(&s.text)};
                if let Some(word)=original.get(a..b).map(str::to_owned) {
                    let prev=self.st.draft(Field::WordFrom);
                    let value=if prev.is_empty(){word}else{format!("{prev} {word}")};
                    self.st.drafts.insert(Field::WordFrom,lunet_core::edit::TextBox::new(&value));
                    self.set_field(Some(Field::WordTo));
                }
            }
            Button::Done=>{s.editing=None; self.set_field(None); }
            Button::Download if !s.ready => self.speech_begin(Command::Download(self.st.cfg.tools.speech_language)),
            Button::Confirm => s.phase = Phase::Confirm,
            Button::Remove if s.phase == Phase::Confirm => self.speech_begin(Command::Remove(self.st.cfg.tools.speech_language)),
            Button::Languages(page) => s.phase=Phase::Languages(page),
            Button::Select(lang) => {
                s.clear();
                s.check(lang);
                self.set(|c| c.tools.speech_language=lang);
            }
            Button::Back => s.phase = Phase::Idle,
            Button::Record if s.ready => self.speech_begin(Command::Record(self.st.cfg.tools.speech_language)),
            Button::File if s.ready && s.phase == Phase::Idle => {
                s.clear();
                s.phase = Phase::Choosing;
                let epoch = s.generation;
                let parent = self.settings_owner();
                let send = self.link.post(Msg::Tool);
                let result = std::thread::Builder::new().name("select recording".into()).spawn(move || {
                    let picked = select_file(parent);
                    send(ResultMsg::Speech(epoch, Signal::Picked(picked)));
                });
                if result.is_err() {
                    self.st.extra.speech.clear();
                    self.st.extra.speech.error = Some(Issue::Busy);
                }
            }
            Button::Stop if matches!(s.phase, Phase::Record(..)) => {
                if let Some(job) = &s.job {
                    job.stop();
                }
                s.phase = Phase::Processing(0);
            }
            Button::Cancel | Button::Clear => s.clear(),
            Button::Copy if !s.text.is_empty() => {
                let value = s.text.clone();
                if self.copy(&value) {
                    self.st.extra.speech.copied = true;
                }
            }
            Button::Paste if !s.text.is_empty() => {
                let value = s.text.clone();
                self.paste_speech(value);
            }
            Button::Page(0) => {
                s.trail.pop();
            }
            Button::Page(start) if start > s.trail.last().copied().unwrap_or(0) && start < s.text.len() && s.text.is_char_boundary(start) => s.trail.push(start),
            _ => {}
        }
        self.dirty |= topic::VIEW | topic::SOUND;
    }
}

fn select_file(parent: isize) -> Option<PathBuf> {
    use windows::core::{w, HSTRING};
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::{Common::COMDLG_FILTERSPEC, *};
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let path = (|| {
            let dialog: IFileDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            dialog.SetTitle(&HSTRING::from(tr("Choose audio or video"))).ok()?;
            dialog.SetOptions(dialog.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST | FOS_DONTADDTORECENT).ok()?;
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("WAV, MP3, M4A, FLAC, MP4, WMA, AAC"), pszSpec: w!("*.wav;*.mp3;*.m4a;*.flac;*.mp4;*.wma;*.aac") }]).ok()?;
            dialog.Show(crate::pick::owner(parent)).ok()?;
            let name = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            Some(PathBuf::from(lunet_platform::util::take(name)))
        })();
        CoUninitialize();
        path
    }
}

fn issue(e: Issue) -> &'static str {
    match e {
        Issue::Cancelled => tr("Cancel"),
        Issue::Download => tr("Download failed. Check the connection and try again."),
        Issue::Write => tr("Cannot write to the model folder."),
        Issue::Model => tr("Model missing or damaged. Download it again."),
        Issue::Microphone => tr("Check your microphone and Windows permissions."),
        Issue::Format => tr("Cannot read this recording. Try a WAV or MP3 file."),
        Issue::Empty => tr("No speech detected. Check the language and try again."),
        Issue::Limit => tr("Choose a recording under two hours."),
        Issue::Busy => tr("Cannot start speech recognition."),
    }
}

pub fn wave(ui: &Ui, r: Rect, s: &Status, scale: f32) {
    let (c, peak) = match s.phase {
        Phase::Record(_, v) => (ui.c.bad, 0.5 + v as f32 * 0.005),
        Phase::Idle if !s.text.is_empty() => (ui.c.good, 1.),
        Phase::Idle => (ui.c.text, 1.),
        _ => (ui.c.accent, 1.),
    };
    // The taskbar button is a caption frame, visually separate from the
    // neighbouring player's equalizer. Its waveform only reacts to recording.
    let frame = r.center(16. * scale, 13. * scale);
    ui.p.stroke(frame, 3. * scale, 1.3 * scale, c);
    for (i, h) in [3.5, 7., 4.5].into_iter().enumerate() {
        let h = h * scale * peak;
        let w = 1.55 * scale;
        ui.p.fill(rect(r.cx() + (i as f32 - 1.) * 3.35 * scale - w * 0.5, r.cy() - h * 0.5, w, h), w * 0.5, c);
    }
}
pub fn height(st: &crate::state::State) -> f32 {
    let s = &st.extra.speech;
    if s.editing.is_some(){return 286.}
    if !s.text.is_empty() {
        252.
    } else if matches!(s.phase, Phase::Languages(_)) {
        308.
    } else if !s.ready {
        206.
    } else {
        176.
    }
}

pub fn draw(ui: &mut Ui) {
    let s = &ui.st.extra.speech;
    let mut r = ui.p.area().inset(17., 15.);
    let mut top = r.cut_top(34.);
    ui.icon_button(top.cut_right(31.), g::CLOSE, tr("Close"), Act::Close);
    if s.ready && s.phase == Phase::Idle && s.text.is_empty() {
        ui.icon_button(top.cut_right(32.), g::DELETE, tr("Remove model"), button(Button::Confirm)).tip = Some(tr("Remove model").into());
    }
    wave(ui, top.cut_left(29.), s, 1.16);
    top.cut_left(4.);
    ui.text("TinyASR", top.cut_left(77.), 16., 600, ui.c.text);
    ui.right(tr("On this PC"), top.inset(6., 0.), 12., 400, ui.c.dim);
    r.cut_top(8.);
    ui.out.body = Some((r, height(ui.st)));
}
pub fn body(ui: &mut Ui) {
    let s = &ui.st.extra.speech;
    let c = ui.c;
    let mut a = ui.p.area().inset(1., 1.);
    let buttons = a.cut_bottom(37.);
    a.cut_bottom(10.);
    if let Some(page)=s.editing{
        let original=if s.original{&s.text}else{s.alternative.as_ref().unwrap_or(&s.text)};
        let parts:Vec<_>=original.split(|c:char|c.is_whitespace()||",.:;!?()".contains(c)).filter(|w|!w.is_empty()).skip(page*9).take(10).collect();
        let mut nav=a.cut_top(30.);
        if parts.len()>9 {ui.icon_button(nav.cut_right(30.),g::RIGHT,tr("Next"),button(Button::Learn(page+1)));}
        if page>0 {ui.icon_button(nav.cut_right(30.),g::LEFT,tr("Previous"),button(Button::Learn(page-1)));}
        ui.text(tr("Personal dictation dictionary"),nav,13.,600,c.text);
        for chunk in parts[..parts.len().min(9)].chunks(3) {
            let cols=a.cut_top(36.).inset(0.,2.).columns(3,6.);
            for (i,&word) in chunk.iter().enumerate(){
                let start=word.as_ptr() as usize - original.as_ptr() as usize;
                ui.button(cols[i],None,word,Kind::Normal,button(Button::Choose(start,start+word.len()))).tip=Some(word.to_string());
            }
        }
        ui.field(a.cut_bottom(38.).inset(0.,2.),Field::WordTo,tr("Replace with"),None,13.);
        ui.field(a.cut_bottom(38.).inset(0.,2.),Field::WordFrom,tr("Recognised phrase"),None,13.);
        let cols=buttons.columns(2,8.);
        ui.button(cols[0],None,tr("Back"),Kind::Normal,button(Button::Done));
        ui.button(cols[1],None,tr("Save"),Kind::Primary,crate::extras::act(crate::extras::Command::SaveWord));
        return
    }
    if let Phase::Languages(page)=s.phase {
        let pages=SpeechLanguage::ALL.chunks(12);
        let total=pages.len();
        for row in pages.skip(page).take(1).flatten().collect::<Vec<_>>().chunks(2) {
            let cols=a.cut_top(42.).inset(0.,2.).columns(2,6.);
            for (i,&&l) in row.iter().enumerate() {
                let active=ui.st.cfg.tools.speech_language==l;
                let label=if l==SpeechLanguage::Ukrainian {"Українська".to_string()}else{format!("{l:?}")};
                ui.button(cols[i],None,&label,if active{Kind::Primary}else{Kind::Normal},button(Button::Select(l)));
            }
        }
        let mut nav=buttons;
        ui.icon_button(nav.cut_left(40.),g::LEFT,tr("Previous"),button(Button::Languages((page+total-1)%total)));
        ui.icon_button(nav.cut_right(40.),g::RIGHT,tr("Next"),button(Button::Languages((page+1)%total)));
        ui.button(nav,None,&format!("{}  ·  {} / {}",tr("Back"),page+1,total),Kind::Normal,button(Button::Back));
        return;
    }
    if s.phase == Phase::Confirm {
        ui.para(tr("Remove speech files from this PC? You can download them again."), a.inset(5., 14.), 14., c.text);
        let cols = buttons.columns(2, 8.);
        ui.button(cols[0], None, tr("Cancel"), Kind::Normal, button(Button::Back));
        ui.button(cols[1], None, tr("Remove model"), Kind::Primary, button(Button::Remove));
        return;
    }
    if s.phase != Phase::Idle {
        ui.card(a);
        let mut q = a.inset(15., 12.);
        let line = q.cut_top(32.);
        ui.center(&s.label(), line, 15., 600, c.text);
        if let Phase::Record(_, level) | Phase::Download(level) = s.phase {
            let mut bar = q.cut_top(16.).inset(0., 5.);
            ui.p.fill(bar, 3., c.track);
            let recording = matches!(s.phase, Phase::Record(..));
            bar.w = (bar.w * level as f32 / 100.).max(6.);
            ui.p.fill(bar, 3., if recording { c.bad } else { c.accent });
            if recording {
                q.cut_top(6.);
                if s.live.is_empty(){ui.para(tr("Up to 3 minutes. Closing this panel cancels recording."), q, 12., c.dim);}else{ui.para(&s.live,q,13.,c.text);}
            } else {
                ui.center("34.4 MiB", q, 12., 400, c.dim);
            }
        } else {
            ui.center(tr("Local speech recognition"), q, 13., 400, c.dim);
        }
        if matches!(s.phase, Phase::Record(..)) {
            let cols = buttons.columns(2, 7.);
            ui.button(cols[0], None, tr("Cancel"), Kind::Normal, button(Button::Cancel));
            ui.button(cols[1], Some(g::STOP), tr("Stop"), Kind::Primary, button(Button::Stop));
        } else if s.phase != Phase::Removing {
            ui.button(buttons, None, tr("Cancel"), Kind::Normal, button(Button::Cancel));
        }
        return;
    }
    if !s.text.is_empty() {
        let mut head = a.cut_top(30.);
        let pos = s.trail.last().copied().unwrap_or(0);
        let rest = &s.text[pos..];
        let (page, advance) = page_slice(rest, |v| ui.p.shared().measure(v, 14., 400, Some((a.w - 26.).max(60.))).1 <= (a.h - 24.).max(30.));
        let next = pos + advance;
        if pos != 0 || next < s.text.len() {
            let forward = head.cut_right(28.);
            if next < s.text.len() {
                ui.icon_button(forward, g::RIGHT, tr("Next"), button(Button::Page(next)));
            }
            ui.center(&(s.trail.len() + 1).to_string(), head.cut_right(42.), 12., 500, c.dim);
            if pos != 0 {
                ui.icon_button(head.cut_right(28.), g::LEFT, tr("Previous"), button(Button::Page(0)));
            }
        }
        if ui.st.on(Feature::Vocabulary){
            ui.icon_button(head.cut_right(32.),g::EDIT,tr("Personal dictation dictionary"),button(Button::Learn(0))).tip=Some(tr("Personal dictation dictionary").into());
            if s.alternative.is_some(){
                let label=if s.original{tr("Apply")}else{tr("Original")};
                ui.button(head.cut_right(90.).inset(3.,1.),None,label,Kind::Normal,button(Button::Original));
            }
        }
        ui.text(tr("Transcript"), head.inset(4., 0.), 13., 600, c.dim);
        ui.card(a);
        ui.para(page, a.inset(13., 10.), 14., c.text);
        let mut actions = buttons;
        ui.icon_button(actions.cut_right(36.), g::DELETE, tr("Clear"), button(Button::Clear)).tip = Some(tr("Clear").into());
        actions.cut_right(6.);
        let cols = actions.columns(2, 8.);
        ui.button(cols[0], Some(if s.copied { g::CHECK } else { g::COPY }), if s.copied { tr("Copied") } else { tr("Copy") }, Kind::Normal, button(Button::Copy));
        ui.button(cols[1], Some(g::PASTE), tr("Paste"), Kind::Primary, button(Button::Paste));
        return;
    }
    let lang=ui.st.cfg.tools.speech_language;
    let index=SpeechLanguage::ALL.iter().position(|x|*x==lang).unwrap_or(0);
    let label=if lang==SpeechLanguage::Ukrainian {"Українська".to_string()}else{format!("{lang:?}")};
    ui.button(a.cut_top(34.),Some(g::RIGHT),&format!("{} · {}",tr("Language"),label),Kind::Normal,button(Button::Languages(index/12)));
    a.cut_top(10.);
    if !s.ready {
        ui.card(a);
        let mut q = a.inset(13., 10.);
        let mut title = q.cut_top(25.);
        ui.right(&format!("{:.1} MiB",speech::size_mb(lang)), title.cut_right(83.), 12., 500, c.dim);
        ui.text(&label, title, 13., 600, c.text);
        q.cut_top(4.);
        if let Some(e) = s.error {
            ui.para(issue(e), q, 13., c.warn);
        } else {
            ui.para(tr("Download once from GitHub. Audio stays on this PC."), q, 13., c.dim);
        }
        ui.button(buttons, Some(g::DOWNLOAD), tr("Download model"), Kind::Primary, button(Button::Download));
        return;
    }
    ui.card(a);
    if let Some(e) = s.error {
        ui.para(issue(e), a.inset(12., 10.), 13., c.warn);
    } else {
        ui.para(tr("Record your voice or choose a file. Review the text before pasting."), a.inset(12., 10.), 13., c.dim);
    }
    let cols = buttons.columns(2, 8.);
    ui.button(cols[0], Some(g::FOLDER), tr("Open file"), Kind::Normal, button(Button::File));
    ui.button(cols[1], Some(g::MIC), tr("Record"), Kind::Primary, button(Button::Record));
}

// Only measure the visible page. The cost stays bounded for long recordings.
// Take one extra boundary so a single long unbroken word can't expand the last probe.
fn page_slice(text: &str, mut fits: impl FnMut(&str) -> bool) -> (&str, usize) {
    if text.is_empty() {
        return ("", 0);
    }
    let ends: Vec<_> = text.char_indices().skip(1).map(|(i, _)| i).chain([text.len()]).take(700).collect();
    let (mut low, mut high) = (0, ends.len() - 1);
    while low < high {
        let mid = (low + high).div_ceil(2);
        if fits(&text[..ends[mid]]) {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let mut len = ends[low];
    if len < text.len() && !text[len..].starts_with(char::is_whitespace) {
        if let Some(i) = text[..len].rfind(char::is_whitespace).filter(|i| *i > len / 2) {
            len = i;
        }
    }
    (text[..len].trim_end(), text.len() - text[len..].trim_start().len())
}

#[test]
fn paging_preserves_words_and_only_measures_a_bounded_prefix() {
    let all = "Сьогодні хмарно завтра сонячно ".repeat(6000);
    let (first, n) = page_slice(&all, |s| {
        assert!(s.chars().count() <= 700);
        s.chars().count() <= 16
    });
    assert_eq!(first, "Сьогодні хмарно");
    assert!(all[n..].starts_with("завтра"));
    let word = "я".repeat(90_000);
    let mut probes = 0;
    let (first, n) = page_slice(&word, |s| {
        probes += 1;
        assert!(s.len() <= 1400);
        true
    });
    assert!(probes <= 10);
    assert_eq!((first.len(), n), (1400, 1400));
    assert!(word.is_char_boundary(n));
    assert_eq!(page_slice("ї", |_| false), ("ї", 2));
    assert_eq!(page_slice("", |_| false), ("", 0));
}

#[test]
fn closing_mic_cancels_pending_capture_but_does_not_forget_a_completed_transcript() {
    let mut s = Status { phase: Phase::Record(1, 0), ..Default::default() };
    let id = s.generation;
    s.leave();
    assert_eq!(s.phase, Phase::Idle);
    assert_ne!(s.generation, id);
    s.text = "one".into();
    s.leave();
    assert_eq!(s.text, "one");
    s.clear();
    assert!(s.text.is_empty());
}
