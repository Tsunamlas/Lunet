//! Battery, power modes and plans, screen brightness.
use crate::Post;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use windows::core::*;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::IO::DeviceIoControl;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub plugged: bool,
    pub saver: bool,
    pub minutes: Option<u32>,
}
pub fn battery() -> Option<Battery> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()? };
    // 128: no battery; 255: unknown.
    if s.BatteryFlag & 128 != 0 || s.BatteryFlag == 255 || s.BatteryLifePercent > 100 { return None; }
    Some(Battery {
        percent: s.BatteryLifePercent,
        charging: s.BatteryFlag & 8 != 0,
        plugged: s.ACLineStatus == 1,
        saver: s.SystemStatusFlag == 1,
        minutes: battery_minutes(&s, || {
            let mut state = SYSTEM_BATTERY_STATE::default();
            unsafe {
                CallNtPowerInformation(SystemBatteryState, None, 0, Some(std::ptr::addr_of_mut!(state).cast()),
                    std::mem::size_of::<SYSTEM_BATTERY_STATE>() as u32).ok().ok()?;
            }
            Some(state)
        }),
    })
}

fn battery_minutes(status: &SYSTEM_POWER_STATUS, details: impl FnOnce() -> Option<SYSTEM_BATTERY_STATE>) -> Option<u32> {
    if status.ACLineStatus == 1 || status.BatteryFlag & 8 != 0 { return None; }
    let minutes = |s: u32| (s != 0 && s != BATTERY_UNKNOWN_TIME).then_some(s.div_ceil(60));
    if let Some(t) = minutes(status.BatteryLifeTime) { return Some(t); }
    let b = details()?;
    if !b.BatteryPresent || b.AcOnLine || b.Charging || !b.Discharging { return None; }
    if let Some(t) = minutes(b.EstimatedTime) { return Some(t); }
    // Last resort on hardware without a firmware prediction. Rate is a
    // signed mW value stored in a DWORD. Positive rates mean charging.
    if matches!(b.RemainingCapacity, 0 | BATTERY_UNKNOWN_CAPACITY) || b.Rate == BATTERY_UNKNOWN_RATE { return None; }
    let rate = b.Rate as i32;
    if rate >= 0 { return None; }
    let secs = u64::from(b.RemainingCapacity) * 3600 / u64::from(rate.unsigned_abs());
    minutes(u32::try_from(secs).ok()?)
}

#[test]
fn discharge_time_prefers_windows_and_never_uses_ac_or_unknown_rate() {
    let mut s = SYSTEM_POWER_STATUS { BatteryLifeTime: 7201, ..Default::default() };
    assert_eq!(battery_minutes(&s, || panic!("extra query")), Some(121));
    s.BatteryLifeTime = BATTERY_UNKNOWN_TIME;
    let mut b = SYSTEM_BATTERY_STATE { BatteryPresent: true, Discharging: true,
        EstimatedTime: 5400, RemainingCapacity: 30000, Rate: -12000i32 as u32, ..Default::default() };
    assert_eq!(battery_minutes(&s, || Some(b)), Some(90));
    b.EstimatedTime = BATTERY_UNKNOWN_TIME;
    assert_eq!(battery_minutes(&s, || Some(b)), Some(150));
    for rate in [0, 12000, BATTERY_UNKNOWN_RATE] {
        b.Rate = rate;
        assert_eq!(battery_minutes(&s, || Some(b)), None);
    }
    s.BatteryLifeTime = 1;
    assert_eq!(battery_minutes(&s, || None), Some(1));
    s.ACLineStatus = 1;
    assert_eq!(battery_minutes(&s, || panic!("charging")), None);
    s.ACLineStatus = 0;
    s.BatteryFlag = 8;
    assert_eq!(battery_minutes(&s, || None), None);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Efficiency,
    Balanced,
    Performance,
}
const EFFICIENCY: GUID = GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a);
const BETTER: GUID = GUID::from_u128(0x3af9b8d9_7c97_431d_ad78_34a8bfea439f);
const BEST: GUID = GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238);

fn powrprof(name: PCSTR) -> Option<unsafe extern "system" fn() -> isize> {
    static DLL: OnceLock<Option<isize>> = OnceLock::new();
    let h = (*DLL.get_or_init(|| unsafe { LoadLibraryExW(w!("powrprof.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok().map(|h| h.0 as isize) }))?;
    unsafe { GetProcAddress(HMODULE(h as _), name) }
}
/// The slider in Windows' power settings. `None` when the current plan has no modes.
pub fn mode() -> Option<Mode> {
    unsafe {
        let f: unsafe extern "system" fn(*mut GUID) -> u32 = std::mem::transmute(powrprof(s!("PowerGetEffectiveOverlayScheme"))?);
        let mut g = GUID::zeroed();
        (f(&mut g) == 0).then_some(match g {
            EFFICIENCY => Mode::Efficiency,
            BEST | BETTER => Mode::Performance,
            id if id == GUID::zeroed() => Mode::Balanced,
            _ => return None,
        })
    }
}
fn set_mode(m: Mode) {
    unsafe {
        let Some(f) = powrprof(s!("PowerSetActiveOverlayScheme")) else { return };
        let f: unsafe extern "system" fn(*const GUID) -> u32 = std::mem::transmute(f);
        f(&match m {
            Mode::Efficiency => EFFICIENCY,
            Mode::Balanced => GUID::zeroed(),
            Mode::Performance => BEST,
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub id: u128,
    pub name: String,
    // Language-neutral string resource for a built-in scheme, even a
    // duplicated one. A plain FriendlyName is the user's own and stays as is.
    pub builtin: Option<&'static str>,
    pub active: bool,
}

impl Plan {
    pub fn label(&self) -> &str {
        self.builtin.map(lunet_core::i18n::tr).unwrap_or(&self.name)
    }
}

fn scheme_key(value: &str) -> Option<&'static str> {
    let mut parts = value.strip_prefix('@')?.split(',');
    let dll = parts.next()?.rsplit(['\\', '/']).next()?;
    if !dll.eq_ignore_ascii_case("powrprof.dll") { return None; }
    Some(match parts.next()?.trim() {
        "-11" => "Power saver",
        "-13" => "High performance",
        "-15" => "Balanced",
        "-19" => "Ultimate Performance",
        _ => return None,
    })
}

fn scheme_label(id: u128) -> Option<&'static str> {
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    let hex = format!("{id:032x}");
    let path = format!(r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes\{}-{}-{}-{}-{}",
        &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]);
    scheme_key(&crate::util::reg_text(HKEY_LOCAL_MACHINE, &path, "FriendlyName")?)
}

#[test]
fn power_schemes_localize_only_the_windows_resource() {
    for (number, key) in [(11, "Power saver"), (13, "High performance"), (15, "Balanced"), (19, "Ultimate Performance")] {
        assert_eq!(scheme_key(&format!(r"@%SystemRoot%\system32\POWRPROF.dll,-{number},ignored")), Some(key));
    }
    for s in ["Balanced", "My plan", "@OEM.dll,-19", "@powrprof.dll,-101", "@powrprof.dll,-110"] {
        assert_eq!(scheme_key(s), None);
    }
}
#[test]
#[ignore = "enumerates native power schemes on the test machine"]
fn native_power_labels() {
    let current = plans();
    assert!(!current.is_empty());
    assert_eq!(current.iter().filter(|p| p.active).count(), 1);
    lunet_core::i18n::set_language("en");
    for p in &current {
        if let Some(key) = p.builtin {
            assert_eq!(p.label(), key);
            println!("Windows: {key}");
        } else {
            assert_eq!(p.label(), p.name);
        }
    }
}

pub fn plans() -> Vec<Plan> {
    unsafe {
        let active = active_scheme().unwrap_or_else(GUID::zeroed);
        let mut out = vec![];
        for i in 0.. {
            let (mut g, mut n) = (GUID::zeroed(), 16u32);
            if PowerEnumerate(None, None, None, ACCESS_SCHEME, i, Some(&mut g as *mut _ as _), &mut n).is_err() {
                break;
            }
            let (mut b, mut n) = ([0u16; 256], 512u32);
            if PowerReadFriendlyName(None, Some(&g), None, None, Some(b.as_mut_ptr() as _), &mut n).is_ok() {
                out.push(Plan { id: g.to_u128(), name: crate::util::text(&b), builtin: scheme_label(g.to_u128()), active: g == active });
            }
        }
        out
    }
}
fn set_plan(id: u128) {
    let _ = unsafe { PowerSetActiveScheme(None, Some(&GUID::from_u128(id))) };
}

// These are DC-only values. AC policy and the selected power plan are never
// changed by a battery-saver preference.
use windows::Win32::System::SystemServices::{
    GUID_ENERGY_SAVER_BATTERY_THRESHOLD, GUID_ENERGY_SAVER_POLICY, GUID_ENERGY_SAVER_SUBGROUP,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Saver {
    pub plan: u128,
    pub threshold: u8,
    pub aggressive: Option<bool>,
}

impl Saver {
    // Only the DC threshold changes. While plugged in this selects what will
    // happen on battery, and does not pretend that the PC is saving power now.
    pub fn enabled(self, b: Battery) -> bool {
        self.threshold == 100 || (!b.plugged && b.saver)
    }

    pub fn toggled(self, b: Battery, restore: Option<u8>) -> u8 {
        if !self.enabled(b) { return 100; }
        // Keep the user's auto threshold unless it would immediately turn
        // the saver back on at this charge level.
        restore.filter(|&n| n < 100 && (b.plugged || n < b.percent)).unwrap_or(0)
    }
}

#[test]
fn saver_button_preserves_auto_unless_it_would_reactivate_now() {
    let s = Saver { plan: 7, threshold: 30, aggressive: None };
    let b = Battery { percent: 75, charging: false, plugged: false, saver: false, minutes: None };
    assert_eq!(s.toggled(b, None), 100);
    let on = Saver { threshold: 100, ..s };
    assert_eq!(on.toggled(b, Some(30)), 30);
    assert_eq!(on.toggled(b, Some(100)), 0);
    let low = Battery { percent: 18, saver: true, ..b };
    assert_eq!(s.toggled(low, None), 0);
    assert_eq!(on.toggled(low, Some(30)), 0);
    assert_eq!(on.toggled(Battery { plugged: true, ..low }, Some(30)), 30);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saving {
    Threshold(u8),
    Aggressive(bool),
}

impl Saving {
    fn value(self) -> Option<(GUID, u32)> {
        match self {
            Self::Threshold(n) if n <= 100 => Some((GUID_ENERGY_SAVER_BATTERY_THRESHOLD, n as u32)),
            Self::Threshold(_) => None,
            Self::Aggressive(on) => Some((GUID_ENERGY_SAVER_POLICY, on as u32)),
        }
    }
}

fn active_scheme() -> Option<GUID> {
    unsafe {
        let mut ptr = std::ptr::null_mut();
        PowerGetActiveScheme(None, &mut ptr).ok().ok()?;
        let value = *ptr.as_ref()?;
        let _ = LocalFree(Some(HLOCAL(ptr as _)));
        Some(value)
    }
}

fn dc_value(plan: GUID, option: GUID) -> Option<u32> {
    let mut value = 0;
    let rc = unsafe { PowerReadDCValueIndex(None, Some(&plan), Some(&GUID_ENERGY_SAVER_SUBGROUP), Some(&option), &mut value) };
    (rc == 0).then_some(value)
}

fn saver(plan: GUID) -> Option<Saver> {
    let n = dc_value(plan, GUID_ENERGY_SAVER_BATTERY_THRESHOLD).filter(|v| *v <= 100)?;
    let policy = dc_value(plan, GUID_ENERGY_SAVER_POLICY).filter(|v| *v <= 1);
    Some(Saver { plan: plan.to_u128(), threshold: n as u8, aggressive: policy.map(|n| n == 1) })
}

fn change_saver(expected: u128, change: Saving) -> Option<()> {
    battery()?;
    let (option, value) = change.value()?;
    let plan = active_scheme().filter(|p| p.to_u128() == expected)?;
    let old = dc_value(plan, option)?;
    if old == value { return Some(()); }
    let write = |v| unsafe { PowerWriteDCValueIndex(None, &plan, Some(&GUID_ENERGY_SAVER_SUBGROUP), Some(&option), v) == 0 };
    if !write(value) { return None; }
    let active = || active_scheme() == Some(plan);
    if active() && unsafe { PowerSetActiveScheme(None, Some(&plan)) }.is_ok() && dc_value(plan, option) == Some(value) {
        return Some(());
    }
    // Never re-select a scheme the user changed elsewhere during the operation.
    if dc_value(plan, option) == Some(value) && write(old) && active() {
        let _ = unsafe { PowerSetActiveScheme(None, Some(&plan)) };
    }
    None
}

#[test]
fn saver_limits_and_policy_are_independent_of_power_mode() {
    assert!(Saving::Threshold(101).value().is_none());
    for n in [0, 20, 30, 50, 100] {
        assert_eq!(Saving::Threshold(n).value(), Some((GUID_ENERGY_SAVER_BATTERY_THRESHOLD, n as u32)));
    }
    assert_eq!(Saving::Aggressive(true).value(), Some((GUID_ENERGY_SAVER_POLICY, 1)));
}

#[test]
#[ignore = "reads local power values, never changes them"]
fn installed_saver_policy_is_readable() {
    let plan = active_scheme().unwrap();
    let current = saver(plan).unwrap();
    assert!(current.threshold <= 100 && current.plan == plan.to_u128());
}

pub struct Schemes {
    pub mode: Option<Mode>,
    pub plans: Vec<Plan>,
    pub saver: Option<Saver>,
    pub failed: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Pick {
    Refresh,
    Mode(Mode),
    Plan(u128),
    Saver(u128, Saving),
}
/// Sets and tells the mode and the plans away from the interface: Windows takes a third of a second to say which mode is on.
pub fn schemes(post: Post<Schemes>) -> Sender<Pick> {
    let (tx, rx) = channel::<Pick>();
    crate::util::thread("schemes", move || {
        let mut next = rx.recv().ok();
        let mut failed = false;
        while let Some(first) = next {
            for p in std::iter::once(first).chain(rx.try_iter()) {
                match p {
                    Pick::Refresh => {}
                    Pick::Mode(m) => set_mode(m),
                    Pick::Plan(id) => set_plan(id),
                    Pick::Saver(id, v) => failed |= change_saver(id, v).is_none(),
                }
            }
            let plans = plans();
            let saver = battery().and_then(|_| plans.iter().find(|p| p.active)).and_then(|p| saver(GUID::from_u128(p.id)));
            let now = Schemes { mode: mode(), plans, saver, failed };
            // What was picked meanwhile makes this answer an old one.
            next = rx.try_recv().ok();
            if next.is_none() {
                post(now);
                failed = false;
                next = rx.recv().ok();
            }
        }
    });
    tx
}

/// One screen whose brightness can be changed, 0–1.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub monitor: isize,
    pub level: f32,
}
#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Refresh,
    Set(isize, f32),
    Sync(Option<[u8; 5]>),
    Mode(usize),
}

/// Index is the bit position in Armoury Crate's selected/enabled mode masks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Armoury {
    pub monitor: isize,
    pub selected: usize,
    pub enabled: u32,
    pub locked: bool,
}
impl Armoury {
    pub fn switchable(&self, index: usize) -> bool {
        !self.locked && (1..=3).contains(&index) && self.enabled & (1 << index) != 0 && self.selected != index
    }
    // ProfileBrightness stores Silent / Performance / Turbo at bits 0..2,
    // whereas Armoury Crate uses bits 1..3. Windows and Manual restart at Silent.
    fn next_profile(&self, skipped: u32) -> Option<usize> {
        let first = if (1..=3).contains(&self.selected) { self.selected % 3 } else { 0 };
        (0..3).map(|n| (first+n)%3).find(|&i| skipped & (1<<i) == 0 && self.switchable(i+1)).map(|i| i+1)
    }
    /// Ask ASUS directly, using the same request as ProfileSwitcher.Cycle.
    /// The helper may run without a built-in display or brightness sync.
    pub(crate) fn cycle_profile(skipped: u32) -> bool {
        let Some(state) = Self::read(0) else { return false; };
        let Some(next) = state.next_profile(skipped) else { return false; };
        state.request(next)
    }
    fn read(monitor: isize) -> Option<Self> {
        use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
        let field = |name| crate::util::reg_u32(HKEY_LOCAL_MACHINE,
            r"SOFTWARE\ASUS\Armoury Crate Service\ThrottlePlugin\External", name);
        let mode = field("SelectedMode")?;
        if !mode.is_power_of_two() || mode > 16 { return None; }
        Some(Self {
            monitor, selected: mode.trailing_zeros() as usize,
            enabled: field("EnabledModes")?, locked: field("IsLocked").unwrap_or(0) != 0,
        })
    }
    fn request(&self, index: usize) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{RegisterWindowMessageW, PostMessageW, HWND_BROADCAST};
        if !self.switchable(index) { return false; }
        // Only an explicit click requests a mode, never the brightness watcher.
        unsafe {
            let msg = RegisterWindowMessageW(w!("Operating Mode Notification from External Program"));
            msg != 0 && PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(2), LPARAM(1 << index)).is_ok()
        }
    }
}

const QUERY: u32 = 0x23_0498;
const SET: u32 = 0x23_049C;
fn ac_plugged() -> Option<bool> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()? };
    match s.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}
fn panel_level(b: [u8; 3], plugged: Option<bool>) -> f32 {
    let raw = match b[0] {
        1 => b[1],
        2 => b[2],
        _ => {
            if plugged == Some(false) {
                b[2]
            } else {
                b[1]
            }
        }
    };
    raw.min(100) as f32 / 100.0
}
/// The laptop's own panel.
pub fn night_light() -> Option<bool> {
    win_nightlight_lib::Nightlight::new().read_state().ok().map(|s|s.is_active())
}
pub fn toggle_night_light() -> Option<bool> {
    win_nightlight_lib::Nightlight::new().toggle().ok()?;
    night_light()
}
#[allow(non_snake_case)]
fn wmi_panel(set: Option<f32>) -> Option<f32> {
    #[derive(serde::Deserialize)]
    struct WmiMonitorBrightness { CurrentBrightness:u8 }
    #[derive(serde::Deserialize)]
    struct WmiMonitorBrightnessMethods { __Path:String }
    #[derive(serde::Serialize)]
    struct Input { Timeout:u32, Brightness:u8 }
    #[derive(serde::Deserialize)]
    struct Output { ReturnValue:u32 }
    let conn=wmi::WMIConnection::with_namespace_path(r"ROOT\WMI").ok()?;
    if let Some(v)=set {
        let mut methods:Vec<WmiMonitorBrightnessMethods>=conn.raw_query("SELECT * FROM WmiMonitorBrightnessMethods WHERE Active = TRUE").ok()?;
        if methods.len()!=1 {return None}
        let value=(v.clamp(0.,1.)*100.).round() as u8;
        let out:Output=conn.exec_instance_method::<WmiMonitorBrightnessMethods,_>(methods.pop()?.__Path,"WmiSetBrightness",Input{Timeout:0,Brightness:value}).ok()?;
        return (out.ReturnValue==0).then_some(value as f32/100.);
    }
    let rows:Vec<WmiMonitorBrightness>=conn.raw_query("SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active = TRUE").ok()?;
    (rows.len()==1 && rows[0].CurrentBrightness<=100).then(||rows[0].CurrentBrightness as f32/100.)
}
fn panel(set: Option<f32>) -> Option<f32> {
    lcd(set).or_else(||wmi_panel(set))
}
fn lcd(set: Option<f32>) -> Option<f32> {
    unsafe {
        let h = CreateFileW(w!(r"\\.\LCD"), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, Default::default(), None).ok()?;
        let mut n = 0u32;
        let r = if let Some(v) = set {
            let v = v.clamp(0.0, 1.0);
            let p = (v * 100.0).round() as u8;
            let b = [3u8, p, p];
            DeviceIoControl(h, SET, Some(b.as_ptr() as _), 3, None, 0, Some(&mut n), None).ok().map(|_| v)
        } else {
            let mut b = [0u8; 3];
            DeviceIoControl(h, QUERY, None, 0, Some(b.as_mut_ptr() as _), 3, Some(&mut n), None).ok().filter(|_| n == 3).map(|_| panel_level(b, ac_plugged()))
        };
        let _ = CloseHandle(h);
        r
    }
}
/// A monitor on a cable, through DDC/CI. Each call takes tens of milliseconds.
fn external(m: isize, set: Option<f32>) -> Option<f32> {
    unsafe {
        let m = HMONITOR(m as _);
        let mut n = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(m, &mut n).ok()?;
        let mut v = vec![PHYSICAL_MONITOR::default(); n as usize];
        GetPhysicalMonitorsFromHMONITOR(m, &mut v).ok()?;
        let mut out = None;
        for p in &v {
            let h = p.hPhysicalMonitor;
            let (mut lo, mut now, mut hi) = (0, 0, 0);
            if GetMonitorBrightness(h, &mut lo, &mut now, &mut hi) != 0 && hi > lo {
                out = Some((now.saturating_sub(lo)) as f32 / (hi - lo) as f32);
                if let Some(x) = set {
                    SetMonitorBrightness(h, lo + ((hi - lo) as f32 * x).round() as u32);
                    out = set;
                }
            }
        }
        let _ = DestroyPhysicalMonitors(&v);
        out
    }
}

/// Is a screen wired into the computer itself, going by how Windows says it is connected?
fn built_in(t: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> bool {
    [DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED].contains(&t)
}
/// The names (`\\.\DISPLAY1`) of the screens in use that are built in. `None` when Windows does not say.
fn built_in_names() -> Option<Vec<String>> {
    unsafe {
        let (mut np, mut nm) = (0, 0);
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).ok().ok()?;
        let (mut paths, mut modes) = (vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize], vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize]);
        QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None).ok().ok()?;
        paths.truncate(np as usize);
        let mut out = vec![];
        for p in paths.iter().filter(|p| built_in(p.targetInfo.outputTechnology)) {
            let mut n = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            n.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            n.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            n.header.adapterId = p.sourceInfo.adapterId;
            n.header.id = p.sourceInfo.id;
            if DisplayConfigGetDeviceInfo(&mut n.header) == 0 {
                out.push(crate::util::text(&n.viewGdiDeviceName));
            }
        }
        Some(out)
    }
}
/// The monitor that is the laptop's own panel. It need not be the main one: with a big screen on the desk it seldom is.
fn own_panel(all: &[crate::util::Monitor], names: Option<&[String]>) -> Option<isize> {
    match names {
        Some(n) => all.iter().find(|m| n.iter().any(|name|name.eq_ignore_ascii_case(&m.name))).map(|m| m.id)
            .or_else(|| (all.len()==1 && battery().is_some() && wmi_panel(None).is_some()).then(||all[0].id)),
        None => all.iter().find(|m| m.primary || all.len() == 1).map(|m| m.id),
    }
}

/// Windows counts the brightness of ordinary content on an HDR screen in thousandths of 80 nits.
/// Its own slider has a hundred steps, from 80 to 480 nits.
const DIMMEST: u32 = 1000;
const STEP: u32 = 50;
fn level_of(white: u32) -> f32 {
    (white.saturating_sub(DIMMEST) as f32 / STEP as f32 / 100.0).min(1.0)
}
fn white_of(level: f32) -> u32 {
    DIMMEST + STEP * (level.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2`, which tells HDR from a wide range of colours.
#[repr(C)]
struct ColorInfo {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    flags: u32,
    encoding: u32,
    bits: u32,
    mode: u32,
}
#[repr(C)]
struct SetWhite {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    white: u32,
    last: u8,
}
const COLOR_INFO: i32 = 15;
const HDR: u32 = 2;
/// Not documented, though Twinkle Tray uses it too. So the answer is always checked.
const SET_WHITE: i32 = 0xFFFF_FFEE_u32 as i32;
static REFUSED: AtomicBool = AtomicBool::new(false);

fn header<T>(kind: i32, t: &DISPLAYCONFIG_PATH_TARGET_INFO) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(kind), size: size_of::<T>() as u32, adapterId: t.adapterId, id: t.id }
}
/// Whether a target shows HDR right now. Versions of Windows without the newer question only know "advanced colour".
fn shows_hdr(t: &DISPLAYCONFIG_PATH_TARGET_INFO) -> bool {
    unsafe {
        let mut c = ColorInfo { header: header::<ColorInfo>(COLOR_INFO, t), flags: 0, encoding: 0, bits: 0, mode: 0 };
        if DisplayConfigGetDeviceInfo(&mut c.header) == 0 {
            return c.mode == HDR;
        }
        let kind = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO.0;
        let mut c = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO { header: header::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(kind, t), ..Default::default() };
        DisplayConfigGetDeviceInfo(&mut c.header) == 0 && c.Anonymous.value & 2 != 0
    }
}
/// The targets behind a screen on a cable that shows HDR; more than one when it is duplicated.
fn hdr_targets(m: isize) -> Vec<DISPLAYCONFIG_PATH_TARGET_INFO> {
    let Some(screen) = crate::util::monitors().into_iter().find(|s| s.id == m) else { return vec![] };
    unsafe {
        let (mut n, mut k) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n, &mut k) != ERROR_SUCCESS {
            return vec![];
        }
        let (mut paths, mut modes) = (vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize], vec![DISPLAYCONFIG_MODE_INFO::default(); k as usize]);
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut n, paths.as_mut_ptr(), &mut k, modes.as_mut_ptr(), None) != ERROR_SUCCESS {
            return vec![];
        }
        paths.truncate(n as usize);
        let here = |p: &DISPLAYCONFIG_PATH_INFO| {
            let header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: p.sourceInfo.adapterId,
                id: p.sourceInfo.id,
            };
            let mut s = DISPLAYCONFIG_SOURCE_DEVICE_NAME { header, ..Default::default() };
            DisplayConfigGetDeviceInfo(&mut s.header) == 0 && crate::util::text(&s.viewGdiDeviceName) == screen.name
        };
        // The panel of a laptop keeps its own brightness, with HDR too.
        paths.iter().filter(|p| here(p)).map(|p| p.targetInfo).filter(|t| !built_in(t.outputTechnology) && shows_hdr(t)).collect()
    }
}
/// A screen that shows HDR. Some of them take a brightness over the cable and then do nothing with it, so
/// this is the one Windows has for ordinary content, as in Settings → Display → HDR.
fn hdr(m: isize, set: Option<f32>) -> Option<f32> {
    if REFUSED.load(Ordering::Relaxed) {
        return None;
    }
    let mut out = None;
    for t in hdr_targets(m) {
        unsafe {
            if let Some(v) = set {
                let s = SetWhite { header: header::<SetWhite>(SET_WHITE, &t), white: white_of(v), last: 1 };
                if DisplayConfigSetDeviceInfo(&s.header) != 0 {
                    REFUSED.store(true, Ordering::Relaxed);
                    return None;
                }
                out = set;
            } else {
                let kind = DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL.0;
                let mut w = DISPLAYCONFIG_SDR_WHITE_LEVEL { header: header::<DISPLAYCONFIG_SDR_WHITE_LEVEL>(kind, &t), ..Default::default() };
                if DisplayConfigGetDeviceInfo(&mut w.header) == 0 {
                    out = Some(level_of(w.SDRWhiteLevel));
                }
            }
        }
    }
    out
}

/// The laptop panel is asked as such first; everything else only by way of its own cable, never by way of the panel.
fn level(m: isize, own: Option<isize>, set: Option<f32>) -> Option<f32> {
    (own == Some(m)).then(|| panel(set)).flatten().or_else(|| hdr(m, set)).or_else(|| external(m, set))
}

pub fn brightness(post: Post<(Vec<Screen>, Option<Armoury>)>) -> Sender<Cmd> {
    let (tx, rx) = channel::<Cmd>();
    crate::util::thread("brightness", move || {
        let mut screens: Vec<Screen> = vec![];
        let own = |all: &[crate::util::Monitor]| own_panel(all, built_in_names().as_deref());
        let mut asus: Option<Armoury> = None;
        let mut sync = None;
        loop {
            let first = if let Some(old) = asus {
                match rx.recv_timeout(std::time::Duration::from_millis(800)) {
                    Ok(c) => c,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        let next = Armoury::read(old.monitor);
                        if next != asus {
                            Cmd::Refresh
                        } else {
                            // Hardware keys can change the laptop's level without
                            // going through Lunet. Never poll DDC/CI here.
                            if sync.is_some() {
                                if let Some(s) = screens.iter_mut().find(|s| s.monitor == old.monitor) {
                                    if let Some(now) = panel(None).filter(|v| (v - s.level).abs() > 0.005) {
                                        s.level = now;
                                        post((screens.clone(), asus));
                                    }
                                }
                            }
                            continue;
                        }
                    }
                }
            } else if let Ok(c) = rx.recv() { c } else { break };
            // A dragged slider sends many values; only the last one for each screen matters.
            let (mut look, mut set) = (false, vec![]);
            for c in std::iter::once(first).chain(rx.try_iter()) {
                match c {
                    Cmd::Refresh => look = true,
                    Cmd::Sync(levels) => {
                        if sync.is_none() && levels.is_some() {
                            asus = None;
                            look = true;
                        }
                        sync = levels;
                    }
                    Cmd::Mode(i) => {
                        if let Some(a) = asus.and_then(|p| Armoury::read(p.monitor)) {
                            a.request(i);
                        }
                    }
                    Cmd::Set(m, v) => {
                        set.retain(|s: &(isize, f32)| s.0 != m);
                        set.push((m, v.clamp(0.0, 1.0)));
                    }
                }
            }
            let mine = if set.is_empty() { None } else { own(&crate::util::monitors()) };
            for (m, v) in set {
                if level(m, mine, Some(v)).is_some() {
                    if let Some(s) = screens.iter_mut().find(|s| s.monitor == m) {
                        s.level = v;
                    }
                }
            }
            if look {
                let all = crate::util::monitors();
                let names = built_in_names();
                let mine = own_panel(&all, names.as_deref());
                screens = all.iter().filter_map(|m| level(m.id, mine, None).map(|level| Screen { monitor: m.id, level })).collect();
                // Never choose an external monitor via the primary-display fallback.
                let next = mine.filter(|m| names.is_some() && screens.iter().any(|s| s.monitor == *m))
                    .and_then(Armoury::read).filter(|_| panel(None).is_some());
                if let (Some(a), Some(saved)) = (next, sync) {
                    let level = saved[a.selected];
                    if asus.is_none_or(|old| old.selected != a.selected || old.monitor != a.monitor) && level <= 100 {
                        if let Some(v) = panel(Some(level as f32 / 100.0)) {
                            if let Some(s) = screens.iter_mut().find(|s| s.monitor == a.monitor) {
                                s.level = v;
                            }
                        }
                    }
                }
                asus = next;
                post((screens.clone(), asus));
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_cycle_honors_both_masks_and_the_service_lock() {
        let mut a = Armoury { monitor: 0, selected: 1, enabled: 0b11111, locked: false };
        assert_eq!(a.next_profile(0), Some(2));
        assert_eq!(a.next_profile(0b010), Some(3));
        assert_eq!(a.next_profile(0b110), None);
        a.enabled = 0b1010;
        assert_eq!(a.next_profile(0), Some(3));
        a.selected = 3;
        assert_eq!(a.next_profile(0), Some(1));
        for outside in [0,4] {
            a.selected = outside;
            assert_eq!(a.next_profile(0), Some(1));
            assert_eq!(a.next_profile(0b111), None);
        }
        a.locked = true;
        assert_eq!(a.next_profile(0), None);
    }
    #[test]
    fn armoury_requests_only_available_user_modes() {
        let mut p = Armoury { monitor: 1, selected: 1, enabled: 7, locked: false };
        assert!(p.switchable(2));
        for i in [0, 1, 3, 4, 99] { assert!(!p.switchable(i)); }
        p.locked = true;
        assert!(!p.switchable(2));
    }
    fn screen(id: isize, name: &str, primary: bool) -> crate::util::Monitor {
        crate::util::Monitor { id, name: name.into(), x: 0, y: 0, w: 1920, h: 1200, scale: 1.0, primary }
    }
    #[test]
    fn the_laptop_panel_need_not_be_the_main_screen() {
        let desk = [screen(1, "D2", true), screen(2, "D1", false)];
        assert_eq!(own_panel(&desk, Some(&["D1".to_string()])), Some(2));
        assert_eq!(own_panel(&desk, Some(&[])), None, "lid shut, or a desktop computer");
        assert_eq!(own_panel(&desk, None), Some(1));
        assert_eq!(own_panel(&desk[1..], None), Some(2));
    }
    #[test]
    fn brightness_of_an_hdr_screen_is_that_of_the_windows_slider() {
        assert_eq!((level_of(1000), level_of(3500), level_of(6000)), (0.0, 0.5, 1.0));
        assert_eq!((white_of(0.0), white_of(0.5), white_of(1.0)), (1000, 3500, 6000));
        assert_eq!((level_of(0), level_of(9000), white_of(-1.0), white_of(2.0)), (0.0, 1.0, 1000, 6000));
        for n in 0..=100 {
            assert_eq!(white_of(level_of(1000 + 50 * n)), 1000 + 50 * n);
        }
    }
    #[test]
    fn panel_brightness_follows_policy_and_power_source() {
        assert_eq!((panel_level([1, 30, 70], Some(true)), panel_level([1, 30, 70], Some(false)), panel_level([1, 30, 70], None)), (0.3, 0.3, 0.3));
        assert_eq!((panel_level([2, 30, 70], Some(true)), panel_level([2, 30, 70], Some(false)), panel_level([2, 30, 70], None)), (0.7, 0.7, 0.7));
        assert_eq!((panel_level([3, 30, 70], Some(true)), panel_level([3, 30, 70], Some(false)), panel_level([3, 30, 70], None)), (0.3, 0.7, 0.3));
        assert_eq!((panel_level([1, 150, 20], Some(false)), panel_level([2, 20, 255], Some(true))), (1.0, 1.0));
        assert_eq!((panel_level([3, 200, 120], Some(true)), panel_level([3, 200, 120], Some(false)), panel_level([3, 200, 120], None)), (1.0, 1.0, 1.0));
    }
    #[test]
    fn structures_have_the_size_windows_expects() {
        assert_eq!((size_of::<ColorInfo>(), size_of::<SetWhite>()), (36, 28));
    }
}
