//! Compact panels attached to the taskbar. Lists use the normal scroll container.
use crate::state::*;
use crate::tools::{action, Action as A};
use crate::ui::*;
use lunet_core::i18n::{percent, plural, tr};
use lunet_core::{rect, Rect};

#[derive(Debug, Clone, PartialEq)]
pub enum Deck {
    Shelf,
    Stack(usize),
    Digest,
    Group(usize),
    Transfers,
    Workspaces,
    Picture,
    Speech,
    Reply,
    Hardware,
    Discord,
}
impl Deck {
    pub fn title(&self, st: &State) -> String {
        match self {
            Self::Stack(_)|Self::Shelf=>tr("File shelf").into(),
            Self::Digest=>tr("While you were away").into(),
            Self::Group(i) => st.cfg.tools.groups.get(*i).map(|g| g.name.clone()).unwrap_or_else(|| tr("App folders").into()),
            Self::Speech => "TinyASR".into(),
            Self::Discord => "Discord".into(),
            Self::Hardware => tr("Hardware monitor").into(),
            Self::Reply => tr("Quick reply").into(),
            Self::Picture => tr("Screenshot editor").into(),
            Self::Transfers => tr("Download centre").into(),
            Self::Workspaces => tr("Workspaces").into(),
        }
    }
    fn dimensions(&self, st: &State) -> (f32, f32, f32) {
        match self {
            Self::Stack(_)=>(212.,160.,0.),
            Self::Shelf if st.extra.more.shelf.preview.is_some()=>(520.,380.,0.),
            Self::Shelf if !st.extra.more.shelf.expanded => (212.,160.,0.),
            Self::Shelf=>(380.,108.,st.extra.more.shelf.len() as f32*48.),
            Self::Digest=>(358.,108.,crate::extras::digest::height(st)),
            Self::Group(i) => (332., 106., 52. * st.cfg.tools.groups.get(*i).map_or(0, |g| g.members.len()) as f32),
            Self::Discord => {
                let mixer = st.sound.sessions.iter().any(|s| lunet_platform::discord::client(&s.exe));
                (280., 68., 74. + if mixer { 39. } else { 0. } + if st.extra.voice.state.is_none() && st.discord_window().is_some() { 38. } else { 0. })
            }
            Self::Speech => (402., 76., crate::speech::height(st)),
            Self::Hardware => {
                let d=&st.extra.perf.sample.sensors;
                (344.,68.,if [d.cpu_c,d.gpu_c,d.cpu_w,d.gpu_w].contains(&None){371.}else{311.})
            }
            Self::Reply => (388., 102., 62.),
            Self::Picture => (796., 52., 520.),
            Self::Transfers => (342., 68., 62. * st.downloads().count() as f32),
            Self::Workspaces => (350., 106., 58. * st.cfg.tools.spaces.len() as f32),
        }
    }
    pub fn size(&self, st: &State, ctx: Ctx) -> (f32, f32) {
        let (w, pad, body) = self.dimensions(st);
        (w.min((ctx.w - 24.).max(170.)), (pad + body.max(52.)).min((ctx.h - 90.).clamp(164., 514.)))
    }
    pub fn open(self) -> Act {
        Act::Toggle(What::Deck(self))
    }
    pub fn draw(&self, ui: &mut Ui) {
        if let Self::Stack(i)=self {return crate::extras::shelf::inactive(ui,*i);}
        if *self == Self::Shelf {
            if ui.st.extra.more.shelf.preview.is_some(){return crate::extras::shelf::preview(ui);}
            crate::extras::shelf::grip_bar(ui);
            if !ui.st.extra.more.shelf.expanded { return crate::extras::shelf::stack(ui); }
        }
        if matches!(self, Self::Speech) { return crate::speech::draw(ui); }
        if matches!(self, Self::Picture) {
            return crate::picture_editor::draw(ui);
        }
        let (st, c) = (ui.st, ui.c);
        let mut a = ui.p.area().inset(14., 14.);
        let mut row = a.cut_top(34.);
        let close=if *self==Self::Shelf{crate::extras::act(crate::extras::Command::HideShelf)}else{Act::Close};
        ui.icon_button(row.cut_right(30.), g::CLOSE, tr("Close"), close);
        if matches!(self, Self::Reply) {
            ui.text(tr("Quick reply"), row.inset(4., 0.), 15., 600, c.text);
            if let Some(n) = st.extra.target.as_ref().filter(|n| st.can_reply(n)) {
                ui.sender(n, a.cut_left(44.).center(32., 32.));
                ui.text(&n.app, a.cut_top(22.), 12., 500, c.dim);
                ui.text(&n.title, a.cut_top(28.), 13., 600, c.text);
                a.cut_top(6.);
                let mut r = a.cut_top(36.);
                let label = n.reply.as_ref().map(|v| v.label.as_str()).filter(|s| !s.is_empty() && !s.starts_with("ms-resource:")).unwrap_or(tr("Send"));
                let w = (ui.p.measure(label, 13., 600) + 24.).clamp(66., 112.);
                ui.button(r.cut_right(w), None, if st.extra.reply_pending { "…" } else { label }, Kind::Primary, action(A::SendReply));
                r.cut_right(6.);
                ui.field(r, Field::Reply, tr("Your message"), None, 13.);
            }
            return;
        }
        if let Self::Group(i) = self {
            let button = row.cut_right(34.);
            ui.icon_button(button, g::FOLDER, tr("Ungroup"), action(A::Ungroup(*i, None)));
        }
        if *self == Self::Shelf {
            row.cut_left(34.);
            ui.icon_button(row.cut_right(34.),g::MORE,tr("File shelf"),crate::extras::act(crate::extras::Command::ShelfMenu));
        }
        ui.text(&self.title(st), row.inset(4., 0.), 16., 600, c.text);
        match self {
            Self::Shelf=>crate::extras::shelf::header(ui,&mut a),
            Self::Digest=>crate::extras::digest::header(ui,&mut a),
            Self::Group(i) => {
                let mut q = a.cut_top(38.).inset(0., 3.);
                ui.icon_button(q.cut_right(36.), g::CHECK, tr("Rename"), action(A::Rename(*i)));
                ui.field(q, Field::Group(*i), tr("Rename"), None, 13.);
            }
            Self::Workspaces => {
                let mut q = a.cut_top(38.).inset(0., 3.);
                ui.button(q.cut_right(100.), None, tr("Save"), Kind::Primary, action(A::Capture));
                q.cut_right(6.);
                ui.field(q, Field::Workspace, tr("Name"), None, 13.);
            }
            _ => {}
        }
        a.cut_top(6.);
        let total = self.dimensions(st).2;
        if total == 0. {
            if *self==Self::Digest{ui.center(tr("No notifications"),a,12.5,400,c.dim);return}
            if *self==Self::Shelf{ui.center(tr("Drop on the shelf"),a,12.5,400,c.dim);return}
            ui.center(if matches!(self, Self::Transfers) { tr("No active transfers") } else { tr("Save your open windows") }, a, 13., 400, c.dim);
        } else {
            ui.out.body = Some((a, total));
        }
    }
    pub fn body(&self, ui: &mut Ui) {
        let (st, c) = (ui.st, ui.c);
        let mut a = ui.p.area();
        match self {
            Self::Group(i) => {
                if let Some(group) = st.cfg.tools.groups.get(*i) {
                    for id in &group.members {
                        let mut r = a.cut_top(52.).inset(1., 2.);
                        let name = st.app_name(id);
                        let rm = r.cut_right(34.).center(28., 28.);
                        ui.icon_button(rm, g::CLOSE, tr("Remove from folder"), action(A::Ungroup(*i, Some(id.clone()))));
                        let s = ui.spot(r, &name, 7., Act::App(id.clone()));
                        s.alt = Act::Open(What::Menu(Menu::App(id.clone())));
                        s.tip = Some(name.clone());
                        let key = st.cfg.bar.icons.get(id).unwrap_or(id);
                        ui.picture(&IconRef::App(key.clone()), r.cut_left(48.).center(29., 29.));
                        if !st.windows_on(id, ui.ctx.monitor).is_empty() {
                            let dot = r.cut_right(16.);
                            ui.p.circle(dot.cx(), dot.cy(), 2.8, c.accent);
                        }
                        ui.text(&name, r, 13., 500, c.text);
                    }
                }
            }
            Self::Workspaces => {
                for (i, ws) in st.cfg.tools.spaces.iter().enumerate() {
                    let mut r = a.cut_top(58.).inset(1., 2.);
                    ui.icon_button(r.cut_right(34.).center(28., 28.), g::CLOSE, tr("Remove"), action(A::DeleteWorkspace(i)));
                    let s = ui.spot(r, &ws.name, 8., action(A::Restore(i)));
                    s.tip = Some(ws.name.clone());
                    let icons = r.cut_left(64.);
                    for (n, w) in ws.windows.iter().take(3).enumerate() {
                        ui.picture(&IconRef::App(w.app.clone()), rect(icons.x + 5. + 12. * n as f32, icons.cy() - 13., 26., 26.));
                    }
                    ui.text(&ws.name, r.cut_top(29.), 13., 600, c.text);
                    ui.text(&plural(ws.windows.len() as u64, "window", "windows"), r, 12., 400, c.dim);
                }
            }
            Self::Discord => crate::voice::voice(ui),
            Self::Hardware => crate::telemetry::hardware(ui),
            Self::Shelf=>crate::extras::shelf::rows(ui,a),
            Self::Digest=>crate::extras::digest::rows(ui,a),
            Self::Speech => crate::speech::body(ui),
            Self::Stack(_) | Self::Picture | Self::Reply => {}
            Self::Transfers => {
                for (hwnd, id, progress) in st.downloads() {
                    use lunet_platform::tray::ProgressKind::*;
                    let mut r = a.cut_top(62.).inset(1., 2.);
                    let name = st.app_name(id);
                    ui.spot(r, &name, 7., Act::Window(hwnd)).tip = Some(name.clone());
                    ui.picture(&IconRef::App(id.into()), r.cut_left(46.).center(28., 28.));
                    r.cut_right(9.);
                    let mut title = r.cut_top(35.);
                    let col = match progress.kind {
                        Paused => c.warn,
                        Error => c.bad,
                        _ => c.accent,
                    };
                    let label = match progress.kind {
                        Pending => tr("In progress").into(),
                        Paused => tr("Paused").into(),
                        Error => tr("Error").into(),
                        Running => percent(progress.percent),
                    };
                    ui.right(&label, title.cut_right(98.), 12., 500, col);
                    ui.text(&name, title, 13., 600, c.text);
                    let track = r.cut_top(4.);
                    ui.p.fill(track, 2., c.track);
                    if progress.kind == Pending {
                        super::bar::busy_bar(ui, &format!("transfer:{hwnd}"), track, col);
                    } else if progress.percent > 0 {
                        ui.p.fill(Rect { w: track.w * progress.percent.min(100) as f32 / 100., ..track }, 2., col);
                    }
                }
            }
        }
    }
}

pub fn folder_icon(st: &State, i: usize) -> Drawn {
    let icons = st.cfg.tools.groups.get(i).into_iter().flat_map(|g| g.members.iter()).take(4).map(|id| st.icon(st.cfg.bar.icons.get(id).unwrap_or(id))).collect();
    Drawn::Folder(icons)
}
