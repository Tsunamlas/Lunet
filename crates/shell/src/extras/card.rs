//! A shareable image is built with a fresh scene. No screenshot, user icons,
//! window titles, live messages, profile names or wallpaper enter the renderer.
use super::{act, Command};
use crate::{
    app::App,
    layout,
    state::{Page, State, To, Toast, What},
    ui::{g, Ctx, Kind, Ui},
};
use lunet_compose::{Bitmap, Gfx};
use lunet_core::{
    color::{rgb, Color, Palette},
    config::{Config, Island, Theme},
    date::Date,
    i18n::tr,
    rect,
    tasks::Task,
    tools::{Feature as F, ThemeFile},
    Rect,
};
use lunet_platform::{self as os, image::Pixels};
use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub enum Decision {
    Cancel,
    Keep,
    Apply,
}
pub struct Comparison {
    theme: ThemeFile,
    imported: bool,
    current: Rc<Bitmap>,
    candidate: Rc<Bitmap>,
}
impl Comparison {
    pub fn draw(&self, ui: &mut Ui, mut a: Rect) {
        let mut actions = a.cut_bottom(42.);
        let h = ((a.h - 74.) * 0.5).clamp(20., a.w * 0.3);
        for (title, image) in [(tr("Current style"), &self.current), (&self.theme.name, &self.candidate)] {
            ui.text(title, a.cut_top(32.), 14., 600, ui.c.text);
            let r = a.cut_top(h);
            ui.p.image(image, r.center(h / 0.3, h), 12., 1.);
            a.cut_top(5.);
        }
        for (label, choice, kind) in [(tr("Apply"), Decision::Apply, Kind::Primary), (tr("Save"), Decision::Keep, Kind::Normal), (tr("Cancel"), Decision::Cancel, Kind::Quiet)] {
            if !self.imported && matches!(choice, Decision::Keep) {
                continue;
            }
            let w = (ui.p.measure(label, 13., 600) + 32.).clamp(98., 155.);
            ui.button(actions.cut_right(w).center(w, 34.), None, label, kind, act(Command::Compare(choice)));
            actions.cut_right(8.);
        }
    }
}

fn demo(gfx: &Rc<Gfx>, theme: &ThemeFile, dark: bool) -> windows::core::Result<State> {
    let mut cfg = Config::default();
    theme.apply(&mut cfg);
    cfg.bar.order = vec![Island::Pill, Island::Apps, Island::Status];
    let dark = match cfg.look.theme {
        Theme::Light => false,
        Theme::Dark => true,
        Theme::Auto => dark,
    };
    let mut st = State::new(cfg, os::util::SystemLook { dark, transparency: true, animations: true, h24: true, language: "en", accent: None });
    st.day = Date::new(2027, 5, 14);
    st.now = st.day.at(16 * 60 + 29);
    st.main = 1;
    st.accent = Color::parse(&theme.look.accent).unwrap_or(rgb(0x81a4ff));
    st.pal = Palette::new(dark, st.accent, theme.look.tint);
    for (i, (glyph, color)) in [(g::FOLDER, 0xf29b25), (g::GLOBE, 0x259cb1), (g::CALENDAR, 0x4a76dc), (g::CAMERA, 0xa765f1), (g::HEADPHONES, 0x119265), (g::BRUSH, 0xd84a68)].into_iter().enumerate() {
        let id = format!("demo-{i}");
        let px = gfx.offscreen(72, 72, 3., |p| {
            p.fill_gradient(p.area(), 6., &[(0., rgb(color).mix(Color::WHITE, 0.25)), (1., rgb(color))], false);
            p.icon(glyph, p.area(), 15., Color::WHITE);
        })?;
        st.icons.borrow_mut().insert(id.clone(), Some(Bitmap::new(72, 72, px)));
        st.tasks.push(Task { id, windows: if i == 1 || i == 4 { vec![i as isize + 1] } else { vec![] }, pinned: true });
    }
    let cover = gfx.offscreen(96, 96, 3., |p| {
        p.fill_gradient(p.area(), 0., &[(0., rgb(0xffb976)), (0.55, rgb(0xc16a84)), (1., rgb(0x424a91))], false);
        p.circle(21., 12., 6., rgb(0xffe2b8));
        p.circle(7., 42., 26., rgb(0x3a4075));
        p.circle(28., 38., 18., rgb(0x273257));
    })?;
    let art = Arc::new(Pixels { w: 96, h: 96, bgra: cover.clone() });
    st.cover = Some((art.clone(), Bitmap::new(96, 96, cover), Some(rgb(0xc16a84))));
    st.track = Some(os::media::Track {
        app: "Music".into(),
        title: "Northern Lights".into(),
        artist: "The Quiet Hours".into(),
        cover: Some(art),
        playing: true,
        position: 83.,
        duration: 214.,
        at: Instant::now(),
        can_next: true,
        can_prev: true,
        can_seek: true,
        sources: 1,
    });
    Ok(st)
}

pub fn paint(gfx: &Rc<Gfx>, theme: &ThemeFile, dark: bool, scale: f32) -> windows::core::Result<Pixels> {
    let mut st = demo(gfx, theme, dark)?;
    let w = (1200. * scale) as u32;
    let h = (360. * scale) as u32;
    let bgra = gfx.offscreen(w, h, scale, |p| {
        let mut ctx = Ctx { fit: Default::default(), codex_shortcut: false, density: Default::default(), apps: 8, monitor: 1, w: 1120., h: 800. };
        let bg = if st.pal.dark { [rgb(0x1a233d), rgb(0x45537d), rgb(0x735d7d)] } else { [rgb(0xbac9e4), rgb(0xc8d0ea), rgb(0xecc9c5)] };
        p.fill_gradient(p.area(), 0., &[(0., bg[0]), (0.6, bg[1]), (1., bg[2])], true);
        let ink = if st.pal.dark { Color::WHITE } else { rgb(0x192643) };
        p.image(&st.mark(st.pal.dark), rect(41., 29., 32., 32.), 0., 1.);
        Ui::new(p, &st, ctx).text("Lunet", rect(83., 23., 380., 43.), 25., 600, ink);
        for (n, y) in [139., 261.].into_iter().enumerate() {
            st.cfg.bar.continuous = if n == 0 { theme.continuous } else { !theme.continuous };
            if n == 1 {
                let note = os::notify::Note {
                    fraction: 0,
                    id: 1,
                    app: "Calendar".into(),
                    aumid: "demo-2".into(),
                    title: "Studio".into(),
                    body: "Design review".into(),
                    at: 0,
                    reply: None,
                    face: None,
                    link: None,
                };
                st.toast = Some(Toast { note, until: Instant::now() + Duration::from_secs(30), to: To::Sender });
            }
            let parts = layout::islands(&st, &gfx.shared, &mut ctx, None);
            let b = st.bar_scene(1, st.cfg.bar.backgrounds[0]);
            let tint = st.styled_tint(1, b, st.strip_tint(b, None));
            let rim = st.glass_palette(true).rim;
            if st.cfg.bar.continuous {
                let h = layout::strip_height(&st);
                let strip = rect(40., y - h * 0.5, ctx.w, h);
                p.fill(strip, 0., tint);
                if b.border {
                    p.fill(rect(strip.x, strip.y, strip.w, 1.), 0., rim);
                }
            }
            for (i, r) in parts {
                let what = What::Island(i);
                let r = rect(40. + r.x, y - r.h * 0.5, r.w, r.h);
                if !st.cfg.bar.continuous || r.h > layout::strip_height(&st) {
                    let radius = st.bar_radius(&what, r.h);
                    p.fill(r, radius, tint);
                    if b.border {
                        p.stroke(r, radius, 1., rim);
                    }
                }
                crate::render::view(p, &st, ctx, &what, r);
            }
        }
    })?;
    Ok(Pixels { w, h, bgra })
}

#[test]
fn sample_pixels_never_use_profile_or_live_data() {
    use windows::Win32::System::WinRT::*;
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED).unwrap() };
    let _queue = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
    };
    let gfx = Gfx::new().unwrap();
    let mut cfg = Config::default();
    let before = paint(&gfx, &ThemeFile::capture(&cfg, String::new()), true, 1.).unwrap();
    cfg.bar.pins = Some(vec!["Sensitive application".into()]);
    cfg.bar.tray_pins = vec!["Private chat".into()];
    cfg.bar.order = vec![Island::Status, Island::Apps, Island::Pill];
    let t = ThemeFile::capture(&cfg, "Private name".into());
    let after = paint(&gfx, &t, true, 1.).unwrap();
    assert!(before.bgra == after.bgra);
    let mut light = t.clone();
    light.look.theme = Theme::Light;
    let mut dark = t;
    dark.look.theme = Theme::Dark;
    assert!(paint(&gfx, &light, true, 1.).unwrap().bgra != paint(&gfx, &dark, true, 1.).unwrap().bgra);
    assert_eq!(cfg.bar.pins.unwrap(), ["Sensitive application"]);
}

fn write(path: &std::path::Path, px: &Pixels) -> Result<(), ()> {
    let dir = path.parent().ok_or(())?.canonicalize().map_err(|_| ())?;
    if !path.extension().is_some_and(|v| v.eq_ignore_ascii_case("png")) || dir.starts_with(os::util::data_dir().canonicalize().map_err(|_| ())?) {
        return Err(());
    }
    let tmp = dir.join(format!(".lunet-card-{}.tmp", std::process::id()));
    drop(std::fs::File::create_new(&tmp).map_err(|_| ())?);
    let saved = os::image::save_png(&tmp, px).map_err(|_| ()).and_then(|_| std::fs::rename(&tmp, path).map_err(|_| ()));
    if saved.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    saved
}
impl App {
    pub fn save_card(&mut self, index: Option<usize>) {
        if self.st.extra.theme_wait {
            return;
        }
        let t = match index {
            Some(i) => {
                let Some(t) = self.st.cfg.tools.themes.get(i) else { return };
                t.clone()
            }
            None => ThemeFile::capture(&self.st.cfg, String::new()),
        };
        let Ok(px) = paint(&self.gfx, &t, self.st.look.dark, 2.) else {
            self.say(tr("Theme"), tr("That did not work"));
            return;
        };
        let parent = self.settings_owner();
        let link = self.link.clone();
        self.st.extra.theme_wait = true;
        if std::thread::Builder::new()
            .name("Lunet preview".into())
            .spawn(move || {
                use windows::Win32::System::Com::*;
                let result = unsafe {
                    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map_err(|_| ()).and_then(|_| {
                        let r = crate::profiles::card_file(parent).map_err(|_| ()).and_then(|p| p.map(|path| write(&path, &px).map(|_| t)).transpose());
                        CoUninitialize();
                        r
                    })
                };
                link.send(crate::jobs::Msg::Tool(crate::tools::ResultMsg::Theme(result, true)));
            })
            .is_err()
        {
            self.st.extra.theme_wait = false;
            self.say(tr("Theme"), tr("That did not work"));
        }
    }

    pub fn preview_theme(&mut self, t: ThemeFile, imported: bool) {
        if !matches!(self.panel(), Some(What::Settings(Page::Look))) || !self.st.on(F::Themes) {
            return;
        }
        let draw = |theme: &ThemeFile| paint(&self.gfx, theme, self.st.look.dark, 1.).map(|p| Bitmap::new(p.w, p.h, p.bgra));
        let base = ThemeFile::capture(&self.st.cfg, String::new());
        match draw(&base).and_then(|current| draw(&t).map(|candidate| (current, candidate))) {
            Ok((current, candidate)) => {
                self.st.extra.more.comparison = Some(Comparison { theme: t, imported, current, candidate });
            }
            Err(_) => self.say(tr("Theme"), tr("That did not work")),
        }
    }
    pub fn accept_theme(&mut self, choice: Decision) {
        let Some(c) = self.st.extra.more.comparison.take() else { return };
        if matches!(choice, Decision::Cancel) || !self.st.on(F::ThemeCard) || !self.st.on(F::Themes) {
            return;
        }
        self.set(|cfg| {
            if matches!(choice, Decision::Apply) {
                c.theme.apply(cfg);
            }
            if c.imported {
                cfg.tools.themes.insert(0, c.theme);
            }
        });
    }
}
