//! One independent, resizable top-level destination for a compositor
//! thumbnail. Only the DWM handle is attached to the HWND, never an App pointer.
use super::{App, F};
use crate::{app::Tick, views::topic, win};
use lunet_core::i18n::tr;
use lunet_platform::{util, wins};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::*,
            Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH},
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
};
const CLASS: PCWSTR = w!("LunetPinnedPreview");
fn dst(w: i32, h: i32, sw: i32, sh: i32) -> Option<RECT> {
    if [w, h, sw, sh].into_iter().any(|x| x < 2) {
        return None;
    }
    let k = (w as f32 / sw as f32).min(h as f32 / sh as f32);
    let (x, y) = ((w - (sw as f32 * k).round() as i32) / 2, (h - (sh as f32 * k).round() as i32) / 2);
    Some(RECT { left: x, top: y, right: w - x, bottom: h - y })
}
fn fit(host: HWND, thumb: isize) -> Option<(i32, i32)> {
    unsafe {
        let mut r = RECT::default();
        GetClientRect(host, &mut r).ok()?;
        let src = DwmQueryThumbnailSourceSize(thumb).ok()?;
        let bounds = dst(r.right, r.bottom, src.cx, src.cy)?;
        DwmUpdateThumbnailProperties(
            thumb,
            &DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY, rcDestination: bounds, opacity: 255, fVisible: true.into(), ..Default::default() },
        )
        .ok()?;
        Some((src.cx, src.cy))
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_LBUTTONUP | WM_CLOSE => {
                win::push(win::Ev::Pinned(util::id(h), msg == WM_LBUTTONUP));
                return LRESULT(0);
            }
            WM_GETMINMAXINFO if l.0 != 0 => {
                let info = &mut *(l.0 as *mut MINMAXINFO);
                info.ptMinTrackSize.x = 164;
                info.ptMinTrackSize.y = 120;
                return LRESULT(0);
            }
            WM_DPICHANGED if l.0 != 0 => {
                let r = *(l.0 as *const RECT);
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                return LRESULT(0);
            }
            WM_SIZE => {
                let t = GetWindowLongPtrW(h, GWLP_USERDATA);
                if t != 0 {
                    fit(h, t);
                }
            }
            _ => (),
        }
        DefWindowProcW(h, msg, w, l)
    }
}
pub struct Pin {
    pub source: isize,
    pid: u32,
    host: isize,
    thumb: isize,
    size: (i32, i32),
    hidden: bool,
    minimized: bool,
}
impl Drop for Pin {
    fn drop(&mut self) {
        unsafe {
            let host = util::hwnd(self.host);
            let owns = wins::pid(host) == std::process::id() && GetWindowLongPtrW(host, GWLP_USERDATA) == self.thumb;
            if owns {
                SetWindowLongPtrW(host, GWLP_USERDATA, 0);
            }
            if self.thumb != 0 {
                let _ = DwmUnregisterThumbnail(self.thumb);
            }
            if owns {
                let _ = DestroyWindow(host);
            }
        }
    }
}
impl Pin {
    fn allowed(h: isize, pid: u32) -> bool {
        if pid == 0 || wins::pid(util::hwnd(h)) != pid {
            return false;
        }
        let mut flags = 0;
        !unsafe { GetWindowDisplayAffinity(util::hwnd(h), &mut flags) }.is_ok() || flags == WDA_NONE.0
    }
    fn make(source: isize, pid: u32, monitor: &util::Monitor, top: bool) -> Option<Self> {
        if !Self::allowed(source, pid) {
            return None;
        }
        unsafe {
            let module = GetModuleHandleW(None).ok()?;
            static REGISTERED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            let cursor = LoadCursorW(None, IDC_ARROW).ok()?;
            if !*REGISTERED.get_or_init(|| {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(proc),
                    hInstance: module.into(),
                    lpszClassName: CLASS,
                    hCursor: cursor,
                    hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                    ..Default::default()
                }) != 0
            }) {
                return None;
            }
            let k = monitor.scale;
            let width = ((368. * k) as i32).min(monitor.w - 32).max(164);
            let height = ((238. * k) as i32).min(monitor.h - 32).max(120);
            let x = monitor.x + monitor.w - width - (18. * k) as i32;
            let y = monitor.y + ((if top { 96. } else { 18. }) * k) as i32;
            let host = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                CLASS,
                &HSTRING::from("Lunet"),
                WS_POPUP | WS_CAPTION | WS_THICKFRAME | WS_SYSMENU,
                x,
                y,
                width,
                height,
                None,
                None,
                Some(module.into()),
                None,
            )
            .ok()?;
            let mut out = Self { source, pid, host: util::id(host), thumb: 0, size: (0, 0), hidden: true, minimized: false };
            out.thumb = DwmRegisterThumbnail(host, util::hwnd(source)).ok()?;
            SetWindowLongPtrW(host, GWLP_USERDATA, out.thumb);
            out.size = fit(host, out.thumb)?;
            let _ = SetWindowDisplayAffinity(host, WDA_EXCLUDEFROMCAPTURE);
            out.caption();
            Some(out)
        }
    }
    fn caption(&mut self) {
        self.minimized = wins::minimized(self.source);
        let label = if self.minimized { tr("Minimised · last frame") } else { tr("Click to open the source") };
        unsafe {
            let _ = SetWindowTextW(util::hwnd(self.host), &HSTRING::from(format!("Lunet  ·  {label}")));
        }
    }
    fn visible(&mut self, on: bool) {
        if self.hidden == on {
            win::visible(self.host, on);
            self.hidden = !on;
        }
    }
    fn update(&mut self) -> bool {
        if !wins::exists(self.host) || !Self::allowed(self.source, self.pid) {
            return false;
        }
        if wins::minimized(self.source) != self.minimized {
            self.caption()
        }
        let Ok(size) = (unsafe { DwmQueryThumbnailSourceSize(self.thumb) }) else { return false };
        if self.size != (size.cx, size.cy) {
            let Some(size) = fit(util::hwnd(self.host), self.thumb) else { return false };
            self.size = size;
        }
        true
    }
}
impl App {
    pub(super) fn set_pin(&mut self, h: isize, m: isize) {
        if h == 0 || self.st.extra.more.pin.as_ref().is_some_and(|p| p.source == h) {
            self.unpin();
            return;
        }
        if !self.st.on(F::LivePin) || self.st.private_mode() || self.run.hands_off {
            return;
        }
        let Some(w) = self.st.wins.iter().find(|w| w.hwnd == h && w.pid != std::process::id()) else { return };
        let Some(display) = self.screen(m) else { return };
        let Some(pin) = Pin::make(h, w.pid, &display.m, self.st.cfg.bar.edge == lunet_core::config::Edge::Top) else {
            self.say(tr("Window previews"), tr("Preview unavailable"));
            return;
        };
        self.st.extra.more.pin = Some(pin);
        self.close(false);
        self.after(Tick::Pinned, 500);
    }
    pub fn unpin(&mut self) {
        if self.st.extra.more.pin.take().is_some() {
            self.cancel(Tick::Pinned);
            self.dirty |= topic::VIEW;
        }
    }
    pub fn pin_event(&mut self, h: isize, open: bool) {
        let Some(pin) = self.st.extra.more.pin.as_ref().filter(|p| p.host == h) else { return };
        if open && !self.st.private_mode() && Pin::allowed(pin.source, pin.pid) {
            wins::activate(pin.source);
        } else {
            self.unpin();
        }
    }
    pub fn sync_pin(&mut self) {
        if self.st.extra.more.pin.is_none() {
            return;
        }
        if !self.st.on(F::LivePin) || self.st.private_mode() {
            self.unpin();
            return;
        }
        if let Some(pin) = &mut self.st.extra.more.pin {
            pin.visible(!self.game && !self.st.extra.fullscreen);
        }
    }
    pub fn check_pin(&mut self) {
        if self.st.extra.more.pin.as_mut().is_some_and(|p| p.update()) {
            self.after(Tick::Pinned, 500);
        } else {
            self.unpin();
        }
    }
}
#[test]
#[ignore = "requires an interactive DWM session; uses two hidden test windows"]
fn live_pin_releases_thumbnail_and_never_closes_its_source() {
    unsafe {
        let module = GetModuleHandleW(None).unwrap();
        let src = CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!("Lunet QA"), WS_OVERLAPPEDWINDOW, 42, 42, 512, 300, None, None, Some(module.into()), None).unwrap();
        let m = util::monitors().remove(0);
        let h = util::id(src);
        let pid = std::process::id();
        let mut pin = Pin::make(h, pid, &m, false).unwrap();
        assert!(!IsWindowVisible(util::hwnd(pin.host)).as_bool());
        let first = pin.host;
        assert!(pin.update());
        SetWindowPos(util::hwnd(first), None, 25, 15, 277, 202, SWP_NOZORDER | SWP_NOACTIVATE).unwrap();
        assert!(pin.update());
        drop(pin);
        assert!(!wins::exists(first) && wins::exists(h));
        let mut next = Pin::make(h, pid, &m, true).unwrap();
        let second = next.host;
        DestroyWindow(src).unwrap();
        assert!(!next.update());
        drop(next);
        assert!(!wins::exists(second));
    }
}
#[test]
fn fits_landscape_portrait_and_rejects_unavailable() {
    assert_eq!(dst(400, 300, 1920, 1080), Some(RECT { left: 0, top: 37, right: 400, bottom: 263 }));
    assert_eq!(dst(400, 300, 100, 200), Some(RECT { left: 125, top: 0, right: 275, bottom: 300 }));
    assert!(dst(400, 300, 0, 200).is_none());
}
