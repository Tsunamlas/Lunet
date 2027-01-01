//! Volume, outputs, per-app volume, and the live levels behind the music animation.
#![allow(non_snake_case)] // for `IPolicyConfig`, whose names are not ours
mod mix;
use crate::util::{process_path, take};
use crate::Post;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Devices::Properties::DEVPKEY_Device_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

/// WinMM retains the pointer during asynchronous playback. Keep only the last
/// decoded sound alive and stop it before replacing that buffer.
pub fn notice_sound(style: lunet_core::config::NoticeSound) {
    use std::sync::Mutex;
    static SOUND: Mutex<(u8, Vec<u8>)> = Mutex::new((0, Vec::new()));
    let Ok(mut current) = SOUND.lock() else { return };
    let id = style as u8;
    if current.0 != id || current.1.is_empty() {
        let wave = notice_wave(style);
        unsafe { let _ = PlaySoundA(PCSTR::null(), None, SND_NODEFAULT); }
        *current = (id, wave);
    }
    if !current.1.is_empty() {
        unsafe { let _ = PlaySoundA(PCSTR(current.1.as_ptr()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT); }
    }
}

fn notice_wave(style: lunet_core::config::NoticeSound) -> Vec<u8> {
    use std::io::Read;
    macro_rules! sound {
        ($name:literal) => { include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".z")) };
    }
    use lunet_core::config::NoticeSound::*;
    let packed: &[u8] = match style {
        Off => return Vec::new(),
        Diode => sound!("11"),
        DiodeShort => sound!("12"),
        DiodeWarm => sound!("13"),
        DiodeLight => sound!("14"),
        DiodeEcho => sound!("15"),
        Glass => sound!("01"),
        Soft => sound!("02"),
        Drop => sound!("03"),
        Halo => sound!("04"),
        Dawn => sound!("05"),
        Flow => sound!("06"),
        Sky => sound!("07"),
        Mist => sound!("08"),
        Echo => sound!("09"),
        Glow => sound!("10"),
    };
    let mut data = Vec::new();
    flate2::read::ZlibDecoder::new(&packed[1..]).read_to_end(&mut data).expect("bundled PCM");
    let mut wav = Vec::with_capacity(data.len());
    wav.extend_from_slice(&data[..44]);
    let (low, high) = data[44..].split_at((data.len()-44)/2);
    let mut history = [[0i16; 2]; 3];
    for (i, (&lo, &hi)) in low.iter().zip(high).enumerate() {
        let v = u16::from_le_bytes([lo, hi]);
        let mut sample = ((v >> 1) as i16) ^ -((v & 1) as i16);
        for channel in &mut history[..packed[0] as usize] {
            sample = sample.wrapping_add(channel[i % 2]);
            channel[i % 2] = sample;
        }
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

#[cfg(test)]
fn original_wave(style: lunet_core::config::NoticeSound) -> &'static [u8] {
    use lunet_core::config::NoticeSound::*;
    match style {
        Off => &[],
        Diode => include_bytes!("../sounds/11.wav"),
        DiodeShort => include_bytes!("../sounds/12.wav"),
        DiodeWarm => include_bytes!("../sounds/13.wav"),
        DiodeLight => include_bytes!("../sounds/14.wav"),
        DiodeEcho => include_bytes!("../sounds/15.wav"),
        Glass => include_bytes!("../sounds/01.wav"),
        Soft => include_bytes!("../sounds/02.wav"),
        Drop => include_bytes!("../sounds/03.wav"),
        Halo => include_bytes!("../sounds/04.wav"),
        Dawn => include_bytes!("../sounds/05.wav"),
        Flow => include_bytes!("../sounds/06.wav"),
        Sky => include_bytes!("../sounds/07.wav"),
        Mist => include_bytes!("../sounds/08.wav"),
        Echo => include_bytes!("../sounds/09.wav"),
        Glow => include_bytes!("../sounds/10.wav"),
    }
}

#[test]
fn alerts_are_short_faded_pcm_buffers() {
    use lunet_core::config::NoticeSound;
    assert!(notice_wave(NoticeSound::Off).is_empty());
    let mut sounds = std::collections::HashSet::new();
    for &sound in NoticeSound::ALL {
        if sound == NoticeSound::Off { continue; }
        let wav = notice_wave(sound);
        assert_eq!(wav, original_wave(sound));
        let word = |p| u32::from_le_bytes(wav[p..p+4].try_into().unwrap()) as usize;
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(word(4) + 8, wav.len());
        assert_eq!(word(24), 48000);
        assert_eq!(word(40) + 44, wav.len());
        assert_eq!(&wav[44..46], &[0,0]);
        assert_eq!(&wav[wav.len()-2..], &[0,0]);
        let channels = u16::from_le_bytes(wav[22..24].try_into().unwrap());
        assert_eq!(channels, 2);
        assert!(wav.len() < 2 * 48000 * 4);
        let peak = wav[44..].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b).unsigned_abs()).max().unwrap();
        assert!((4000..11500).contains(&peak));
        assert!(sounds.insert(wav));
    }
    assert_eq!(sounds.len(),NoticeSound::ALL.len()-1);
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub headphones: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    /// Program path, or empty for system sounds.
    pub exe: String,
    pub volume: f32,
    pub muted: bool,
    pub playing: bool,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sound {
    pub active_mix:String,
    pub volume: f32,
    pub muted: bool,
    /// Id of the output in use; empty when there is none.
    pub device: String,
    pub devices: Vec<Device>,
    pub sessions: Vec<Session>,
}
#[derive(Clone, Debug)]
pub enum Cmd {
    Refresh,
    Volume(f32),
    /// Change by hundredths.
    Step(i32),
    ToggleMute,
    Device(String),
    Session(String, f32),
    SessionStep(String, Vec<String>, i32),
    SessionMute(String, bool),
    Mix(String, Option<lunet_core::extras::Mix>,bool),
    RestoreProfiles(Sender<()>),
    /// Keep the per-app list fresh; only while someone is looking at it.
    Watch(bool),
}

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn a(&self) -> HRESULT;
    fn b(&self) -> HRESULT;
    fn c(&self) -> HRESULT;
    fn d(&self) -> HRESULT;
    fn e(&self) -> HRESULT;
    fn f(&self) -> HRESULT;
    fn g(&self) -> HRESULT;
    fn h(&self) -> HRESULT;
    fn i(&self) -> HRESULT;
    fn j(&self) -> HRESULT;
    fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}
const POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[implement(IAudioEndpointVolumeCallback, IMMNotificationClient, IAudioSessionNotification, IAudioSessionEvents)]
struct Listener(Box<dyn Fn()>);
impl IAudioEndpointVolumeCallback_Impl for Listener_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        self.0();
        Ok(())
    }
}
impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        self.0();
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        self.0();
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        self.0();
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        self.0();
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, key: &PROPERTYKEY) -> Result<()> {
        if (key.fmtid == DEVPKEY_Device_FriendlyName.fmtid && key.pid == DEVPKEY_Device_FriendlyName.pid)
            || (key.fmtid == PKEY_AudioEndpoint_FormFactor.fmtid && key.pid == PKEY_AudioEndpoint_FormFactor.pid)
        {
            self.0();
        }
        Ok(())
    }
}
impl IAudioSessionNotification_Impl for Listener_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
        self.0();
        Ok(())
    }
}
impl IAudioSessionEvents_Impl for Listener_Impl {
    fn OnStateChanged(&self, _: AudioSessionState) -> Result<()> {
        self.0();
        Ok(())
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> {
        self.0();
        Ok(())
    }
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> {
        Ok(())
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
fn devices(e: &IMMDeviceEnumerator) -> Result<Vec<Device>> {
    unsafe {
        let c = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut out = vec![];
        for i in 0..c.GetCount()? {
            let d = c.Item(i)?;
            let p = d.OpenPropertyStore(STGM_READ)?;
            let key = PROPERTYKEY { fmtid: DEVPKEY_Device_FriendlyName.fmtid, pid: DEVPKEY_Device_FriendlyName.pid };
            let form = p.GetValue(&PKEY_AudioEndpoint_FormFactor).ok().and_then(|v| u32::try_from(&v).ok()).unwrap_or(1);
            out.push(Device { id: take(d.GetId()?), name: p.GetValue(&key)?.to_string(), headphones: matches!(form as i32, 3 | 5) });
        }
        Ok(out)
    }
}

type Control = (IAudioSessionControl2, ISimpleAudioVolume, String);
fn controls(d: &IMMDevice) -> Result<Vec<Control>> {
    unsafe {
        let m: IAudioSessionManager2 = d.Activate(CLSCTX_ALL, None)?;
        let l = m.GetSessionEnumerator()?;
        let mut out = vec![];
        for i in 0..l.GetCount()? {
            let c: IAudioSessionControl2 = l.GetSession(i)?.cast()?;
            if c.GetState()? == AudioSessionStateExpired {
                continue;
            }
            let exe = if c.IsSystemSoundsSession().0 == 0 { String::new() } else { c.GetProcessId().ok().and_then(process_path).unwrap_or_default() };
            if exe.is_empty() && c.IsSystemSoundsSession().0 != 0 {
                continue;
            }
            let v = c.cast()?;
            out.push((c, v, exe));
        }
        Ok(out)
    }
}
fn sessions(d: &IMMDevice) -> Vec<Session> {
    let mut out: Vec<Session> = vec![];
    for (c, v, exe) in controls(d).unwrap_or_default() {
        unsafe {
            let s = Session { exe, volume: v.GetMasterVolume().unwrap_or(1.0), muted: v.GetMute().is_ok_and(|m| m.as_bool()), playing: c.GetState().is_ok_and(|s| s == AudioSessionStateActive) };
            match out.iter_mut().find(|o| o.exe == s.exe) {
                Some(o) => o.playing |= s.playing,
                None => out.push(s),
            }
        }
    }
    out.sort_by_key(|s| (s.exe.is_empty(), !s.playing, s.exe.to_lowercase()));
    out
}

/// Tracks which programs use a microphone.
pub struct Ears {
    e: IMMDeviceEnumerator,
    listener: ComObject<Listener>,
    /// Our event subscriptions. Must be kept alive, and renewed on each call to `recording`.
    held: Vec<(IAudioSessionManager2, Vec<Control>)>,
}
impl Ears {
    /// `changed` is called on other threads and must return at once. After it, ask `recording` again.
    pub fn new(changed: impl Fn() + 'static) -> Result<Ears> {
        let ears = Ears { e: enumerator()?, listener: ComObject::new(Listener(Box::new(changed))), held: vec![] };
        unsafe { ears.e.RegisterEndpointNotificationCallback(&ears.listener.to_interface::<IMMNotificationClient>())? };
        Ok(ears)
    }
    /// Register before reading so we don't miss any events.
    pub fn recording(&mut self) -> Vec<String> {
        let (on_new, on_state): (IAudioSessionNotification, IAudioSessionEvents) = (self.listener.to_interface(), self.listener.to_interface());
        let mut out = vec![];
        unsafe {
            for (m, list) in self.held.drain(..) {
                let _ = m.UnregisterSessionNotification(&on_new);
                list.iter().for_each(|c| drop(c.0.UnregisterAudioSessionNotification(&on_state)));
            }
            let Ok(all) = self.e.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) else { return out };
            for d in (0..all.GetCount().unwrap_or(0)).filter_map(|i| all.Item(i).ok()) {
                let Ok(m) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
                let _ = m.RegisterSessionNotification(&on_new);
                // Looks unused, but Windows only reports new sessions after we've counted the existing ones...
                let _ = m.GetSessionEnumerator().and_then(|l| l.GetCount());
                let list = controls(&d).unwrap_or_default();
                list.iter().for_each(|c| drop(c.0.RegisterAudioSessionNotification(&on_state)));
                out.extend(sessions(&d).into_iter().filter(|s| s.playing && !s.exe.is_empty()).map(|s| s.exe));
                self.held.push((m, list));
            }
        }
        out.sort();
        out.dedup();
        out
    }
}

/// Runs until the sender is dropped.
pub fn start(post: Post<Sound>) -> Sender<Cmd> {
    start_with_feedback(post,std::sync::Arc::new(|_|{}))
}
fn session_level(current:f32, delta:i32) -> f32 {
    ((current*100.0).round()+delta as f32).clamp(0.0,100.0)/100.0
}
#[test]
fn session_steps_are_relative_and_bounded() {
    assert_eq!(session_level(0.50,2),0.52);
    assert_eq!(session_level(0.01,-2),0.0);
    assert_eq!(session_level(0.99,2),1.0);
}
pub fn start_with_feedback(post: Post<Sound>, feedback: Post<(String,Option<u8>)>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("sound", move || unsafe {
        let Ok(e) = enumerator() else { return };
        // Endpoint properties do not change on each volume step. Preserve
        // invalidation even when a Refresh is coalesced with a slider command.
        let rescan = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let changed = rescan.clone();
        let devices_tx = own.clone();
        let on_volume: IAudioEndpointVolumeCallback = Listener(Box::new(move || drop(own.send(Cmd::Refresh)))).into();
        let on_device: IMMNotificationClient = Listener(Box::new(move || {
            changed.store(true, Relaxed);
            let _ = devices_tx.send(Cmd::Refresh);
        })).into();
        let subscribed = e.RegisterEndpointNotificationCallback(&on_device).is_ok();
        let mut open: Option<(IMMDevice, IAudioEndpointVolume, String)> = None;
        let mut last = Sound::default();
        let mut profiles=mix::Profiles::default();
        let mut watch = false;
        let mut next = Cmd::Refresh;
        // Taken from the queue, but not yet its turn.
        let mut kept = None;
        loop {
            let current = e.GetDefaultAudioEndpoint(eRender, eMultimedia).ok();
            let id = current.as_ref().and_then(|d| d.GetId().ok()).map(take).unwrap_or_default();
            if open.as_ref().map_or("", |o| o.2.as_str()) != id {
                if let Some(o) = open.take() {
                    if !profiles.active().is_empty(){profiles.apply(&o.0,None,false);}
                    profiles=mix::Profiles::default();
                    let _ = o.1.UnregisterControlChangeNotify(&on_volume);
                }
                if let Some(d) = current {
                    if let Ok(v) = d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                        let _ = v.RegisterControlChangeNotify(&on_volume);
                        open = Some((d, v, id.clone()));
                    }
                }
            }
            // Task buttons adjust their app session. Tray icons deliver
            // wheel events directly to their native owner.
            if let Cmd::SessionStep(id,paths,delta) = &next {
                let delta = *delta;
                let mut level = None;
                if let Some((d,_,_)) = &open {
                    for (_,volume,exe) in controls(d).unwrap_or_default() {
                        if exe.is_empty() || !paths.iter().any(|p|p.eq_ignore_ascii_case(&exe)) { continue; }
                        if delta == 0 { break; }
                        let Ok(old) = volume.GetMasterVolume() else {continue};
                        let target = session_level(old,delta);
                        if volume.SetMasterVolume(target,std::ptr::null()).is_ok() {
                            if delta>0 { let _ = volume.SetMute(false,std::ptr::null()); }
                            level = Some((target*100.0).round() as u8);
                        }
                    }
                }
                feedback((id.clone(),level));
            }
            if let Some((d, v, _)) = &open {
                match &next {
                    Cmd::Volume(x) => {
                        let _ = v.SetMasterVolumeLevelScalar(x.clamp(0.0, 1.0), std::ptr::null());
                        let _ = v.SetMute(*x <= 0.001, std::ptr::null());
                    }
                    Cmd::Step(n) => {
                        let now = v.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                        let x = ((now * 100.0).round() + *n as f32) / 100.0;
                        let _ = v.SetMasterVolumeLevelScalar(x.clamp(0.0, 1.0), std::ptr::null());
                        let _ = v.SetMute(x <= 0.001, std::ptr::null());
                    }
                    Cmd::ToggleMute => {
                        let m = v.GetMute().is_ok_and(|m| m.as_bool());
                        let _ = v.SetMute(!m, std::ptr::null());
                    }
                    Cmd::Mix(expected,m,temp) if *expected==id && !id.is_empty() &&
                        m.as_ref().is_none_or(|profile|profile.output.is_empty()||profile.output==id)=>{
                        profiles.apply(d,m.as_ref(),*temp);
                    }
                    Cmd::RestoreProfiles(_) if !profiles.active().is_empty()=>profiles.apply(d,None,false),
                    Cmd::Session(exe, x) => {
                        for (_, s, _) in controls(d).unwrap_or_default().iter().filter(|c| c.2 == *exe) {
                            let _ = s.SetMasterVolume(x.clamp(0.0, 1.0), std::ptr::null());
                            let _ = s.SetMute(false, std::ptr::null());
                        }
                    }
                    Cmd::SessionMute(exe, m) => {
                        for (_, s, _) in controls(d).unwrap_or_default().iter().filter(|c| c.2 == *exe) {
                            let _ = s.SetMute(*m, std::ptr::null());
                        }
                    }
                    _ => {}
                }
            }
            match &next {
                Cmd::Device(id) => {
                    if let Ok(p) = CoCreateInstance::<_, IPolicyConfig>(&POLICY, None, CLSCTX_ALL) {
                        let id = HSTRING::from(id);
                        for role in [eConsole, eMultimedia, eCommunications] {
                            let _ = p.SetDefaultEndpoint(PCWSTR(id.as_ptr()), role).ok();
                        }
                    }
                }
                Cmd::Watch(w) => watch = *w,
                Cmd::RestoreProfiles(done)=>{let _=done.send(());}
                _ => {}
            }
            let scan = rescan.swap(false,Relaxed) || !subscribed || last.device != id
                || matches!(next, Cmd::Device(_) | Cmd::Watch(true));
            let outputs = if scan {
                devices(&e).unwrap_or_else(|_| {
                    rescan.store(true, Relaxed);
                    last.devices.clone()
                })
            } else { last.devices.clone() };
            let mut now = Sound { device: id, devices: outputs, active_mix:profiles.active(), ..Default::default() };
            if let Some((d, v, _)) = &open {
                now.volume = v.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                now.muted = v.GetMute().is_ok_and(|m| m.as_bool());
                if watch {
                    now.sessions = sessions(d);
                }
            }
            if now != last {
                last = now.clone();
                post(now);
            }
            next = match kept.take() {
                Some(c) => c,
                None => match if watch { rx.recv_timeout(Duration::from_millis(900)) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } {
                    Ok(c) => c,
                    Err(RecvTimeoutError::Timeout) => Cmd::Refresh,
                    Err(_) => break,
                },
            };
            // A dragged slider sends many values; only the latest matters.
            while let Ok(c) = rx.try_recv() {
                match (&next, &c) {
                    (_, Cmd::Refresh) => {}
                    (Cmd::Refresh, _) | (Cmd::Volume(_), Cmd::Volume(_)) => next = c,
                    (Cmd::Session(a, _), Cmd::Session(b, _)) if a == b => next = c,
                    (Cmd::SessionStep(id,paths,a),Cmd::SessionStep(other,_,b)) if id==other && a.signum()==b.signum() =>
                        next = Cmd::SessionStep(id.clone(),paths.clone(),a+b),
                    (Cmd::Step(a), Cmd::Step(b)) => next = Cmd::Step(a + b),
                    _ => {
                        kept = Some(c);
                        break;
                    }
                }
            }
        }
        let _ = e.UnregisterEndpointNotificationCallback(&on_device);
    });
    tx
}
pub const BANDS: usize = 5;
static LISTENING: AtomicU32 = AtomicU32::new(0);

/// Listen to what `app` plays and report how much each band moves, about 30 times a second. `app` is the name the
/// player has in the media controls.
/// Only the levels leave this function; the sound itself is thrown away.
pub fn listen(app: String, post: Post<[f32; BANDS]>) {
    let me = LISTENING.fetch_add(1, Relaxed) + 1;
    crate::util::thread("levels", move || {
        let mut flat = true;
        while LISTENING.load(Relaxed) == me {
            // The output may change or vanish; start over with whatever is there.
            let _ = capture(me, &app, &post, &mut flat);
            if LISTENING.load(Relaxed) != me {
                break;
            }
            if !flat {
                post([0.0; BANDS]);
                flat = true;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}
pub fn stop_listening() {
    LISTENING.fetch_add(1, Relaxed);
}

/// The output that `app` plays on. Many players hide behind a name that says nothing, and then it is the usual output,
/// or the loudest one if the usual one is silent.
fn output_of(e: &IMMDeviceEnumerator, app: &str) -> Result<IMMDevice> {
    unsafe {
        let usual = e.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let all = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        if all.GetCount()? < 2 {
            return Ok(usual);
        }
        let mut best = (rank(app, &sessions(&usual), peak(&usual), true), usual);
        for d in (0..all.GetCount()?).filter_map(|i| all.Item(i).ok()) {
            let r = rank(app, &sessions(&d), peak(&d), false);
            if r > best.0 {
                best = (r, d);
            }
        }
        Ok(best.1)
    }
}
fn peak(d: &IMMDevice) -> f32 {
    unsafe { d.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None).and_then(|m| m.GetPeakValue()).unwrap_or(0.0) }
}
/// The player itself, then the usual output with any sound at all, then the loudest.
fn rank(app: &str, playing: &[Session], peak: f32, usual: bool) -> (bool, bool, f32) {
    let app = app.to_lowercase();
    let its = |s: &Session| {
        let stem = std::path::Path::new(&s.exe).file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        s.playing && stem.len() > 2 && app.contains(&stem)
    };
    (playing.iter().any(its), usual && peak > 0.0, peak)
}

const N: usize = 1024;
fn capture(me: u32, app: &str, post: &Post<[f32; BANDS]>, flat: &mut bool) -> Result<()> {
    unsafe {
        let e = enumerator()?;
        let d = output_of(&e, app)?;
        let here = take(d.GetId()?);
        let c: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
        let f = c.GetMixFormat()?;
        let (channels, rate, bits) = ((*f).nChannels as usize, (*f).nSamplesPerSec as f32, (*f).wBitsPerSample);
        let r = c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, f, None);
        CoTaskMemFree(Some(f as _));
        r?;
        // The shared mix is always 32-bit float.
        if bits != 32 || channels == 0 {
            return Ok(());
        }
        let cap: IAudioCaptureClient = c.GetService()?;
        c.Start()?;
        let mut ring = vec![0f32; N];
        let mut spectrum = Spectrum::new(rate);
        let mut at = 0;
        let mut dance = Dance::default();
        while LISTENING.load(Relaxed) == me {
            std::thread::sleep(Duration::from_millis(33));
            if LISTENING.load(Relaxed) != me {
                break;
            }
            let mut any = false;
            while cap.GetNextPacketSize()? > 0 {
                let (mut p, mut n, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                cap.GetBuffer(&mut p, &mut n, &mut flags, None, None)?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || p.is_null();
                for i in 0..n as usize {
                    let s = if silent { 0.0 } else { (0..channels).map(|k| *(p as *const f32).add(i * channels + k)).sum::<f32>() / channels as f32 };
                    ring[at] = s;
                    at = (at + 1) % N;
                }
                any |= n > 0 && !silent;
                cap.ReleaseBuffer(n)?;
            }
            if let Some(levels) = dance.step(if any { spectrum.bands(&ring, at) } else { [SILENCE; BANDS] }) {
                if LISTENING.load(Relaxed) == me {
                    *flat = levels == [0.0; BANDS];
                    post(levels);
                }
            }
            // Nothing to hear for two seconds: is it playing somewhere else by now?
            if dance.quiet > 0 && dance.quiet % 60 == 0 && take(output_of(&e, app)?.GetId()?) != here {
                break;
            }
        }
        c.Stop()
    }
}

const SILENCE: f32 = -120.0;
/// How far below its loudest moments a band can drop before its bar lies flat, in dB. Music as it is sold today stays
/// within a few dB, so measured against full scale the bars would hardly move.
const SPAN: f32 = 22.0;
/// Anything whose peaks are lower than this is shown as quiet, not blown up.
const FAINT: f32 = -38.0;

/// Turns loudness into the height of the bars.
struct Dance {
    /// The loudest each band has been lately.
    top: [f32; BANDS],
    out: [f32; BANDS],
    quiet: u32,
}
impl Default for Dance {
    fn default() -> Dance {
        Dance { top: [FAINT; BANDS], out: [0.0; BANDS], quiet: 0 }
    }
}
impl Dance {
    /// Called about 30 times a second. `None`: still flat, nothing new to show.
    fn step(&mut self, db: [f32; BANDS]) -> Option<[f32; BANDS]> {
        for (t, db) in self.top.iter_mut().zip(db) {
            // It takes some ten seconds to get used to a quieter song.
            *t = (*t - 0.1).max(db).max(FAINT);
        }
        let loudest = self.top.iter().copied().fold(FAINT, f32::max);
        for ((o, db), t) in self.out.iter_mut().zip(db).zip(self.top) {
            // Mostly against its own peaks, and a little against the loudest band, so that a deep voice still looks deep.
            let top = t * 0.8 + loudest * 0.2;
            let now = ((db - top) / SPAN + 1.0).clamp(0.0, 1.0);
            // Up at once, down gently.
            *o = if now > *o { *o + (now - *o) * 0.65 } else { *o * 0.7 + now * 0.3 };
        }
        if self.out.iter().all(|v| *v < 0.01) {
            self.out = [0.0; BANDS];
            self.quiet = self.quiet.saturating_add(1);
        } else {
            self.quiet = 0;
        }
        (self.quiet <= 1).then_some(self.out)
    }
}

/// Shared Hann window, bit permutation and FFT rotations for the fixed-size ring.
struct FftPlan {
    input: [(usize,f32); N],
    stages: Vec<Vec<(f32,f32)>>,
}
impl FftPlan {
    fn get() -> &'static Self {
        static PLAN: std::sync::OnceLock<FftPlan> = std::sync::OnceLock::new();
        PLAN.get_or_init(|| {
            let input = std::array::from_fn(|i| {
                let rev = i.reverse_bits() >> (usize::BITS - N.trailing_zeros());
                (rev, 0.5 - 0.5*(std::f32::consts::TAU*i as f32/N as f32).cos())
            });
            let stages = (1..=N.trailing_zeros()).map(|power| {
                let len = 1usize << power;
                let (ws,wc) = (-std::f32::consts::TAU / len as f32).sin_cos();
                let (mut cr,mut ci) = (1.0f32,0.0f32);
                (0..len/2).map(|_| {
                    let current = (cr,ci);
                    (cr,ci) = (cr*wc-ci*ws, cr*ws+ci*wc);
                    current
                }).collect()
            }).collect();
            Self { input, stages }
        })
    }
}

struct Spectrum {
    plan: &'static FftPlan,
    bins: [(usize,usize); BANDS],
    re: Vec<f32>,
    im: Vec<f32>,
}
impl Spectrum {
    fn new(rate: f32) -> Self {
        let edges = [50.,160.,400.,1000.,3000.,10000.].map(|hz| ((hz*N as f32/rate) as usize).clamp(1,N/2-1));
        let bins = std::array::from_fn(|i| (edges[i],edges[i+1].max(edges[i]+1)));
        Self { plan:FftPlan::get(), bins, re:vec![0.;N], im:vec![0.;N] }
    }
    fn bands(&mut self, ring:&[f32], at:usize) -> [f32;BANDS] {
        // Some endpoints send all-zero PCM without setting the silence flag.
        if ring.iter().all(|&s| s == 0.) { return [SILENCE;BANDS]; }
        let (re,im) = (&mut self.re,&mut self.im);
        im.fill(0.);
        for (i,&(rev,window)) in self.plan.input.iter().enumerate() {
            re[rev] = ring[(at+i)%N]*window;
        }
        for stage in &self.plan.stages {
            let half = stage.len();
            for s in (0..N).step_by(half*2) {
                for (j,&(cr,ci)) in stage.iter().enumerate() {
                    let k = s+j;
                    let m = k+half;
                    let (tr,ti) = (re[m]*cr-im[m]*ci, re[m]*ci+im[m]*cr);
                    (re[m],im[m]) = (re[k]-tr, im[k]-ti);
                    re[k] += tr;
                    im[k] += ti;
                }
            }
        }
        std::array::from_fn(|b| {
            let (lo,hi) = self.bins[b];
            let power = (lo..hi).map(|k| re[k]*re[k]+im[k]*im[k]).fold(0.,f32::max);
            let peak = power.sqrt() / (N as f32 / 4.);
            20.0 * (peak * (1.0 + b as f32 * 0.9)).max(1e-6).log10()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_tone_lights_up_its_band() {
        let mut spectrum = Spectrum::new(48000.);
        for (hz, band) in [(90.0, 0), (250.0, 1), (700.0, 2), (2000.0, 3), (6000.0, 4)] {
            let mut ring: Vec<f32> = (0..N).map(|i| (std::f32::consts::TAU * hz * i as f32 / 48000.0).sin() * 0.5).collect();
            let b = spectrum.bands(&ring,0);
            ring.rotate_right(73);
            assert_eq!(spectrum.bands(&ring,73), b);
            let top = (0..BANDS).max_by(|x, y| b[*x].total_cmp(&b[*y])).unwrap();
            assert_eq!(top, band, "{hz} Hz: {b:?}");
        }
        assert_eq!(spectrum.bands(&[0.; N],0), [SILENCE; BANDS]);
    }
    #[test]
    fn silence_settles_to_exact_zero_and_goes_idle() {
        let mut d = Dance { out: [0.8, 0.6, 0.9, 0.4, 0.5], ..Default::default() };
        let sent: Vec<_> = (0..40).filter_map(|_| d.step([SILENCE; BANDS])).collect();
        assert_eq!(sent.last().copied(), Some([0.0; BANDS]));
        assert_eq!(d.step([SILENCE; BANDS]), None);
    }
    #[test]
    fn the_bars_move_as_much_in_a_quiet_song_as_in_a_loud_one() {
        // A beat twice a second that falls by 12 dB in between, after the bars got used to a loud one.
        let swing = |level: f32| {
            let mut d = Dance { top: [0.0; BANDS], ..Default::default() };
            let heights: Vec<f32> = (0..900).filter_map(|i| d.step([level - (i % 15) as f32 * 0.8; BANDS])).skip(600).map(|v| v[0]).collect();
            heights.iter().copied().fold(0.0, f32::max) - heights.iter().copied().fold(1.0, f32::min)
        };
        let (loud, quiet) = (swing(-6.0), swing(-26.0));
        assert!(loud > 0.25 && (loud - quiet).abs() < 0.05, "{loud} {quiet}");
        // But a whisper stays a whisper.
        let mut d = Dance::default();
        let v = (0..90).filter_map(|_| d.step([-55.0; BANDS])).last().unwrap();
        assert!(v[0] < 0.3, "{v:?}");
    }
    #[test]
    fn the_player_decides_which_output() {
        let s = |exe: &str, playing| Session { exe: exe.into(), volume: 1.0, muted: false, playing };
        let spotify = [s(r"C:\Apps\Spotify\Spotify.exe", true)];
        let game = [s(r"C:\Games\game.exe", true)];
        let app = "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify";
        assert!(rank(app, &spotify, 0.1, false) > rank(app, &game, 0.9, true));
        // Paused there, or a name that says nothing.
        assert!(rank(app, &[s("Spotify.exe", false)], 0.0, false) < rank(app, &game, 0.9, true));
        assert!(rank("308046B0AF4A39CB", &spotify, 0.9, false) < rank("308046B0AF4A39CB", &game, 0.1, true));
        assert!(rank("308046B0AF4A39CB", &spotify, 0.9, false) > rank("308046B0AF4A39CB", &[], 0.0, true));
    }
}
