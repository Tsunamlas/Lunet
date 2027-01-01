//! One screen: its two windows, the islands and whatever is open above them.
use crate::clips::Flight;
use crate::layout;
use crate::state::*;
use crate::surface::{px, Cx, Place, Poke, Surface};
use crate::ui::{Ctx, Spot};
use crate::views;
use crate::win;
use lunet_compose::parts::{Frame, Lens};
use lunet_compose::play::{Away, Carrier, Held, Touch};
use lunet_compose::{Backdrop, Bitmap, Gfx, Glass, GlassStyle, Layer, Shape, Thumbs};
use lunet_core::config::{Edge, Island, MusicEffect, MusicIntensity};
use lunet_core::color::Color;
use lunet_compose::glass::{fade as fade_light, ui_color, span as time_span};
use std::cell::Cell;
use lunet_core::{rect, Rect};
use lunet_motion::Motion;
use lunet_platform::taskbar::Strip;
use lunet_platform::util::Monitor;
use lunet_platform::wins::Landing;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;

// Store only the compositor's copy after upload. Keeping the decoded pixels
// and their cached D2D texture pinned costs two more full frames per screen.
pub(crate) struct Wall {
    pub stamp: u64,
    pub layer: Layer,
}

impl Wall {
    pub fn upload(gfx: &Rc<Gfx>, stamp: u64, bitmap: Rc<Bitmap>) -> Result<Rc<Self>> {
        let layer = gfx.layer()?;
        layer.paint(bitmap.w as f32, bitmap.h as f32, 1., |p| {
            p.image(&bitmap, p.area(), 0., 1.);
        })?;
        layer.wallpaper()?;
        Ok(Rc::new(Self { stamp, layer }))
    }
}

// The size picker belongs to the taskbar. A settings sheet and its editor
// always use the monitor DPI, including the scroll tiles and input geometry.
fn view_scale(what: &What, bar: f32, dpi: f32) -> f32 {
    if matches!(what, What::Settings(_) | What::Menu(Menu::SettingsBackdrop(_))) { dpi } else { bar }
}

impl<'a> Cx<'a> {
    fn for_view(&self, what: &What, m: &Monitor) -> Cx<'a> {
        let scale = view_scale(what, self.scale, m.scale);
        let ctx = Ctx { w: m.w as f32 / scale, h: m.h as f32 / scale, ..self.ctx };
        Cx { gfx:self.gfx, st:self.st, motion:self.motion, ctx, scale, lens:self.lens }
    }
}

/// Something open on a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub what: What,
    pub monitor: isize,
    /// What it belongs to: an island, a button, the point of a click.
    pub from: Rect,
}

/// A window taken from the bar by its picture, on its way to another place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cargo {
    pub win: isize,
    /// The pointer, on the desktop, and where on the picture it holds it, in units of the interface.
    pub at: (i32, i32),
    pub grip: (f32, f32),
    /// The part of the desktop where letting go puts it back.
    pub home: Rect,
    /// Where it goes when it is let go now, if anywhere.
    pub to: Option<Landing>,
}

/// Which island a panel grows out of, if it does.
pub fn grows_from(st: &State, w: &What) -> Option<Island> {
    if st.cfg.bar.floating_panels {
        None
    } else {
        panel_owner(w)
    }
}

/// The island that normally expands, even when the panel is set to float.
pub fn panel_owner(w: &What) -> Option<Island> {
    match w {
        What::Home | What::Player | What::Clips | What::Shot => Some(Island::Pill),
        What::Quick(_) | What::Code | What::Update => Some(Island::Status),
        _ => None,
    }
}
pub fn in_the_middle(w: &What) -> bool {
    matches!(w, What::Settings(_) | What::Welcome(_) | What::Switcher)
}

/// How much of the bar a screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Here,
    /// Only the pill, because it has something to say.
    Pill,
    /// Nothing of it, but there is a panel in the middle of the screen.
    Panel,
    /// Nothing at all, and the window is gone too.
    Gone,
}

/// What decides about that.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
    /// The bar is not wanted right now.
    pub away: bool,
    /// The pointer called it back.
    pub revealed: bool,
    /// Something belonging to the bar is open.
    pub used: bool,
    pub middle: bool,
    pub news: bool,
}
impl Side {
    pub fn of(s: Scene) -> Side {
        match s {
            _ if !s.away || s.revealed || s.used => Side::Here,
            _ if s.news => Side::Pill,
            _ if s.middle => Side::Panel,
            _ => Side::Gone,
        }
    }
    pub fn shows(self, i: Island) -> bool {
        match self {
            Side::Here => true,
            Side::Pill => i == Island::Pill,
            Side::Panel | Side::Gone => false,
        }
    }
}

#[derive(Default, Clone)]
pub struct Shown {
    /// A monitor/DPI handoff is not a second opening animation.
    pub relocating_settings: bool,
    pub panel: Option<Panel>,
    pub shelf: Option<Panel>,
    pub menu: Option<Panel>,
    pub tip: Option<Panel>,
    /// The colour preview outlives hover and the bar itself.
    pub picker: Option<Panel>,
    /// An island under the pointer while it is being dragged, and the pointer's place.
    pub held: Option<(Island, f32)>,
    pub cargo: Option<Cargo>,
}

/// The layers of a screen, from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Menu,
    Sheet,
    Pop,
    Shelf,
    Stack(usize),
    Bar(Island),
}

/// One idle desktop should not keep sampling as fast as a changing second display.
#[derive(Default)]
pub(crate) struct TintClock {
    last: Option<Instant>,
    next: Option<Instant>,
    quiet: u8,
    invalidated: Option<Instant>,
}
impl TintClock {
    pub const NORMAL: Duration = Duration::from_millis(850);
    pub const IDLE: Duration = Duration::from_millis(2500);

    pub fn request(&mut self, now: Instant) -> std::result::Result<(), Instant> {
        if let Some(due) = self.next.filter(|&due| now < due) {
            return Err(due);
        }
        self.last = Some(now);
        self.next = Some(now + Self::IDLE); // retry even if GetDC fails
        Ok(())
    }

    fn advance(&mut self, at: Instant) -> Instant {
        let next = self.next.map_or(at, |due| due.min(at));
        self.next = Some(next);
        next
    }

    pub fn sampled(&mut self, changed: bool) -> Instant {
        self.quiet = if changed { 0 } else { self.quiet.saturating_add(1) };
        let delay = if self.quiet >= 4 { Self::IDLE } else { Self::NORMAL };
        self.advance(self.last.unwrap_or_else(Instant::now) + delay)
    }

    pub fn current(&self, requested: Instant) -> bool {
        self.last == Some(requested) && self.invalidated.is_none_or(|at| requested >= at)
    }

    pub fn foreground(&mut self, now: Instant) -> Instant {
        self.invalidated = Some(now);
        self.quiet = 0;
        // Let the new window settle. Coalesce a burst without delaying its first request.
        let soon = now + Duration::from_millis(36);
        self.advance(self.last.map_or(soon, |t| soon.max(t + Duration::from_millis(120))))
    }
}

struct BarMaterial<'a> {
    style: &'a GlassStyle,
    scale: f32,
    sample: Option<Color>,
    monitor:isize,
    cast_shadow: bool,
    over_fill: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct LightStyle {
    effect: MusicEffect,
    strength: MusicIntensity,
    color: Color,
    accent: Color,
    top: bool,
    continuous: bool,
    gutter: bool,
}

// Keep the music under the labels. Only three cached radial gradients and
// their compositor properties move, never the bar bitmap or the blur source.
struct LightShow {
    root: ContainerVisual,
    style: LightStyle,
    lights: Vec<SpriteVisual>,
    envelope: Cell<Envelope>,
    last: Cell<[[f32; 2]; 3]>,
    width: f32,
    light_radius: f32,
    easing: LinearEasingFunction,
    scalar: ScalarKeyFrameAnimation,
}

#[derive(Default, Clone, Copy)]
struct Envelope {
    bands: [f32; 3],
    beat: f32,
    energy: f32,
    phase: f32,
}

impl Envelope {
    fn advance(&mut self, levels: [f32; 5]) {
        let v = levels.map(|n| if n.is_finite() { n.clamp(0.,1.) } else { 0. });
        if v == [0.; 5] {
            *self = Self { phase: self.phase, ..Default::default() };
            return;
        }
        let bands = [v[0]*0.72 + v[1]*0.28, v[1]*0.18 + v[2]*0.64 + v[3]*0.18, v[3]*0.35 + v[4]*0.65];
        // Spectral flux distinguishes transients from a sustained loud note.
        let rise = bands.iter().zip(self.bands).zip([1.25,0.55,0.35])
            .map(|((&x, y), k)| (x-y).max(0.)*k).sum::<f32>();
        self.beat = (self.beat*0.81).max(rise.min(1.));
        self.bands = bands;
        let rms = ((bands[0]*bands[0] + bands[1]*bands[1] + bands[2]*bands[2])/3.).sqrt();
        self.energy += (rms-self.energy) * if rms > self.energy { 0.36 } else { 0.12 };
        self.phase = (self.phase + 0.009 + 0.044*self.energy + 0.055*self.beat) % std::f32::consts::TAU;
    }

    fn targets(&self, fx: MusicEffect, gain: f32) -> [[f32; 2]; 3] {
        let (e, beat) = (self.energy, self.beat);
        std::array::from_fn(|i| {
            let side = i as f32 - 1.;
            let band = self.bands[i];
            let (x, alpha) = match fx {
                MusicEffect::Glow => (0.5 + side*0.345, 0.37*band*band + 0.12*e + 0.08*beat),
                MusicEffect::Pulse => (0.5 + side*(0.065 + 0.29*beat + 0.11*e),
                    if i == 1 { 0.28*e + 0.30*beat } else { 0.33*beat + 0.19*band }),
                MusicEffect::Flow => (0.5 + 0.47*(self.phase + side*0.55).sin(), 0.13*e + 0.34*band + 0.1*beat),
                MusicEffect::Off => (0.5, 0.),
            };
            [x.clamp(0., 1.), (alpha * gain).clamp(0., 0.60)]
        })
    }
}

impl LightShow {
    fn new(c: &Compositor, style: LightStyle, area: Rect) -> Result<Self> {
        use windows_numerics::{Vector2, Vector3};
        let root = c.CreateContainerVisual()?;
        root.SetSize(Vector2 { X: area.w, Y: area.h })?;
        root.SetOffset(Vector3 { X: area.x, Y: area.y, Z: 0. })?;
        root.SetClip(&c.CreateInsetClip()?)?;
        let primary = style.color.mix(style.accent, 0.24);
        let colors = [primary, primary.mix(Color::WHITE, 0.24), style.accent.mix(primary, 0.26)];
        let w = area.w * match style.effect { MusicEffect::Glow => 0.93, MusicEffect::Pulse => 0.49, _ => 0.42 };
        let h = area.h * match style.effect { MusicEffect::Glow => 1., MusicEffect::Pulse => 0.55, _ => 0.77 };
        let mut lights = Vec::with_capacity(3);
        for color in colors {
            let v = c.CreateSpriteVisual()?;
            let brush = c.CreateRadialGradientBrush()?;
            brush.SetEllipseCenter(Vector2 { X: 0.5, Y: if style.top { 0. } else { 1. } })?;
            brush.SetEllipseRadius(Vector2 { X: 0.5, Y: 1. })?;
            for (offset, alpha) in [(0.,1.),(0.34,0.63),(0.73,0.16),(1.,0.)] {
                brush.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(offset, ui_color(color.alpha(alpha)))?)?;
            }
            v.SetBrush(&brush)?;
            v.SetSize(Vector2 { X: w, Y: h })?;
            v.SetOpacity(0.)?;
            v.SetOffset(Vector3 { X: 0., Y: if style.top { 0. } else { area.h - h }, Z: 0. })?;
            root.Children()?.InsertAtTop(&v)?;
            lights.push(v);
        }
        Ok(Self { root, lights, style, envelope: Cell::new(Envelope::default()), width: area.w, light_radius: w * 0.5,
            easing: c.CreateLinearEasingFunction()?, scalar: c.CreateScalarKeyFrameAnimation()?,
            last: Cell::new([[-1., 0.]; 3]) })
    }
    fn react(&self, levels: [f32; 5], time: Duration) -> Result<()> {
        let mut env = self.envelope.get();
        env.advance(levels);
        self.envelope.set(env);
        let strength = match self.style.strength { MusicIntensity::Soft => 0.40, MusicIntensity::Normal => 0.72, MusicIntensity::Strong => 1. };
        let next = env.targets(self.style.effect, strength);
        let mut prev = self.last.get();
        let width = self.width;
        let time = if levels == [0.; 5] { time } else { match self.style.effect {
            MusicEffect::Glow => Duration::from_millis(151),
            MusicEffect::Pulse => Duration::from_millis(73),
            _ => Duration::from_millis(101),
        }};
        self.scalar.SetDuration(time_span(time.max(Duration::from_millis(1))))?;
        for (i, v) in self.lights.iter().enumerate() {
            let [x, alpha] = next[i];
            if (prev[i][1]-alpha).abs() > 0.012 || (prev[i][1] != 0. && alpha == 0.) {
                self.scalar.InsertKeyFrameWithEasingFunction(1., alpha, &self.easing)?;
                v.StartAnimation(h!("Opacity"), &self.scalar)?;
                prev[i][1] = alpha;
            }
            if alpha > 0. && (x-prev[i][0]).abs()*width >= 1. {
                let offset = x * width - self.light_radius;
                if prev[i][0] < 0. {
                    let mut start = v.Offset()?;
                    start.X = offset;
                    v.SetOffset(start)?;
                } else {
                    self.scalar.InsertKeyFrameWithEasingFunction(1., offset, &self.easing)?;
                    v.StartAnimation(h!("Offset.X"), &self.scalar)?;
                }
                prev[i][0] = x;
            }
        }
        self.last.set(prev);
        Ok(())
    }
}

#[test]
fn music_is_bounded_tracks_transients_and_releases_on_silence() {
    let mut e = Envelope::default();
    for _ in 0..25 { e.advance([0.14; 5]); }
    let calm = e;
    e.advance([1.,0.84,0.9,0.7,0.8]);
    let strong = e;
    assert!(strong.beat > calm.beat && strong.energy > calm.energy);
    assert!(strong.targets(MusicEffect::Pulse, 1.)[2][0] > calm.targets(MusicEffect::Pulse, 1.)[2][0]);
    for &fx in MusicEffect::ALL {
        for [x, alpha] in strong.targets(fx, 1.) {
            assert!((0.0..=1.0).contains(&x) && (0.0..=0.60).contains(&alpha));
        }
    }
    e.advance([0.; 5]);
    for &fx in MusicEffect::ALL { assert!(e.targets(fx, 1.).iter().all(|t| t[1] == 0.)); }
}

pub struct Overlay {
    pub m: Monitor,
    pub scale: f32,
    pub ctx: Ctx,
    pub show: isize,
    pub input: isize,
    exclude_capture:Option<bool>,
    pub input_bounds: (i32, i32, i32, i32),
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    /// The islands, and what opens above them.
    bars: ContainerVisual,
    band: Option<(Glass, Carrier)>,
    // Separate from band: island geometry, hit testing and menu transitions
    // are unchanged when only the space underneath is reserved.
    gutter: Option<(Glass, Carrier)>,
    music: Option<LightShow>,
    gutter_color: Option<lunet_core::color::Color>,
    stable_wall: Option<(Rc<Wall>, GlassStyle)>,
    pub launch_pending: Option<(Island, Poke)>,
    strip_config: Option<lunet_core::config::Strip>,
    pub(crate) bar_color: Option<lunet_core::color::Color>,
    pub(crate) tint_clock: TintClock,
    panels: ContainerVisual,
    touch: Touch,
    style: GlassStyle,
    wall: Option<Rc<Wall>>,
    material: Option<(u64, bool, lunet_core::color::Palette)>,
    lens: Lens,
    thumbs: Thumbs,
    thumbs_at: Option<Instant>,
    thumbs_for: Vec<(isize, Rect)>,
    strip: Option<Strip>,
    allow_room: bool,
    insets: lunet_platform::wins::Insets,
    strip_at: Option<Instant>,
    pub bar: Vec<(Island, Surface)>,
    /// What takes each of them over the edge and back.
    carriers: Vec<(Island, Carrier)>,
    pop: Option<Surface>,
    shelf: Option<Surface>,
    stacks:[Option<Surface>;7],
    sheet: Option<Surface>,
    menu: Option<Surface>,
    tip: Option<Surface>,
    /// The picture under the pointer, and the outline and the shade of the place the window goes to.
    cargo: Option<Surface>,
    target: Option<[Frame; 2]>,
    leaving: Vec<(Surface, Option<Carrier>)>,
    /// Drag previews fading out after a drop, and when to remove them.
    fading_drags: Vec<(ContainerVisual, Instant)>,
    /// Only one screenshot can own the pill. Fading clipboard drags are independent.
    shot_flight: Option<ContainerVisual>,
    /// What is being dragged out of the stash.
    held: Option<Held>,
    region: Vec<(i32, i32, i32, i32, i32)>,
    pub side: Side,
    /// The pill is out without the others, so it takes the middle of the screen.
    alone: bool,
    /// What was out of sight goes to its new place unseen.
    unseen: bool,
    /// Something is full screen here, and the edge belongs to it.
    kept_off: bool,
    hide_at: Option<Instant>,
}

impl Overlay {
    pub fn new(gfx: &Rc<Gfx>, st: &State, m: &Monitor) -> Result<Overlay> {
        let (show, input) = win::pair(m.x, m.y, m.w, m.h)?;
        Self::inside(gfx, st, m, show, input).inspect_err(|_| {
            win::destroy(input);
            win::destroy(show);
        })
    }
    fn inside(gfx: &Rc<Gfx>, st: &State, m: &Monitor, show: isize, input: isize) -> Result<Overlay> {
        let scale = m.scale * st.bar_factor(m);
        let c = &gfx.compositor;
        // Not the topmost layer: live pictures of windows go above it.
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(lunet_platform::util::hwnd(show), false)? };
        let root = c.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        let (bars, panels) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let glow = st.pal.accent;
        let touch = Touch::new(gfx, (620.0 * scale, 150.0 * scale), glow.alpha(0.55))?;
        root.Children()?.InsertAtTop(&touch.visual)?;
        let band = if st.cfg.bar.continuous {
            let (glass, carrier) = Self::make_band(gfx, st, m, scale)?;
            carrier.stow()?;
            root.Children()?.InsertAtTop(&carrier.visual)?;
            Some((glass, carrier))
        } else {
            None
        };
        root.Children()?.InsertAtTop(&bars)?;
        root.Children()?.InsertAtTop(&panels)?;
        let o = Overlay {
            ctx: Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 0, monitor: m.id, w: m.w as f32 / scale, h: m.h as f32 / scale },
            m: m.clone(),
            scale,
            show,
            input,
            exclude_capture:None,
            input_bounds: (0, 0, 1, 1),
            gfx: gfx.clone(),
            _target: target,
            bars,
            band,
            gutter: None,
            music: None,
            gutter_color: None,
            stable_wall: None,
            launch_pending: None,
            strip_config: None,
            bar_color: None,
            tint_clock: TintClock::default(),
            panels,
            touch,
            style: GlassStyle::new(gfx, Backdrop::Solid, scale, Self::shadow(st))?,
            wall: None,
            material: None,
            lens: Lens::new(gfx)?,
            thumbs: Thumbs::new(show),
            thumbs_at: None,
            thumbs_for: vec![],
            strip: None,
            allow_room: false,
            insets: Default::default(),
            strip_at: None,
            bar: vec![],
            carriers: vec![],
            pop: None,
            shelf: None,
            stacks: Default::default(),
            sheet: None,
            menu: None,
            tip: None,
            cargo: None,
            target: None,
            leaving: vec![],
            fading_drags: vec![],
            shot_flight: None,
            held: None,
            region: vec![],
            side: Side::Here,
            alone: false,
            unseen: false,
            kept_off: false,
            hide_at: None,
        };
        win::visible(show, true);
        win::visible(input, true);
        Ok(o)
    }
    fn make_band(gfx: &Rc<Gfx>, st: &State, m: &Monitor, scale: f32) -> Result<(Glass, Carrier)> {
        let glass = Glass::new(gfx, (m.w as f32, m.h as f32))?;
        let (top, bottom) = layout::strip_insets(st, scale, m.h);
        let (y, h) = (top as f32, (m.h - top - bottom) as f32);
        // Extend the ends beyond the viewport: only the inner hairline shows.
        glass.move_to(Shape { rect: rect(-2.0, y, m.w as f32 + 4.0, h), radius: 0.5 }, None)?;
        glass.flat_strip()?;
        let c = Carrier::new(gfx, &glass)?;
        c.visual.SetSize(windows_numerics::Vector2 { X: m.w as f32, Y: m.h as f32 })?;
        let clip = gfx.compositor.CreateInsetClipWithInsets(0., top as f32, 0., bottom as f32)?;
        c.visual.SetClip(&clip)?;
        glass.show()?;
        Ok((glass, c))
    }
    fn strip_style(&self) -> &GlassStyle {
        self.strip_style_for(self.strip.is_some())
    }

    fn strip_style_for(&self, reserved: bool) -> &GlassStyle {
        if reserved {
            if let Some((_, style)) = &self.stable_wall { return style; }
        }
        &self.style
    }

    /// Match the visible window at the reserved edge, not the wallpaper.
    /// Selective mode never registers a monitor-wide AppBar.
    pub fn update_gutter(&mut self, st: &State) -> Result<bool> {
        let b = &st.cfg.bar;
        let selective = self.allow_room && b.individual_space();
        let global = self.strip.is_some() && b.island_fill && !b.continuous;
        let top = b.edge == Edge::Top;
        let m = &self.m;
        let height = layout::strip_px(st, self.scale);
        let y = if top { m.y + height } else { m.y + m.h - height - 1 };
        let mut targets = vec![];
        let mut behind = None;
        if global || selective {
            for w in st.wins.iter().filter(|w| w.monitor == m.id && !w.minimized && w.pid != std::process::id()) {
                let eligible = global || st.space_key(w).is_some_and(|key| b.fill_apps.includes(key));
                let max = lunet_platform::wins::maximized(w.hwnd);
                if !max && (behind.is_some() || !lunet_platform::wins::reaches(w.hwnd, m.id, (m.x, y, m.x + m.w, y + 1))) {
                    continue;
                }
                // A snip must not recolour the bar or resize an underlying app.
                if !max && lunet_platform::wins::capture_surface(w) { continue; }
                if selective && eligible && max { targets.push(w); }
                behind.get_or_insert((w.hwnd, eligible && (global || max)));
                if global { break; }
            }
        }
        self.insets.sync(m, top, height, &targets);
        let limit = if top { m.y + height } else { m.y + m.h - height };
        let reserved = behind.is_some_and(|(id, eligible)| {
            eligible && lunet_platform::wins::Insets::clear_for_bar(id, top, limit)
        });
        let changed = reserved != self.gutter.is_some();
        self.sync_gutter(st, reserved)?;
        Ok(changed)
    }

    pub(crate) fn sync_gutter(&mut self, st: &State, reserved: bool) -> Result<()> {
        let want = reserved && st.cfg.bar.island_fill && !st.cfg.bar.continuous;
        if want == self.gutter.is_some() { return Ok(()); }
        let layers = self.bars.Parent()?.Children()?;
        if want {
            let (glass, carrier) = Self::make_band(&self.gfx, st, &self.m, self.scale)?;
            glass.strip_layers(false, false, 0., false)?;
            let bg = self.gutter_color.unwrap_or(st.pal.solid).alpha(1.);
            glass.tint_to(bg, bg, false)?;
            if self.side != Side::Here { carrier.stow()?; }
            layers.InsertBelow(&carrier.visual, &self.bars)?;
            self.gutter = Some((glass, carrier));
        } else if let Some((_, carrier)) = self.gutter.take() {
            layers.Remove(&carrier.visual)?;
        }
        for (_, s) in &mut self.bar {
            if s.island_bg.is_some() {
                s.clear_island_background()?;
                s.glass.style(&self.style, &st.glass_palette(false))?;
            }
        }
        self.tint_clock = TintClock::default();
        Ok(())
    }

    pub fn tint_gutter(&mut self, st: &State, edge: lunet_core::color::Color) -> bool {
        let Some((glass, _)) = &self.gutter else { return false };
        let from = self.gutter_color.unwrap_or(st.pal.solid);
        if self.gutter_color.is_some() && (edge.r-from.r).abs().max((edge.g-from.g).abs()).max((edge.b-from.b).abs()) < 0.028 {
            return false;
        }
        if glass.tint_to(from, edge.alpha(1.), st.look.animations).is_err() { return false; }
        self.gutter_color = Some(edge);
        true
    }

    /// Switch the strip in place. The settings sheet and its backdrop stay on
    /// the same compositor surface, preserving scroll position and keyboard focus.
    pub fn switch_bar(&mut self, st: &State) -> Result<()> {
        if st.cfg.bar.continuous == self.band.is_some() { return Ok(()); }
        let layers = self.bars.Parent()?.Children()?;
        if st.cfg.bar.continuous {
            let (glass, carrier) = Self::make_band(&self.gfx, st, &self.m, self.scale)?;
            glass.style(self.strip_style(), &st.glass_palette(true))?;
            if self.side != Side::Here { carrier.stow()?; }
            layers.InsertBelow(&carrier.visual, &self.bars)?;
            self.band = Some((glass, carrier));
        } else if let Some((_, carrier)) = &self.band {
            layers.Remove(&carrier.visual)?;
            self.band = None;
        }
        self.strip_config = None;
        for (_, s) in &mut self.bar {
            s.clear_island_background()?;
            s.glass.style(&self.style, &st.glass_palette(false))?;
            if self.band.is_none() { s.glass.decorate(true)?; }
        }
        Ok(())
    }
    /// Resize the existing desktop reservation in place. Destroying the
    /// AppBar first briefly expands the desktop, then snaps its icons to
    /// another grid when Explorer sees the replacement window.
    pub fn rescale_bar(&mut self, st: &State) -> Result<()> {
        let scale = self.m.scale * st.bar_factor(&self.m);
        let layers = self.bars.Parent()?.Children()?;
        let mut next = if st.cfg.bar.continuous || self.gutter.is_some() {
            let (glass, carrier) = Self::make_band(&self.gfx, st, &self.m, scale)?;
            if self.side != Side::Here { carrier.stow()?; }
            if st.cfg.bar.continuous {
                glass.style(self.strip_style(), &st.glass_palette(true))?;
            } else {
                glass.strip_layers(false, false, 0., false)?;
                let bg = self.gutter_color.unwrap_or(st.pal.solid).alpha(1.);
                glass.tint_to(bg, bg, false)?;
            }
            Some((glass, carrier))
        } else { None };
        if let Some((_, c)) = &next { layers.InsertBelow(&c.visual, &self.bars)?; }
        for (_, c) in self.band.take().into_iter().chain(self.gutter.take()) {
            layers.Remove(&c.visual)?;
        }
        if st.cfg.bar.continuous { self.band = next.take(); } else { self.gutter = next; }
        self.remove_lights();
        self.scale = scale;
        self.ctx.w = self.m.w as f32 / scale;
        self.ctx.h = self.m.h as f32 / scale;
        self.material = None;
        self.strip_config = None;
        self.tint_clock = TintClock::default();
        self.unseen = true;
        Ok(())
    }

    fn shadow(st: &State) -> f32 {
        if st.pal.dark {
            1.0
        } else {
            0.55
        }
    }
    /// Pixels of the window as units of the interface.
    pub fn point(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.scale, y as f32 / self.scale)
    }
    /// Pixels of the desktop as units of the interface on this screen.
    pub fn desktop_point(&self, sx: i32, sy: i32) -> (f32, f32) {
        self.point(sx - self.m.x, sy - self.m.y)
    }

    /// Keep our own sheets, flyouts and tooltips out of the screen sample.
    /// Fixed styles have no reason to read back screen pixels.
    pub fn wants_tint(&self, shown: &Shown) -> bool {
        self.side == Side::Here && (self.gutter.is_some() || self.strip_config.is_some_and(|b|
            b.style == lunet_core::config::StripStyle::Adaptive && b.color.is_none()))
            && ![&shown.panel, &shown.shelf, &shown.menu, &shown.picker, &shown.tip].into_iter()
                .flatten().any(|p| p.monitor == self.m.id)
    }

    pub fn invalidate_style(&mut self) {
        self.strip_config = None;
        for (_, s) in &mut self.bar {
            s.island_bg = None;
        }
    }
    /// Rebind after Explorer or DWM starts, without replacing any visible
    /// windows, appbar registration or input handles.
    pub fn renew_backdrop(&mut self) {
        win::bind_backdrop(self.show);
        self.material = None;
        self.invalidate_style();
    }
    /// Explorer and a display driver reset can hide one of our two HWNDs.
    /// Repair only a mismatched one, preserving the Z order of real menus.
    pub fn reconcile_visibility(&self, hidden_for_game: bool) {
        let show = self.side != Side::Gone;
        if show && !win::is_visible(self.show) {
            win::visible(self.show, true);
        }
        let input = !hidden_for_game || self.shelf.is_some() || self.stacks.iter().any(Option::is_some) || self.switching();
        if input != win::is_visible(self.input) {
            win::visible(self.input, input);
        }
    }
    pub fn light(&self, slot: Option<Slot>, at: Option<(f32, f32)>, animate: bool) {
        let pos = at.map(|(x, y)| (x * self.scale, y * self.scale));
        let point = |s: &Surface, id| {
            let _ = s.glass.point_light(pos.filter(|_| slot == Some(id)), self.scale, animate);
        };
        for (i, s) in &self.bar {
            point(s, Slot::Bar(*i));
        }
        for id in [Slot::Menu, Slot::Pop, Slot::Sheet, Slot::Shelf] {
            if let Some(s) = self.surface(id) {
                point(s, id);
            }
        }
    }
    pub fn tint_bar(&mut self, st: &State, to: lunet_core::color::Color) {
        let from = self.bar_color.unwrap_or(st.glass_palette(true).solid);
        if self.strip_config.is_some_and(|b| b.style != lunet_core::config::StripStyle::Adaptive || b.color.is_some()) {
            // Keep the latest sample ready when the next scene uses adaptive colour.
            self.bar_color = Some(to);
            return;
        }
        if (to.r - from.r).abs().max((to.g - from.g).abs()).max((to.b - from.b).abs()) < 0.016 {
            return;
        }
        let target=self.strip_config.map_or(to,|b|st.styled_tint(self.m.id,b,to));
        if let Some((band, _)) = &self.band {
            let _ = band.tint_to(from, target, st.look.animations);
        } else {
            for (_, s) in &self.bar {
                if s.island_bg.is_some() {
                    let _ = s.glass.tint_to(from, target, st.look.animations);
                }
            }
        }
        self.bar_color = Some(to);
    }

    pub fn restyle(&mut self, st: &State, motion: Motion, solid: bool, wall: Option<&Rc<Wall>>) -> Result<()> {
        // Rebinding a host backdrop briefly exposes the unblurred desktop. Palette
        // and content edits can keep the running effect and the last adaptive sample.
        let generation = self.gfx.generation();
        let palette = st.glass_palette(true);
        // Only the reserved bar gets the common, already blurred wallpaper frame.
        // Keep application menus and settings on the user's live backdrop.
        let live = !solid && st.cfg.look.glass == lunet_core::config::Glass::Live && lunet_platform::util::win11();
        let stable = wall.filter(|_| live && st.cfg.bar.stable_blur);
        let wall = wall.filter(|_| !live);
        let same_source = match (&self.style.backdrop, solid, wall) {
            (Backdrop::Solid, true, _) | (Backdrop::Live, false, None) => true,
            (Backdrop::Wallpaper(_), false, Some(b)) => self.wall.as_ref().is_some_and(|old| Rc::ptr_eq(old, b)),
            _ => false,
        };
        let material = (generation, st.obsidian(), st.pal);
        let reuse = same_source && self.material.is_some_and(|(device, obsidian, old)| {
            device == generation && obsidian == st.obsidian() && old.dark == st.pal.dark
                && (!solid || old.solid == st.pal.solid)
        });
        if !reuse {
            self.wall = None;
            let backdrop = match wall {
                _ if solid => Backdrop::Solid,
                Some(b) => {
                    let brush = b.layer.brush().cast()?;
                    self.wall = Some(b.clone());
                    Backdrop::Wallpaper(brush)
                }
                None => Backdrop::Live,
            };
            self.style = GlassStyle::new(&self.gfx, backdrop, self.scale, Self::shadow(st))?;
            self.strip_config = None;
            if !st.obsidian() { self.bar_color = None; }
        }
        let new_wall = match (&self.stable_wall, stable) {
            (Some((prev, _)), Some(b)) => !Rc::ptr_eq(prev, b) || prev.layer.stale(),
            (None, None) => false,
            _ => true,
        };
        if new_wall || !reuse {
            self.stable_wall = match stable {
                Some(b) => {
                    let style = GlassStyle { backdrop: Backdrop::Wallpaper(b.layer.brush().cast()?),
                        shadow: self.style.shadow.clone(), shadow_reach: self.style.shadow_reach };
                    Some((b.clone(), style))
                }
                None => None,
            };
            if let Some((band, _)) = &self.band {
                band.style(self.strip_style(), &palette)?;
                self.strip_config = None;
            }
        }
        let retint = reuse && self.material != Some(material);
        let sample = self.bar_color;
        let mid = self.m.id;
        let tint = |glass: &Glass, b| glass.tint_to(palette.solid, st.styled_tint(mid, b, st.strip_tint(b, sample)), st.look.animations);
        if retint {
            if let (Some((band, _)), Some(b)) = (&self.band, self.strip_config) { tint(band, b)?; }
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.shelf, &mut self.sheet, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()).chain(self.stacks.iter_mut().flatten()) {
            let view = cx.for_view(&s.what, &self.m);
            if reuse && (!retint || s.island_bg.is_some()) {
                if let Some(b) = s.island_bg.filter(|_| retint) { tint(&s.glass, b)?; }
                s.redo_content(&view)?;
            } else {
                s.redo(&view, &self.style)?;
            }
        }
        self.material = Some(material);
        self.target = None;
        Ok(())
    }

    /// Keep maximised windows off the bar.
    pub fn reserve(&mut self, st: &State, on: bool) {
        self.allow_room = on;
        let was_reserved = self.strip.is_some();
        let reserve = on && st.cfg.bar.reserves_space();
        let next = reserve.then(|| (st.cfg.bar.edge == Edge::Top, layout::strip_px(st, self.scale)));
        self.insets.changing_strip(&self.m, next, &st.wins);
        if let Some((top, height)) = next {
            self.strip.get_or_insert_with(|| Strip::new(self.show, win::STRIP)).set(&self.m, top, height);
            self.strip_at = Some(Instant::now());
        } else {
            self.strip = None;
            self.strip_at = None;
        }
        if was_reserved != reserve && self.stable_wall.is_some() {
            if let Some((band, _)) = &self.band {
                let _ = band.style(self.strip_style(), &st.glass_palette(true));
                self.strip_config = None;
            }
        }
        let _ = self.update_gutter(st);
        self.sync_gap(st);
    }
    /// Re-apply the reserved strip if Explorer dropped it from this screen's work area.
    pub fn check_strip(&mut self, st: &State) {
        if self.strip.is_none() || self.strip_at.is_some_and(|t| t.elapsed() < Duration::from_millis(300)) {
            return;
        }
        let height = layout::strip_px(st, self.scale);
        let top = st.cfg.bar.edge == Edge::Top;
        let Some(work) = lunet_platform::taskbar::work_area(self.m.id) else { return; };
        if lunet_platform::taskbar::strip_uncovered(work, &self.m, top, height) {
            self.reserve(st, true);
        } else {
            self.insets.repair_reserved(&self.m, work, &st.wins);
        }
    }
    /// The part of the monitor the bar needs, down to the edge: `left, top, right, bottom`.
    pub fn area(&self, st: &State) -> (i32, i32, i32, i32) {
        let depth = if self.full_width() { layout::strip_height(st) } else { layout::STRIP + 4.0 - layout::MARGIN };
        let (m, h) = (&self.m, (depth * self.scale).round() as i32);
        match st.cfg.bar.edge {
            Edge::Bottom => (m.x, m.y + m.h - h, m.x + m.w, m.y + m.h),
            Edge::Top => (m.x, m.y, m.x + m.w, m.y + h),
        }
    }
    pub fn forget_strip(&mut self) {
        self.strip = None;
        self.strip_at = None;
    }

    fn scene(&self, st: &State, what: Option<&What>) -> lunet_core::config::Strip {
        let scenes = &st.cfg.bar.backgrounds;
        let b = match what {
            _ if scenes[6].enabled && st.battery.is_some_and(|b| b.saver) => scenes[6],
            Some(What::Switcher) if scenes[5].enabled => scenes[5],
            Some(What::Start) if scenes[4].enabled && !st.draft(Field::Search).trim().is_empty() => scenes[4],
            Some(What::Start) if scenes[3].enabled => scenes[3],
            _ if scenes[1].enabled || scenes[2].enabled => {
                let (visible, maximized, overrides) = st.strip_windows(self.m.id);
                if scenes[2].enabled && maximized { overrides[1].unwrap_or(scenes[2]) }
                else if scenes[1].enabled && (visible || maximized) { overrides[0].unwrap_or(scenes[1]) }
                else { scenes[0] }
            }
            _ => scenes[0],
        };
        st.bar_scene(self.m.id, b)
    }
    pub fn scene_changed(&self, st: &State, shown: &Shown) -> bool {
        let panel = shown.panel.as_ref().filter(|p| p.monitor == self.m.id);
        self.strip_config != Some(self.scene(st, panel.map(|p| &p.what)))
    }
    fn background(&mut self, st: &State, what: Option<&What>) -> Result<()> {
        let b = self.scene(st, what);
        if self.strip_config == Some(b) { return Ok(()) }
        if let Some((band, _)) = &self.band {
            let material = BarMaterial { monitor:self.m.id, style: self.strip_style(), scale: self.scale, sample: self.bar_color,
                cast_shadow: false, over_fill: false };
            Self::paint_bar(st, material, band, self.strip_config, b)?;
        }
        self.strip_config = Some(b);
        Ok(())
    }

    // Same scene data for the continuous strip and each floating island.
    // Rebuild brushes only when the resolved style changes.
    fn paint_bar(st: &State, material: BarMaterial<'_>, band: &Glass,
        prev: Option<lunet_core::config::Strip>, b: lunet_core::config::Strip) -> Result<()> {
        use lunet_core::config::StripStyle::*;
        use lunet_core::tools::Feature as F;
        let BarMaterial { monitor, style, scale, sample, cast_shadow, over_fill } = material;
        let bg = st.glass_palette(true).solid;
        let tint = st.styled_tint(monitor, b, st.strip_tint(b, sample));
        let design = st.on(F::Style);
        let shape = st.cfg.tools.shape;
        let lens = if st.on(F::Refraction) && !st.reduced() { shape.lens } else { 0 };
        let blurred = |p: lunet_core::config::Strip| p.blur_radius > 0. && (matches!(p.style, Blur | Acrylic) || (p.style == Adaptive && (!st.obsidian() || lens > 0 || design)));
        let blur = blurred(b);
        let animate = prev.is_some() && st.look.animations;
        if blur && prev.is_none_or(|p| !blurred(p) || p.blur_radius != b.blur_radius) {
            // A system without live effects keeps the backdrop installed by style().
            let _ = band.strip_blur(style, b.blur_radius, scale, st.pal.dark, over_fill,lens);
        }
        if prev.is_none_or(|p| p.style != b.style || p.border != b.border || (p.blur_radius > 0.) != (b.blur_radius > 0.)) {
            let shadow = if !cast_shadow || b.style == Clear {
                0.0
            } else if design {
                shape.shade as f32 / 100.
            } else {
                0.58
            };
            let _ = band.edge_width(if design { shape.border as f32 / 25. } else { 1. });
            band.strip_layers(blur, b.border, shadow, animate)?;
        }
        if prev.is_none_or(|p| p.style != b.style || p.color != b.color) {
            band.tint_to(bg, tint, animate)?;
        }
        Ok(())
    }

    /// Bring everything on this screen in line with the state.
    pub fn refresh(&mut self, st: &State, motion: Motion, shown: &Shown, dirty: u32) -> Result<()> {
        let exclude = st.private_mode() && st.cfg.tools.hide_private;
        if self.exclude_capture != Some(exclude) {
            use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};
            if exclude || self.exclude_capture.is_some() {
                unsafe {
                    let _ = SetWindowDisplayAffinity(lunet_platform::util::hwnd(self.show), if exclude { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE });
                }
            }
            self.exclude_capture = Some(exclude);
        }
        let sh = self.gfx.shared.clone();
        let mine = |p: &Option<Panel>| p.clone().filter(|p| p.monitor == self.m.id);
        let (panel, menu, tip) = (mine(&shown.panel), mine(&shown.menu), mine(&shown.picker).or_else(|| mine(&shown.tip)));
        let shelf=mine(&shown.shelf).filter(|_|st.can_shelve());
        use crate::extras::shelf as shf;
        let stacks:[Option<Panel>;7]=std::array::from_fn(|i|{
            if !st.shelf_on(shf::MULTI)||!st.can_shelve()||shown.shelf.is_none(){return None;}
            let (id,r)=st.extra.more.shelf.other(i)?.frame?;
            (id==self.m.id).then_some(Panel{monitor:id,what:What::Deck(crate::views::deck::Deck::Stack(i)),from:r})
        });
        let stacks_appear=stacks.iter().zip(&self.stacks).any(|(want,old)|want.is_some()&&old.is_none());
        let shelf_changed=self.shelf.is_some()!=shelf.is_some();
        self.background(st, panel.as_ref().map(|p| &p.what))?;
        // Audio decorations are optional. Never take down the bar if an
        // older graphics driver rejects a gradient brush.
        if self.sync_lights(st, motion).is_err() { self.remove_lights(); }
        let grown = panel.as_ref().and_then(|p| Some((grows_from(st, &p.what)?, views::size(st, &sh, self.ctx, &p.what))));
        let old_ctx = self.ctx;
        let mut places = layout::with_peek(st, &sh, &mut self.ctx, grown, self.strip_config.is_none_or(|b| b.peek));
        // The number of visible apps can change even if the overflow panel
        // keeps its size, e.g. when a media title becomes shorter.
        let dirty =
            if old_ctx.fit!=self.ctx.fit{views::topic::ALL}
            else if old_ctx.density != self.ctx.density || old_ctx.apps != self.ctx.apps || old_ctx.codex_shortcut != self.ctx.codex_shortcut { dirty | views::topic::APPS | views::topic::PILL | views::topic::LIMITS | views::topic::STATS } else { dirty };
        // Adding a pin changes the width of the whole bar. Keep the switches under the pointer.
        if matches!(panel.as_ref().map(|p| &p.what), Some(What::Quick(Quick::Tray))) {
            let old = self.surface(Slot::Bar(Island::Status)).filter(|s| s.what == What::Quick(Quick::Tray));
            if let (Some(old), Some((_, new))) = (old, places.iter().find(|p| p.0 == Island::Status)) {
                let dx = old.rect.x - new.x;
                let end = places.iter().find(|p| p.0 == Island::ShowDesktop).map_or(self.ctx.w - layout::MARGIN, |p| p.1.x);
                let dx = dx.min(end - new.right());
                places.retain_mut(|(i, r)| {
                    if *i == Island::ShowDesktop { return true; }
                    r.x += dx;
                    *i == Island::Status || (r.x >= layout::MARGIN && r.right() <= end)
                });
            }
        }
        if self.alone {
            if let Some(p) = places.iter_mut().find(|p| p.0 == Island::Pill) {
                p.1.x = ((self.ctx.w - p.1.w) / 2.0).round();
            }
        }
        if let Some((i, x)) = shown.held {
            if let Some(p) = places.iter_mut().find(|p| p.0 == i) {
                p.1.x = x - p.1.w / 2.0;
            }
        }
        let bottom = st.cfg.bar.edge == Edge::Bottom;
        let edge = if bottom { (0.5, 1.0) } else { (0.5, 0.0) };
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let first = self.bar.is_empty();
        let unseen = std::mem::take(&mut self.unseen);

        let mut old = std::mem::take(&mut self.bar);
        for (i, r) in &places {
            let what = panel.as_ref().map(|p| &p.what).filter(|_| grown.is_some_and(|(owner, _)| owner == *i)).cloned().unwrap_or(What::Island(*i));
            match old.iter().position(|b| b.0 == *i) {
                Some(k) => {
                    let (_, mut s) = old.remove(k);
                    let held = shown.held.is_some_and(|h| h.0 == *i) || *i == crate::icon_order::GHOST;
                    let opens = matches!(s.what, What::Island(_)) && !matches!(what, What::Island(_));
                    // Growing swings a little, going back does not.
                    let spring = match panel {
                        _ if held || unseen => None,
                        _ if matches!(what,What::Island(_)) && matches!(s.what,What::Island(_)) && (!st.on(lunet_core::tools::Feature::Resize)||st.reduced())=>None,
                        None if r.w <= s.rect.w && r.h <= s.rect.h => motion.retreat(),
                        _ => motion.panel(),
                    };
                    s.update(&cx, &what, *r, dirty, spring)?;
                    if opens || held {
                        s.glass.lift(0.0, motion.feedback())?;
                        // Panels lie above the other islands.
                        if let Some((_, c)) = self.carriers.iter().find(|c| c.0 == *i) {
                            self.bars.Children()?.Remove(&c.visual)?;
                            self.bars.Children()?.InsertAtTop(&c.visual)?;
                        }
                    }
                    if *i == Island::Apps {
                        s.page.turn(&cx, panel.as_ref().is_some_and(|p| p.what == What::Start))?;
                    }
                    self.bar.push((*i, s));
                }
                None => {
                    // Clock content follows the moving left edge. The right edge
                    // stays in place as the clip reveals the new message.
                    let anchor = if *i == Island::Status { (0.0, edge.1) } else { edge };
                    let s = Surface::new(&cx, &self.style, size, &what, *r, anchor)?;
                    let c = Carrier::new(&self.gfx, &s.glass)?;
                    self.bars.Children()?.InsertAtTop(&c.visual)?;
                    if *i == crate::icon_order::GHOST {
                        s.glass.show()?;
                    } else if first || !self.side.shows(*i) {
                        c.stow()?;
                        s.glass.show()?;
                    } else {
                        s.glass.pop_in(px(*r, self.scale).center_point(), motion.popover())?;
                    }
                    self.carriers.push((*i, c));
                    self.bar.push((*i, s));
                }
            }
        }
        for (i, s) in old {
            let c = self.carriers.iter().position(|c| c.0 == i).map(|k| self.carriers.remove(k).1);
            // The real button reappears in the destination on this frame.
            // Retiring a second, fading copy would look like a duplicated icon.
            if i == crate::icon_order::GHOST {
                if let Some(c) = c { self.bars.Children()?.Remove(&c.visual)?; }
                continue;
            }
            s.glass.pop_out(motion.popover())?;
            self.leaving.push((s, c));
        }

        for (i, s) in &mut self.bar {
            if *i == Island::Pill {
                let tint = if st.on(lunet_core::tools::Feature::Album) && st.pill() == crate::state::Pill::Media && matches!(s.what, What::Island(_) | What::Player) {
                    st.cover.as_ref().and_then(|c| c.2)
                } else {
                    None
                };
                let _ = s.glass.artwork(tint, st.look.animations && !st.reduced());
            }
            let floating = !matches!(s.what, What::Island(_)) || s.rect.h > layout::strip_height(st) || (*i == Island::Pill && self.alone);
            if self.band.is_some() {
                s.glass.decorate(floating)?;
            } else if floating {
                // Expanded menus keep their own readable panel material.
                if s.island_bg.is_some() {
                    s.clear_island_background()?;
                    s.glass.style(&self.style, &st.surface_palette(&s.what))?;
                }
            } else if let Some(b) = self.strip_config.filter(|b| Some(*b) != s.island_bg) {
                let material = BarMaterial { monitor:self.m.id, style: &self.style, scale: self.scale, sample: self.bar_color,
                    cast_shadow: *i != Island::Status, over_fill: self.gutter.is_some() };
                Self::paint_bar(st, material, &s.glass, s.island_bg, b)?;
                s.island_bg = Some(b);
            }
        }
        if first {
            self.carry(st, motion, None, |i| self.side.shows(i).then_some(true));
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };

        // An embedded player may have replaced the original artwork. Apply
        // feedback to the restored icon, never to the real window or its preview.
        if let Some((island, action)) = self.launch_pending.take() {
            if let Some(widget) = self.surface(Slot::Bar(island)) {
                let _ = widget.page.poke(&cx, crate::ui::LAUNCH_ICON, action);
            }
        }
        // What floats: at most one popover, one sheet, one menu, one tooltip.
        let floating = |p: &Option<Panel>, sheet: bool| p.clone().filter(|p| grown.is_none() && in_the_middle(&p.what) == sheet);
        let apps = places.iter().find(|i| i.0 == Island::Apps && st.cfg.bar.magnify).map(|i| i.1);
        let rect_of = |p: &Panel, cx: &Cx| {
            let s = views::size(st, &sh, cx.ctx, &p.what);
            match &p.what {
                What::Deck(crate::views::deck::Deck::Stack(_))=>shf::fit(p.from,cx.ctx.w,cx.ctx.h),
                What::Deck(crate::views::deck::Deck::Shelf) => {
                    let saved=st.extra.more.shelf.frame;
                    let size=saved.map_or(s,|(_,r)|(r.w,r.h));
                    let r=saved.filter(|(id,_)| *id==self.m.id).map(|(_,r)|r)
                        .unwrap_or_else(||layout::above(st,cx.ctx,p.from,size,10.));
                    let mut r = r;
                    if st.extra.more.shelf.preview.is_some(){
                        r.w=r.w.max(s.0);r.h=r.h.max(s.1);
                    }else if st.extra.more.shelf.expanded {
                        r.w = r.w.max(350.);
                        r.h = r.h.max(s.1.min(360.));
                    }
                    crate::extras::shelf::fit(r,cx.ctx.w,cx.ctx.h)
                }
                What::Settings(_) => {
                    let mut r = layout::middle(cx.ctx, s);
                    if let Some((_, x, y)) = st.settings_origin.filter(|(id, _, _)| *id == self.m.id) {
                        r.x = x.clamp(0., (cx.ctx.w - r.w).max(0.));
                        r.y = y.clamp(0., (cx.ctx.h - r.h).max(0.));
                    }
                    r
                }
                w if in_the_middle(w) => layout::middle(cx.ctx, s),
                What::Start => layout::start(st, cx.ctx, s),
                What::Menu(_) => layout::at(st, cx.ctx, p.from.x * self.scale / cx.scale, p.from.y * self.scale / cx.scale, s),
                // Magnified apps reach above the bar.
                What::Tip(_) => layout::above(st, cx.ctx, p.from, s, if apps.is_some_and(|a| a.contains(p.from.cx(), p.from.cy())) { 19.0 } else { 9.0 }),
                w if st.cfg.bar.floating_panels && panel_owner(w).is_some() => layout::popover(st, cx.ctx, p.from, s),
                _ => layout::above(st, cx.ctx, p.from, s, 10.0),
            }
        };
        let preview_dy = if bottom { 7.0 } else { -7.0 } * self.scale;
        if stacks_appear || shelf_changed && shelf.is_some(){self.vanish(false); self.raise();}
        let slots = [(&mut self.shelf, shelf, edge), (&mut self.pop, floating(&panel, false), edge), (&mut self.sheet, floating(&panel, true), (0.5, 0.5)), (&mut self.menu, menu, (0.0, 0.0)), (&mut self.tip, tip, edge)];
        let more=self.stacks.iter_mut().zip(stacks).map(|(slot,p)|(slot,p,edge));
        for (slot, want, anchor) in slots.into_iter().chain(more) {
            match (slot.as_mut(), want) {
                (Some(s), Some(p)) => {
                    let cx = cx.for_view(&p.what, &self.m);
                    let r = rect_of(&p, &cx);
                    let jump = matches!(p.what, What::Settings(_) | What::Deck(crate::views::deck::Deck::Shelf | crate::views::deck::Deck::Stack(_))) || (matches!(p.what, What::Menu(_)) && s.what != p.what);
                    // From one app to the next the pointer is waiting for the pictures.
                    let quick = s.what == p.what || crate::views::flows(&s.what,&p.what) || matches!((&s.what, &p.what), (What::Windows(_), What::Windows(_)));
                    let glide = matches!(&p.what, What::Windows(_)) && (s.what != p.what || s.rect != r);
                    if (s.what == What::Start) != (p.what == What::Start)
                        || matches!(s.what, What::Settings(_)) != matches!(p.what, What::Settings(_)) {
                        let palette = st.surface_palette(&p.what);
                        if p.what == What::Start {
                            let tint = palette.solid.alpha(0.50);
                            s.glass.tint_to(tint,tint,false)?;
                        } else { s.glass.style(&self.style,&palette)?; }
                    }
                    s.update(&cx, &p.what, r, dirty, if jump { None } else { motion.follow().filter(|_| quick).or(motion.panel()) })?;
                    if glide {
                        // Bind the incoming live images to the current spring before
                        // the first moving frame. Never wait at the destination.
                        let list: Vec<_> = s.page.out.thumbs.iter().map(|(h, bounds)|
                            (*h, px(bounds.offset(r.x, r.y), cx.scale))).collect();
                        self.thumbs.follow_preview(&list, 9.0 * cx.scale, &s.glass);
                    }
                }
                (None, Some(p)) => {
                    let cx = cx.for_view(&p.what, &self.m);
                    let r = rect_of(&p, &cx);
                    let s = Surface::new(&cx, &self.style, size, &p.what, r, anchor)?;
                    if matches!(p.what,What::Deck(crate::views::deck::Deck::Shelf|crate::views::deck::Deck::Stack(_))){
                        self.panels.Children()?.InsertAtBottom(&s.glass.root)?;
                    }else{self.panels.Children()?.InsertAtTop(&s.glass.root)?;}
                    let at = match &p.what {
                        What::Menu(_) => (p.from.x * self.scale / cx.scale, p.from.y * self.scale / cx.scale),
                        What::Start => (r.cx(), if bottom { r.bottom() } else { r.y }),
                        _ if anchor == (0.5, 0.5) => (r.cx(), r.cy()),
                        _ => (p.from.cx(), if bottom { r.bottom() } else { r.y }),
                    };
                    if !st.shelf_on(shf::ANIMATE) && matches!(p.what,What::Deck(crate::views::deck::Deck::Shelf|crate::views::deck::Deck::Stack(_))) || shown.relocating_settings && matches!(p.what, What::Settings(_) | What::Deck(crate::views::deck::Deck::Shelf)) {
                        s.glass.show()?;
                    } else if matches!(p.what, What::Windows(_)) {
                        let time = motion.popover().mul_f32(1.4);
                        let list: Vec<_> = s.page.out.thumbs.iter().map(|(h, bounds)|
                            (*h, px(bounds.offset(r.x, r.y), cx.scale))).collect();
                        self.thumbs.enter_preview(&list, 9.0 * cx.scale, preview_dy, time);
                        s.glass.preview(true,preview_dy,time)?;
                    } else {
                        let time = if p.what == What::Switcher { motion.popover().mul_f32(0.6) } else { motion.popover() };
                        s.glass.pop_in((at.0 * cx.scale, at.1 * cx.scale), time)?;
                    }
                    *slot = Some(s);
                }
                (Some(_), None) => {
                    let s = slot.take().unwrap();
                    if !st.shelf_on(shf::ANIMATE) && matches!(s.what,What::Deck(crate::views::deck::Deck::Shelf|crate::views::deck::Deck::Stack(_))) || shown.relocating_settings && matches!(s.what, What::Settings(_) | What::Deck(crate::views::deck::Deck::Shelf)) {
                        s.glass.hide()?;
                    } else if matches!(s.what, What::Windows(_)) {
                        let time = motion.popover().mul_f32(1.1);
                        self.thumbs.leave_preview(preview_dy, time);
                        s.glass.preview(false,preview_dy,time)?;
                    } else {
                        s.glass.pop_out(motion.popover().mul_f32(0.8))?;
                    }
                    self.leaving.push((s, None));
                }
                (None, None) => {}
            }
        }
        if let Some(s)=&self.shelf {
            let dim=if st.shelf_on(shf::OPACITY){st.extra.more.shelf.dim}else{0};
            s.glass.root.SetOpacity(1.-dim as f32/100.)?;
        }
        for (i,slot) in self.stacks.iter().enumerate(){
            if let (Some(s),Some(other))=(slot,st.extra.more.shelf.other(i)){
                s.glass.root.SetOpacity(if st.shelf_on(shf::OPACITY){1.-other.dim as f32/100.}else{1.})?;
            }
        }
        self.haul(st, motion, shown.cargo.as_ref(), dirty)?;
        if self.cargo.is_none() {
            self.pictures(motion);
        }
        self.mask(st);
        Ok(())
    }

    /// The picture of a carried window, if any of it is on this screen.
    fn card(&self, c: &Cargo) -> Option<Rect> {
        let (x, y) = self.point(c.at.0 - self.m.x, c.at.1 - self.m.y);
        let (w, h) = views::widgets::PREVIEW;
        let r = rect(x - c.grip.0, y - c.grip.1, w, h);
        (r.right() > 0.0 && r.x < self.ctx.w && r.bottom() > 0.0 && r.y < self.ctx.h).then_some(r)
    }
    pub fn concerns(&self, c: &Cargo) -> bool {
        c.to.is_some_and(|l| l.monitor == self.m.id) || self.card(c).is_some()
    }
    /// The pointer moves with a window, or without one again. Screens next to each other each show
    /// their part of the picture.
    pub fn haul(&mut self, st: &State, motion: Motion, cargo: Option<&Cargo>, dirty: u32) -> Result<()> {
        if cargo.is_none() && self.cargo.is_none() && self.target.is_none() {
            return Ok(());
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let card = cargo.and_then(|c| Some((What::Carried(c.win), self.card(c)?)));
        match (self.cargo.as_mut(), &card) {
            (Some(s), Some((what, r))) => s.update(&cx, what, *r, dirty, None)?,
            (None, Some((what, r))) => {
                // At once: it takes the place of what the pointer was on.
                let s = Surface::new(&cx, &self.style, size, what, *r, (0.0, 0.0))?;
                self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                s.glass.show()?;
                self.cargo = Some(s);
            }
            (Some(_), None) => {
                let s = self.cargo.take().unwrap();
                s.glass.pop_out(motion.popover())?;
                self.leaving.push((s, None));
                self.thumbs.clear();
                self.thumbs_for.clear();
            }
            (None, None) => {}
        }
        if self.cargo.is_some() {
            self.thumbs_at = None;
            self.thumbs_for.clear();
            let list = self.wanted_pictures();
            self.thumbs.show(&list, 9.0 * self.scale);
        }

        let k = self.scale;
        let to = cargo.and_then(|c| c.to).filter(|l| l.monitor == self.m.id).map(|l| l.seen.offset(-self.m.x as f32, -self.m.y as f32).inset(3.0 * k, 3.0 * k));
        match (to, &self.target) {
            (Some(to), t) => {
                if t.is_none() {
                    let accent = st.pal.accent;
                    let f = [Frame::new(&self.gfx, size, (2.0 * k).round(), accent)?, Frame::new(&self.gfx, size, 0.0, accent.alpha(0.12))?];
                    for f in &f {
                        self.panels.Children()?.InsertAtBottom(&f.visual)?;
                    }
                    self.target = Some(f);
                }
                for f in self.target.iter().flatten() {
                    // It opens out of the picture.
                    if let (None, Some((_, r))) = (f.at(), &card) {
                        f.go(px(*r, k), 15.0 * k, None, motion.popover())?;
                    }
                    f.go(to, 11.0 * k, motion.follow(), motion.popover())?;
                }
            }
            (None, Some(t)) => {
                for f in t {
                    f.hide(motion.popover())?;
                }
            }
            (None, None) => {}
        }
        Ok(())
    }
    /// The open popover and what is between it and the edge, on the desktop.
    pub fn nest(&self, st: &State) -> Option<Rect> {
        let r = self.pop.as_ref()?.rect;
        let r = if st.cfg.bar.edge == Edge::Bottom { rect(r.x, r.y, r.w, self.ctx.h - r.y) } else { rect(r.x, 0.0, r.w, r.bottom()) };
        Some(px(r, self.scale).offset(self.m.x as f32, self.m.y as f32))
    }
    /// Drop the thumbnail composition device after a display or graphics reset and refresh any open preview.
    pub fn recover_thumbs(&mut self) {
        self.thumbs.recover();
        self.thumbs_for.clear();
        let list = self.wanted_pictures();
        if list.is_empty() {
            self.thumbs_at = None;
        } else {
            self.thumbs_for = list;
            self.thumbs_at = Some(Instant::now());
        }
    }
    /// Rebuild thumbnails only when their composition device has been lost.
    pub fn check_thumbs(&mut self) {
        if !self.thumbs.healthy() {
            self.recover_thumbs();
        }
    }
    /// DWM thumbnails belong to popovers and the switcher only. Minimize and
    /// restore never share the preview tree with Windows' own transition.
    fn pictures(&mut self, motion: Motion) {
        let list = self.wanted_pictures();
        if list.is_empty() && self.thumbs_at.is_none() && self.thumbs_for.is_empty() && self.thumbs.idle() { return; }
        if self.thumbs.leaving() {
            self.thumbs_at = None;
            self.thumbs_for.clear();
            if list.is_empty() && self.pop.is_none() && self.sheet.is_none() { return; }
            self.thumbs.hide();
        }
        let now = Instant::now();
        let there = self.pop.as_ref().map_or(Duration::ZERO, |s| s.glass.left(now));
        let delay = if self.sheet.is_some() { motion.content_out() / 2 } else {
            // Show live frames early without waiting through the full popover transition.
            motion.popover().max(there).min(Duration::from_millis(48))
        };
        match plan_thumbs(&list, self.thumbs.shows(&list), self.thumbs_at, &self.thumbs_for, now, delay) {
            ThumbPlan::Clear => {
                self.thumbs.hide();
                self.thumbs_at = None;
                self.thumbs_for.clear();
            }
            ThumbPlan::Shown => {
                self.thumbs_at = None;
                self.thumbs_for.clear();
            }
            ThumbPlan::Keep => {}
            ThumbPlan::Wait(at) => {
                if !self.thumbs.any(&list) {
                    // The windows of another app, whose panel this was a moment ago.
                    self.thumbs.hide();
                }
                self.thumbs_for = list;
                self.thumbs_at = Some(at);
            }
        }
    }
    #[cfg(test)]
    pub fn no_window_previews(&self) -> bool {
        self.thumbs.idle() && self.thumbs_at.is_none() && self.wanted_pictures().is_empty()
    }
    fn wanted_pictures(&self) -> Vec<(isize, Rect)> {
        let k = self.scale;
        [&self.sheet, &self.pop, &self.cargo].into_iter().flatten().flat_map(|s| s.page.out.thumbs.iter().map(move |(h, r)| (*h, px(r.offset(s.rect.x, s.rect.y), k)))).collect()
    }

    pub fn space_pending(&self) -> bool { self.insets.pending() }

    pub fn full_width(&self) -> bool {
        self.band.is_some() || self.gutter.is_some() || self.strip.is_some()
    }

    pub fn gap_band(&self, st: &State) -> Option<crate::gap::Band> {
        if !self.allow_room || self.full_width() || st.cfg.bar.continuous ||
            self.side != Side::Here || self.kept_off { return None; }
        let m = &self.m;
        let height = layout::strip_px(st, self.scale);
        let y = if st.cfg.bar.edge == Edge::Bottom { m.y + m.h - height } else { m.y };
        Some((m.x, y, m.x + m.w, y + height))
    }

    fn sync_gap(&self, st: &State) {
        crate::gap::update(self.input, self.gap_band(st));
    }

    /// Take clicks exactly where there is glass.
    fn switching(&self) -> bool {
        self.sheet.as_ref().is_some_and(|s| s.what == What::Switcher)
    }
    fn mask(&mut self, st: &State) {
        self.sync_gap(st);
        let k = self.scale;
        let mut v: Vec<_> = vec![];
        // Keep the game from handling WM_SETCURSOR outside the thumbnails.
        if self.switching() {
            v.push((0, 0, self.m.w, self.m.h, 0));
        }
        if self.full_width() && self.side == Side::Here {
            let h = layout::strip_px(st, k);
            let y = if st.cfg.bar.edge == Edge::Bottom { self.m.h - h } else { 0 };
            v.push((0, y, self.m.w, y + h, 0));
        } else if !st.cfg.bar.continuous && self.side == Side::Here && !self.kept_off && !self.allow_room {
            // When running alongside the Windows taskbar, use the rim only.
            let h = (3.0 * k).round().max(2.0) as i32;
            let y = if st.cfg.bar.edge == Edge::Bottom { self.m.h - h } else { 0 };
            v.push((0, y, self.m.w, y + h, 0));
        }
        if self.side != Side::Here && !self.kept_off {
            // A thread at the edge brings the bar back.
            let strip = (2.0 * k).round().max(2.0) as i32;
            let y = if st.cfg.bar.edge == Edge::Bottom { self.m.h - strip } else { 0 };
            v.push((0, y, self.m.w, y + strip, 0));
        }
        let resting: Vec<Rect> = self.bar.iter().filter(|b| self.side.shows(b.0) && matches!(b.1.what, What::Island(_))).filter_map(|b| self.to_the_edge(st, b.0, b.1.rect)).collect();
        for r in resting {
            let r = px(r, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, 0));
        }
        for s in self.bar.iter().filter(|b| self.side.shows(b.0)).map(|b| &b.1).chain([&self.pop, &self.shelf, &self.sheet, &self.menu].into_iter().flatten()).chain(self.stacks.iter().flatten()) {
            let k = view_scale(&s.what, self.scale, self.m.scale);
            if let Some(a) = s.page.out.toast {
                let t = px(a.offset(s.rect.x,s.rect.y),k);
                v.push((t.x as i32,t.y as i32,t.right() as i32,t.bottom() as i32,(24.*k) as i32));
            }
            let r = px(s.rect, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, (st.bar_radius(&s.what, s.rect.h) * k) as i32));
        }
        if v != self.region {
            let bounds = lunet_core::layout::input_bounds(&v, self.m.w, self.m.h);
            if bounds != self.input_bounds {
                win::place(self.input, self.m.x + bounds.0, self.m.y + bounds.1, bounds.2, bounds.3);
                self.input_bounds = bounds;
            }
            win::region(self.input, (bounds.0, bounds.1), &v);
            self.region = v;
        }
    }

    /// The part between the middle of an island and the edge of the screen. It belongs to the island
    /// too: the edge is easy to hit, and the pointer is there when it has called the bar. The button for the
    /// desktop has all of its corner.
    fn to_the_edge(&self, st: &State, i: Island, r: Rect) -> Option<Rect> {
        if st.cfg.bar.continuous && matches!(i, Island::Apps | Island::Tray | Island::Status | Island::Controls(_)) {
            let h = layout::strip_height(st);
            let y = if st.cfg.bar.edge == Edge::Bottom { self.ctx.h - h } else { 0.0 };
            return Some(rect(r.x, y, r.w, h));
        }
        if i == Island::ShowDesktop {
            let h = layout::strip_height(st);
            let y = if st.cfg.bar.edge == Edge::Bottom { self.ctx.h - h } else { 0.0 };
            return Some(rect(r.x, y, self.ctx.w - r.x, h));
        }
        Some(match st.cfg.bar.edge {
            Edge::Bottom => rect(r.x, r.cy(), r.w, self.ctx.h - r.cy()),
            Edge::Top => rect(r.x, 0.0, r.w, r.cy()),
        })
    }

    /// The places whose list changed under its chrome since anyone asked.
    pub fn swapped(&mut self) -> Vec<Slot> {
        let mut out = vec![];
        for (i, s) in &mut self.bar {
            if std::mem::take(&mut s.swapped) {
                out.push(Slot::Bar(*i));
            }
        }
        for (slot, s) in [(Slot::Shelf,&mut self.shelf),(Slot::Pop, &mut self.pop), (Slot::Sheet, &mut self.sheet), (Slot::Menu, &mut self.menu)] {
            if let Some(s) = s {
                if std::mem::take(&mut s.swapped) {
                    out.push(slot);
                }
            }
        }
        for s in [&mut self.tip, &mut self.cargo].into_iter().flatten() {
            s.swapped = false;
        }
        out
    }
    pub fn surface_scale(&self, slot: Slot) -> f32 {
        self.surface(slot).map_or(self.scale, |s| view_scale(&s.what, self.scale, self.m.scale))
    }
    pub fn surface(&self, s: Slot) -> Option<&Surface> {
        match s {
            Slot::Menu => self.menu.as_ref(),
            Slot::Sheet => self.sheet.as_ref(),
            Slot::Pop => self.pop.as_ref(),
            Slot::Shelf => self.shelf.as_ref(),
            Slot::Stack(i)=>self.stacks.get(i)?.as_ref(),
            Slot::Bar(i) => self.bar.iter().find(|b| b.0 == i).map(|b| &b.1),
        }
    }
    /// Do something to a surface that may paint.
    pub fn with<R>(&mut self, st: &State, motion: Motion, s: Slot, f: impl FnOnce(&Cx, &mut Surface) -> R) -> Option<R> {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let surface = match s {
            Slot::Menu => self.menu.as_mut(),
            Slot::Sheet => self.sheet.as_mut(),
            Slot::Pop => self.pop.as_mut(),
            Slot::Shelf => self.shelf.as_mut(),
            Slot::Stack(i)=>self.stacks.get_mut(i)?.as_mut(),
            Slot::Bar(i) => self.bar.iter_mut().find(|b| b.0 == i).map(|b| &mut b.1),
        }?;
        Some(f(&cx.for_view(&surface.what, &self.m), surface))
    }
    /// What is at a point, from the top layer down.
    pub fn hit(&self, st: &State, x: f32, y: f32) -> Option<(Slot, Option<Place>)> {
        let mut slots = vec![Slot::Menu, Slot::Sheet, Slot::Pop, Slot::Shelf];
        slots.extend((0..7).map(Slot::Stack));
        // An open panel covers its neighbours.
        let (open, rest): (Vec<_>, Vec<_>) = self.bar.iter().filter(|b| self.side.shows(b.0)).partition(|b| !matches!(b.1.what, What::Island(_)));
        slots.extend(open.into_iter().chain(rest).map(|b| Slot::Bar(b.0)));
        slots.into_iter().find_map(|s| {
            let f = self.surface(s)?;
            let below = || {
                let What::Island(i) = f.what else { return None };
                self.to_the_edge(st, i, f.rect)?.contains(x, y).then(|| ((x - f.rect.x).min(f.rect.w - 1.0), f.rect.h / 2.0))
            };
            let k = self.scale / view_scale(&f.what, self.scale, self.m.scale);
            let (lx, ly) = f.local(x * k, y * k).or_else(below)?;
            Some((s, f.page.hit(lx, ly)))
        })
    }
    pub fn spot(&self, s: Slot, p: Place) -> Option<(&Spot, Rect)> {
        let f = self.surface(s)?;
        let k = view_scale(&f.what, self.scale, self.m.scale) / self.scale;
        let r = f.page.place(p)?.offset(f.rect.x, f.rect.y);
        Some((f.page.spot(p)?, rect(r.x * k, r.y * k, r.w * k, r.h * k)))
    }
    pub fn island(&self, i: Island) -> Option<Rect> {
        self.bar.iter().find(|b| b.0 == i).map(|b| b.1.rect)
    }

    /// The pointer is over the apps, at `x` in units of the interface, or no longer there.
    pub fn magnify(&self, x: Option<f32>, motion: Motion) {
        let _ = match x {
            Some(x) => {
                let left = self.island(Island::Apps).map_or(0.0, |r| r.x);
                self.lens.follow((x - left) * self.scale)
            }
            None => Ok(()),
        }
        .and_then(|_| self.lens.strength(x.is_some() as u8 as f32, motion.popover()));
    }
    pub fn lens_to(&self, x: f32) {
        let left = self.island(Island::Apps).map_or(0.0, |r| r.x);
        let _ = self.lens.follow((x - left) * self.scale);
    }

    fn remove_lights(&mut self) {
        if let Some(old) = self.music.take() {
            let _ = old.root.Parent().and_then(|p| p.Children()).and_then(|c| c.Remove(&old.root));
        }
    }

    #[cfg(test)]
    pub(crate) fn exercise_backdrop(&mut self, st: &mut State, motion: Motion) {
        if !lunet_platform::util::win11() { return; }
        use lunet_core::config::{Glass as Setting, Strip, StripStyle};
        let original = (st.cfg.look.glass, st.cfg.bar.stable_blur);
        st.cfg.look.glass = Setting::Live;
        st.cfg.bar.stable_blur = true;
        let pixels = Bitmap::new(64, 36, [19, 43, 88, 255].repeat(64 * 36));
        let original_pixels = Rc::downgrade(&pixels);
        let bmp = Wall::upload(&self.gfx, 1, pixels).unwrap();
        assert!(original_pixels.upgrade().is_none());
        self.restyle(st, motion, false, Some(&bmp)).unwrap();
        assert!(matches!(self.strip_style_for(false).backdrop, Backdrop::Live));
        let Backdrop::Wallpaper(first) = &self.strip_style_for(true).backdrop else { panic!("missing stable source") };
        let first = first.clone();
        for radius in [9., 24., 3., 0., 71., 9.] {
            let style = self.strip_style_for(true);
            let band = &self.band.as_ref().unwrap().0;
            let mat = BarMaterial { monitor:self.m.id, style, scale: self.scale, sample: self.bar_color, cast_shadow: false, over_fill: false };
            let b = Strip { style: StripStyle::Blur, blur_radius: radius, ..Default::default() };
            Self::paint_bar(st, mat, band, self.strip_config, b).unwrap();
            self.strip_config = Some(b);
            self.restyle(st, motion, false, Some(&bmp)).unwrap();
            assert!(matches!(&self.strip_style_for(true).backdrop, Backdrop::Wallpaper(b) if *b == first));
            assert_eq!(self.strip_config, Some(b));
        }
        st.cfg.bar.stable_blur = false;
        self.restyle(st, motion, false, Some(&bmp)).unwrap();
        assert!(matches!(self.strip_style_for(true).backdrop, Backdrop::Live));
        (st.cfg.look.glass, st.cfg.bar.stable_blur) = original;
        self.restyle(st, motion, false, None).unwrap();
    }

    #[cfg(test)]
    pub(crate) fn exercise_lights(&mut self, st: &State, motion: Motion) {
        self.sync_lights(st, motion).unwrap();
        let light = self.music.as_ref().expect("expected an active effect");
        for frame in [[0.1; 5], [1., 0.8, 0.4, 0.5, 0.85], [0.; 5]] {
            light.react(frame, Duration::from_millis(65)).unwrap();
        }
        self.sync_lights(st, Motion { reduced: true, ..motion }).unwrap();
        assert!(self.music.is_none());
    }

    fn sync_lights(&mut self, st: &State, motion: Motion) -> Result<()> {
        let b = &st.cfg.bar;
        if b.music_effect == MusicEffect::Off || motion.reduced || !b.order.contains(&Island::Pill) || st.track.is_none() {
            self.remove_lights();
            return Ok(());
        }
        let color = views::bar::music_color(st);
        let style = LightStyle { effect: b.music_effect, strength: b.music_intensity, color,
            accent: st.pal.accent, top: b.edge == Edge::Top, continuous: b.continuous, gutter: self.gutter.is_some() };
        if self.music.as_ref().is_some_and(|m| m.style == style) { return Ok(()); }
        let (top,bottom) = layout::strip_insets(st, self.scale, self.m.h);
        let area = rect(0., top as f32, self.m.w as f32, (self.m.h-top-bottom) as f32);
        let new = LightShow::new(&self.gfx.compositor, style, area)?;
        new.root.SetOpacity(if self.side == Side::Here { 1. } else { 0. })?;
        self.bars.Parent()?.Children()?.InsertBelow(&new.root, &self.bars)?;
        self.remove_lights();
        self.music = Some(new);
        Ok(())
    }

    pub fn levels(&self, v: &[f32; 5], time: Duration) {
        if let Some(show) = &self.music { let _ = show.react(*v, time); }
        for (_, s) in &self.bar {
            s.page.levels(v, time);
        }
    }
    pub fn has_wave(&self) -> bool {
        (self.side == Side::Here && self.music.is_some()) || self.bar.iter().any(|b| self.side.shows(b.0) && b.1.page.has_wave())
    }

    /// Send islands over the edge (`false`) or bring them back (`true`), in a wave that starts at
    /// `from`, a place along the bar, or ends there. Returns how long the last one is on its way.
    fn carry(&self, st: &State, motion: Motion, from: Option<f32>, which: impl Fn(Island) -> Option<bool>) -> Duration {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let x = from.unwrap_or(self.ctx.w / 2.0);
        let dy = if st.cfg.bar.edge == Edge::Bottom { 76.0 } else { -76.0 } * self.scale;
        if let Some((_, band)) = &self.band {
            // All visible items travel the same distance at the same time.
            // The pill can still surface by itself over a hidden bar.
            let away = Away { x: 0.0, y: dy.signum() * layout::strip_height(st) * self.scale, scale: 1.0 };
            let slide = |carrier: &Carrier, on: bool| {
                if on {
                    carrier.enter(away, motion.sink(), Duration::ZERO, motion.content_out())
                } else {
                    carrier.leave(away, motion.sink(), Duration::ZERO, motion.popover())
                }
            };
            if let Some(on) = which(Island::Apps) {
                let _ = slide(band, on);
            }
            for (i, carrier) in &self.carriers {
                if let Some(on) = which(*i) {
                    let _ = slide(carrier, on);
                }
            }
            return motion.popover();
        }
        if let Some((_, base)) = &self.gutter {
            if let Some(on) = which(Island::Apps) {
                let away = Away { x: 0., y: dy, scale: 1. };
                let _ = if on { base.enter(away, motion.sink(), Duration::ZERO, motion.content_in()) }
                    else { base.leave(away, motion.sink(), Duration::ZERO, motion.popover()) };
            }
        }
        // The pill alone comes out from below itself.
        let far = |r: Rect| if self.alone { 0.0 } else { (r.x - x).max(x - r.right()).max(0.0) };
        let list: Vec<_> = self.bar.iter().filter_map(|(i, s)| Some((*i, s, &self.carriers.iter().find(|c| c.0 == *i)?.1, which(*i)?))).collect();
        let (first, last) = list.iter().map(|l| far(l.1.rect)).fold((f32::MAX, 0.0f32), |a, f| (a.0.min(f), a.1.max(f)));
        let mut longest = Duration::ZERO;
        for (i, s, c, on) in list {
            let f = far(s.rect);
            // Gathered under the pointer, from where they spread out.
            let pull = if self.alone { 0.0 } else { ((x - s.rect.cx()) * 0.24).clamp(-150.0, 150.0) * self.scale };
            let _ = if on {
                let after = motion.wave(f - first);
                if i == Island::Apps {
                    let _ = s.page.emerge(&cx, x - s.rect.x, after);
                }
                // What grows from less swings further, so the place of the pointer stands out.
                let near = (1.0 - f / 600.0).max(0.0);
                c.enter(Away { x: pull, y: dy, scale: 0.66 - 0.36 * near }, motion.emerge(near), after, motion.content_out())
            } else {
                // The furthest go first, the last one is where the pointer was.
                let after = motion.wave((last - f) * 0.4);
                longest = longest.max(after);
                c.leave(Away { x: pull * 0.6, y: dy, scale: 0.72 }, motion.sink(), after, motion.popover())
            };
        }
        longest + motion.popover()
    }

    /// Step aside, or come back. `from`: where along the bar the pointer is, if it is on this screen.
    pub fn step_aside(&mut self, st: &State, motion: Motion, side: Side, from: Option<f32>) {
        let was = std::mem::replace(&mut self.side, side);
        if was == side {
            return;
        }
        if let Some(s) = &self.music {
            let _ = fade_light(&s.root, None, if side == Side::Here { 1. } else { 0. }, motion.popover(), Duration::ZERO);
        }
        if side.shows(Island::Pill) {
            let alone = side == Side::Pill;
            self.unseen |= !was.shows(Island::Pill) && self.alone != alone;
            self.alone = alone;
            if self.band.is_some() {
                if let Some(s) = self.surface(Slot::Bar(Island::Pill)) {
                    let _ = s.glass.decorate(alone || s.rect.h > layout::strip_height(st) || !matches!(s.what, What::Island(_)));
                }
            }
        }
        // Slow only the full bar's exit, keeping the window hide deadline in sync.
        let motion = if was == Side::Here && side == Side::Gone { Motion { speed: lunet_motion::Speed::Relaxed, ..motion } } else { motion };
        let time = self.carry(st, motion, from, |i| Some(side.shows(i)).filter(|on| *on != was.shows(i)));
        if side == Side::Gone {
            // Gone from the screen altogether, so the system can hand it to the video or the game.
            self.hide_at = Some(Instant::now() + time + Duration::from_millis(60));
            if !self.kept_off {
                win::raise(self.input);
            }
        } else if was == Side::Gone {
            self.wake();
        }
        self.mask(st);
    }
    fn wake(&mut self) {
        self.hide_at = None;
        win::visible(self.show, true);
        win::raise(self.show);
        win::raise(self.input);
    }
    /// Leave the edge to what is full screen: neither the pointer nor clicks end up with us there.
    pub fn keep_off(&mut self, st: &State, on: bool) {
        if std::mem::replace(&mut self.kept_off, on) != on {
            self.mask(st);
        }
    }
    /// The pointer touches the edge where the bar is hidden: answer at once.
    pub fn touched(&mut self, st: &State, motion: Motion, x: f32) {
        let time = motion.bloom();
        if time.is_zero() || self.side == Side::Here {
            return;
        }
        if self.side == Side::Gone {
            self.wake();
            self.hide_at = Some(Instant::now() + time);
        }
        let _ = self.touch.at(x * self.scale, if st.cfg.bar.edge == Edge::Bottom { self.m.h as f32 } else { 0.0 }, time);
    }
    /// An island rises to meet the pointer.
    pub fn lift(&self, st: &State, i: Island, up: bool, motion: Motion) {
        // Keep the configured Windows-style bar on the same baseline even as islands.
        if self.band.is_some() || st.cfg.bar.obsidian {
            return;
        }
        let Some(s) = self.surface(Slot::Bar(i)).filter(|s| i != Island::Apps && (!up || matches!(s.what, What::Island(_)))) else { return };
        let dy = if st.cfg.bar.edge == Edge::Bottom { -3.0 } else { 3.0 } * self.scale;
        let _ = s.glass.lift(if up && !motion.reduced { dy.round() } else { 0.0 }, motion.follow());
    }
    /// Would something of this size show here, with the pointer there on the desktop?
    pub fn touches(&self, (w, h): (f32, f32), at: (i32, i32)) -> bool {
        // As it leans, it takes a little more.
        let (x, y, r) = (at.0 - self.m.x, at.1 - self.m.y, (w.max(h) * self.scale) as i32 + 40);
        x > -r && x < self.m.w + r && y > -r && y < self.m.h + r
    }
    /// Something of the stash hangs on the pointer. Screens next to each other show their part of it.
    pub fn hold(&mut self, motion: Motion, b: &Bitmap, size: (f32, f32), at: (i32, i32), lean: f32) -> Result<()> {
        let k = self.scale;
        if self.held.is_none() {
            if !self.touches(size, at) {
                return Ok(());
            }
            let (w, h) = ((size.0 * k).round(), (size.1 * k).round());
            // By its lower part, so that the place it goes to can be seen.
            let v = Held::new(&self.gfx, b, (w, h), (w / 2.0, h * 0.86), k, motion.follow())?;
            self.panels.Children()?.InsertAtTop(&v.root)?;
            self.held = Some(v);
            // Over windows that stay on top as well.
            self.raise();
        }
        let v = self.held.as_ref().unwrap();
        v.at((at.0 - self.m.x) as f32, (at.1 - self.m.y) as f32)?;
        v.lean(lean, motion.swing())
    }
    /// The button is up. What was held goes into the program below, or is gone at once.
    pub fn let_go(&mut self, motion: Motion, gently: bool) {
        let Some(v) = self.held.take() else { return };
        let time = if gently { motion.popover() } else { Duration::ZERO };
        if !time.is_zero() {
            let _ = v.leave(motion.retreat(), time);
        }
        self.fading_drags.push((v.root, Instant::now() + time));
    }
    pub fn end_flight(&mut self) -> bool {
        let Some(v) = self.shot_flight.take() else { return false };
        let _ = self.panels.Children().and_then(|c| c.Remove(&v));
        true
    }
    /// The picture of a screenshot flies from the pointer into the pill. Says when it is there; `None`
    /// if it cannot go.
    pub fn fly(&mut self, st: &State, motion: Motion, f: &Flight) -> Option<Duration> {
        if st.pill() != Pill::Shot {
            return None;
        }
        let (b, at) = (&f.picture, f.at);
        let time = motion.flight();
        let k = self.scale;
        let pill = self.surface(Slot::Bar(Island::Pill)).filter(|s| !time.is_zero() && self.side.shows(Island::Pill) && matches!(s.what, What::Island(_)))?.rect;
        let to = px(views::bar::shot_place(st)?.offset(pill.x, pill.y), k);
        // As large as the pointer can hold, and all of it on the screen.
        let w = (f.width * k).min(self.m.w as f32 / 3.0);
        let h = w * to.h / to.w;
        let on = |at: i32, size: f32, all: i32| (at as f32 - size / 2.0).clamp(12.0 * k, (all as f32 - size - 12.0 * k).max(12.0 * k));
        let from = rect(on(at.0 - self.m.x, w, self.m.w), on(at.1 - self.m.y, h, self.m.h), w, h);
        let v = lunet_compose::play::fly(&self.gfx, b, k, from, to, views::bar::SHOT_ROUND * k, f.fresh, time).ok()?;
        self.panels.Children().and_then(|c| c.InsertAtTop(&v)).ok()?;
        self.shot_flight = Some(v);
        Some(time)
    }
    /// Something has landed in an island: it gives way for a moment.
    pub fn land(&self, i: Island, motion: Motion) {
        if let Some(s) = self.surface(Slot::Bar(i)).filter(|_| !motion.reduced && self.side.shows(i)) {
            let _ = s.glass.press(true, None).and_then(|_| s.glass.press(false, motion.bounce()));
        }
    }
    /// For games: not even the thread at the edge stays.
    pub fn vanish(&self, gone: bool) {
        win::visible(self.input, !gone || self.shelf.is_some() || self.stacks.iter().any(Option::is_some) || self.switching());
    }

    /// Finish what was scheduled. Returns when to look again.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut soon = |t: Option<Instant>| {
            if let Some(t) = t {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.shelf, &mut self.sheet, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()).chain(self.stacks.iter_mut().flatten()) {
            soon(s.tick(now));
        }
        self.leaving.retain_mut(|(s, c)| {
            let t = s.tick(now);
            soon(t);
            // A surface on its way out lives until its glass is hidden.
            let keep = s.glass.leaving();
            if !keep {
                let _ = match c {
                    Some(c) => self.bars.Children().and_then(|k| k.Remove(&c.visual)),
                    None => self.panels.Children().and_then(|k| k.Remove(&s.glass.root)),
                };
            }
            keep
        });
        if self.thumbs_at.is_some_and(|t| now >= t) {
            self.thumbs_at = None;
            self.thumbs_for.clear();
            let list = self.wanted_pictures();
            self.thumbs.show(&list, 9.0 * self.scale);
        }
        soon(self.thumbs_at);
        soon(self.thumbs.tick_preview(now));
        soon(self.thumbs.expire(now));
        let panels = &self.panels;
        self.fading_drags.retain(|(v, t)| {
            if now >= *t {
                let _ = panels.Children().and_then(|c| c.Remove(v));
            }
            now < *t
        });
        soon(self.fading_drags.iter().map(|f| f.1).min());
        if self.hide_at.is_some_and(|t| now >= t) {
            self.hide_at = None;
            win::visible(self.show, false);
        }
        soon(self.hide_at);
        next
    }
    pub fn raise(&self) {
        if self.side != Side::Gone {
            win::raise(self.show);
            win::raise(self.input);
        } else if !self.kept_off {
            win::raise(self.input);
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        crate::gap::update(self.input, None);
        self.thumbs.clear();
        self.strip = None;
        crate::uia::forget(self.input);
        crate::drop::refuse(self.input);
        win::destroy(self.input);
        win::destroy(self.show);
    }
}

#[derive(Debug, PartialEq)]
enum ThumbPlan {
    Clear,
    Shown,
    Keep,
    Wait(Instant),
}

/// Decide whether live window previews need a new reveal timer. Repeated refreshes while a popover
/// is still opening must keep the first deadline instead of pushing it forward indefinitely.
fn plan_thumbs(list: &[(isize, Rect)], shown: bool, pending_at: Option<Instant>, pending_for: &[(isize, Rect)], now: Instant, delay: Duration) -> ThumbPlan {
    if list.is_empty() {
        return ThumbPlan::Clear;
    }
    if shown {
        return ThumbPlan::Shown;
    }
    if pending_at.is_some() && pending_for == list {
        return ThumbPlan::Keep;
    }
    ThumbPlan::Wait(now + delay)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tint_clock_slows_only_after_four_quiet_samples_and_coalesces_focus_events() {
        let mut clock = TintClock::default();
        let mut now = Instant::now();
        for n in 1..=4 {
            assert!(clock.request(now).is_ok());
            let delay = if n < 4 { TintClock::NORMAL } else { TintClock::IDLE };
            assert_eq!(clock.sampled(false), now + delay);
            assert_eq!(clock.request(now + Duration::from_millis(500)), Err(now + delay));
            now += delay;
        }
        assert!(clock.request(now).is_ok());
        assert_eq!(clock.sampled(true), now + TintClock::NORMAL);
        let first = now + Duration::from_millis(120);
        assert_eq!(clock.foreground(now), first);
        assert_eq!(clock.foreground(now + Duration::from_millis(95)), first);
        assert_eq!(clock.request(now + Duration::from_millis(110)), Err(first));
        assert!(clock.request(first).is_ok());
        assert_eq!(clock.sampled(false), first + TintClock::NORMAL);
    }

    #[test]
    fn refreshes_do_not_starve_pending_window_previews() {
        let t0 = Instant::now();
        let delay = Duration::from_millis(180);
        let a = [(1, rect(10.0, 20.0, 160.0, 90.0))];
        let b = [(2, rect(10.0, 20.0, 160.0, 90.0))];

        assert_eq!(plan_thumbs(&a, false, None, &[], t0, delay), ThumbPlan::Wait(t0 + delay));
        // Another refresh arrives before the reveal deadline: keep the original deadline.
        assert_eq!(plan_thumbs(&a, false, Some(t0 + delay), &a, t0 + Duration::from_millis(80), delay), ThumbPlan::Keep);
        // Once shown on a healthy device, no extra timer is armed.
        assert_eq!(plan_thumbs(&a, true, None, &[], t0 + delay, delay), ThumbPlan::Shown);
        // Switching to another app reschedules for the new target.
        assert_eq!(plan_thumbs(&b, false, Some(t0 + delay), &a, t0 + Duration::from_millis(100), delay), ThumbPlan::Wait(t0 + Duration::from_millis(100) + delay));
        // If the preview device is lost (`shown == false`), a refresh schedules recovery immediately.
        assert_eq!(plan_thumbs(&a, false, None, &[], t0 + Duration::from_secs(5), delay), ThumbPlan::Wait(t0 + Duration::from_secs(5) + delay));
        assert_eq!(plan_thumbs(&[], false, Some(t0 + delay), &a, t0, delay), ThumbPlan::Clear);
    }
    #[test]
    fn floating_panels_leave_their_islands_in_place() {
        let look = lunet_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        for floating in [false, true, false] {
            st.cfg.bar.floating_panels = floating;
            assert_eq!(grows_from(&st, &What::Start), None);
            for what in [What::Home, What::Player, What::Clips, What::Shot] {
                assert_eq!(grows_from(&st, &what), (!floating).then_some(Island::Pill));
            }
            for what in [What::Quick(Quick::Main), What::Code, What::Update] {
                assert_eq!(grows_from(&st, &what), (!floating).then_some(Island::Status));
            }
            assert_eq!(grows_from(&st, &What::Widget(Island::Github)), None);
        }
    }
    #[test]
    fn the_bar_leaves_only_when_nobody_needs_it() {
        let away = Scene { away: true, ..Default::default() };
        assert_eq!(Side::of(Scene { news: true, middle: true, ..Default::default() }), Side::Here);
        assert_eq!(Side::of(away), Side::Gone);
        assert_eq!(Side::of(Scene { revealed: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { used: true, news: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { news: true, middle: true, ..away }), Side::Pill);
        assert_eq!(Side::of(Scene { middle: true, ..away }), Side::Panel);
        assert!(Side::Pill.shows(Island::Pill) && !Side::Pill.shows(Island::Apps));
    }
}
