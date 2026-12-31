//! Notifications that other apps show.
use crate::sqlite::Db;
use crate::Post;
use lunet_core::looks::Looks;
use lunet_core::toast::{face, lines, link, Face};
use std::collections::HashSet;
use std::ffi::CStr;
use std::fs::File;
use std::path::PathBuf;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, SystemTime};
use windows::core::*;
use windows::UI::Notifications::Management::*;
use windows::UI::Notifications::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub reply:Option<Reply>,
    pub id: u32,
    pub app: String,
    pub aumid: String,
    pub title: String,
    pub body: String,
    /// Seconds since 1970, UTC.
    pub at: i64,
    /// Windows reports arrivals to 100 ns. Keep that ordering within the same second.
    pub fraction: u32,
    pub face: Option<Face>,
    /// Where a click leads, when the notification says so itself.
    pub link: Option<String>,
}
impl Note {
    pub fn arrival(&self) -> (i64, u32, u32) {
        (self.at, self.fraction, self.id)
    }

    pub fn external(&self) -> bool {
        self.id != 0 || !self.aumid.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Windows does not let us read them.
    Denied,
    /// Everything there is, and which of it is new.
    All(Vec<Note>, Vec<u32>),
}
#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Look,
    /// Lunet has accepted this arrival. Do not remove pre-existing messages.
    Transfer((i64, u32, u32)),
    Remove(u32),
    Clear,
}

const BANNER_ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";

/// Opt-in belongs to this Windows account, never to a portable profile.
pub fn banners_suppressed() -> bool {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    crate::util::reg_keys(HKEY_CURRENT_USER, BANNER_ROOT).iter().any(|sender| {
        matches!(crate::util::reg_u32(HKEY_CURRENT_USER, &format!(r"{BANNER_ROOT}\{sender}"), "SmoothGlassPreviousBanner"), Some(1 | 2))
    })
}

/// Change only the banner flag for existing senders. The marker lives next to the
/// value, so restoration also works after an upgrade or an interrupted session.
pub fn suppress_banners() -> (usize, usize) {
    set_banners(false)
}

pub fn restore_banners() -> (usize, usize) {
    set_banners(true)
}

#[derive(Debug, PartialEq, Eq)]
enum BannerEdit {
    Keep,
    Hide(u32),
    Restore,
    Inherit,
    Forget,
    Invalid,
}

fn banner_edit(restore: bool, previous: Option<u32>, current: Option<u32>) -> BannerEdit {
    use BannerEdit::*;
    match (restore, previous, current) {
        (true, None, _) | (false, None, Some(0)) => Keep,
        (false, None, Some(1)) => Hide(1),
        (false, None, None) => Hide(2),
        (false, Some(1 | 2), _) => Keep, // Don't undo a manual change on a later scan.
        (true, Some(1), Some(0)) => Restore,
        (true, Some(2), Some(0)) => Inherit,
        (true, Some(1 | 2), _) => Forget,
        _ => Invalid,
    }
}

fn set_banners(restore: bool) -> (usize, usize) {
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::*;
    const BANNER: PCWSTR = w!("ShowBanner");
    const MARKER: PCWSTR = w!("SmoothGlassPreviousBanner");

    // Distinguish an absent DWORD from an access error or an unexpected type.
    fn read_value(key: HKEY, name: PCWSTR) -> Option<Option<u32>> {
        let (mut n, mut value) = (4u32, 0u32);
        let status = unsafe { RegGetValueW(key, PCWSTR::null(), name, RRF_RT_REG_DWORD, None, Some(&mut value as *mut _ as _), Some(&mut n)) };
        if status == ERROR_FILE_NOT_FOUND { Some(None) }
        else if status.is_ok() && n == 4 { Some(Some(value)) }
        else { None }
    }

    fn edit_sender(key: HKEY, restore: bool) -> Option<bool> {
        let previous = read_value(key, MARKER)?;
        if restore && previous.is_none() { return Some(false); }
        let current = read_value(key, BANNER)?;
        let write = |name: PCWSTR, value: u32| unsafe {
            RegSetValueExW(key, name, None, REG_DWORD, Some(&value.to_le_bytes())).ok().ok()
        };
        let edit = banner_edit(restore, previous, current);
        match edit {
            BannerEdit::Keep => return Some(false),
            BannerEdit::Invalid => return None,
            BannerEdit::Hide(original) => {
                write(MARKER, original)?;
                if write(BANNER, 0).is_none() {
                    let _ = unsafe { RegDeleteValueW(key, MARKER) };
                    return None;
                }
                return Some(true);
            }
            BannerEdit::Restore => write(BANNER, 1)?,
            BannerEdit::Inherit => unsafe { RegDeleteValueW(key, BANNER).ok().ok()? },
            BannerEdit::Forget => {}
        }
        // Keep the marker for retry if restoring the original failed above.
        unsafe { RegDeleteValueW(key, MARKER).ok().ok()? };
        Some(edit != BannerEdit::Forget)
    }

    let (mut changed, mut failed) = (0, 0);
    for sender in crate::util::reg_keys(HKEY_CURRENT_USER, BANNER_ROOT) {
        let path = HSTRING::from(format!(r"{BANNER_ROOT}\{sender}"));
        let mut key = HKEY::default();
        // Never recreate a key if Windows removed the sender since enumeration.
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_QUERY_VALUE | KEY_SET_VALUE, &mut key) }.is_err() {
            failed += 1;
            continue;
        }
        let result = edit_sender(key, restore);
        let _ = unsafe { RegCloseKey(key) };
        match result {
            Some(true) => changed += 1,
            Some(false) => {}
            None => failed += 1,
        }
    }
    (changed, failed)
}

/// The list that Windows itself keeps.
fn database() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\Windows\Notifications\wpndatabase.db"))
}
type Stamp = (u64, SystemTime);
/// Changes whenever a notification comes or goes, and costs next to nothing to ask for. The time in the
/// folder lags behind, only an open file tells the real one.
fn stamp() -> Option<(Stamp, Option<Stamp>)> {
    let of = |p: PathBuf| {
        let m = File::open(p).ok()?.metadata().ok()?;
        Some((m.len(), m.modified().ok()?))
    };
    let db = database()?;
    // New entries go to a second file first, which is not always there.
    Some((of(db.clone())?, of(db.with_extension("db-wal"))))
}

const ONE: &CStr = c"SELECT n.Payload, h.PrimaryId, n.ArrivalTime FROM Notification n JOIN NotificationHandler h ON h.RecordId = n.HandlerId WHERE n.Id = ?1 ORDER BY n.ArrivalTime DESC LIMIT 1";

// A reply box, action, alarm or custom activation argument cannot be reproduced
// in Lunet. Always keep those originals in Windows, along with unknown layouts.
fn simple_toast(xml: &str) -> bool {
    let Some((_, tail)) = xml.split_once("<toast") else { return false };
    let Some((head, _)) = tail.split_once('>') else { return false };
    !["<action", "<input", "<commands", "<progress", "<header", "<audio"].iter().any(|s| xml.contains(*s))
        && !head.contains("scenario") && !head.contains("duration")
        && (!(head.contains("launch") || head.contains("activationType")) || link(xml).is_some())
}

// Check identity at hand-off. An ID may have been reused or modified since
// the bell was drawn. Missing or unreadable metadata must leave Windows intact.

/// A toast that explicitly binds one foreground action to one text box.
/// Its arguments are opaque and are given only to the registered sender.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    input: String,
    args: String,
    pub label: String,
}
pub fn reply_for(xml: &str) -> Option<Reply> {
    use windows::Data::Xml::Dom::*;
    if xml.len()>128*1024||!xml.contains("hint-inputId"){return None}
    let cfg=XmlLoadSettings::new().ok()?;
    cfg.SetProhibitDtd(true).ok()?;cfg.SetResolveExternals(false).ok()?;cfg.SetMaxElementDepth(32).ok()?;
    let d=XmlDocument::new().ok()?;
    d.LoadXmlWithSettings(&HSTRING::from(xml),&cfg).ok()?;
    let list=d.SelectNodes(&HSTRING::from("/toast/actions/input")).ok()?;
    if list.Length().ok()?!=1{return None}
    let action=d.SelectNodes(&HSTRING::from("/toast/actions/action[@hint-inputId]")).ok()?;
    if action.Length().ok()?!=1{return None}
    let attr=|n:&IXmlNode,key:&str|{
        n.Attributes().ok()?.GetNamedItem(&HSTRING::from(key)).ok()?.InnerText().ok().map(|s|s.to_string())
    };
    let field=list.Item(0).ok()?;
    let button=action.Item(0).ok()?;
    if attr(&field,"type")?!="text" || attr(&button,"activationType").is_some_and(|s|s!="foreground") {return None}
    let input=attr(&field,"id")?;
    if input.is_empty()||input.len()>256||attr(&button,"hint-inputId")?!=input{return None}
    let args=attr(&button,"arguments")?;
    if args.is_empty()||args.len()>16384||args.contains('\0'){return None}
    let label=attr(&button,"content").unwrap_or_default();
    Some(Reply{input,args,label})
}
pub fn reply(note:&Note,text:&str)->bool{
    use windows::Win32::System::Com::{CoCreateInstance,CLSCTX_LOCAL_SERVER};
    use windows::Win32::UI::Notifications::{INotificationActivationCallback,NOTIFICATION_USER_INPUT_DATA};
    if text.trim().is_empty()||text.len()>8192||text.contains('\0')||note.id==0{return false}
    let Some(expected)=note.reply.as_ref()else{return false};
    // The action itself can change without changing the notification text.
    if matching_xml(note).as_deref().and_then(reply_for).as_ref()!=Some(expected){return false}
    let Some(class)=crate::apps::notification_class(&note.aumid)else{return false};
    let key=HSTRING::from(&expected.input);
    let value=HSTRING::from(text);
    let input=NOTIFICATION_USER_INPUT_DATA{Key:PCWSTR(key.as_ptr()),Value:PCWSTR(value.as_ptr())};
    unsafe {
        let callback: Result<INotificationActivationCallback> = CoCreateInstance(&class, None, CLSCTX_LOCAL_SERVER);
        callback.and_then(|c| c.Activate(&HSTRING::from(&note.aumid), &HSTRING::from(&expected.args), &[input])).is_ok()
    }
}
#[test]
fn reply_requires_exactly_one_foreground_action_and_input() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let xml = r#"<toast><actions><input id="msg" type="text"/><action content="Reply" hint-inputId="msg" activationType="foreground" arguments="id=123&amp;what=reply"/></actions></toast>"#;
    let a = reply_for(xml).unwrap();
    assert_eq!(a.args, "id=123&what=reply");
    for t in ["background", "system", "protocol"] {
        assert!(reply_for(&xml.replace("foreground", t)).is_none());
    }
    assert!(reply_for(&xml.replace("id=\"msg\"", "id=\"another\"")).is_none());
    assert!(reply_for(&xml.replace("<action ", "<input type=\"text\" id=\"other\"/><action ")).is_none());
    assert!(reply_for(&xml.replace("type=\"text\"", "type=\"selection\"")).is_none());
}

fn matching_xml(note: &Note) -> Option<String> {
    let db = Db::open(&database()?)?;
    let [xml, sender, time] = <[String; 3]>::try_from(db.rows(ONE, note.id as i64)?.pop()?).ok()?;
    let at = time.parse::<i64>().ok()? / 10_000_000 - 11_644_473_600;
    let mut text = lines(&xml);
    let title = if text.is_empty() { String::new() } else { text.remove(0) };
    (at == note.at && sender == note.aumid && title == note.title && text.join("\n") == note.body
        && link(&xml) == note.link).then_some(xml)
}

fn transferable(note: &Note) -> Option<()> {
    simple_toast(&matching_xml(note)?).then_some(())
}

/// Run off the UI thread. Recheck the notification, not just its numeric ID:
/// Windows recycles IDs and can update a toast while the user is reading it.
pub fn invoke(note: &Note) -> bool {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_LOCAL_SERVER};
    use windows::Win32::UI::Notifications::INotificationActivationCallback;
    if let Some(url) = &note.link { return crate::util::open(url); }
    if note.id == 0 { return false; }
    let Some(args) = matching_xml(note).and_then(|xml| lunet_core::toast::foreground_args(&xml)) else { return false; };
    let Some(class) = crate::apps::notification_class(&note.aumid) else { return false };
    unsafe {
        let callback: Result<INotificationActivationCallback> = CoCreateInstance(&class, None, CLSCTX_LOCAL_SERVER);
        callback.and_then(|c| c.Activate(&HSTRING::from(&note.aumid), &HSTRING::from(args), &[])).is_ok()
    }
}

fn merge_transferred(inbox: &mut Vec<Note>, moved: &mut Vec<Note>) {
    // Windows can acknowledge removal before it stops returning the ID.
    // A new message reusing that ID takes precedence over the old copy.
    moved.retain(|n| !inbox.iter().any(|current| current.id == n.id && current != n));
    for note in moved {
        if !inbox.iter().any(|current| current.id == note.id) {
            inbox.push(note.clone());
        }
    }
}

/// Read them from the list that Windows itself keeps. The official way to the words of a notification brings
/// some builds of Windows 11 down, along with whoever asked, as soon as there are three of them. It also leaves
/// out the pictures. `None` when the list cannot be read or looks different than expected. `known` are those
/// from the last time.
// Cache only the UI capability, never a COM activation target. Actual
// reply and launch still revalidate the notification and resolve its owner.
#[derive(Default)]
struct ReplySupport(std::collections::HashMap<String, (std::time::Instant, bool)>);

impl ReplySupport {
    fn check(&mut self, sender: &str, now: std::time::Instant, resolve: impl FnOnce() -> bool) -> bool {
        if let Some(&(at, value)) = self.0.get(sender) {
            if now.saturating_duration_since(at) < Duration::from_secs(300) {
                return value;
            }
        }
        if self.0.len() >= 128 {
            if let Some(oldest) = self.0.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone()) {
                self.0.remove(&oldest);
            }
        }
        let value = resolve();
        self.0.insert(sender.to_owned(), (now, value));
        value
    }
}

#[test]
fn reply_support_caches_hits_and_misses_but_rechecks_after_expiry() {
    let mut cache = ReplySupport::default();
    let t = std::time::Instant::now();
    for (sender, supported) in [("a", true), ("b", false)] {
        assert_eq!(cache.check(sender, t, || supported), supported);
        for _ in 0..100 {
            assert_eq!(cache.check(sender, t + Duration::from_secs(10), || panic!("repeated shortcut scan")), supported);
        }
        assert_eq!(cache.check(sender, t + Duration::from_secs(300), || !supported), !supported);
    }
    for i in 0..512 {
        cache.check(&i.to_string(), t, || false);
    }
    assert_eq!(cache.0.len(), 128);
}

fn read(ids: &[u32], known: &[Note], support: &mut ReplySupport) -> Option<Vec<Note>> {
    if ids.is_empty() { return Some(Vec::new()); }
    let db = Db::open(&database()?)?;
    let mut out = vec![];
    for id in ids {
        let Some([xml, sender, at]) = db.rows(ONE, *id as i64)?.pop().and_then(|r| <[String; 3]>::try_from(r).ok()) else { continue };
        let mut lines = lines(&xml);
        let title = if lines.is_empty() { String::new() } else { lines.remove(0) };
        let reply = reply_for(&xml).filter(|_| support.check(&sender, std::time::Instant::now(), || crate::apps::notification_class(&sender).is_some()));
        let arrival = at.parse::<i64>().unwrap_or(0);
        out.push(Note {
            reply,
            id: *id,
            app: known.iter().find(|n| n.aumid == sender).map_or_else(|| crate::apps::sender_name(&sender), |n| n.app.clone()),
            aumid: sender,
            title,
            body: lines.join("\n"),
            at: arrival / 10_000_000 - 11_644_473_600,
            fraction: arrival.rem_euclid(10_000_000) as u32,
            face: face(&xml),
            link: link(&xml),
        });
    }
    Some(out)
}
/// The official way, in case the other one stops working.
fn ask(n: &UserNotification) -> Result<Note> {
    // Windows does not say who sent it when the program was not installed as a package.
    let info = n.AppInfo().ok();
    let mut lines = vec![];
    for b in n.Notification()?.Visual()?.Bindings()? {
        for t in b.GetTextElements()? {
            let t = t.Text()?.to_string();
            if !t.trim().is_empty() {
                lines.push(t.trim().to_string());
            }
        }
    }
    let title = if lines.is_empty() { String::new() } else { lines.remove(0) };
    let arrival = n.CreationTime()?.UniversalTime;
    Ok(Note {
        reply:None,
        id: n.Id()?,
        app: info.as_ref().and_then(|i| i.DisplayInfo().ok()?.DisplayName().ok()).map(|s| s.to_string()).unwrap_or_default(),
        aumid: info.and_then(|i| i.AppUserModelId().ok()).map(|s| s.to_string()).unwrap_or_default(),
        title,
        body: lines.join("\n"),
        at: arrival / 10_000_000 - 11_644_473_600,
        fraction: arrival.rem_euclid(10_000_000) as u32,
        face: None,
        link: None,
    })
}

/// Removing or clearing a notification through the listener does not always take: Windows keeps handing
/// the same ones back, so they would reappear. We remember the ids the user got rid of and leave them out
/// until Windows drops them for good. `present` are the ids it lists now; `cleared` means the user just
/// cleared everything.
fn still_gone(gone: &mut HashSet<u32>, present: &[u32], cleared: bool) {
    if cleared {
        gone.extend(present.iter().copied());
    }
    // Once Windows forgets one, so do we, so a later notification may reuse its id.
    gone.retain(|id| present.contains(id));
}

pub fn start(post: Post<Event>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    crate::util::thread("notifications", move || {
        let Ok(l) = UserNotificationListener::Current() else { return post(Event::Denied) };
        let allowed = |s: Result<UserNotificationListenerAccessStatus>| s.is_ok_and(|s| s == UserNotificationListenerAccessStatus::Allowed);
        let mut denied = !allowed(l.GetAccessStatus()) && !allowed(l.RequestAccessAsync().and_then(|a| a.join()));
        if denied {
            post(Event::Denied);
        }
        let mut last: Vec<Note> = vec![];
        // Keep transferred messages in memory only. The worker is the sole
        // owner so a concurrent refresh can never drop the local copy.
        let mut moved = Vec::<Note>::new();
        // What there was at the last look, words or not.
        let (mut looked, mut late): (Vec<u32>, u32) = (vec![], 0);
        let mut seen: Option<HashSet<u32>> = None;
        // The ones the user removed or cleared, kept out until Windows stops listing them.
        let mut gone: HashSet<u32> = HashSet::new();
        // Still to be done, if the look right after it fails.
        let (mut cleared, mut forced) = (false, false);
        let mut looks = Looks::default();
        let mut support = ReplySupport::default();
        loop {
            // The change event only works for packaged apps, so look every now and then. Every notification
            // there is costs several calls into another process, so ask first whether anything was written.
            match rx.recv_timeout(Duration::from_millis(if denied { 2000 } else { 300 })) {
                Ok(Cmd::Transfer(stamp)) => {
                    let id = stamp.2;
                    let Some(note) = last.iter().find(|n| n.arrival() == stamp) else { continue };
                    if denied || id == 0 || gone.contains(&id) || moved.len() >= 256 || moved.iter().any(|n| n.id == id)
                        || !allowed(l.GetAccessStatus()) || transferable(note).is_none() {
                        continue;
                    }
                    if l.RemoveNotification(id).is_ok() {
                        moved.push(note.clone());
                        looks.again();
                    }
                }
                Ok(Cmd::Remove(id)) => {
                    if !moved.iter().any(|n| n.id == id) || looked.contains(&id) {
                        let _ = l.RemoveNotification(id);
                    }
                    moved.retain(|n| n.id != id);
                    gone.insert(id);
                    forced = true;
                    looks.again();
                }
                Ok(Cmd::Clear) => {
                    let _ = l.ClearNotifications();
                    moved.clear();
                    (cleared, forced) = (true, true);
                    looks.again();
                }
                Ok(Cmd::Look) => looks.again(),
                Err(RecvTimeoutError::Timeout) => {}
                Err(_) => break,
            }
            // Before the look: what is written during it counts for the next one.
            if !denied && !looks.due(stamp()) {
                continue;
            }
            if !allowed(l.GetAccessStatus()) {
                if !denied {
                    denied = true;
                    support.0.clear();
                    moved.clear();
                    last.clear();
                    seen = None;
                    post(Event::Denied);
                }
                looks.again();
                continue;
            }
            let Ok(list) = l.GetNotificationsAsync(NotificationKinds::Toast).and_then(|a| a.join()) else {
                looks.again();
                continue;
            };
            let ids: Vec<u32> = (&list).into_iter().filter_map(|n| n.Id().ok()).collect();
            still_gone(&mut gone, &ids, cleared);
            cleared = false;
            if !forced && seen.is_some() && ids.is_empty() && looked.is_empty() {
                continue;
            }
            let mut now = match read(&ids, &last, &mut support) {
                Some(v) => v,
                None if late < 5 => {
                    late += 1;
                    looks.again();
                    continue;
                }
                None => list.into_iter().filter_map(|n| ask(&n).ok()).collect(),
            };
            // One that is not written down yet is there the next time. If it never is, that is that.
            late = if now.len() < ids.len() && late < 5 { late + 1 } else { 0 };
            looked = if late == 0 {
                ids
            } else {
                looks.again();
                vec![]
            };
            forced = false;
            now.retain(|n| !n.title.is_empty() || !n.body.is_empty());
            merge_transferred(&mut now, &mut moved);
            // Leave out the ones the user got rid of, so a closed panel stays cleared.
            now.retain(|n| !gone.contains(&n.id));
            now.sort_by_key(|n| std::cmp::Reverse(n.arrival()));
            let ids: HashSet<u32> = now.iter().map(|n| n.id).collect();
            // What was there before we started is not news.
            // A messenger may replace a toast in place, keeping the same ID.
            // Ignore edits to progress text but detect a new arrival or sender.
            let new = seen.as_ref().map_or(vec![], |s| now.iter().filter(|n| !s.contains(&n.id) ||
                last.iter().any(|old| old.id == n.id && (old.arrival() != n.arrival() || old.aumid != n.aumid))).map(|n| n.id).collect());
            seen = Some(ids);
            if now != last || denied {
                denied = false;
                last = now.clone();
                post(Event::All(now, new));
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_restoration_only_reverts_smooth_changes() {
        use BannerEdit::*;
        assert_eq!(banner_edit(false, None, Some(0)), Keep);
        assert_eq!(banner_edit(false, None, Some(1)), Hide(1));
        assert_eq!(banner_edit(false, None, None), Hide(2));
        assert_eq!(banner_edit(false, Some(1), Some(0)), Keep);
        assert_eq!(banner_edit(false, Some(2), Some(1)), Keep);
        assert_eq!(banner_edit(true, None, Some(0)), Keep);
        assert_eq!(banner_edit(true, Some(1), Some(0)), Restore);
        assert_eq!(banner_edit(true, Some(2), Some(0)), Inherit);
        assert_eq!(banner_edit(true, Some(1), None), Forget);
        assert_eq!(banner_edit(true, Some(2), Some(1)), Forget);
        assert_eq!(banner_edit(true, Some(5), Some(0)), Invalid);
    }

    #[test]
    fn only_simple_notifications_can_move() {
        assert!(simple_toast("<toast><visual/></toast>"));
        assert!(simple_toast(r#"<toast activationType="protocol" launch="https://example.org"><visual/></toast>"#));
        for xml in ["<toast><actions/></toast>", "<toast><progress/></toast>", "<toast scenario='alarm'/>", "<toast launch='custom'/>", ""] {
            assert!(!simple_toast(xml));
        }
    }

    #[test]
    fn moved_notifications_survive_refresh_until_dismissal_or_id_reuse() {
        let one = Note { id: 1, fraction: 0, app: "App".into(), aumid: "id".into(), title: "Text".into(), body: "".into(), at: 1, face: None, reply:None, link: None };
        let mut moved = vec![one.clone()];
        let mut inbox = vec![one.clone()];
        merge_transferred(&mut inbox, &mut moved);
        assert_eq!(inbox.len(), 1);
        inbox.clear();
        merge_transferred(&mut inbox, &mut moved);
        assert_eq!(inbox, vec![one]);
        inbox[0].at = 2;
        merge_transferred(&mut inbox, &mut moved);
        assert!(moved.is_empty());
        assert_eq!(inbox.len(), 1);
    }

    #[test]
    fn cleared_notifications_stay_gone_until_windows_drops_them() {
        let mut gone = HashSet::new();
        // The user clears while 1, 2 and 3 are listed: all are remembered.
        still_gone(&mut gone, &[1, 2, 3], true);
        assert_eq!(gone, HashSet::from([1, 2, 3]));
        // Windows keeps handing the same ones back: still left out, so the reopened panel is empty.
        still_gone(&mut gone, &[3, 2, 1], false);
        assert_eq!(gone, HashSet::from([1, 2, 3]));
        // Windows finally drops 2: forgotten, the other two stay out.
        still_gone(&mut gone, &[1, 3], false);
        assert_eq!(gone, HashSet::from([1, 3]));
        // A genuinely new notification is not held back.
        still_gone(&mut gone, &[1, 3, 4], false);
        assert!(!gone.contains(&4));
        // Once they all leave, nothing is remembered and an id may be reused.
        still_gone(&mut gone, &[], false);
        assert!(gone.is_empty());
    }

    #[test]
    fn one_removed_notification_does_not_come_back() {
        // The user dismissed 7 while 7 and 8 were listed.
        let mut gone = HashSet::from([7]);
        still_gone(&mut gone, &[7, 8], false);
        assert!(gone.contains(&7), "held back while Windows still lists it");
        still_gone(&mut gone, &[8], false);
        assert!(gone.is_empty(), "forgotten once Windows drops it");
    }
}
