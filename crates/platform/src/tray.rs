//! Notification-area icons. Programs send them to whatever window is called `Shell_TrayWnd`;
//! this one stands in front of Explorer's, keeps a copy, and passes every message on.
use crate::image::{self, Pixels};
use crate::util::{hwnd, id, text};
use crate::Post;
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Icon {
    pub hwnd: isize,
    pub uid: u32,
    guid: u128,
    /// Window handles, list positions and tooltips can all change during a session.
    pub pin_key: String,
    pub tip: String,
    pub image: Option<std::sync::Arc<Pixels>>,
    pub hidden: bool,
    callback: u32,
    version: u32,
}

impl Icon {
    pub fn available(&self) -> bool {
        !self.hidden && !self.of_windows() && self.image.is_some()
    }

    /// Volume, network, battery and notifications, which Windows itself puts there.
    pub fn of_windows(&self) -> bool {
        (0x7820_AE73..=0x7820_AE76).contains(&(self.guid as u32))
    }

    fn matches(&self, guid: u128, hwnd: isize, uid: u32) -> bool {
        if guid != 0 {
            self.guid == guid
        } else {
            self.hwnd == hwnd && self.uid == uid
        }
    }
}

fn pin_key(r: &Request, by_guid: bool) -> String {
    if by_guid {
        return format!("guid:{:032x}", r.guid);
    }
    let h = hwnd(r.hwnd);
    if let Some(path) = crate::util::process_path(crate::wins::pid(h)) {
        return format!("app:{}:{}", crate::util::file_stem(&path).to_lowercase(), r.uid);
    }
    // A higher-integrity process may not allow a query for its executable.
    let mut name = [0u16; 256];
    let len = unsafe { GetClassNameW(h, &mut name) };
    format!("class:{}:{}", String::from_utf16_lossy(&name[..len as usize]), r.uid)
}

const STEAM_KEY: &str = "app:steam:1";

// Steam can keep its original Explorer icon without answering TaskbarCreated
// after a Lunet update. Discover the actual registered HWND/UID, not a running
// process or an old entry in the user's pin list. This must never start Steam.
fn steam_path(window: isize) -> Option<String> {
    let path = crate::util::process_path(window_pid(window))?;
    if !path.rsplit(['\\', '/']).next()?.eq_ignore_ascii_case("steam.exe") { return None; }
    Some(path)
}

fn steam_owner(window: isize) -> Option<String> {
    let path = steam_path(window)?;
    let item = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd(window),
        uID: 1,
        guidItem: GUID::zeroed(),
    };
    unsafe { Shell_NotifyIconGetRect(&item) }.ok()?;
    Some(path)
}

fn steam_icon() -> Option<Icon> {
    let mut after = None;
    while let Ok(h) = unsafe { FindWindowExW(None, after, w!("vguiPopupWindow"), None) } {
        after = Some(h);
        let Some(path) = steam_owner(id(h)) else { continue };
        let mut icon = HICON::default();
        if unsafe { ExtractIconExW(&HSTRING::from(path), 0, Some(&mut icon), None, 1) } != 1 { continue; }
        let image = image::from_hicon(icon);
        let _ = unsafe { DestroyIcon(icon) };
        let image = image::trim(image?);
        return Some(Icon {
            hwnd: id(h), uid: 1, pin_key: STEAM_KEY.into(), tip: "Steam".into(),
            image: Some(image.into()), ..Default::default()
        });
    }
    None
}

/// Explorer does not publish the application's private callback. Route only
/// explicit user clicks through the normal app controls until Steam sends it.
pub fn steam_fallback(i: &Icon) -> Option<String> {
    if i.callback != 0 || i.uid != 1 || i.pin_key != STEAM_KEY { return None; }
    steam_path(i.hwnd)
}

fn recover_steam(icons: &mut Vec<Icon>, recovered: Icon) -> bool {
    // A native add may arrive reentrantly while querying Explorer. Keep its
    // callback, image, and any explicit choice to hide this icon.
    if let Some(native) = icons.iter_mut().find(|i| i.matches(0, recovered.hwnd, recovered.uid)) {
        if native.hidden || native.image.is_some() { return false; }
        native.image = recovered.image;
    } else {
        icons.push(recovered);
    }
    true
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Icons(Vec<Icon>),
    Progress { hwnd: isize, pid: u32, progress: Option<Progress> },
    /// An old-style balloon: icon owner, title, text.
    Balloon {
        hwnd: isize,
        title: String,
        body: String,
    },
}

/// One request to add, change or remove an icon, as it travels between processes.
#[derive(Debug, PartialEq)]
struct Request {
    what: u32,
    hwnd: isize,
    uid: u32,
    flags: u32,
    callback: u32,
    hicon: isize,
    tip: String,
    state: u32,
    mask: u32,
    info: String,
    version: u32,
    title: String,
    guid: u128,
}
fn parse(b: &[u8]) -> Option<Request> {
    let u = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    let s = |at: usize, n: usize| b.get(at..at + n * 2).map(|x| text(&x.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>())).unwrap_or_default();
    if u(0)? != 0x3475_3423 {
        return None;
    }
    const N: usize = 8;
    Some(Request {
        what: u(4)?,
        // Handles travel as 32 bits and are sign-extended.
        hwnd: u(N + 4)? as i32 as isize,
        uid: u(N + 8)?,
        flags: u(N + 12)?,
        callback: u(N + 16)?,
        hicon: u(N + 20)? as i32 as isize,
        tip: s(N + 24, 128),
        state: u(N + 280).unwrap_or(0),
        mask: u(N + 284).unwrap_or(0),
        info: s(N + 288, 256),
        version: u(N + 800).unwrap_or(0),
        title: s(N + 804, 64),
        guid: b.get(N + 936..N + 952).map_or(0, |x| u128::from_le_bytes(x.try_into().unwrap())),
    })
}

/// A tray icon and its current rectangle in desktop pixels.
struct Clicked {
    hwnd: isize,
    uid: u32,
    guid: u128,
    place: RECT,
}
static CLICKED: Mutex<Option<Clicked>> = Mutex::new(None);
static VISIBLE: Mutex<Vec<Clicked>> = Mutex::new(Vec::new());

/// Publish before the first click. Mouse hooks may ask for icon bounds before
/// the shell even receives the wheel message.
pub fn publish_places<'a>(icons: impl IntoIterator<Item=(&'a Icon, RECT)>) {
    let mut visible = VISIBLE.lock().unwrap();
    visible.clear();
    visible.extend(icons.into_iter().map(|(i, place)| Clicked { hwnd: i.hwnd, uid: i.uid, guid: i.guid, place }));
}

fn query_place(bytes: &[u8], cursor: POINT, visible: &[Clicked]) -> Option<isize> {
    let mut first = None;
    for item in visible {
        if let Some(value) = whereabouts(bytes, item) {
            let r = item.place;
            if (r.left..r.right).contains(&cursor.x) && (r.top..r.bottom).contains(&cursor.y) {
                return Some(value);
            }
            first.get_or_insert(value);
        }
    }
    first
}

/// A program asks where its icon is (`Shell_NotifyIconGetRect`), often to put a menu there. It asks
/// twice, for the corner and for the size. Explorer would name a place on its hidden taskbar.
/// Prefer the copy under the cursor when the same icon is shown on several screens.
fn whereabouts(b: &[u8], clicked: &Clicked) -> Option<isize> {
    let u = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    if u(0)? != 0x3475_3423 {
        return None;
    }
    let guid = u128::from_le_bytes(b.get(24..40)?.try_into().unwrap());
    let same = if guid != 0 { guid == clicked.guid } else { (u(16)? as i32 as isize, u(20)?) == (clicked.hwnd, clicked.uid) };
    let (x, y) = match u(4)? {
        1 => (clicked.place.left, clicked.place.top),
        2 => (clicked.place.right - clicked.place.left, clicked.place.bottom - clicked.place.top),
        _ => return None,
    };
    same.then_some(((y as i16 as i32) << 16 | x as u16 as i32) as isize)
}

const ADD: u32 = 0;
const MODIFY: u32 = 1;
const DELETE: u32 = 2;
const SETVERSION: u32 = 4;

/// Apply a request. Returns whether the list changed, or `None` if there was no such icon.
fn apply(list: &mut Vec<Icon>, r: &Request, image: impl Fn(isize) -> Option<Pixels>, removed: impl FnOnce(Icon)) -> Option<bool> {
    let by_guid = r.flags & NIF_GUID.0 != 0 && r.guid != 0;
    let guid = if by_guid { r.guid } else { 0 };
    let at = list.iter().position(|i| i.matches(guid, r.hwnd, r.uid));
    match r.what {
        DELETE => at.map(|i| {
            removed(list.remove(i));
            true
        }),
        SETVERSION => at.map(|i| {
            // The shell keeps a separate snapshot for input, including the callback protocol.
            std::mem::replace(&mut list[i].version,r.version)!=r.version
        }),
        ADD | MODIFY => {
            if r.what == MODIFY && at.is_none() {
                return None;
            }
            let i = at.unwrap_or_else(|| {
                list.push(Icon { hwnd: r.hwnd, uid: r.uid, guid, pin_key: pin_key(r, by_guid), ..Default::default() });
                list.len() - 1
            });
            let before = list[i].clone();
            let o = &mut list[i];
            // A program that names its icon by GUID may leave its window out of later requests.
            // Keep the one we know, or the icon is taken for dead and removed.
            if r.hwnd != 0 {
                (o.hwnd, o.uid) = (r.hwnd, r.uid);
            }
            if r.flags & NIF_MESSAGE.0 != 0 {
                o.callback = r.callback;
            }
            if r.flags & NIF_TIP.0 != 0 {
                o.tip = r.tip.clone();
            }
            if r.flags & NIF_ICON.0 != 0 {
                if let Some(p) = image(r.hicon) {
                    if o.image.as_deref() != Some(&p) {
                        o.image = Some(p.into());
                    }
                }
            }
            if r.flags & NIF_STATE.0 != 0 && r.mask & NIS_HIDDEN.0 != 0 {
                o.hidden = r.state & NIS_HIDDEN.0 != 0;
            }
            Some(before != list[i] || at.is_none())
        }
        _ => Some(false),
    }
}

/// On TaskbarCreated some programs (e.g. Proton VPN) delete their icon before adding it
/// again. The delete can come to us and the add go to Explorer's new window.
#[derive(Default)]
struct Restart {
    bar: isize,
    wait: u8,
    removed: Vec<Removed>,
}
struct Removed {
    guid: u128,
    hwnd: isize,
    uid: u32,
    pid: u32,
}
impl Restart {
    fn remember(&mut self, i: &Icon, owner: impl Fn(isize) -> u32) {
        // A delete can precede the first tick of a restart. Ignore ordinary deletes
        // while the taskbar from the last tick is still alive.
        if !i.available() || (self.wait == 0 && owner(self.bar) != 0) {
            return;
        }
        let pid = owner(i.hwnd);
        if pid != 0 && pid != std::process::id() {
            self.removed.push(Removed { guid: i.guid, hwnd: i.hwnd, uid: i.uid, pid });
        }
    }

    /// Once the new taskbar has settled, ask only owners whose icons never came back.
    fn tick(&mut self, bar: isize, in_front: bool, icons: &[Icon], pid: impl Fn(isize) -> u32) -> Vec<isize> {
        if bar != self.bar {
            self.bar = bar;
            self.wait = 2;
            return vec![];
        }
        if self.wait == 0 {
            self.removed.clear();
            return vec![];
        }
        self.wait -= 1;
        if self.wait > 0 {
            return vec![];
        }
        let mut ask = vec![];
        for r in self.removed.drain(..) {
            if bar == 0 || !in_front || icons.iter().any(|i| i.matches(r.guid, r.hwnd, r.uid)) {
                continue;
            }
            if !ask.contains(&r.hwnd) && pid(r.hwnd) == r.pid {
                ask.push(r.hwnd);
            }
        }
        ask
    }
}

/// ITaskbarList3 sends normalized percentages to the task band; no
/// information about file names or download destinations is needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressKind { Pending, Running, Paused, Error }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub kind: ProgressKind,
    pub percent: u8,
}

impl Progress {
    pub fn priority(self) -> (u8, u8) {
        let rank = match self.kind {
            ProgressKind::Error => 4, ProgressKind::Paused => 3,
            ProgressKind::Running => 2, ProgressKind::Pending => 1,
        };
        (rank, 100u8.saturating_sub(self.percent))
    }
}

const PROGRESS_VALUE: u32 = WM_USER + 64;
const PROGRESS_STATE: u32 = WM_USER + 65;
static TRACK_PROGRESS: AtomicBool = AtomicBool::new(true);

pub fn track_progress(on: bool) { TRACK_PROGRESS.store(on, Relaxed); }

fn progress_change(old: Option<Progress>, msg: u32, value: isize) -> Option<Progress> {
    use ProgressKind::*;
    let mut p = old.unwrap_or(Progress { kind: Running, percent: 0 });
    match msg {
        // ITaskbarList3 forwards fixed-point progress to the task band.
        // A full transfer is 0xfffe. Quantize here so sub-percent changes
        // don't wake the composition thread or refresh accessible labels.
        PROGRESS_VALUE if (0..=0xfffe).contains(&value) => {
            p.percent = ((value * 100 + 0x7fff) / 0xfffe) as u8;
            if p.kind == Pending { p.kind = Running; }
        }
        PROGRESS_STATE => p.kind = match i32::try_from(value).ok().map(TBPFLAG) {
            Some(TBPF_NOPROGRESS) => return None,
            Some(TBPF_INDETERMINATE) => { p.percent = 0; Pending }
            Some(TBPF_NORMAL) => Running,
            Some(TBPF_PAUSED) => Paused,
            Some(TBPF_ERROR) => Error,
            _ => return old,
        },
        _ => return old,
    }
    Some(p)
}

#[test]
fn native_progress_obeys_blocking_states_and_clears() {
    use ProgressKind::*;
    let mut p = progress_change(None, PROGRESS_STATE, TBPF_INDETERMINATE.0 as isize);
    assert_eq!(p.unwrap().kind, Pending);
    // Windows 11 ITaskbarList3::SetProgressValue(hwnd, n, 100) samples.
    for (raw, percent) in [(0, 0), (656, 1), (3277, 5), (21626, 33), (55047, 84), (62256, 95), (65534, 100), (24247, 37)] {
        p = progress_change(p, PROGRESS_VALUE, raw);
        assert_eq!(p, Some(Progress { kind: Running, percent }));
    }
    let paused = progress_change(p, PROGRESS_STATE, TBPF_PAUSED.0 as isize);
    assert_eq!(progress_change(paused, PROGRESS_VALUE, 32767), Some(Progress { kind: Paused, percent: 50 }));
    assert!(paused.unwrap().priority() > p.unwrap().priority());
    let error = progress_change(paused, PROGRESS_STATE, TBPF_ERROR.0 as isize);
    assert!(error.unwrap().priority() > paused.unwrap().priority());
    assert_eq!(progress_change(p, PROGRESS_VALUE, -1), p);
    assert_eq!(progress_change(p, PROGRESS_VALUE, 65536), p);
    assert_eq!(progress_change(p, PROGRESS_STATE, TBPF_NOPROGRESS.0 as isize), None);
}

struct Host {
    icons: Vec<Icon>,
    checked_steam: bool,
    progress: HashMap<isize, (u32, Progress)>,
    post: Post<Event>,
    restart: Restart,
}
thread_local!(static HOST: RefCell<Option<Host>> = const { RefCell::new(None) });
static WINDOW: AtomicIsize = AtomicIsize::new(0);

// SendMessageTimeout can re-enter this procedure. Never keep a borrow across a send.
// The existing two-second taskband check also refreshes the verified shell handle.
thread_local!(static EXPLORER: std::cell::Cell<Option<(isize,u32)>> = const { std::cell::Cell::new(None) });

fn resolve_bar(cached: Option<(isize, u32)>, owner: impl Fn(isize) -> u32,
               find: impl FnOnce() -> Option<(isize, u32)>) -> Option<(isize, u32)> {
    cached.filter(|&(h, pid)| pid != 0 && owner(h) == pid).or_else(find)
}

fn explorer() -> Option<HWND> {
    let resolved = resolve_bar(EXPLORER.get(), window_pid, || {
        crate::taskbar::explorer_target().map(|(h,pid)| (id(h),pid))
    });
    EXPLORER.set(resolved);
    resolved.map(|(h,_)| hwnd(h))
}
/// Explorer sends this to whichever window is called `Shell_TrayWnd` while it starts its taskbar.
/// Forwarded with `SendMessage`, Explorer runs the startup inside our synchronous send and
/// aborts; posted, Explorer handles it in its own loop, as it expects.
const START_TASKBAR: u32 = 0x574;
fn forward(m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(h) = explorer() else { return LRESULT(0) };
    if m == START_TASKBAR {
        let _ = unsafe { PostMessageW(Some(h), m, w, l) };
        return LRESULT(0);
    }
    let mut out = 0usize;
    unsafe {
        SendMessageTimeoutW(h, m, w, l, SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG, 1500, Some(&mut out));
    }
    LRESULT(out as isize)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AppBarDataV2 {
    size: u32,
    hwnd: u32,
    callback: u32,
    edge: u32,
    rect: RECT,
    param: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AppBarMsg {
    data: AppBarDataV2,
    message: u32,
    _pad0: u32,
    shared: i64,
    source_pid: u32,
    _pad1: u32,
}

type FarProc = unsafe extern "system" fn() -> isize;
type ShAllocSharedFn = unsafe extern "system" fn(*const c_void, u32, u32) -> *mut c_void;
type ShLockSharedFn = unsafe extern "system" fn(*mut c_void, u32) -> *mut c_void;
type ShUnlockSharedFn = unsafe extern "system" fn(*mut c_void) -> BOOL;
type ShFreeSharedFn = unsafe extern "system" fn(*mut c_void, u32) -> BOOL;

struct ShShared {
    alloc: ShAllocSharedFn,
    lock: ShLockSharedFn,
    unlock: ShUnlockSharedFn,
    free: ShFreeSharedFn,
}

fn sh_shared() -> Option<&'static ShShared> {
    static API: OnceLock<Option<ShShared>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let m = LoadLibraryExW(w!("shlwapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let alloc = std::mem::transmute::<FarProc, ShAllocSharedFn>(GetProcAddress(m, s!("SHAllocShared"))?);
        let lock = std::mem::transmute::<FarProc, ShLockSharedFn>(GetProcAddress(m, s!("SHLockShared"))?);
        let unlock = std::mem::transmute::<FarProc, ShUnlockSharedFn>(GetProcAddress(m, s!("SHUnlockShared"))?);
        let free = std::mem::transmute::<FarProc, ShFreeSharedFn>(GetProcAddress(m, s!("SHFreeShared"))?);
        Some(ShShared { alloc, lock, unlock, free })
    })
    .as_ref()
}

fn appbar_needs_remarshal(cb_data: u32, msg: &AppBarMsg) -> bool {
    cb_data as usize == size_of::<AppBarMsg>() && msg.data.size as usize == size_of::<AppBarDataV2>() && msg.shared != 0 && msg.source_pid != 0
}

/// `SHAppBarMessage` allocates its shared `APPBARDATA` block for whichever process owns the
/// topmost `Shell_TrayWnd` (us). Re-allocate it for Explorer's process before forwarding so
/// in-process, elevated, and third-party AppBar calls (`ABM_QUERYPOS`, `ABM_SETPOS`, etc.) all
/// succeed and receive Explorer's updated rectangle back.
unsafe fn forward_appbar(w: WPARAM, c: &COPYDATASTRUCT) -> LRESULT {
    let raw = || forward(WM_COPYDATA, w, LPARAM(c as *const _ as isize));
    if c.lpData.is_null() || c.cbData as usize != size_of::<AppBarMsg>() {
        return raw();
    }
    let mut msg = unsafe { std::ptr::read_unaligned(c.lpData as *const AppBarMsg) };
    if !appbar_needs_remarshal(c.cbData, &msg) {
        return raw();
    }
    let (Some(eh), Some(sh)) = (explorer(), sh_shared()) else {
        return raw();
    };
    let mut explorer_pid = 0u32;
    unsafe { GetWindowThreadProcessId(eh, Some(&mut explorer_pid)) };
    if explorer_pid == 0 {
        return raw();
    }
    let old = unsafe { (sh.lock)(msg.shared as *mut c_void, msg.source_pid) };
    if old.is_null() {
        return raw();
    }
    let new_h = unsafe { (sh.alloc)(old, size_of::<AppBarDataV2>() as u32, explorer_pid) };
    if new_h.is_null() {
        unsafe {
            let _ = (sh.unlock)(old);
        }
        return raw();
    }
    msg.shared = new_h as isize as i64;
    msg.source_pid = explorer_pid;
    let fwd = COPYDATASTRUCT { dwData: c.dwData, cbData: size_of::<AppBarMsg>() as u32, lpData: &mut msg as *mut _ as *mut c_void };
    let mut out = 0usize;
    let sent = unsafe { SendMessageTimeoutW(eh, WM_COPYDATA, w, LPARAM(&fwd as *const _ as isize), SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG, 1500, Some(&mut out)) };
    if sent.0 != 0 {
        let back = unsafe { (sh.lock)(new_h, explorer_pid) };
        if !back.is_null() {
            unsafe {
                std::ptr::copy_nonoverlapping(back as *const u8, old as *mut u8, size_of::<AppBarDataV2>());
                let _ = (sh.unlock)(back);
            }
        }
    }
    unsafe {
        let _ = (sh.free)(new_h, explorer_pid);
        let _ = (sh.unlock)(old);
    }
    LRESULT(out as isize)
}

thread_local!(static BAND: std::cell::Cell<isize> = const { std::cell::Cell::new(0) });

fn report_progress(m: u32, w: WPARAM, l: LPARAM) {
    if !TRACK_PROGRESS.load(Relaxed) || !matches!(m, PROGRESS_STATE | PROGRESS_VALUE) { return; }
    let app = w.0 as isize;
    let pid = window_pid(app);
    if pid == 0 { return; }
    let change = HOST.with_borrow_mut(|host| {
        let host = host.as_mut()?;
        let old = host.progress.get(&app).filter(|x| x.0 == pid).map(|x| x.1);
        let progress = progress_change(old, m, l.0);
        if progress == old { return None; }
        if let Some(p) = progress { host.progress.insert(app, (pid, p)); }
        else { host.progress.remove(&app); }
        Some((host.post.clone(), Event::Progress { hwnd: app, pid, progress }))
    });
    if let Some((post, event)) = change { post(event); }
}

fn explorer_band() -> Option<HWND> {
    let bar = explorer()?;
    let dest = HWND(unsafe { GetPropW(bar, w!("TaskbandHWND")) }.0);
    let owner = window_pid(id(dest));
    (!dest.is_invalid() && owner != 0 && owner == window_pid(id(bar))).then_some(dest)
}

// This is a child of Lunet's own tray. Only our tray property changes;
// Explorer keeps its original task band and continues to receive requests.
// Never hold a HOST borrow while forwarding a reentrant shell operation.
unsafe extern "system" fn taskband_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m < WM_USER && m != WM_COPYDATA { return unsafe { DefWindowProcW(h, m, w, l) }; }
    report_progress(m, w, l);
    let Some(dest) = explorer_band() else { return LRESULT(0); };
    if matches!(m, PROGRESS_VALUE | PROGRESS_STATE) {
        unsafe { let _ = PostMessageW(Some(dest), m, w, l); }
        return LRESULT(0);
    }
    let mut out = 0;
    unsafe { SendMessageTimeoutW(dest, m, w, l, SMTO_ABORTIFHUNG, 1000, Some(&mut out)); }
    LRESULT(out as isize)
}

/// Programs look on the first taskbar for the window that keeps the list of tasks. Without it `ITaskbarList` refuses to
/// work at all, which some programs do not survive. Explorer still has one, and a new one whenever it starts again.
unsafe fn lend_tasks(h: HWND) -> isize {
    const NAME: PCWSTR = w!("TaskbandHWND");
    unsafe {
        EXPLORER.set(None);
        let bar = explorer();
        let real = bar.map(|e| GetPropW(e, NAME)).unwrap_or_default();
        let relay = BAND.get();
        let active = relay != 0 && TRACK_PROGRESS.load(Relaxed) && explorer_band().is_some();
        let target = if active { HANDLE(hwnd(relay).0) } else { real };
        if target != GetPropW(h, NAME) {
            let _ = if target.is_invalid() { RemovePropW(h, NAME).map(|_| ()) } else { SetPropW(h, NAME, Some(target)) };
        }
        HOST.with_borrow_mut(|host| {
            if let Some(host) = host {
                host.progress.retain(|&h, (pid, _)| active && window_pid(h) == *pid);
            }
        });
        bar.map_or(0, id)
    }
}

const RAISE: usize = 1;

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_COPYDATA => {
                let c = &*(l.0 as *const COPYDATASTRUCT);
                if c.dwData == 3 && !c.lpData.is_null() {
                    let bytes = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize);
                    let mut cursor = POINT::default();
                    let _ = GetCursorPos(&mut cursor);
                    if let Some(at) = query_place(bytes, cursor, &VISIBLE.lock().unwrap())
                        .or_else(|| CLICKED.lock().unwrap().as_ref().and_then(|i| whereabouts(bytes, i))) {
                        return LRESULT(at);
                    }
                }
                // Do not make a tray repaint wait behind an Explorer message.
                // The caller owns the HICON for the duration of this call.
                if c.dwData != 1 || c.lpData.is_null() {
                    return if c.dwData == 0 { forward_appbar(w, c) } else { forward(m, w, l) };
                }
                let bytes = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize);
                let Some(r) = parse(bytes) else { return forward(m, w, l) };
                let mut ok = None;
                let mut events = vec![];
                HOST.with_borrow_mut(|host| {
                    let Some(host) = host else { return };
                    match apply(&mut host.icons, &r, |i| image::from_hicon(HICON(i as _)), |i| host.restart.remember(&i, window_pid)) {
                        Some(changed) => {
                            ok = Some(LRESULT(1));
                            if changed {
                                events.push((host.post.clone(), Event::Icons(host.icons.clone())));
                            }
                        }
                        None => ok = Some(LRESULT(0)),
                    }
                    if r.what <= MODIFY && r.flags & NIF_INFO.0 != 0 && !r.info.is_empty() {
                        events.push((host.post.clone(), Event::Balloon { hwnd: r.hwnd, title: r.title.clone(), body: r.info.clone() }));
                    }
                });
                for (p, e) in events {
                    p(e);
                }
                // No HOST borrow survives a synchronous reentrant shell call.
                let through = forward(m, w, l);
                ok.unwrap_or(through)
            }
            WM_TIMER => {
                let bar = lend_tasks(h);
                // Explorer raises its own window now and then; whoever is in front gets the icons.
                let mut first = FindWindowW(w!("Shell_TrayWnd"), None).ok();
                if first.is_some_and(|f| f != h) {
                    let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    first = FindWindowW(w!("Shell_TrayWnd"), None).ok();
                }
                let mut ask = vec![];
                let dead = HOST.with_borrow_mut(|host| {
                    let host = host.as_mut()?;
                    let n = host.icons.len();
                    host.icons.retain(|i| IsWindow(Some(hwnd(i.hwnd))).as_bool());
                    ask = host.restart.tick(bar, first == Some(h), &host.icons, window_pid);
                    (n != host.icons.len()).then(|| (host.post.clone(), host.icons.clone()))
                });
                if let Some((p, i)) = dead {
                    p(Event::Icons(i));
                }
                for owner in ask {
                    let _ = PostMessageW(Some(hwnd(owner)), RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
                }
                // One check after startup. Never keep a HOST borrow over a
                // shell call; it can synchronously send WM_COPYDATA back here.
                if bar != 0 && first == Some(h) && HOST.with_borrow_mut(|host| {
                    host.as_mut().is_some_and(|host| {
                        !std::mem::replace(&mut host.checked_steam, true)
                            && !host.icons.iter().any(|i| i.pin_key == STEAM_KEY && (i.hidden || i.available()))
                    })
                }) {
                    if let Some(icon) = steam_icon() {
                        let owner = icon.hwnd;
                        let update = HOST.with_borrow_mut(|host| {
                            let host = host.as_mut()?;
                            recover_steam(&mut host.icons, icon).then(|| (host.post.clone(), host.icons.clone()))
                        });
                        if let Some((post, icons)) = update {
                            post(Event::Icons(icons));
                            // The initial broadcast can race Explorer's tray
                            // window after an upgrade. Retry just this verified
                            // owner once; never launch a new Steam process.
                            if steam_path(owner).is_some() {
                                let _ = PostMessageW(Some(hwnd(owner)), RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
                            }
                        }
                    }
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = RemovePropW(h, w!("TaskbandHWND"));
                PostQuitMessage(0);
                LRESULT(0)
            }
            // Everything else that programs ask of the taskbar goes to the real one.
            _ if m >= WM_USER => {
                report_progress(m, w, l);
                forward(m, w, l)
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

/// Start collecting icons. Programs are asked to send theirs again.
pub fn start(post: Post<Event>) {
    if WINDOW.load(Relaxed) != 0 {
        return;
    }
    crate::util::thread("tray", move || unsafe {
        let Ok(hi) = GetModuleHandleW(None) else { return };
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi.into(), lpszClassName: w!("Shell_TrayWnd"), ..Default::default() };
        RegisterClassW(&wc);
        HOST.set(Some(Host { icons: vec![], checked_steam: false, post, restart: Restart::default(), progress: HashMap::new() }));
        let Ok(h) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("Shell_TrayWnd"), None, WS_POPUP, 0, 0, 0, 0, None, None, Some(hi.into()), None) else { return };
        // Programs look for the notification area inside.
        let _ = CreateWindowExW(Default::default(), w!("Static"), None, WS_CHILD, 0, 0, 0, 0, Some(h), None, Some(hi.into()), None);
        let band_class = w!("LunetTaskBand");
        let wc = WNDCLASSW { lpfnWndProc: Some(taskband_proc), hInstance: hi.into(), lpszClassName: band_class, ..Default::default() };
        if RegisterClassW(&wc) != 0 {
            if let Ok(child) = CreateWindowExW(Default::default(), band_class, None, WS_CHILD, 0, 0, 0, 0, Some(h), None, Some(hi.into()), None) {
                BAND.set(id(child));
            }
        }
        // Programs running as administrator are allowed to talk to us, and so are the ones below.
        let _ = ChangeWindowMessageFilterEx(h, WM_COPYDATA, MSGFLT_ALLOW, None);
        let bar = lend_tasks(h);
        HOST.with_borrow_mut(|host| {
            if let Some(host) = host {
                host.restart.bar = bar;
            }
        });
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        WINDOW.store(id(h), Relaxed);
        SetTimer(Some(h), RAISE, 2000, None);
        let _ = SendNotifyMessageW(HWND_BROADCAST, RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        WINDOW.store(0, Relaxed);
        let _ = UnregisterClassW(band_class, Some(hi.into()));
        let _ = UnregisterClassW(w!("Shell_TrayWnd"), Some(hi.into()));
    });
}
pub fn stop() {
    let h = WINDOW.load(Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        for _ in 0..100 {
            if WINDOW.load(Relaxed) == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Left,
    /// The second click; the first was already sent.
    Double,
    Right,
    Middle,
    Wheel(i32),
}

#[derive(Debug, PartialEq)]
pub enum WheelTarget {
    Native,
    Brightness,
}

fn has_bridge(window: HWND) -> bool {
    unsafe { !window.0.is_null() && GetPropW(window,w!("ProfileBrightness.SmoothInput.v1")).0 == window.0 }
}

/// Only consider the actual owner. Tooltips and pinned names are not identities.
pub fn wheel_target(i: &Icon) -> WheelTarget {
    if i.uid != 1 || has_bridge(hwnd(i.hwnd)) { return WheelTarget::Native; }
    let Some(path) = crate::util::process_path(owner_pid(i)) else { return WheelTarget::Native };
    classify_wheel(path, i.uid)
}

fn ini_preference(ini: &str, name: &str) -> Option<i32> {
    ini.trim_start_matches('\u{feff}').lines().rev().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        if !key.trim().eq_ignore_ascii_case(name) { return None; }
        value.trim().parse::<i32>().ok()
    })
}

fn ini_wheel_step(ini: &str) -> Option<u8> {
    ini_preference(ini, "WheelStep").map(|v| v.clamp(1,25) as u8)
}

pub fn profile_icon(i: &Icon) -> bool {
    has_bridge(hwnd(i.hwnd)) || (i.uid == 1 && crate::util::process_path(owner_pid(i))
        .is_some_and(|path| classify_wheel(path,i.uid) == WheelTarget::Brightness))
}

pub fn double_click_radius() -> (i32,i32) {
    unsafe { (GetSystemMetrics(SM_CXDOUBLECLK)/2, GetSystemMetrics(SM_CYDOUBLECLK)/2) }
}

fn skipped_profiles(path: &std::path::Path) -> Option<u32> {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    let dir = path.parent()?;
    if dir.file_name()?.eq_ignore_ascii_case("Runtime") {
        let file = dir.parent()?.join("Settings.ini");
        match file.metadata() {
            Ok(meta) if meta.is_file() && meta.len() <= 65_536 => {
                let text = std::fs::read_to_string(file).ok()?;
                Some(ini_preference(&text, "SkippedProfiles").unwrap_or_default() as u32 & 7)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(0),
            _ => None,
        }
    } else {
        Some(crate::util::reg_u32(HKEY_CURRENT_USER, r"Software\ProfileBrightness", "SkippedProfiles").unwrap_or_default() & 7)
    }
}

/// Only an explicit double click may cycle. A successful bridge post owns
/// the gesture exclusively, so the helper never races a second ASUS request.
pub fn cycle_profiles(i: &Icon) -> bool {
    let window = hwnd(i.hwnd);
    if has_bridge(window) {
        return unsafe { PostMessageW(Some(window),0x8541,WPARAM(2),LPARAM(0)).is_ok() };
    }
    let Some(path) = crate::util::process_path(owner_pid(i)) else { return false };
    if classify_wheel(path.clone(), i.uid) != WheelTarget::Brightness { return false; }
    skipped_profiles(std::path::Path::new(&path)).is_some_and(crate::power::Armoury::cycle_profile)
}

/// The unmodified tray utility only accepts its own wheel events on Explorer.
/// Follow its live preference rather than the unrelated Lunet slider setting.
pub fn profile_step(i: &Icon) -> u8 {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    use std::path::Path;
    if let Some(exe) = crate::util::process_path(owner_pid(i)) {
        let path = Path::new(&exe);
        if let Some(dir) = path.parent().filter(|dir| dir.ends_with("Runtime") ||
            dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("runtime"))) {
            if let Some(base) = dir.parent() {
                let ini = base.join("Settings.ini");
                if ini.metadata().is_ok_and(|m| m.is_file() && m.len() <= 65_536) {
                    if let Ok(s) = std::fs::read_to_string(ini) {
                        return ini_wheel_step(&s).unwrap_or(10);
                    }
                }
            }
        }
    }
    crate::util::reg_u32(HKEY_CURRENT_USER, r"Software\ProfileBrightness", "WheelStep")
        .map(|n| (n as i32).clamp(1,25) as u8).unwrap_or(10)
}

#[test]
fn respects_profile_brightness_wheel_step() {
    assert_eq!(ini_preference("\u{feff}SkippedProfiles = 2\r\nWheelStep=7\r\nskippedprofiles=5", "SkippedProfiles"), Some(5));
    assert_eq!(ini_wheel_step("\u{feff}WheelStep = 5\r\nIconStyle=1\r\n"), Some(5));
    assert_eq!(ini_wheel_step("wheelstep=3\nWheelStep = +5\nWheelStep=bad"), Some(5));
    assert_eq!(ini_wheel_step("WheelStep=0"), Some(1));
    assert_eq!(ini_wheel_step("WheelStep=90"), Some(25));
    assert_eq!(ini_wheel_step("Step=25"), None);
}

fn classify_wheel(path: String, uid: u32) -> WheelTarget {
    let exe = path.rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase();
    // The original helper filters its low-level wheel events to Explorer's PID.
    // Only its single brightness icon needs the local monitor slider fallback.
    if exe == "profilebrightnesstray.exe" && uid == 1 { return WheelTarget::Brightness; }
    // A tray app may implement its own wheel shortcut even when it has
    // an audio session. Only task buttons should adjust app volume.
    WheelTarget::Native
}

/// Tell the icon's owner it was clicked at a point on screen. `place`: where the icon itself is.
pub fn click(i: &Icon, c: Click, x: i32, y: i32, place: RECT) {
    unsafe {
        if (i.callback == 0 && !matches!(c, Click::Wheel(_))) || !IsWindow(Some(hwnd(i.hwnd))).as_bool() {
            return;
        }
        *CLICKED.lock().unwrap() = Some(Clicked { hwnd: i.hwnd, uid: i.uid, guid: i.guid, place });
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd(i.hwnd), Some(&mut pid));
        let window=hwnd(i.hwnd);
        if !matches!(c,Click::Wheel(_)){let _ = AllowSetForegroundWindow(pid);}
        let bridge=has_bridge(window);
        if bridge {
            let (kind,value)=match c {
                Click::Left=>(1,0), Click::Double=>(2,0), Click::Wheel(d)=>(3,d),
                Click::Right=>(4,0), Click::Middle=>(0,0),
            };
            if kind!=0 && PostMessageW(Some(window),0x8541,WPARAM(kind),LPARAM(value as isize)).is_ok() && kind!=4 {return;}
        }
        let c=if c==Click::Left && !bridge && i.pin_key.starts_with("app:profilebrightnesstray:") {Click::Right} else {c};
        let modern = i.version >= 4;
        let send = |msg: u32| {
            let (w, l) = if modern { (((y as u16 as usize) << 16) | x as u16 as usize, ((i.uid << 16) | msg) as isize) } else { (i.uid as usize, msg as isize) };
            if i.callback != 0 {
                // Queue in input order, including wheel and double-clicks.
                // A busy tray owner must never delay the bar's UI thread.
                let _ = PostMessageW(Some(window), i.callback, WPARAM(w), LPARAM(l));
            }
        };
        send(WM_MOUSEMOVE);
        match c {
            Click::Left => {
                send(WM_LBUTTONDOWN);
                send(WM_LBUTTONUP);
                if i.version >= 3 {
                    send(NIN_SELECT);
                }
            }
            Click::Double => {
                send(WM_LBUTTONDBLCLK);
                send(WM_LBUTTONUP);
            }
            Click::Right => {
                send(WM_RBUTTONDOWN);
                send(WM_RBUTTONUP);
                if i.version >= 3 {
                    send(WM_CONTEXTMENU);
                }
            }
            Click::Wheel(delta) => {
                // A tray callback and a window procedure are separate input paths.
                // Preserve the icon identity in the callback, and send the actual
                // signed delta to the owner, including partial precision-wheel steps.
                let point=((y as u16 as u32)<<16)|x as u16 as u32;
                if i.callback != 0 && i.callback != WM_MOUSEWHEEL {
                    let (w,l) = if modern {
                        (point as usize, (i.uid << 16) | WM_MOUSEWHEEL)
                    } else {
                        (i.uid as usize, WM_MOUSEWHEEL)
                    };
                    let _ = PostMessageW(Some(window), i.callback, WPARAM(w), LPARAM(l as isize));
                }
                let _=PostMessageW(Some(window),WM_MOUSEWHEEL,WPARAM((delta as u16 as usize)<<16),LPARAM(point as i32 as isize));
            }
            Click::Middle => {
                send(WM_MBUTTONDOWN);
                send(WM_MBUTTONUP);
            }
        }
    }
}
fn window_pid(w: isize) -> u32 {
    crate::wins::pid(hwnd(w))
}
pub fn owner_pid(i: &Icon) -> u32 {
    window_pid(i.hwnd)
}
pub fn double_click_time() -> std::time::Duration {
    std::time::Duration::from_millis(unsafe { GetDoubleClickTime() } as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explorer_handle_requires_a_live_verified_owner() {
        let bar = Some((41, 230));
        assert_eq!(resolve_bar(bar, |_| 230, || panic!("re-enumerated shell")), bar);
        assert_eq!(resolve_bar(bar, |_| 0, || None), None);
        assert_eq!(resolve_bar(bar, |_| 19, || Some((42, 231))), Some((42, 231)));
        assert_eq!(resolve_bar(None, |_| 0, || bar), bar);
    }
    fn wire(what: u32, uid: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut b = vec![0u8; 8 + 956];
        let mut put = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0, 0x3475_3423);
        put(4, what);
        put(8 + 4, 0xFFFF_FF00);
        put(8 + 8, uid);
        put(8 + 12, flags);
        put(8 + 16, 1234);
        for (i, u) in tip.encode_utf16().enumerate() {
            b[8 + 24 + i * 2..][..2].copy_from_slice(&u.to_le_bytes());
        }
        b
    }
    #[test]
    fn tray_version_reaches_shell_immediately() {
        let mut icons=vec![];
        let add=parse(&wire(ADD,1,5,"test")).unwrap();
        apply(&mut icons,&add,|_|None,drop);
        let mut version=parse(&wire(SETVERSION,1,0,"")).unwrap();
        version.version=4;
        assert_eq!(apply(&mut icons,&version,|_|None,drop),Some(true));
        assert_eq!(icons[0].version,4);
        assert_eq!(apply(&mut icons,&version,|_|None,drop),Some(false));
    }
    #[test]
    fn steam_recovery_keeps_native_callbacks_and_obeys_delete() {
        let image = Pixels { w: 1, h: 1, bgra: vec![255; 4] };
        let recovered = Icon { hwnd: -256, uid: 1, pin_key: STEAM_KEY.into(),
            image: Some(image.into()), ..Default::default() };
        let mut icons = vec![];
        assert!(recover_steam(&mut icons, recovered.clone()));
        assert!(icons[0].available());
        assert!(!recover_steam(&mut icons, recovered.clone()));
        let add = parse(&wire(ADD, 1, NIF_MESSAGE.0 | NIF_TIP.0, "Steam")).unwrap();
        assert_eq!(apply(&mut icons, &add, |_|None, drop), Some(true));
        assert_eq!(icons.len(), 1);
        assert_eq!(icons[0].callback, 1234);
        assert_eq!(steam_fallback(&icons[0]), None);
        icons[0].image = None;
        assert!(recover_steam(&mut icons, recovered.clone()));
        assert_eq!(icons[0].callback, 1234);
        icons[0].hidden = true;
        assert!(!recover_steam(&mut icons, recovered));
        assert!(!icons[0].available());
        let delete = parse(&wire(DELETE, 1, 0, "")).unwrap();
        assert_eq!(apply(&mut icons, &delete, |_|None, drop), Some(true));
        assert!(icons.is_empty());
    }
    #[test]
    #[ignore = "Requires a running Steam client with a live Windows tray icon"]
    fn running_steam_has_a_registered_notification_icon() {
        let icon = steam_icon().expect("registered Steam icon");
        assert!(icon.available());
        assert_eq!(icon.pin_key, STEAM_KEY);
        assert!(steam_fallback(&icon).is_some());
    }
    #[test]
    fn life_of_an_icon() {
        let mut l = vec![];
        let go = |l: &mut Vec<Icon>, b: Vec<u8>| apply(l, &parse(&b).unwrap(), |_| None, drop);
        assert_eq!(go(&mut l, wire(MODIFY, 7, 5, "x")), None, "changing an unknown icon fails");
        assert_eq!(go(&mut l, wire(ADD, 7, 5, "Zażółć")), Some(true));
        assert_eq!((l[0].tip.as_str(), l[0].hwnd, l[0].callback), ("Zażółć", -256, 1234));
        assert_eq!(go(&mut l, wire(MODIFY, 7, 4, "Zażółć")), Some(false), "same tip, nothing to redraw");
        assert_eq!(go(&mut l, wire(DELETE, 7, 0, "")), Some(true));
        assert!(l.is_empty());
    }
    /// As Proton VPN does it: the window comes with the icon and is left out afterwards.
    #[test]
    fn an_icon_named_by_guid_keeps_its_window() {
        let named = |what: u32, window: u32, state: u32| {
            let mut b = wire(what, 0, NIF_GUID.0 | NIF_STATE.0, "");
            let mut put = |at: usize, v: u32| b[8 + at..][..4].copy_from_slice(&v.to_le_bytes());
            put(4, window);
            put(280, state);
            put(284, NIS_HIDDEN.0);
            put(936, 0x5048_7227);
            b
        };
        let mut l = vec![];
        let go = |l: &mut Vec<Icon>, b: Vec<u8>| apply(l, &parse(&b).unwrap(), |_| None, drop);
        assert_eq!(go(&mut l, named(ADD, 67296, NIS_HIDDEN.0)), Some(true));
        let key = l[0].pin_key.clone();
        assert_eq!(go(&mut l, named(MODIFY, 0, 0)), Some(true), "it comes out of hiding");
        assert_eq!((l.len(), l[0].hwnd, l[0].hidden), (1, 67296, false));
        go(&mut l, named(DELETE, 67296, 0));
        go(&mut l, named(ADD, 72951, 0));
        assert_eq!(l[0].pin_key, key);
    }
    #[test]
    fn ask_once_for_an_icon_that_went_to_explorer() {
        let mut restart = Restart { bar: 10, ..Default::default() };
        let owner = |h| if h == 42 { 7 } else { 0 };
        let icon = Icon { hwnd: 42, guid: 123, image: Some(Pixels { w: 1, h: 1, bgra: vec![0; 4] }.into()), ..Default::default() };
        let mut list = vec![icon.clone()];
        let mut delete = parse(&wire(DELETE, 0, NIF_GUID.0, "")).unwrap();
        delete.hwnd = 0;
        delete.guid = 123;
        // The old bar is gone, but we haven't had a timer tick yet.
        assert_eq!(apply(&mut list, &delete, |_| None, |i| restart.remember(&i, owner)), Some(true));
        assert!(list.is_empty());
        assert_eq!(restart.removed.len(), 1);
        assert!(restart.tick(0, true, &list, owner).is_empty());
        assert!(restart.tick(0, true, &list, owner).is_empty());
        assert!(restart.tick(11, false, &list, owner).is_empty());
        restart.remember(&Icon { guid: 456, ..icon }, owner);
        assert!(restart.tick(12, false, &list, owner).is_empty());
        assert!(restart.tick(12, true, &list, owner).is_empty());
        assert_eq!(restart.tick(12, true, &list, owner), [42], "one message even for two icons");
        assert!(restart.tick(12, true, &list, owner).is_empty());
    }
    #[test]
    fn skip_normal_deletes_returned_icons_and_reused_windows() {
        let mut restart = Restart { bar: 10, ..Default::default() };
        let icon = Icon { hwnd: 42, guid: 123, image: Some(Pixels { w: 1, h: 1, bgra: vec![0; 4] }.into()), ..Default::default() };
        restart.remember(&icon, |_| 7);
        assert!(restart.removed.is_empty(), "old taskbar still alive");
        let owner = |h| if h == 10 { 0 } else { 7 };
        restart.remember(&icon, owner);
        restart.remember(&Icon { hwnd: 43, guid: 0, ..icon.clone() }, owner);
        assert_eq!(restart.removed.len(), 2);
        let list = [Icon { hwnd: 44, ..icon }];
        for _ in 0..3 {
            assert!(restart.tick(11, true, &list, |h| if h == 43 { 8 } else { 7 }).is_empty());
        }
        assert!(restart.removed.is_empty());
    }
    #[test]
    fn a_program_learns_where_its_icon_was_clicked() {
        let ask = |what: u32, window: u32, uid: u32, guid: u128| {
            let mut b: Vec<u8> = [0x3475_3423, what, 40, 0, window, uid].iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
            b.extend(guid.to_le_bytes());
            b
        };
        // On a screen to the left of the main one.
        let mut i = Clicked { hwnd: -256, uid: 7, guid: 0, place: RECT { left: -300, top: 1030, right: -268, bottom: 1062 } };
        let pair = |v: Option<isize>| v.map(|v| (v as i16, (v >> 16) as i16));
        assert_eq!(pair(whereabouts(&ask(1, 0xFFFF_FF00, 7, 0), &i)), Some((-300, 1030)));
        assert_eq!(pair(whereabouts(&ask(2, 0xFFFF_FF00, 7, 0), &i)), Some((32, 32)), "the size and not the other corner");
        assert_eq!(whereabouts(&ask(1, 0xFFFF_FF00, 8, 0), &i), None, "another icon");
        assert_eq!(whereabouts(&ask(1, 0, 0, 5), &i), None);
        i.guid = 5;
        assert_eq!(pair(whereabouts(&ask(1, 0, 0, 5), &i)), Some((-300, 1030)));
        assert_eq!(whereabouts(&ask(1, 0, 0, 5)[..30], &i), None);
        assert_eq!(whereabouts(&[], &i), None);
        let other = Clicked { place: RECT {left: 900, top: 700, right: 940, bottom: 740}, ..i };
        let visible = [other, i];
        assert_eq!(pair(query_place(&ask(1,0,0,5), POINT{x:-280,y:1040}, &visible)),Some((-300,1030)));
        assert_eq!(pair(query_place(&ask(2,0,0,5), POINT{x:910,y:720}, &visible)),Some((40,40)));
    }
    #[test]
    fn wheel_goes_directly_to_tray_owner_even_if_it_has_an_audio_session() {
        use WheelTarget::*;
        let target = |s: &str, uid| classify_wheel(s.to_string(), uid);
        assert_eq!(target(r"C:\Tray\ProfileBrightnessTray.exe",1), Brightness);
        assert_eq!(target("ProfileBrightnessTray.exe",2), Native);
        assert_eq!(target("MyProfileBrightnessTray.exe",1), Native);
        for name in ["EarTrumpet.exe", "SndVol.exe", "Twinkle Tray.exe", "VolumeMixer.exe"] {
            assert_eq!(target(name,1), Native);
        }
        let owner = r"C:\Volume\Discord.exe";
        assert_eq!(target(owner, 47), Native);
        assert_eq!(target("Spotify.exe", 1), Native);
    }
    #[test]
    fn native_clicks_reach_the_registered_owner_in_order() {
        unsafe {
            let h = CreateWindowExW(Default::default(), w!("Static"), None, WS_CHILD,
                0,0,0,0, Some(HWND_MESSAGE), None, None, None).unwrap();
            let mut icon = Icon { hwnd: id(h), uid: 18, callback: WM_APP + 316, ..Default::default() };
            for version in [0, 3, 4] {
                icon.version = version;
                for gesture in [Click::Left, Click::Double, Click::Right, Click::Middle] {
                    click(&icon, gesture, -210, 370, RECT::default());
                }
                let mut expected = vec![WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP];
                if version >= 3 { expected.push(NIN_SELECT); }
                expected.extend([WM_MOUSEMOVE, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP]);
                if version >= 3 { expected.push(WM_CONTEXTMENU); }
                expected.extend([WM_MOUSEMOVE, WM_MBUTTONDOWN, WM_MBUTTONUP]);
                let mut m = MSG::default();
                for code in expected {
                    assert!(PeekMessageW(&mut m,Some(h),icon.callback,icon.callback,PM_REMOVE).as_bool());
                    let (w,l) = if version == 4 { ((370<<16)|(-210i16 as u16 as usize), (18<<16)|code) } else { (18,code) };
                    assert_eq!((m.wParam.0,m.lParam.0), (w,l as isize));
                }
                assert!(!PeekMessageW(&mut m,Some(h),icon.callback,icon.callback,PM_REMOVE).as_bool());
            }
            let _ = DestroyWindow(h);
        }
    }
    #[test]
    fn wheel_reaches_owner_and_callback_or_only_the_brightness_bridge() {
        unsafe {
            let h = CreateWindowExW(Default::default(), w!("Static"), None, WS_CHILD,
                0,0,0,0, Some(HWND_MESSAGE), None, None, None).unwrap();
            let mut icon = Icon { hwnd: id(h), uid: 7, callback: WM_APP + 452, ..Default::default() };
            let read = |code| {
                let mut msg = MSG::default();
                PeekMessageW(&mut msg,Some(h),code,code,PM_REMOVE).as_bool()
                    .then_some((msg.wParam.0, msg.lParam.0))
            };
            let point = (1130 << 16) | (-300i16 as u16 as usize);
            for version in [0,4] {
                icon.version = version;
                click(&icon,Click::Wheel(-60),-300,1130,RECT::default());
                // The owner receives the hover notification first. Both
                // messages are queued, so check them in dispatch order.
                let hover = if version == 4 { (point, ((7 << 16) | WM_MOUSEMOVE) as isize) }
                    else { (7, WM_MOUSEMOVE as isize) };
                assert_eq!(read(icon.callback), Some(hover));
                let callback = if version == 4 { (point,((7<<16) | WM_MOUSEWHEEL) as isize) }
                    else { (7,WM_MOUSEWHEEL as isize) };
                assert_eq!(read(icon.callback),Some(callback));
                assert_eq!(read(WM_MOUSEWHEEL),Some(((-60i16 as u16 as usize)<<16, point as isize)));
            }
            SetPropW(h,w!("ProfileBrightness.SmoothInput.v1"),Some(HANDLE(h.0))).unwrap();
            assert_eq!(wheel_target(&icon), WheelTarget::Native);
            assert!(profile_icon(&icon));
            assert!(cycle_profiles(&icon));
            assert_eq!(read(0x8541),Some((2,0)));
            assert_eq!(read(0x8541),None);
            click(&icon, Click::Wheel(240), -300,1130, RECT::default());
            assert_eq!(read(0x8541),Some((3,240)));
            assert_eq!(read(WM_MOUSEWHEEL),None);
            assert_eq!(read(icon.callback),None);
            let _ = DestroyWindow(h);
        }
    }
    #[test]
    fn rubbish_is_refused() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[1; 40]), None);
        assert!(parse(&wire(ADD, 1, 0, "a")[..40]).is_some_and(|r| r.tip.is_empty()));
    }
    #[test]
    fn appbar_wire_layout_matches_windows() {
        assert_eq!(size_of::<AppBarDataV2>(), 40);
        assert_eq!(size_of::<AppBarMsg>(), 64);
        assert_eq!(std::mem::offset_of!(AppBarDataV2, rect), 16);
        assert_eq!(std::mem::offset_of!(AppBarMsg, message), 40);
        assert_eq!(std::mem::offset_of!(AppBarMsg, shared), 48);
        assert_eq!(std::mem::offset_of!(AppBarMsg, source_pid), 56);
        let mut msg =
            AppBarMsg { data: AppBarDataV2 { size: 40, hwnd: 1, callback: 0, edge: 3, rect: RECT::default(), param: 0 }, message: ABM_SETPOS, _pad0: 0, shared: 0x1234, source_pid: 42, _pad1: 0 };
        assert!(appbar_needs_remarshal(64, &msg));
        assert!(!appbar_needs_remarshal(32, &msg));
        msg.shared = 0;
        assert!(!appbar_needs_remarshal(64, &msg));
        msg.shared = 0x1234;
        msg.data.size = 48;
        assert!(!appbar_needs_remarshal(64, &msg));
    }
}
