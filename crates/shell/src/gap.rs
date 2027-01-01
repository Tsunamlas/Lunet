//! A floating bar has real holes: normal clicks, scrolling and dragging there
//! belong to the application. Route only a right click in the visible strip.
//! Never turn a transparent gap into an input window covering the document.
use lunet_platform::util::hwnd;
use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, Once};
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::*;

pub type Band = (i32, i32, i32, i32);

static BANDS: Mutex<Vec<(isize, Band)>> = Mutex::new(Vec::new());
static START: Once = Once::new();
static THREAD: AtomicU32 = AtomicU32::new(0);
thread_local! { static TAKEN: Cell<bool> = const { Cell::new(false) }; }

pub fn contains((l, t, r, b): Band, x: i32, y: i32) -> bool {
    x >= l && x < r && y >= t && y < b
}

pub fn update(input: isize, band: Option<Band>) {
    let Ok(mut bands) = BANDS.lock() else { return };
    let was_empty = bands.is_empty();
    match (bands.iter().position(|(id, _)| *id == input), band) {
        (None, None) => return,
        (Some(i), None) => { bands.swap_remove(i); }
        (Some(i), Some(rect)) => bands[i].1 = rect,
        (None, Some(rect)) => bands.push((input, rect)),
    }
    if was_empty == bands.is_empty() { return; }
    drop(bands);
    // Keep the installer off the renderer's message pump. No disk, drawing
    // or synchronous cross-process calls in the low-level callback.
    ensure_hook();
}

fn ensure_hook() {
    START.call_once(|| {
        let _ = std::thread::Builder::new().name("bar-gap".into()).spawn(listen);
    });
    wake();
}

fn wake() {
    let thread = THREAD.load(Ordering::Acquire);
    if thread != 0 {
        unsafe { let _ = PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)); }
    }
}

fn listen() {
    unsafe {
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), Ordering::Release);
        let mut handler = None;
        loop {
            let want = SHAKE_HOST.load(Ordering::Relaxed) != 0 || TAKEN.get() || BANDS.lock().is_ok_and(|bands| !bands.is_empty());
            if want && handler.is_none() {
                handler = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0).ok();
            } else if !want {
                if let Some(h) = handler.take() { let _ = UnhookWindowsHookEx(h); }
            }
            if GetMessageW(&mut msg, None, 0, 0).0 <= 0 { break; }
        }
        if let Some(h) = handler { let _ = UnhookWindowsHookEx(h); }
        THREAD.store(0, Ordering::Release);
    }
}

fn route(p: POINT) -> bool {
    let Some(input) = BANDS.try_lock().ok().and_then(|bands| {
        bands.iter().find(|(_, r)| contains(*r, p.x, p.y)).map(|(h, _)| *h)
    }) else { return false };
    unsafe {
        // Shift deliberately reaches the document. Do not capture a
        // secondary press during a drag or while using the colour picker.
        if [VK_SHIFT, VK_LBUTTON, VK_MBUTTON].iter().any(|k| GetAsyncKeyState(k.0 as i32) < 0) ||
            !IsWindowVisible(hwnd(input)).as_bool() || crate::pick::looking() {
            return false;
        }
        let at = WindowFromPoint(p);
        let mut pid = 0;
        GetWindowThreadProcessId(at, Some(&mut pid));
        // Existing islands and popup controls already get normal messages.
        if pid == 0 || pid == std::process::id() { return false; }
        let mut class = [0u16; 16];
        let n = GetClassNameW(at, &mut class) as usize;
        if class[..n].iter().copied().eq("#32768".encode_utf16()) { return false; }
        PostMessageW(Some(hwnd(input)), crate::win::GAP_MENU, WPARAM(p.x as usize), LPARAM(p.y as isize)).is_ok()
    }
}

static SHAKE_HOST: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
pub fn listen_shake(host: isize) {
    if SHAKE_HOST.load(Ordering::Relaxed) != host {
        SHAKE_HOST.store(host, Ordering::Release);
        ensure_hook();
    }
}

#[derive(Clone,Copy)]
struct Shake {
    peak: i32,
    direction: i32,
    turns: u8,
    start: u32,
}
impl Shake {
    fn new(x:i32, time:u32) -> Self {
        Self {peak:x, direction:0, turns:0, start:time}
    }
    fn update(&mut self, x:i32, time:u32) -> bool {
        let delta = x - self.peak;
        if delta.signum() == self.direction {
            self.peak=x;
        } else if delta.abs() >= 36 {
            if self.direction == 0 || time.wrapping_sub(self.start) > 650 {
                self.turns=0;
                self.start=time;
            } else {
                self.turns+=1;
            }
            self.direction=delta.signum();
            self.peak=x;
        }
        self.turns >= 3
    }
}
thread_local! { static DRAG: Cell<Option<Shake>> = const { Cell::new(None) }; }
fn shake(msg:u32, event:&MSLLHOOKSTRUCT) {
    let host=SHAKE_HOST.load(Ordering::Acquire);
    if host==0 || msg==WM_LBUTTONUP { DRAG.set(None); return; }
    if msg==WM_LBUTTONDOWN {
        DRAG.set(Some(Shake::new(event.pt.x,event.time)));
    } else if msg==WM_MOUSEMOVE {
        if let Some(mut drag)=DRAG.take() {
            if drag.update(event.pt.x,event.time) {
                unsafe { let _=PostMessageW(Some(hwnd(host)),crate::win::SHELF_SHAKE,WPARAM(0),LPARAM(0)); }
            } else { DRAG.set(Some(drag)); }
        }
    }
}

#[test]
fn shake_needs_fast_deliberate_reversals() {
    for (step, distance, trigger) in [(90,60,true),(90,10,false),(400,60,false)] {
        let mut s=Shake::new(0,0);
        for i in 1..=4 {
            assert_eq!(s.update(if i%2==1 {distance} else {0},i*step),trigger && i==4);
        }
    }
}

unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            shake(w.0 as u32, &*(l.0 as *const MSLLHOOKSTRUCT));
            match w.0 as u32 {
                WM_RBUTTONDOWN if route((*(l.0 as *const MSLLHOOKSTRUCT)).pt) => {
                    TAKEN.set(true);
                    return LRESULT(1);
                }
                WM_RBUTTONUP if TAKEN.replace(false) => {
                    wake();
                    return LRESULT(1);
                }
                _ => {}
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

#[test]
fn includes_the_entire_gap_on_both_edges_and_negative_monitors() {
    let bottom = (0, 1007, 1920, 1080);
    for (x, y) in [(0, 1007), (615, 1028), (1919,1079)] { assert!(contains(bottom, x, y)); }
    for (x, y) in [(615,1006), (1920,1079), (-1,1079), (8,1080)] { assert!(!contains(bottom, x, y)); }
    let top = (-1600, -90, 0, -28);
    assert!(contains(top, -1600, -90));
    assert!(contains(top, -50, -29));
    assert!(!contains(top, 0, -50));
}
