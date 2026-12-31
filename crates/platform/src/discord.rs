//! Discord voice via the desktop client's visible accessibility controls.
//! No account credentials, message content, simulated shortcuts, or network.
use crate::{util, wins};
use windows::core::Interface;
use windows::Win32::System::{Com::*, Variant::VARIANT};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{LockSetForegroundWindow, LSFW_LOCK, LSFW_UNLOCK};

pub fn client(path: &str) -> bool {
    let n = path.rsplit(['\\', '/']).next().unwrap_or("");
    ["Discord.exe", "DiscordPTB.exe", "DiscordCanary.exe"].iter().any(|s| n.eq_ignore_ascii_case(s))
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Voice {
    pub channel: Option<String>,
    pub muted: bool,
    pub deaf: bool,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Button {
    Mic,
    Deafen,
}
/// Explicit panel targets are absolute. The taskbar shortcut is relative
/// to the microphone's state when the accessibility worker handles it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Set(Button, bool),
    ToggleMic,
}
impl Press {
    pub fn button(self) -> Button {
        match self {
            Self::Set(button, _) => button,
            Self::ToggleMic => Button::Mic,
        }
    }
    pub fn target(self, voice: &Voice) -> (Button, bool) {
        match self {
            Self::Set(button, desired) => (button, desired),
            Self::ToggleMic => (Button::Mic, !voice.muted),
        }
    }
}

fn action(s: &str) -> Option<Button> {
    let normalized = s.trim().to_lowercase();
    let s = normalized.split(" (").next()?.trim();
    // Refuse ambiguous or unfamiliar controls, even when one happens to be
    // in the same position as a mute button.
    if [
        "mute",
        "unmute",
        "mute microphone",
        "unmute microphone",
        "заглушити",
        "увімкнути мікрофон",
        "вимкнути мікрофон",
        "приглушити",
        "stumm schalten",
        "stummschaltung aufheben",
        "mikrofon stummschalten",
        "silenciar",
        "activar micrófono",
        "reactivar sonido",
        "couper le micro",
        "réactiver le micro",
        "rendre muet",
        "silenzia",
        "riattiva microfono",
        "wycisz",
        "wyłącz wyciszenie",
        "wycisz mikrofon",
        "ztlumit",
        "zrušit ztlumení",
        "némítás",
        "némítás feloldása",
        "silenciar microfone",
        "ativar microfone",
        "mikrofonu kapat",
        "mikrofonu aç",
        "tắt tiếng",
        "bật tiếng",
        "ミュート",
        "ミュート解除",
        "静音",
        "取消静音",
        "靜音",
        "取消靜音",
        "음소거",
        "음소거 해제",
    ]
    .contains(&s)
    {
        return Some(Button::Mic);
    }
    if [
        "deafen",
        "undeafen",
        "вимкнути звук",
        "увімкнути звук",
        "вимкнути навушники",
        "увімкнути навушники",
        "taub stellen",
        "taubheit aufheben",
        "audio deaktivieren",
        "audio aktivieren",
        "ensordecer",
        "desensordecer",
        "silenciar auriculares",
        "mettre en sourdine",
        "désactiver le son",
        "réactiver le son",
        "disattiva audio",
        "attiva audio",
        "wycisz dźwięk",
        "włącz dźwięk",
        "wycisz słuchawki",
        "vypnout zvuk",
        "zapnout zvuk",
        "süketítés",
        "süketítés feloldása",
        "ensurdecer",
        "desensurdecer",
        "sağırlaştır",
        "sağırlaştırmayı kaldır",
        "tắt âm thanh",
        "bật âm thanh",
        "スピーカーミュート",
        "スピーカーミュート解除",
        "拒听",
        "取消拒听",
        "拒聽",
        "取消拒聽",
        "헤드셋 음소거",
        "헤드셋 음소거 해제",
    ]
    .contains(&s)
    {
        return Some(Button::Deafen);
    }
    None
}
fn pattern(b: &IUIAutomationElement) -> Option<IUIAutomationTogglePattern> {
    unsafe { b.GetCurrentPatternAs(UIA_TogglePatternId).ok() }
}
// Chromium's accessibility provider may request foreground activation
// when toggling a button. The UI thread owns this short guard, independently
// of the accessibility worker, so a hung provider cannot keep it locked.
pub struct KeepForeground(());
impl Drop for KeepForeground {
    fn drop(&mut self) {
        unsafe { let _ = LockSetForegroundWindow(LSFW_UNLOCK); }
    }
}
pub fn keep_foreground() -> Option<KeepForeground> {
    unsafe {
        if wins::pid(util::hwnd(wins::foreground())) != std::process::id() { return None; }
        LockSetForegroundWindow(LSFW_LOCK).ok().map(|_| KeepForeground(()))
    }
}

// A click normally costs two state reads and one toggle. Never walk the
// entire Discord accessibility tree on the hot path. Stale controls can be
// reacquired before a toggle, never after an ambiguous failed write.
struct Controls {
    window: isize,
    pid: u32,
    group: IUIAutomationElement,
    mic: IUIAutomationTogglePattern,
    sound: IUIAutomationTogglePattern,
    channel: Option<String>,
    channel_read: std::time::Instant,
}
fn known_state(state: ToggleState) -> Option<bool> {
    if state == ToggleState_On { Some(true) }
    else if state == ToggleState_Off { Some(false) }
    else { None }
}

fn apply_press(mut voice: Voice, press: Press, toggle: impl FnOnce(Button) -> Option<()>) -> Option<Voice> {
    let (button, desired) = press.target(&voice);
    let state = match button {
        Button::Mic => &mut voice.muted,
        Button::Deafen => &mut voice.deaf,
    };
    if *state != desired {
        // The provider may return an error after processing the action.
        // Never repeat this write. Read back the state on the next poll.
        toggle(button)?;
        *state = desired;
    }
    Some(voice)
}
impl Controls {
    fn read(&self) -> Option<Voice> {
        unsafe {
            Some(Voice {
                channel: self.channel.clone(),
                muted: known_state(self.mic.CurrentToggleState().ok()?)?,
                deaf: known_state(self.sound.CurrentToggleState().ok()?)?,
            })
        }
    }
    fn apply(&self, voice: Voice, press: Option<Press>) -> Option<Voice> {
        let Some(press) = press else { return Some(voice) };
        apply_press(voice, press, |button| {
            let control = match button {
                Button::Mic => &self.mic,
                Button::Deafen => &self.sound,
            };
            unsafe { control.Toggle().ok() }
        })
    }
}

#[derive(Default)]
pub struct Reader {
    automation: Option<IUIAutomation>,
    cached: Option<Controls>,
}
impl Reader {
    pub fn poll(&mut self, h: isize, pid: u32, press: Option<Press>) -> Option<Voice> {
        if h == 0 || pid == 0 || wins::pid(util::hwnd(h)) != pid || !client(&util::process_path(pid)?) {
            self.cached = None;
            return None;
        }
        let mut previous = self.cached.take().filter(|c| c.window == h && c.pid == pid);
        if let Some(c) = &mut previous {
            if let Some(mut voice) = c.read() {
                // Button confirmation should only need two cached UIA reads.
                if press.is_none() && c.channel_read.elapsed().as_secs() >= 1 {
                    voice.channel = Self::channel(self.automation.as_ref()?, &c.group);
                    c.channel.clone_from(&voice.channel);
                    c.channel_read = std::time::Instant::now();
                }
                let voice = c.apply(voice, press)?;
                self.cached = previous;
                return Some(voice);
            }
        }
        unsafe {
            if self.automation.is_none() {
                let ui: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
                if let Ok(settings) = ui.cast::<IUIAutomation2>() {
                    let _ = settings.SetConnectionTimeout(800);
                    let _ = settings.SetTransactionTimeout(1000);
                }
                self.automation = Some(ui);
            }
            let ui = self.automation.as_ref()?;
            let toggle = ui.CreatePropertyCondition(UIA_IsTogglePatternAvailablePropertyId, &VARIANT::from(true)).ok()?;
            let group = {
                let root = ui.ElementFromHandle(util::hwnd(h)).ok()?;
                let controls = root.FindAll(TreeScope_Descendants, &toggle).ok()?;
                let walker = ui.ControlViewWalker().ok()?;
                (0..controls.Length().ok()?.min(180)).find_map(|i| {
                    let b = controls.GetElement(i).ok()?;
                    if b.CurrentControlType().ok()? != UIA_ButtonControlTypeId || action(&b.CurrentName().ok()?.to_string()) != Some(Button::Deafen) {
                        return None;
                    }
                    walker.GetParentElement(&b).ok()
                })?
            };
            let buttons = group.FindAll(TreeScope_Children, &toggle).ok()?;
            let (mut mic, mut sound) = (None, None);
            for i in 0..buttons.Length().ok()?.min(24) {
                let b = buttons.GetElement(i).ok()?;
                if b.CurrentControlType().ok()? != UIA_ButtonControlTypeId {
                    continue;
                }
                match action(&b.CurrentName().ok()?.to_string()) {
                    Some(Button::Mic) if mic.is_none() => mic = pattern(&b),
                    Some(Button::Deafen) if sound.is_none() => sound = pattern(&b),
                    Some(_) => return None,
                    None => {}
                }
            }
            let controls = Controls {
                window: h, pid, channel: Self::channel(ui, &group), group, mic: mic?, sound: sound?,
                channel_read: std::time::Instant::now(),
            };
            let voice = controls.apply(controls.read()?, press)?;
            self.cached = Some(controls);
            Some(voice)
        }
    }
    fn channel(ui: &IUIAutomation, group: &IUIAutomationElement) -> Option<String> {
        unsafe {
            let hyperlink = ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_HyperlinkControlTypeId.0)).ok()?;
            group.FindFirst(TreeScope_Children, &hyperlink).ok().and_then(|e| e.CurrentName().ok()).map(|s| s.to_string()).filter(|s| !s.trim().is_empty() && s.len() < 512 && !s.contains("://"))
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mic_shortcut_toggles_in_both_directions_from_live_state() {
        assert_eq!(known_state(ToggleState_On), Some(true));
        assert_eq!(known_state(ToggleState_Off), Some(false));
        assert_eq!(known_state(ToggleState(2)), None);
        for muted in [false, true] {
            let live = Voice { muted, ..Voice::default() };
            let mut calls = Vec::new();
            let result = apply_press(live, Press::ToggleMic, |b| { calls.push(b); Some(()) }).unwrap();
            assert_eq!(calls, [Button::Mic]);
            assert_eq!(result.muted, !muted);
            assert!(!result.deaf);
            let same = Press::Set(Button::Mic, !muted);
            assert!(apply_press(result, same, |_| panic!("already at target")).is_some());
        }
    }
    #[test]
    fn ambiguous_toggle_failure_is_not_repeated() {
        let mut calls = 0;
        let result = apply_press(Voice::default(), Press::ToggleMic, |_| { calls += 1; None });
        assert_eq!(calls, 1);
        assert!(result.is_none());
    }
    #[test]
    fn controls_must_be_explicit() {
        assert_eq!(action("Заглушити"), Some(Button::Mic));
        assert_eq!(action("Вимкнути звук"), Some(Button::Deafen));
        assert_eq!(action("Disconnect"), None);
        assert_eq!(action("Mute Foo"), None);
        assert!(!client("Discord.exe.txt"));
    }
    #[test]
    #[ignore = "requires a running desktop Discord window"]
    fn detect_local_voice_controls_read_only() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let win = wins::Lister::default().list().into_iter().find(|w| client(&w.exe)).unwrap();
        let mut reader = Reader::default();
        let voice = reader.poll(win.hwnd, win.pid, None).expect("no matching voice buttons");
        eprintln!("Discord controls available. Channel visible: {}", voice.channel.is_some());
        assert!(reader.poll(win.hwnd, win.pid, None).is_some());
    }
}
