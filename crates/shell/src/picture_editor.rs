//! A bounded preview and a short list of normalized operations.
//! Only saving a copy decodes the original at native size.
use crate::{
    app::App,
    state::*,
    tools::{action, Action as A, ResultMsg},
    ui::*,
    views::{deck::Deck, topic},
};
use lunet_compose::Bitmap;
use lunet_core::{i18n::tr, rect, stash::StashKind, tools::Feature as F, Rect};
use lunet_platform::{
    image::{self, Pixels},
    picture_tools::{self as pix, Mark, Tool},
    util,
};
use std::rc::Rc;

#[derive(Clone)]
pub enum Command {
    Start(u64),
    Text(u64),
    Join(Vec<u64>, bool),
    Choose(Tool),
    Color(u32),
    AllText,
    CopyText,
    Canvas,
    Undo,
    Save,
    Back,
}
fn act(cmd: Command) -> Act {
    action(A::Picture(cmd))
}
pub enum ImageResult {
    Edit(String, Pixels),
    Saved(crate::jobs::Copied),
    Text(Pixels, Vec<pix::Word>),
    Missing,
    Failed,
}
#[derive(Default)]
pub struct Stage {
    pub pending: bool,
    pub editor: Option<Editor>,
    pub ticket: u64,
}
pub struct Editor {
    path: String,
    tool: Tool,
    source: Rc<Bitmap>,
    preview: Rc<Bitmap>,
    operations: Vec<Mark>,
    pub drag: Option<Mark>,
    selection: Option<Selection>,
    color: u32,
}

const INK: [u32; 9] = [0xf45044, 0xff9238, 0xffd522, 0x35cb85, 0x36b8ff, 0x6679ff, 0xce6cff, 0xffffff, 0x101010];

#[derive(Default)]
struct Selection {
    words: Vec<pix::Word>,
    selected: Vec<bool>,
    initial: Vec<bool>,
}

impl Selection {
    fn new(words: Vec<pix::Word>) -> Self {
        Self { selected: vec![false; words.len()], words, initial: vec![] }
    }
    fn drag(&mut self, start: [f32; 2], end: [f32; 2]) {
        let point = (start[0] - end[0]).abs() < 0.003 && (start[1] - end[1]).abs() < 0.003;
        for (i, w) in self.words.iter().enumerate() {
            let overlaps = (0..2).all(|j| w.to[j] >= start[j].min(end[j]) && w.from[j] <= start[j].max(end[j]));
            self.selected[i] = self.initial.get(i).copied().unwrap_or(false) ^ (overlaps && (!point || (0..2).all(|j| (w.from[j]..=w.to[j]).contains(&start[j]))));
        }
    }
    fn text(&self) -> String {
        let mut out = String::new();
        let mut last = None;
        for (word, selected) in self.words.iter().zip(&self.selected) {
            if !selected {
                continue;
            }
            if let Some(line) = last {
                if line != word.line {
                    out.push('\n');
                } else if !word.text.starts_with([',', '.', ':', '!', '?', ')', ']']) {
                    out.push(' ');
                }
            }
            last = Some(word.line);
            out.push_str(&word.text);
        }
        out
    }
}

impl Editor {
    fn new(path: String, source: Pixels, words: Option<Vec<pix::Word>>) -> Self {
        let source = Bitmap::new(source.w, source.h, source.bgra);
        let preview = source.clone();
        Self { path, source, preview, tool: Tool::Crop, operations: vec![], drag: None, color: INK[0], selection: words.map(Selection::new) }
    }
    pub(crate) fn ocr_demo(source: Pixels, words: Vec<pix::Word>) -> Self {
        let mut e = Self::new(String::new(), source, Some(words));
        if let Some(s) = e.selection.as_mut() {
            s.selected.iter_mut().take(2).for_each(|v| *v = true);
        }
        e
    }
    pub(crate) fn demo(source: Pixels) -> Self {
        let source = Bitmap::new(source.w, source.h, source.bgra);
        let preview = source.clone();
        let mut e = Self {
            path: String::new(),
            source,
            preview,
            tool: Tool::Arrow,
            drag: None,
            selection: None,
            color: INK[0],
            operations: vec![
                Mark::new(Tool::Highlight, [0.18, 0.16], [0.41, 0.26], INK[2]),
                Mark::new(Tool::Redact, [0.66, 0.18], [0.87, 0.25], INK[8]),
                Mark::new(Tool::Arrow, [0.8, 0.6], [0.58, 0.46], INK[0]),
            ],
        };
        e.render();
        e
    }
    fn render(&mut self) {
        if self.operations.is_empty() {
            self.preview = self.source.clone();
            return;
        }
        // Drop the previous GPU texture before rebuilding an undo preview.
        self.preview = self.source.clone();
        let mut p = Pixels { w: self.source.w, h: self.source.h, bgra: self.source.bgra.clone() };
        for m in &self.operations {
            pix::apply(&mut p, m);
        }
        self.preview = Bitmap::new(p.w, p.h, p.bgra);
    }
}
pub fn paths(st: &State, ids: &[u64]) -> Option<Vec<String>> {
    let mut result = Vec::new();
    let mut unique = std::collections::HashSet::new();
    for id in ids {
        let i = st.stash.get(*id)?;
        let StashKind::Image(ref p) = i.kind else { return None };
        if !unique.insert(id) {
            continue;
        }
        result.push(p.clone());
    }
    Some(result)
}
fn product(p: Pixels) -> Option<crate::jobs::Copied> {
    crate::jobs::keep_picture(&p, None, "Lunet")
}
impl App {
    fn background_picture(&mut self, f: impl FnOnce() -> Option<ImageResult> + Send + 'static) {
        let link = self.link.clone();
        let stage = &mut self.st.extra.pictures;
        if stage.pending {
            return;
        }
        stage.pending = true;
        stage.ticket = stage.ticket.wrapping_add(1);
        let id = stage.ticket;
        util::thread("picture tools", move || {
            let r = f().unwrap_or(ImageResult::Failed);
            link.send(crate::jobs::Msg::Tool(ResultMsg::Picture(id, r)));
        });
    }
    pub fn picture_command(&mut self, cmd: Command) {
        if self.st.private_mode() {
            return;
        }
        match cmd {
            Command::Start(id) if self.st.on(F::Annotate) => {
                let Some(mut paths) = paths(&self.st, &[id]) else { return };
                let path = paths.remove(0);
                self.background_picture(move || {
                    let p = image::load(&path, 1120).ok()?;
                    Some(ImageResult::Edit(path, p))
                });
            }
            Command::Text(id) if self.st.on(F::Ocr) => {
                let Some(p) = paths(&self.st, &[id]) else { return };
                let bilingual = matches!(lunet_core::i18n::language_code(), "uk" | "en");
                self.background_picture(move || {
                    Some(match pix::recognize(&p[0], bilingual) {
                        Some(words) => ImageResult::Text(image::load(&p[0], 1540).ok()?, words),
                        None => ImageResult::Missing,
                    })
                });
            }
            Command::Join(ids, across) if self.st.on(F::Join) => {
                let Some(p) = paths(&self.st, &ids) else { return };
                self.background_picture(move || Some(ImageResult::Saved(product(pix::join(&p, across)?)?)));
            }
            Command::Choose(tool) => {
                if let Some(e) = self.st.extra.pictures.editor.as_mut() {
                    if e.tool != tool {
                        e.color = match tool {
                            Tool::Redact => INK[8],
                            Tool::Highlight => INK[2],
                            Tool::Crop => e.color,
                            _ if [INK[8], INK[2]].contains(&e.color) => INK[0],
                            _ => e.color,
                        };
                    }
                    e.tool = tool;
                }
                self.dirty |= topic::VIEW;
            }
            Command::Color(color) => {
                if let Some(e) = self.st.extra.pictures.editor.as_mut() {
                    e.color = color;
                    if e.tool == Tool::Crop {
                        e.tool = Tool::Pencil;
                    }
                    self.dirty |= topic::VIEW;
                }
            }
            Command::AllText => {
                if let Some(s) = self.st.extra.pictures.editor.as_mut().and_then(|e| e.selection.as_mut()) {
                    let active = !s.selected.iter().all(|x| *x);
                    s.selected.fill(active);
                    self.dirty |= topic::VIEW;
                }
            }
            Command::CopyText if self.st.on(F::Ocr) => {
                let Some(s) = self.st.extra.pictures.editor.as_ref().and_then(|e| e.selection.as_ref()) else { return };
                let text = s.text();
                if text.is_empty() {
                    return;
                }
                let k = StashKind::Text(text);
                if self.put(&k) {
                    self.keep(k);
                    self.say(tr("Recognise text"), tr("Copied"));
                }
            }
            Command::Undo => {
                if let Some(e) = self.st.extra.pictures.editor.as_mut() {
                    if e.operations.pop().is_some() {
                        e.render();
                    }
                }
            }
            Command::Save if self.st.on(F::Annotate) => {
                let Some(e) = self.st.extra.pictures.editor.as_ref() else { return };
                if e.operations.is_empty() {
                    return;
                }
                let (source, marks) = (e.path.clone(), e.operations.clone());
                self.background_picture(move || {
                    let mut p = pix::load_full(&source)?;
                    for mark in marks {
                        pix::apply(&mut p, &mark);
                    }
                    Some(ImageResult::Saved(product(p)?))
                });
            }
            Command::Back => {
                self.st.extra.pictures.editor = None;
                self.open(What::Clips, Some(self.st.monitor), None);
            }
            _ => {}
        }
    }
    pub fn finish_picture(&mut self, ticket: u64, result: ImageResult) {
        if self.st.extra.pictures.ticket != ticket {
            return;
        }
        self.st.extra.pictures.pending = false;
        match result {
            ImageResult::Edit(path, p) if self.panel() == Some(&What::Clips) && !self.st.private_mode() => {
                self.st.extra.pictures.editor = Some(Editor::new(path, p, None));
                self.open(What::Deck(Deck::Picture), Some(self.st.monitor), None);
            }
            ImageResult::Saved(copy) => {
                let target = copy.kind.clone();
                self.keep_as(copy.kind, copy.picture);
                self.st.marked.clear();
                if self.panel() == Some(&What::Deck(Deck::Picture)) {
                    self.st.extra.pictures.editor = None;
                    self.open(What::Clips, Some(self.st.monitor), None);
                }
                if self.panel() == Some(&What::Clips) && !self.st.private_mode() {
                    self.sort_clips(lunet_core::stash::Sort::All);
                    self.put(&target);
                }
                self.say(tr("Screenshots"), tr("Saved"));
            }
            ImageResult::Text(p, words) if !self.st.private_mode() && self.panel() == Some(&What::Clips) && self.st.on(F::Ocr) => {
                if words.is_empty() {
                    self.say(tr("Recognise text"), tr("No text found"));
                    return;
                }
                self.st.extra.pictures.editor = Some(Editor::new(String::new(), p, Some(words)));
                self.open(What::Deck(Deck::Picture), Some(self.st.monitor), None);
            }
            ImageResult::Missing => self.say(tr("Recognise text"), tr("No text found")),
            ImageResult::Failed => self.say(tr("Screenshots"), tr("Cannot open the image or it is too large")),
            _ => {}
        }
    }
    pub fn mark_pic(&mut self, r: Rect, x: f32, y: f32, end: bool) {
        let Some(e) = self.st.extra.pictures.editor.as_mut() else { return };
        if self.st.extra.pictures.pending {
            return;
        }
        let pt = [((x - r.x) / r.w.max(1.)).clamp(0., 1.), ((y - r.y) / r.h.max(1.)).clamp(0., 1.)];
        if let Some(s) = e.selection.as_mut().filter(|_| e.drag.is_none()) {
            s.initial.clear();
            if crate::input::ctrl_held() {
                s.initial.clone_from(&s.selected);
            }
        }
        let m = e.drag.get_or_insert_with(|| Mark::new(e.tool, pt, pt, e.color));
        if let Some(s) = e.selection.as_mut() {
            s.drag(m.from, pt);
        } else if m.tool == Tool::Pencil && m.stroke.len() < 4096 && ((m.to[0] - pt[0]) * r.w).hypot((m.to[1] - pt[1]) * r.h) > 0.55 {
            m.stroke.push(pt);
        }
        m.to = pt;
        if end {
            let m = e.drag.take().unwrap();
            let dx = (m.from[0] - pt[0]).abs() * r.w;
            let dy = (m.from[1] - pt[1]).abs() * r.h;
            if e.selection.is_none()
                && e.operations.len() < 96
                && match m.tool {
                    Tool::Pencil => true,
                    Tool::Arrow => dx.hypot(dy) > 4.,
                    _ => dx >= 2. && dy >= 2.,
                }
            {
                // Replay only the new stroke. Moving the unique buffer out also
                // invalidates its GPU texture, and the immutable original remains
                // available for Undo and full-resolution export.
                let old = std::mem::replace(&mut e.preview, e.source.clone());
                let (w, h) = (old.w, old.h);
                let bgra = Rc::try_unwrap(old).map_or_else(|other| other.bgra.clone(), |b| b.bgra);
                let mut pixels = Pixels { w, h, bgra };
                pix::apply(&mut pixels, &m);
                e.preview = Bitmap::new(pixels.w, pixels.h, pixels.bgra);
                e.operations.push(m);
            }
        }
        self.dirty |= topic::VIEW;
    }
}
pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(e) = &st.extra.pictures.editor else { return };
    let mut a = ui.p.area().inset(16., 16.);
    let mut top = a.cut_top(36.);
    ui.icon_button(top.cut_left(32.), g::BACK, tr("Back"), act(Command::Back));
    use lunet_core::color::rgb;
    let buttons = if let Some(sel) = e.selection.as_ref() {
        let all = sel.selected.iter().all(|x| *x);
        let count = sel.selected.iter().filter(|s| **s).count();
        let label = if count == 0 { tr("Copy").into() } else { format!("{} ({count})", tr("Copy")) };
        let w = (ui.p.measure(&label, 13., 600) + 34.).min(top.w * 0.5);
        ui.button(top.cut_right(w), None, &label, if count == 0 { Kind::Quiet } else { Kind::Primary }, act(Command::CopyText));
        (if all { tr("Clear selection") } else { tr("Select all") }, Command::AllText, tr("Recognise text"))
    } else {
        let text = if st.extra.pictures.pending { "…" } else { tr("Save a copy") };
        let width = (ui.p.measure(text, 13., 600) + 28.).min(top.w * 0.44);
        ui.button(top.cut_right(width), None, text, if e.operations.is_empty() { Kind::Quiet } else { Kind::Primary }, act(Command::Save));
        (tr("Undo"), Command::Undo, tr("Screenshot editor"))
    };
    top.cut_right(6.);
    let w = (ui.p.measure(buttons.0, 13., 500) + 28.).min(top.w * 0.67);
    ui.button(top.cut_right(w), None, buttons.0, Kind::Normal, act(buttons.1));
    ui.text(buttons.2, top.inset(10., 0.), 15., 600, c.text);
    a.cut_top(10.);
    if let Some(sel) = e.selection.as_ref() {
        let foot = a.cut_bottom(28.);
        ui.center(tr("Drag over words. Ctrl adds or removes words."), foot, 12., 400, c.dim);
        let preview = sel.text();
        if !preview.is_empty() {
            ui.text(&preview.replace('\n', "  "), a.cut_bottom(25.).inset(6., 0.), 13., 500, c.text);
        } else {
            a.cut_bottom(25.);
        }
    } else {
        let foot = a.cut_bottom(35.);
        ui.segments(
            foot,
            &[(Tool::Crop, tr("Crop")), (Tool::Arrow, tr("Arrow")), (Tool::Pencil, tr("Pencil")), (Tool::Highlight, tr("Highlight")), (Tool::Redact, tr("Redact"))]
                .map(|(t, label)| (label.into(), t == e.tool, act(Command::Choose(t)))),
        );
        let palette = a.cut_bottom(43.);
        let step = (palette.w / INK.len() as f32).min(35.);
        let mut colors = palette.center(step * INK.len() as f32, 32.);
        for color in INK {
            let button = colors.cut_left(step);
            let chip = button.center(20., 20.);
            ui.p.fill(chip, 10., rgb(color));
            ui.p.stroke(chip, 10., 1., c.text.alpha(0.24));
            if color == e.color {
                ui.p.stroke(button.center(27., 27.), 13.5, 1.7, c.text);
            }
            let label = format!("#{color:06X}");
            ui.spot(button, &label, 0., act(Command::Color(color))).tip = Some(label.clone());
        }
    }
    a.cut_bottom(5.);
    ui.p.fill(a, 8., c.text.alpha(0.05));
    let b = &e.preview;
    let k = ((a.w - 12.) / b.w as f32).min((a.h - 12.) / b.h as f32).max(0.001);
    let r = a.center(b.w as f32 * k, b.h as f32 * k);
    ui.p.image(b, r, 0., 1.);
    let point = |pt: [f32; 2]| [r.x + r.w * pt[0], r.y + r.h * pt[1]];
    if let Some(sel) = &e.selection {
        for (w, selected) in sel.words.iter().zip(&sel.selected) {
            let (p, q) = (point(w.from), point(w.to));
            let box_r = rect(p[0] - 1.5, p[1] - 1.5, q[0] - p[0] + 3., q[1] - p[1] + 3.);
            ui.p.fill(box_r, 2., if *selected { rgb(0x2b82ff).alpha(0.48) } else { rgb(0x7fc5ff).alpha(0.16) });
            ui.p.stroke(box_r, 2., if *selected { 1.5 } else { 0.8 }, if *selected { rgb(0x569bff) } else { rgb(0x69baff).alpha(0.56) });
        }
    }
    let label = if e.selection.is_some() { tr("Recognise text") } else { tr("Drag to edit") };
    ui.spot(r, label, 0., act(Command::Canvas)).glow = None;
    if let Some(m) = &e.drag {
        let (p, q) = (point(m.from), point(m.to));
        let area = rect(p[0].min(q[0]), p[1].min(q[1]), (p[0] - q[0]).abs(), (p[1] - q[1]).abs());
        let ink = rgb(m.color);
        match m.tool {
            Tool::Redact => ui.p.fill(area, 0., ink),
            Tool::Highlight => ui.p.fill(area, 0., ink.alpha(0.375)),
            Tool::Crop => {
                ui.p.fill(area, 0., c.accent.alpha(0.14));
                if area.w > 3. && area.h > 3. {
                    ui.p.stroke(area, 0., 1.5, c.accent);
                }
            }
            Tool::Arrow => {
                let width = (r.w.max(r.h) / 290.).max(2.);
                ui.p.line(p, q, width, ink);
                for tip in pix::arrow(p, q, width) {
                    ui.p.line(q, tip, width, ink);
                }
            }
            Tool::Pencil => {
                let width = (r.w.max(r.h) / 490.).max(1.5);
                let mut prev = p;
                for &pt in &m.stroke {
                    let pt = point(pt);
                    ui.p.line(prev, pt, width, ink);
                    prev = pt;
                }
                ui.p.line(prev, q, width, ink);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_and_ctrl_select_only_matching_words() {
        let words = ["Вітаю", "Lunet", "Київ"]
            .into_iter()
            .enumerate()
            .map(|(i, w)| {
                let x = i as f32 * 0.3;
                pix::Word { line: if i == 2 { 2 } else { 1 }, from: [x, 0.3], to: [x + 0.25, 0.4], text: w.into() }
            })
            .collect();
        let mut s = Selection::new(words);
        s.drag([0.5, 0.5], [0.1, 0.2]);
        assert_eq!(s.text(), "Вітаю Lunet");
        s.initial.clone_from(&s.selected);
        s.drag([0.4, 0.35], [0.8, 0.5]);
        assert_eq!(s.text(), "Вітаю\nКиїв");
        s.initial.clear();
        s.drag([0.43, 0.35], [0.43, 0.35]);
        assert_eq!(s.text(), "Lunet");
    }
}
