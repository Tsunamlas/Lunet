//! Live pictures of other windows, drawn by the window manager on top of everything else in ours.
use lunet_shapes::{rect, Rect};
use std::ffi::c_void;
use std::time::{Duration, Instant};

// Keep only detached live registrations, never copies of window contents.
const CACHE_LIMIT: usize = 10;
const CACHE_TIME: Duration = Duration::from_secs(8);
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::*;
use windows_numerics::Matrix3x2;

type Shared = unsafe extern "system" fn(HWND, HWND, u32, *const DWM_THUMBNAIL_PROPERTIES, *mut c_void, *mut *mut c_void, *mut isize) -> HRESULT;

/// Not in the documentation, but what the system's own window switcher is made of. Without it
/// the pictures still work, only their corners are square.
fn shared() -> Option<Shared> {
    unsafe {
        let f = GetProcAddress(GetModuleHandleW(w!("dwmapi.dll")).ok()?, PCSTR(147 as _))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Shared>(f))
    }
}

struct Tree {
    dev: IDCompositionDesktopDevice,
    host: IDCompositionVisual2,
    _target: IDCompositionTarget,
}

#[derive(Clone, Copy)]
struct Fade {
    start: Instant,
    time: Duration,
    dy: f32,
    from: f32,
    to: f32,
}
impl Fade {
    fn level(self, now: Instant) -> f32 {
        if self.time.is_zero() { return self.to; }
        let t = (now.saturating_duration_since(self.start).as_secs_f32()/self.time.as_secs_f32()).min(1.);
        self.from + (self.to-self.from)*t*t*(3.-2.*t)
    }
}

// Sample the very same position, velocity and dimensions as the moving glass.
// DWM uses desktop pixels, so the live group needs a transform from its final
// rectangle back to the moving one, including when a glide is interrupted.
const STEP: Duration = Duration::from_millis(8);
const REST: [f32; 3] = [1., 0., 0.];

fn align(frame: Rect, target: Rect, (ax, ay): (f32, f32)) -> [f32; 3] {
    // A group of several windows may be wider than the previous app. Keep
    // the original aspect ratio and pin it to the same edge as the title.
    let k = (frame.w / target.w.max(1.)).min(frame.h / target.h.max(1.)).clamp(0.,1.);
    [k, frame.x + ax*frame.w - k*(target.x + ax*target.w),
        frame.y + ay*frame.h - k*(target.y + ay*target.h)]
}

struct Glide {
    start: Instant,
    samples: Vec<[f32; 3]>,
    manual: bool,
}

impl Glide {
    fn follow(glass: &crate::Glass) -> Option<Self> {
        let start = Instant::now();
        let left = glass.left(start);
        if left.is_zero() { return None; }
        let count = left.as_nanos().div_ceil(STEP.as_nanos()) as u32;
        let target = glass.target().rect;
        let anchor = glass.anchor();
        let samples = (0..count).map(|i| align(glass.shape(start + STEP*i).rect, target, anchor))
            .chain([REST]).collect();
        Some(Self { start, samples, manual: false })
    }
    fn at(&self, now: Instant) -> [f32; 3] {
        let n = now.saturating_duration_since(self.start).as_secs_f32() / STEP.as_secs_f32();
        let i = n as usize;
        let Some(pair) = self.samples.get(i..i+2) else { return REST; };
        std::array::from_fn(|j| pair[0][j] + n.fract()*(pair[1][j]-pair[0][j]))
    }
    fn end(&self) -> Instant { self.start + STEP*(self.samples.len()-1) as u32 }
}

impl Tree {
    // Submit the whole path once. DWM interpolates on the compositor thread,
    // even when the shell is busy loading another application's icons.
    fn glide(&self, motion: &Glide) -> Result<()> {
        unsafe {
            let matrix = self.dev.CreateMatrixTransform()?;
            // All hover paths settle on the preview's untransformed geometry.
            for (i, (row, col)) in [(0,0),(2,0),(2,1)].into_iter().enumerate() {
                let curve = self.dev.CreateAnimation()?;
                for (j, p) in motion.samples.windows(2).enumerate() {
                    let speed = (p[1][i]-p[0][i]) / STEP.as_secs_f32();
                    curve.AddCubic(j as f64 * STEP.as_secs_f64(), p[0][i], speed, 0., 0.)?;
                }
                curve.End((motion.end()-motion.start).as_secs_f64(), REST[i])?;
                matrix.SetMatrixElement(row,col,&curve)?;
                if i == 0 { matrix.SetMatrixElement(1,1,&curve)?; }
            }
            self.host.SetTransform(&matrix)
        }
    }
    fn set_frame(&self, [k,x,y]: [f32; 3]) {
        unsafe { let _ = self.host.SetTransform2(&Matrix3x2 {
            M11:k, M12:0., M21:0., M22:k, M31:x, M32:y
        }); }
    }
    // DirectComposition measures polynomial time in seconds. This gives the
    // same 3t² - 2t³ easing as the preview glass, entirely on the compositor.
    fn animate(&self, f: Fade) -> Result<()> {
        unsafe {
            let delay = f.start.saturating_duration_since(Instant::now()).as_secs_f64();
            let a = |from: f32, to: f32| -> Result<IDCompositionAnimation> {
                let curve = self.dev.CreateAnimation()?;
                let k = 1. / f.time.as_secs_f32();
                let d = (to-from)*k*k;
                if delay > 0. { curve.AddCubic(0., from, 0., 0., 0.)?; }
                curve.AddCubic(delay, from, 0., 3.*d, -2.*d*k)?;
                curve.End(delay + f.time.as_secs_f64(), to)?;
                Ok(curve)
            };
            let group = self.dev.CreateEffectGroup()?;
            group.SetOpacity(&a(f.from, f.to)?)?;
            self.host.SetEffect(&group)?;
            self.host.SetOffsetY(&a(f.dy*(1.-f.from), f.dy*(1.-f.to))?)
        }
    }
    fn reset(&self) {
        unsafe {
            let _ = self.host.SetEffect(None::<&IDCompositionEffect>);
            let _ = self.host.SetOffsetY2(0.);
        }
    }
    fn new(win: HWND) -> Option<Tree> {
        unsafe {
            (|| -> Result<Tree> {
                let dev: IDCompositionDesktopDevice = DCompositionCreateDevice2(None)?;
                let _target = dev.CreateTargetForHwnd(win, true)?;
                let host = dev.CreateVisual()?;
                _target.SetRoot(&host)?;
                Ok(Tree { dev, host, _target })
            })()
            .ok()
        }
    }
    fn valid(&self) -> bool {
        unsafe {
            match self.dev.cast::<IDCompositionDevice>() {
                Ok(d) => d.CheckDeviceState().is_ok_and(|ok| ok.as_bool()),
                Err(_) => true,
            }
        }
    }
}

pub struct Thumbs {
    win: HWND,
    tree: Option<Tree>,
    shown: Vec<Pic>,
    cache: Vec<(Instant, Pic)>,
    /// The last list applied on the current tree, including windows DWM refused to register.
    wanted: Vec<(isize, Rect)>,
    fade: Option<Fade>,
    glide: Option<Glide>,
}

struct Pic {
    source: isize,
    size: (i32, i32),
    /// The place it was given, and the part of it that it fills.
    at: Rect,
    fills: Rect,
    k: f32,
    id: isize,
    /// Only with rounded corners.
    page: Option<IDCompositionVisual2>,
}

#[derive(Debug, PartialEq)]
enum Recovery {
    /// Committed cleanly, or nothing needed DirectComposition.
    Done,
    /// Device failed on first try: drop it, build a fresh one, and try rounded thumbnails again.
    Rebuild,
    /// Still failing after a rebuild: drop it and fall back to plain DWM thumbnails.
    Plain,
}

fn after_commit(ok: bool, rebuilt: bool) -> Recovery {
    if ok {
        Recovery::Done
    } else if !rebuilt {
        Recovery::Rebuild
    } else {
        Recovery::Plain
    }
}

fn settled(tree_valid: bool, wanted: &[(isize, Rect)], list: &[(isize, Rect)]) -> bool {
    tree_valid && wanted == list
}

impl Thumbs {
    pub fn new(win: isize) -> Thumbs {
        Thumbs { win: HWND(win as _), tree: None, shown: vec![], cache: vec![], wanted: vec![], fade: None, glide: None }
    }
    pub fn idle(&self) -> bool {
        self.wanted.is_empty() && self.shown.is_empty() && self.fade.is_none() && self.glide.is_none()
    }
    /// Whether the composition device, if created, is still valid.
    pub fn healthy(&self) -> bool {
        self.tree.as_ref().is_none_or(Tree::valid)
    }
    fn tree(&mut self) -> Option<&Tree> {
        if !self.healthy() {
            self.tree = None;
        }
        if self.tree.is_none() {
            self.tree = Tree::new(self.win);
        }
        self.tree.as_ref()
    }
    /// Whether this exact list has already been applied on a healthy device.
    pub fn shows(&self, list: &[(isize, Rect)]) -> bool {
        settled(self.healthy(), &self.wanted, list)
    }
    /// Drop the composition device so the next preview builds a fresh one after a display or DWM reset.
    pub fn recover(&mut self) {
        self.clear();
        self.tree = None;
    }
    /// Show exactly these windows at these places, in pixels of our window. Each is fitted inside its place.
    pub fn show(&mut self, list: &[(isize, Rect)], radius: f32) {
        self.present(list, radius, None, None);
    }
    pub fn follow_preview(&mut self, list: &[(isize, Rect)], radius: f32, glass: &crate::Glass) {
        self.present(list, radius, None, Some(&|| Glide::follow(glass)));
    }
    pub fn enter_preview(&mut self, list: &[(isize, Rect)], radius: f32, dy: f32, time: Duration) {
        let fade = (!time.is_zero()).then(|| Fade {start: Instant::now(), time, dy, from: 0., to: 1.});
        self.present(list, radius, fade, None);
    }
    pub fn leave_preview(&mut self, dy: f32, time: Duration) {
        if time.is_zero() || self.shown.is_empty() { return self.hide(); }
        let start = Instant::now();
        let from = self.fade.map_or(1., |f| f.level(start));
        let fade = Fade {start, time, dy, from, to: 0.};
        self.fade = Some(fade);
        if let Some(t) = &self.tree {
            let _ = t.animate(fade).and_then(|_| unsafe { t.dev.Commit() });
        }
    }
    pub fn leaving(&self) -> bool { self.fade.is_some_and(|f| f.to == 0.) }
    fn present(&mut self, list: &[(isize, Rect)], radius: f32, fade: Option<Fade>, follow: Option<&dyn Fn() -> Option<Glide>>) {
        if !self.healthy() {
            self.recover();
        }
        if self.wanted == list && !self.leaving() && fade.is_none() && follow.is_none() && self.glide.is_none() {
            return;
        }
        if follow.is_none() || self.leaving() { self.reset_fade(); }
        self.reset_glide();
        self.apply(list, radius, true);
        let mut rebuilt = false;
        loop {
            self.glide = follow.and_then(|path| path());
            if let Some(g) = &mut self.glide {
                if let Some(t) = &self.tree {
                    g.manual = t.glide(g).is_err();
                    if g.manual { t.set_frame(g.at(Instant::now())); }
                }
            }
            if let Some(f) = fade {
                self.fade = Some(f);
                if let Some(t) = &self.tree { let _ = t.animate(f); }
            }
            // A legacy DWM registration becomes visible only when the initial
            // transform is available, never for one frame at full window size.
            let now = Instant::now();
            self.plain_frame(now, self.fade.map_or(1., |f| f.level(now)), self.fade.map_or(0., |f| f.dy));
            let ok = self.tree.as_ref().is_none_or(|t| unsafe { t.dev.Commit() }.is_ok());
            match after_commit(ok, rebuilt) {
                Recovery::Done => break,
                Recovery::Rebuild => {
                    rebuilt = true;
                    self.recover();
                    self.apply(list, radius, true);
                }
                Recovery::Plain => {
                    self.recover();
                    self.apply(list, radius, false);
                    self.glide = follow.and_then(|path| path());
                    self.fade = fade;
                    self.plain_frame(Instant::now(), fade.map_or(1., |f| f.from), fade.map_or(0., |f| f.dy));
                    break;
                }
            }
        }
        self.wanted.clear();
        self.wanted.extend_from_slice(list);
    }
    fn apply(&mut self, list: &[(isize, Rect)], radius: f32, rounded: bool) {
        self.expire(Instant::now());
        let mut old = std::mem::take(&mut self.shown);
        for (source, at) in list {
            // Starting over makes it blink, so one that has only moved is moved. Rounding to whole
            // pixels may have changed its size by one.
            let same = |p: &Pic| p.source == *source && (p.at.w - at.w).abs() < 1.5 && (p.at.h - at.h).abs() < 1.5;
            let pic = match old.iter().position(same) {
                Some(i) => Some(old.remove(i).moved(*at)),
                None => self.cache.iter().position(|(_, p)| same(p))
                    .and_then(|i| self.restore(i, *at))
                    .or_else(|| self.add(*source, *at, radius, rounded)),
            };
            self.shown.extend(pic);
        }
        for p in old {
            self.park(p);
        }
    }
    fn park(&mut self, p: Pic) {
        let hidden = unsafe {
            match (&p.page, &self.tree) {
                (Some(v), Some(t)) => t.host.RemoveVisual(v).is_ok(),
                (Some(_), None) => false,
                (None, _) => DwmUpdateThumbnailProperties(p.id, &DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_VISIBLE, fVisible: false.into(), ..Default::default()
                }).is_ok()
            }
        };
        if !hidden {
            self.drop_pic(p);
            return;
        }
        if self.cache.len() >= CACHE_LIMIT {
            let (_, old) = self.cache.remove(0);
            unsafe { let _ = DwmUnregisterThumbnail(old.id); }
        }
        self.cache.push((Instant::now() + CACHE_TIME, p));
    }
    fn restore(&mut self, index: usize, at: Rect) -> Option<Pic> {
        let (_, p) = self.cache.remove(index);
        unsafe {
            // A closed or resized source needs a fresh registration and clip.
            if DwmQueryThumbnailSourceSize(p.id).is_ok_and(|s| (s.cx, s.cy) == p.size)
                && p.page.as_ref().is_none_or(|v| self.tree.as_ref().is_some_and(|t| t.host.AddVisual(v, false, None).is_ok())) {
                return Some(p.moved(at));
            }
            let _ = DwmUnregisterThumbnail(p.id);
        }
        None
    }
    // Plain DWM thumbnails have no composition visual. Update only these
    // registrations per frame, restoring full opacity before caching them.
    fn plain_frame(&self, now: Instant, level: f32, dy: f32) {
        let [k,x,y] = self.glide.as_ref().map_or(REST, |g| g.at(now));
        for p in self.shown.iter().filter(|p| p.page.is_none()) {
            let q = p.fills;
            let r = rect(x + q.x*k, y + q.y*k + dy*(1.-level), q.w*k, q.h*k);
            let dest = RECT { left:r.x.round() as i32, top:r.y.round() as i32, right:r.right().round() as i32, bottom:r.bottom().round() as i32 };
            let props = DWM_THUMBNAIL_PROPERTIES {dwFlags:DWM_TNP_OPACITY | DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE, fVisible: true.into(),
                opacity:(level*255.).round() as u8, rcDestination:dest, ..Default::default()};
            unsafe { let _ = DwmUpdateThumbnailProperties(p.id,&props); }
        }
    }
    fn reset_fade(&mut self) {
        if self.fade.take().is_some() {
            if let Some(t) = &self.tree { t.reset(); }
        }
    }
    fn reset_glide(&mut self) {
        if self.glide.take().is_some() {
            if let Some(t) = &self.tree { t.set_frame(REST); }
        }
    }
    pub fn tick_preview(&mut self, now: Instant) -> Option<Instant> {
        if self.fade.is_none() && self.glide.is_none() { return None; }
        if self.fade.is_some_and(|f| now >= f.start + f.time) {
            if self.leaving() { self.hide(); return None; }
            self.fade = None;
        }
        // Some older compositors reject animated matrix elements but accept
        // static transforms. Sample the same path on those systems.
        let manual = self.glide.as_ref().filter(|g| g.manual);
        if let (Some(t), Some(g)) = (&self.tree, manual) {
            t.set_frame(g.at(now));
            unsafe { let _ = t.dev.Commit(); }
        }
        let manual = manual.is_some();
        if self.glide.as_ref().is_some_and(|g| g.end() <= now) { self.glide = None; }
        let end = self.fade.map(|f| f.start + f.time).into_iter().chain(self.glide.as_ref().map(Glide::end)).min();
        if manual || self.shown.iter().any(|p| p.page.is_none()) {
            self.plain_frame(now,self.fade.map_or(1., |f| f.level(now)),self.fade.map_or(0., |f| f.dy));
            return end.map(|t| t.min(now + STEP));
        }
        end
    }
    pub fn expire(&mut self, now: Instant) -> Option<Instant> {
        self.cache.retain(|(until,p)| {
            if *until > now { return true; }
            unsafe { let _ = DwmUnregisterThumbnail(p.id); }
            false
        });
        self.cache.first().map(|p| p.0)
    }
    pub fn hide(&mut self) {
        self.reset_glide();
        self.reset_fade();
        self.wanted.clear();
        if self.shown.is_empty() { return; }
        for p in std::mem::take(&mut self.shown) { self.park(p); }
        if self.tree.as_ref().is_some_and(|t| !t.valid() || unsafe {t.dev.Commit()}.is_err()) {
            self.recover();
        }
    }
    /// Whether any of these windows is on show.
    pub fn any(&self, list: &[(isize, Rect)]) -> bool {
        self.shown.iter().any(|p| list.iter().any(|l| l.0 == p.source))
    }
    pub fn clear(&mut self) {
        self.reset_glide();
        self.reset_fade();
        self.wanted.clear();
        for (_, p) in self.cache.drain(..) {
            unsafe { let _ = DwmUnregisterThumbnail(p.id); }
        }
        if self.shown.is_empty() {
            if !self.healthy() {
                self.tree = None;
            }
            return;
        }
        for p in std::mem::take(&mut self.shown) {
            self.drop_pic(p);
        }
        if let Some(t) = &self.tree {
            if !t.valid() || unsafe { t.dev.Commit() }.is_err() {
                self.tree = None;
            }
        }
    }
    fn drop_pic(&self, p: Pic) {
        unsafe {
            let _ = DwmUnregisterThumbnail(p.id);
            if let (Some(v), Some(t)) = (p.page, &self.tree) {
                let _ = t.host.RemoveVisual(&v);
            }
        }
    }
    fn add(&mut self, src: isize, at: Rect, radius: f32, rounded: bool) -> Option<Pic> {
        let win = self.win;
        let source = HWND(src as _);
        unsafe {
            let plain = DwmRegisterThumbnail(win, source).ok()?;
            let size = DwmQueryThumbnailSourceSize(plain).unwrap_or_default();
            if size.cx <= 1 || size.cy <= 1 {
                let _ = DwmUnregisterThumbnail(plain);
                return None;
            }
            let (w, h) = (size.cx as f32, size.cy as f32);
            let k = (at.w / w).min(at.h / h).min(1.0);
            let q = at.center((w * k).round(), (h * k).round());
            let q = rect(q.x.round(), q.y.round(), q.w, q.h);
            let whole = RECT { left: 0, top: 0, right: size.cx, bottom: size.cy };
            if rounded {
                if let (Some(f), Some(t)) = (shared(), self.tree()) {
                    const ENABLE_3D: u32 = 0x400_0000;
                    let p = DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | ENABLE_3D,
                        rcDestination: whole,
                        rcSource: whole,
                        opacity: 255,
                        fVisible: true.into(),
                        ..Default::default()
                    };
                    let (mut v, mut id) = (std::ptr::null_mut(), 0isize);
                    if f(win, source, 2, &p, t.dev.as_raw(), &mut v, &mut id).is_ok() && !v.is_null() {
                        let v = IUnknown::from_raw(v);
                        if let Ok(page) = place(t, &v, q, k, (w, h), radius) {
                            let _ = DwmUnregisterThumbnail(plain);
                            return Some(Pic { source: src, size: (size.cx, size.cy), at, fills: q, k, id, page: Some(page) });
                        }
                        let _ = DwmUnregisterThumbnail(id);
                    }
                }
            }
            let p = Pic { source: src, size: (size.cx, size.cy), at, fills: q, k, id: plain, page: None };
            Some(p)
        }
    }
}

impl Pic {
    fn moved(mut self, at: Rect) -> Pic {
        self.fills = self.fills.offset(at.x - self.at.x, at.y - self.at.y);
        self.at = at;
        if let Some(v) = &self.page {
            unsafe {
                let _ = v.SetTransform2(&Matrix3x2 { M11: self.k, M12: 0.0, M21: 0.0, M22: self.k,
                    M31: self.fills.x, M32: self.fills.y });
            }
        }
        self
    }
}

fn place(t: &Tree, v: &IUnknown, at: Rect, k: f32, size: (f32, f32), radius: f32) -> Result<IDCompositionVisual2> {
    unsafe {
        let v: IDCompositionVisual2 = v.cast()?;
        let clip = t.dev.CreateRectangleClip()?;
        clip.SetLeft2(0.0)?;
        clip.SetTop2(0.0)?;
        clip.SetRight2(size.0)?;
        clip.SetBottom2(size.1)?;
        let q = radius / k;
        clip.SetTopLeftRadiusX2(q)?;
        clip.SetTopLeftRadiusY2(q)?;
        clip.SetTopRightRadiusX2(q)?;
        clip.SetTopRightRadiusY2(q)?;
        clip.SetBottomLeftRadiusX2(q)?;
        clip.SetBottomLeftRadiusY2(q)?;
        clip.SetBottomRightRadiusX2(q)?;
        clip.SetBottomRightRadiusY2(q)?;
        let page = t.dev.CreateVisual()?;
        page.SetTransform2(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: at.x, M32: at.y })?;
        page.SetClip(&clip)?;
        page.AddVisual(&v, false, None)?;
        t.host.AddVisual(&page, false, None)?;
        Ok(page)
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_group_follows_frame_center_and_bar_edge_even_on_resize() {
        let target = rect(400., 300., 500., 200.);
        let frame = rect(100., 400., 250., 140.);
        assert_eq!(align(target, target, (0.5,1.)), REST);
        let [k,x,y] = align(frame, target, (0.5,1.));
        assert_eq!(k, 0.5);
        assert_eq!(target.cx()*k+x, frame.cx());
        assert_eq!(target.bottom()*k+y, frame.bottom());
        let [k,x,y] = align(frame, target, (0.5,0.));
        assert_eq!(target.cx()*k+x, frame.cx());
        assert_eq!(target.y*k+y, frame.y);
        let start = Instant::now();
        let g = Glide {start, samples:vec![[1.,-80.,20.],REST], manual:false};
        assert_eq!(g.at(start + STEP/2),[1.,-40.,10.]);
        assert_eq!(g.at(g.end()), REST);
    }

    #[test]
    fn preview_exit_continues_from_visible_level_and_reduced_motion_is_instant() {
        let start = Instant::now();
        let a = Fade { start, time:Duration::from_millis(200), dy:7., from:0., to:1. };
        let mid = start + a.time/2;
        assert_eq!(a.level(start),0.);
        assert_eq!(a.level(mid),0.5);
        assert_eq!(a.level(start+a.time),1.);
        let b = Fade { start:mid, from:a.level(mid), to:0., ..a };
        assert_eq!(b.level(mid),a.level(mid));
        assert_eq!(b.level(mid+b.time/2),0.25);
        assert_eq!(b.level(mid+b.time),0.);
        assert_eq!(Fade { time:Duration::ZERO, ..a }.level(start),1.);
    }

    #[test]
    fn commit_failure_rebuilds_once_then_falls_back_to_plain() {
        assert_eq!(after_commit(true, false), Recovery::Done);
        assert_eq!(after_commit(true, true), Recovery::Done);
        assert_eq!(after_commit(false, false), Recovery::Rebuild);
        assert_eq!(after_commit(false, true), Recovery::Plain);
    }

    #[test]
    fn settled_list_requires_a_healthy_device_and_matching_targets() {
        let a = [(1, rect(0.0, 0.0, 100.0, 60.0))];
        let b = [(2, rect(0.0, 0.0, 100.0, 60.0))];
        assert!(settled(true, &a, &a));
        assert!(!settled(false, &a, &a), "a lost device must rebuild even for the same list");
        assert!(!settled(true, &a, &b));
        assert!(!settled(true, &[], &a));
    }
}
