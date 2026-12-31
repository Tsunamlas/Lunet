//! The active local Codex log must not wait for network-backed providers.
use super::{age, codex_home, other_limits, thread, Found, Link, Msg};
use lunet_core::config::Ai;
use lunet_core::usage::{self, Plan};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};


/// Only event types, call ids and timestamps are kept in memory. No text
/// or tool arguments from the conversation are shown or persisted.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    pub desktop_running: bool,
    pub today: i64,
    pub count: usize,
    pub waiting: usize,
    pub since: Option<i64>,
}
#[derive(Default)]
struct Run {
    last: i64,
    started: i64,
    waiting: Option<String>,
}
fn update_run(run: &mut Run, text: &str, now: i64) {
    for line in text.lines().filter(|s| s.len() <= 262144 && (s.contains("\"event_msg\"") || s.contains("function_call"))) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let p = &v["payload"];
        if v["type"] == "response_item" {
            if p["type"] == "function_call" && matches!(p["name"].as_str(), Some("request_user_input" | "request_user_input_async")) {
                run.waiting = p["call_id"].as_str().filter(|x| x.len() < 200).map(str::to_owned);
            } else if p["type"] == "function_call_output" && run.waiting.as_deref() == p["call_id"].as_str() {
                run.waiting = None;
            }
            continue
        }
        if v["type"]!="event_msg"{continue}
        match p["type"].as_str().unwrap_or("") {
            "task_started" | "turn_started" => {
                let t = usage::codex_activity(line).unwrap_or(now);
                // An overlapping tail may contain a previous start. Do not
                // restart the timer on each write.
                if t > run.last || run.started == 0 {
                    run.started = t;
                    run.waiting = None;
                }
            }
            "task_complete" | "turn_complete" | "turn_aborted" | "shutdown_complete" => {
                run.waiting = None;
                run.started = 0;
            }
            "user_message" => run.waiting = None,
            _ => {}
        }
    }
    if run.started <= 0 {
        run.started = now;
    }
    run.last = now;
}
#[test]
fn matching_answer_clears_wait_and_preserves_start() {
    let mut a = Run::default();
    update_run(
        &mut a,
        r#"{"type":"event_msg","timestamp":400,"payload":{"type":"task_started"}}
{"type":"response_item","payload":{"type":"function_call","name":"request_user_input","call_id":"x"}}"#,
        405,
    );
    assert_eq!(a.waiting.as_deref(), Some("x"));
    update_run(&mut a, r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"x"}}"#, 409);
    assert!(a.waiting.is_none());
    assert_eq!(a.started, 400);
}

pub enum Update {
    Sources(u64, Vec<Plan>, Found),
    Local(u64, Option<i64>, Option<Plan>),
    Finished(u64, i64),
    Activity(u64, Activity),
}

#[derive(Default)]
pub struct Reader {
    request: u64,
    epoch: u64,
    watch: Option<Sender<Poll>>,
    local: Option<Plan>,
    others: Vec<Plan>,
    found: Found,
    pub completed: Option<i64>,
    pub active: Activity,
}

enum Poll {
    Options(bool, bool),
    Now,
}

impl Reader {
    pub fn check_now(&self) {
        if let Some(tx) = &self.watch {
            let _ = tx.send(Poll::Now);
        }
    }

    pub fn pause(&self) {if let Some(tx)=&self.watch{let _=tx.send(Poll::Options(false,false));}}
    pub fn refresh(&mut self, link: &Link, cfg: &Ai, visible: bool) {
        self.request += 1;
        other_limits(link, cfg, self.request);
        if !cfg.codex {
            if self.watch.take().is_some() {
                self.epoch += 1;
                link.send(Msg::Limits(Update::Local(self.epoch, None, None)));
            }
            return;
        }
        if self.watch.as_ref().is_some_and(|tx| tx.send(Poll::Options(visible, cfg.codex_live)).is_ok()) {
            return;
        }
        self.epoch += 1;
        let (tx, rx) = channel();
        self.watch = Some(tx);
        let (link, epoch) = (link.clone(), self.epoch);
        let online = cfg.codex_live;
        thread("codex-limits", move || watch(link, epoch, visible, online, rx));
    }

    pub fn accept(&mut self, update: Update, enabled: bool) -> Option<(Vec<Plan>, Found)> {
        match update {
            Update::Sources(n, plans, mut found) if n == self.request => {
                found.codex_since = self.found.codex_since;
                self.others = plans;
                self.found = found;
            }
            Update::Local(epoch, since, plan) if epoch == self.epoch => {
                self.local = plan;
                self.found.codex_since = since;
            }
            Update::Activity(epoch, active) if enabled && epoch == self.epoch => self.active = active,
            Update::Finished(epoch, at) if enabled && epoch == self.epoch => {
                self.completed = Some(at);
            }
            _ => return None,
        }
        if !enabled {
            self.active = Activity::default();
            self.local = None;
            self.found.codex_since = None;
        }
        // Recombine with the current local reading, never one captured before a slow fetch.
        let mut all = self.others.clone();
        all.extend(self.local.clone());
        let mut all = usage::merge(all);
        let maker: Vec<_> = all.iter().map(|p| p.maker.clone()).collect();
        all.sort_by_key(|p| match p.id.as_str() {
            "claude" => 0,
            "codex" => 1,
            _ => 2 + maker.iter().position(|m| *m == p.maker).unwrap_or(0),
        });
        Some((all, self.found.clone()))
    }
}

// Resolve only the installed desktop package. Never run "codex" from a
// portable drive, the current working directory or a third party PATH shim.
fn packaged_cli() -> Option<PathBuf> {
    use windows::core::HSTRING;
    use windows::Management::Deployment::PackageManager;
    let packages = PackageManager::new().ok()?.FindPackagesByUserSecurityIdPackageFamilyName(
        &HSTRING::new(), &HSTRING::from("OpenAI.Codex_2p2nqsd0c76g0")).ok()?;
    for pkg in packages {
        if let Ok(root) = pkg.InstalledPath() {
            let exe = PathBuf::from(root.to_os_string()).join(r"app\resources\codex.exe");
            if exe.is_file() { return Some(exe); }
        }
    }
    None
}

// A short lived, read-only account request. Credentials stay in Codex. No
// thread creation, model request, MCP tools or session content are involved.
fn server_plan() -> Option<Plan> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows::Win32::System::Threading::{CREATE_NO_WINDOW, BELOW_NORMAL_PRIORITY_CLASS};
    let exe = packaged_cli()?;
    let mut child = Command::new(&exe).current_dir(exe.parent()?)
        .args(["app-server", "--listen", "stdio://"])
        .creation_flags((CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS).0)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut input = child.stdin.take()?;
    let output = child.stdout.take()?;
    let (tx, rx) = channel();
    thread("codex-account", move || {
        let init = serde_json::json!({"method":"initialize","id":1,"params":{"clientInfo":{
            "name":"lunet","title":lunet_core::APP,"version":env!("CARGO_PKG_VERSION")
        }}});
        if writeln!(input, "{init}").is_err() { return; }
        let mut requested = false;
        for line in BufReader::new(output.take(512 * 1024)).lines().map_while(Result::ok) {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
            match v["id"].as_u64() {
                Some(1) if !requested && v["result"].is_object() => {
                    requested = true;
                    if input.write_all(b"{\"method\":\"initialized\"}\n{\"method\":\"account/rateLimits/read\",\"id\":2}\n").is_err() { return; }
                }
                Some(2) if requested => {
                    let plan = usage::codex_server(&v["result"], lunet_platform::util::now());
                    let _ = tx.send(plan);
                    return;
                }
                Some(1) => return,
                _ => (),
            }
        }
    });
    let result = rx.recv_timeout(Duration::from_secs(9)).ok().flatten();
    // EOF normally exits the server cleanly. Reap a hung process as well.
    for _ in 0..12 {
        if child.try_wait().ok().flatten().is_some() { return result; }
        std::thread::sleep(Duration::from_millis(25));
    }
    let _ = child.kill();
    let _ = child.wait();
    result
}

#[test]
#[ignore = "requires a signed-in Codex desktop installation"]
fn installed_codex_reports_limits() {
    let p = server_plan().expect("Codex app-server did not return limits");
    assert_eq!(p.id, "codex");
    assert!(p.windows.iter().any(|w| w.length > 0));
}

#[derive(Default)]
struct Account {
    pending: Option<Receiver<Option<Plan>>>,
    requested: Option<Instant>,
    plan: Option<Plan>,
}

impl Account {
    fn update(&mut self, enabled: bool, now: i64, manual: bool, visible: bool, local: &Option<Plan>) -> Option<Plan> {
        if !enabled {
            *self = Self::default();
            return local.clone();
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => {
                    if result.is_some() { self.plan = result; }
                    self.pending = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.pending = None,
                Err(_) => (),
            }
        }
        let newest = self.plan.iter().chain(local).max_by_key(|p| p.seen).cloned();
        let stale = newest.as_ref().is_none_or(|p| now - p.seen >= 150 ||
            p.windows.iter().any(|w| w.resets_at > 0 && w.resets_at <= now));
        let cooldown = if manual { 10 } else { 150 };
        if self.pending.is_none() && (manual || (visible && stale)) && self.requested.is_none_or(|t| t.elapsed().as_secs() >= cooldown) {
            let (tx, rx) = channel();
            self.pending = Some(rx);
            self.requested = Some(Instant::now());
            thread("codex-refresh", move || { let _ = tx.send(server_plan()); });
        }
        newest
    }
}

fn watch(link: Link, epoch: u64, mut visible: bool, mut online: bool, rx: Receiver<Poll>) {
    let Some(home) = codex_home() else { return };
    let auth = home.join("auth.json");
    let root = home.join("sessions");
    let mut cache = Sessions::default();
    let mut account = Account::default();
    let mut manual = false;
    let mut active = Activity::default();
    let mut desktop_pid = None;
    let mut probe_at = Instant::now();
    let mut last: Option<(Option<i64>, Option<Plan>)> = None;
    loop {
        let since = age(&auth);
        if last.as_ref().is_none_or(|(old, _)| *old != since) {
            cache = Sessions::default();
            account = Account::default();
        }
        if manual { cache.indexed = Instant::now().checked_sub(Duration::from_secs(32)); }
        let done = cache.scan(&root, since);
        let current = (since, account.update(online && since.is_some(), lunet_platform::util::now(), manual, visible, &cache.latest));
        manual = false;
        if age(&auth) != since {
            last = None;
            continue;
        }
        if last.as_ref() != Some(&current) {
            link.send(Msg::Limits(Update::Local(epoch, since, current.1.clone())));
            last = Some(current);
        }
        let mut count = cache.active(lunet_platform::util::now());
        if visible && Instant::now() >= probe_at {
            desktop_pid = lunet_platform::util::desktop_codex_pid(desktop_pid);
            probe_at = Instant::now() + Duration::from_secs(if desktop_pid.is_some() { 1 } else { 10 });
        }
        count.desktop_running = desktop_pid.is_some();
        if count != active {
            active = count;
            link.send(Msg::Limits(Update::Activity(epoch, active.clone())));
        }
        if let Some(at) = done.filter(|_| visible) {
            link.send(Msg::Limits(Update::Finished(epoch, at)));
        }
        let wait = if account.pending.is_some() { 350 } else if visible { 1000 } else { 600_000 };
        match rx.recv_timeout(Duration::from_millis(wait)) {
            Ok(Poll::Options(v, o)) => { visible = v; online = o; }
            Ok(Poll::Now) => manual = true,
            Err(RecvTimeoutError::Timeout) => (),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

const HOT: usize = 8;

#[derive(Default)]
struct History {
    offset:u64,
    last:i64,
    start:Option<i64>,
    closed:Vec<(i64,i64)>,
}
impl History {
    fn read(&mut self,path:&Path,len:u64) {
        use std::io::BufRead;
        if self.offset>len {*self=Self::default();}
        if self.offset==len{return}
        let Ok(mut f)=std::fs::File::open(path) else{return};
        if self.offset==0 && desktop_session(&mut f)!=Some(true){return}
        if f.seek(SeekFrom::Start(self.offset)).is_err(){return}
        let mut reader=std::io::BufReader::new(f.take(len-self.offset));
        let mut buf=Vec::new();
        loop {
            buf.clear();
            let Ok(n)=reader.read_until(b'\n',&mut buf) else{break};
            if n==0 || buf.last()!=Some(&b'\n'){break}
            self.offset+=n as u64;
            if n>262144 {continue}
            let Ok(line)=std::str::from_utf8(&buf) else{continue};
            if !line.contains("event_msg"){continue}
            let Ok(v)=serde_json::from_str::<serde_json::Value>(line) else{continue};
            if v["type"]!="event_msg"{continue}
            let Some(t)=usage::moment(&v["timestamp"]) else{continue};
            match v["payload"]["type"].as_str().unwrap_or("") {
                "task_started"|"turn_started"=>{self.start.get_or_insert(t);}
                "task_complete"|"turn_complete"|"shutdown_complete"|"turn_aborted"=>{
                    if let Some(start)=self.start.take(){self.closed.push((start,t));}
                }
                _=>{}
            }
            self.last=t;
        }
    }
}
fn union_time(mut ranges:Vec<(i64,i64)>,start:i64,end:i64)->i64 {
    ranges.sort_unstable();
    let (mut cursor,mut seconds)=(start,0);
    for (a,b) in ranges {
        let stop=b.min(end);
        seconds+=(stop-a.max(cursor)).max(0);
        cursor=cursor.max(stop);
    }
    seconds
}
#[test]
fn daily_clock_clips_and_merges(){
    assert_eq!(union_time(vec![(90,120),(110,130),(160,220),(161,162)],100,200),70);
}
#[derive(Default)]
struct Sessions {
    indexed: Option<Instant>,
    files: HashMap<PathBuf, (u64, SystemTime)>,
    roots: HashMap<PathBuf, bool>,
    working: HashMap<PathBuf, Run>,
    history: HashMap<PathBuf,History>,
    latest: Option<Plan>,
    names: Option<Names>,
    rotate: usize,
}

// A directory notification watches for new sessions. It cannot replace
// checking a few active files because NTFS can defer write events until close.
struct Names(windows::Win32::Foundation::HANDLE);

impl Names {
    fn open(root: &Path) -> Option<Self> {
        use windows::Win32::Storage::FileSystem::*;
        let path = windows::core::HSTRING::from(root.as_os_str());
        let flags = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME;
        let handle = unsafe { FindFirstChangeNotificationW(&path, true, flags) }.ok()?;
        (!handle.is_invalid()).then_some(Self(handle))
    }

    fn changed(&self) -> bool {
        use windows::Win32::Foundation::WAIT_OBJECT_0;
        use windows::Win32::Storage::FileSystem::FindNextChangeNotification;
        use windows::Win32::System::Threading::WaitForSingleObject;
        unsafe {
            if WaitForSingleObject(self.0, 0) != WAIT_OBJECT_0 {
                return false;
            }
            let _ = FindNextChangeNotification(self.0);
            true
        }
    }
}

impl Drop for Names {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Storage::FileSystem::FindCloseChangeNotification(self.0);
        }
    }
}

fn subdirs(root: PathBuf) -> std::vec::IntoIter<PathBuf> {
    let mut dirs: Vec<_> = std::fs::read_dir(root).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
    dirs.sort_unstable_by(|a, b| b.cmp(a));
    dirs.into_iter()
}

impl Sessions {
    // On an abnormal process exit there may be no terminal event. Never
    // keep a spinner forever. A new event revives an inactive long-running job.
    fn active(&self, now: i64) -> Activity {
        let mut a = Activity::default();
        let midnight=now-lunet_platform::util::to_local(now).rem_euclid(86400);
        let mut intervals=Vec::new();
        for h in self.history.values(){
            intervals.extend(h.closed.iter().copied());
            if let Some(start)=h.start{
                intervals.push((start,if now-h.last<=180 {now}else{h.last}));
            }
        }
        a.today=union_time(intervals,midnight,now);
        for run in self.working.values().filter(|r| r.last > 0 && (now - if r.waiting.is_some() { 3600 } else { 180 }..=now + 1).contains(&r.last)) {
            a.count += 1;
            a.waiting += usize::from(run.waiting.is_some());
            a.since = Some(a.since.map_or(run.started, |t| t.min(run.started)));
        }
        a
    }

    fn scan(&mut self, root: &Path, since: Option<i64>) -> Option<i64> {
        let live = self.indexed.is_some();
        let named = self.names.as_ref().is_some_and(Names::changed);
        let timed = self.indexed.is_none_or(|t| t.elapsed().as_secs() >= if self.names.is_some() { 30 } else { 3 });
        if !timed && !named && self.files.iter().all(|(path, old)| std::fs::metadata(path).is_ok_and(|m| m.len() == old.0 && m.modified().ok() == Some(old.1))) {
            return None;
        }
        let mut candidates = Vec::new();
        if named || timed {
            if self.names.is_none() {
                self.names = Names::open(root);
            }
            // Walk the newest dates lazily. At startup never enumerate the archive.
            // Rotate a small batch of older dates for long-resumed sessions.
            let mut days = subdirs(root.to_owned()).flat_map(subdirs).flat_map(subdirs);
            let mut recent: Vec<_> = days.by_ref().take(4).collect();
            if live && timed {
                let extra = days.skip(self.rotate).take(8);
                let before = recent.len();
                recent.extend(extra);
                self.rotate = if recent.len() == before + 8 { self.rotate + 8 } else { 0 };
            }
            let mut found = Vec::new();
            for day in recent {
                for entry in std::fs::read_dir(day).into_iter().flatten().flatten() {
                    let path = entry.path();
                    if path.extension().is_none_or(|e| e != "jsonl") {
                        continue;
                    }
                    // Cached directory metadata ranks candidates only. Never use its
                    // potentially stale size to read an open writer's newest events.
                    if let Ok(at) = entry.metadata().and_then(|m| m.modified()) {
                        found.push((at, path));
                    }
                }
            }
            found.sort_unstable_by_key(|e| std::cmp::Reverse(e.0));
            candidates.extend(found.into_iter().take(HOT * 4).map(|e| e.1));
            self.indexed = Some(Instant::now());
        }
        for path in self.files.keys() {
            if !candidates.contains(path) {
                candidates.push(path.clone());
            }
        }
        let mut changed = vec![];
        let mut ranked = Vec::new();
        for path in candidates {
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let Ok(at) = meta.modified() else { continue };
            let stamp = (meta.len(), at);
            let old = self.files.get(&path).copied();
            let growing = old.is_some_and(|(n, _)| n < meta.len());
            if old != Some(stamp) {
                let prior = old.map_or(0, |(n, _)| n);
                changed.push((at, path.clone(), meta.len(), prior));
            }
            if old!=Some(stamp) && at.elapsed().is_ok_and(|t|t.as_secs()<90000) {
                self.history.entry(path.clone()).or_default().read(&path,meta.len());
            }
            ranked.push((growing, at, path, stamp));
        }
        if changed.is_empty() && ranked.len() == self.files.len() {
            return None;
        }
        ranked.sort_unstable_by_key(|v| std::cmp::Reverse((v.0, v.1)));
        self.files = ranked.into_iter().take(HOT).map(|(_, _, path, stamp)| (path, stamp)).collect();
        let cutoff=lunet_platform::util::now()-90000;
        self.history.retain(|p,h| h.last>=cutoff || self.files.contains_key(p));
        self.working.retain(|k, _| self.files.contains_key(k));
        self.roots.retain(|k, _| self.files.contains_key(k));
        changed.retain(|(_, path, _, _)| self.files.contains_key(path));
        changed.sort_unstable_by_key(|x| std::cmp::Reverse(x.0));
        let files: Vec<_> = changed
            .into_iter()
            .enumerate()
            .map(|(i, (at, path, len, prior))| {
                let sec = at.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
                (sec, (path, len, prior, i < 2))
            })
            .collect();
        let done = std::cell::Cell::new(None);
        let fresh = usage::newest_codex(&files, since, |(path, len, prior, deep)| {
            let mut f = std::fs::File::open(path).ok()?;
            let mut bytes = vec![];
            // Keep overlap for a JSON record split between two writes.
            let start = if *prior > 0 && prior < len { prior.saturating_sub(4096).max(len.saturating_sub(256 << 10)) } else { len.saturating_sub(32 << 10) };
            f.seek(SeekFrom::Start(start)).ok()?;
            f.by_ref().take(*len - start).read_to_end(&mut bytes).ok()?;
            if len < prior { self.roots.remove(path); }
            // An empty or partially flushed header must not classify the session
            // as a subagent for its entire lifetime.
            let root = self.roots.get(path).copied().or_else(|| {
                let root = desktop_session(&mut f)?;
                self.roots.insert(path.clone(), root);
                Some(root)
            }).unwrap_or(false);
            if root {
                let text = String::from_utf8_lossy(&bytes);
                if let Some(at) = usage::codex_activity(&text).or_else(|| self.working.get(path).map(|r| r.last)) {
                    if at == 0 || since.is_some_and(|t| at < t) {
                        self.working.remove(path);
                    } else {
                        update_run(self.working.entry(path.clone()).or_default(), &text, at);
                    }
                }
            }
            // At startup the existing end of every file is history. Later, only
            // events whose final byte was appended during this run can signal.
            if root && live && len > prior {
                let before = prior.saturating_sub(start) as usize;
                let now = lunet_platform::util::now();
                if let Some(at) = completion(&bytes, before, now).filter(|at| since.is_none_or(|t| *at > t)) {
                    done.set(done.get().max(Some(at)));
                }
            }
            if *deep && start > 0 && *prior == 0 && usage::codex(&String::from_utf8_lossy(&bytes), 0).is_none() {
                bytes.clear();
                f.seek(SeekFrom::Start(len.saturating_sub(512 << 10))).ok()?;
                f.take(512 << 10).read_to_end(&mut bytes).ok()?;
            }
            Some(bytes)
        });
        // Long tool output and partially written JSON must not clear or regress the last value.
        if let Some(p) = fresh.filter(|p| self.latest.as_ref().is_none_or(|old| old.seen <= p.seen)) {
            self.latest = Some(p);
        }
        done.get()
    }
}

// Read each header once while the session stays active. A subagent has its own
// task_complete in a separate log, with an object-valued source.subagent.
fn desktop_session(file: &mut std::fs::File) -> Option<bool> {
    use std::io::{BufRead, BufReader};
    file.rewind().ok()?;
    let mut line = Vec::new();
    let cap = 256 << 10;
    BufReader::new(file.take(cap)).read_until(b'\n', &mut line).ok()?;
    if line.last() != Some(&b'\n') && line.len() < cap as usize { return None; }
    Some(desktop_header(&line))
}

fn desktop_header(line: &[u8]) -> bool {
    let Ok(meta) = serde_json::from_slice::<serde_json::Value>(line) else { return false };
    let p = &meta["payload"];
    meta["type"] == "session_meta"
        && p["source"] == "vscode"
        && matches!(p["originator"].as_str(), Some("Codex Desktop" | "Codex" | "codex_desktop" | "codex_app" | "Codex App"))
        && p["agent_role"].is_null()
        && p["agent_nickname"].is_null()
}

fn completion(tail: &[u8], before: usize, now: i64) -> Option<i64> {
    let mut end = tail.len();
    for line in tail.rsplit(|b| *b == b'\n') {
        if end <= before {
            break;
        }
        end = end.saturating_sub(line.len() + 1);
        let Ok(s) = std::str::from_utf8(line) else { continue };
        if !s.contains("task_complete") && !s.contains("task_started") && !s.contains("turn_aborted") {
            continue;
        }
        let Ok(event) = serde_json::from_str::<serde_json::Value>(s) else { continue };
        if event["type"] != "event_msg" {
            continue;
        }
        let p = &event["payload"];
        match p["type"].as_str() {
            Some("task_started" | "turn_aborted") => return None,
            Some("task_complete") => {
                if !p["turn_id"].is_string() || (!p["root_turn_id"].is_null() && p["root_turn_id"] != p["turn_id"]) {
                    return None;
                }
                let at = p["completed_at"].as_i64()?;
                return (at <= now + 1 && at >= now - 12).then_some(at);
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_header_is_retried_and_recognized_on_the_next_write() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("lunet-session-header-{}.jsonl", std::process::id()));
        let mut f = std::fs::File::options().read(true).write(true).create_new(true).open(&path).unwrap();
        f.write_all(br#"{"type":"session_meta","pay"#).unwrap();
        let partial = desktop_session(&mut f);
        writeln!(f, r#"load":{{"source":"vscode","originator":"Codex Desktop"}}}}"#).unwrap();
        let complete = desktop_session(&mut f);
        drop(f);
        std::fs::remove_file(path).unwrap();
        assert_eq!(partial, None);
        assert_eq!(complete, Some(true));
    }

    #[test]
    fn only_new_root_completions_can_signal() {
        assert!(desktop_header(br#"{"type":"session_meta","payload":{"source":"vscode","originator":"Codex Desktop"}}"#));
        assert!(!desktop_header(br#"{"type":"session_meta","payload":{"source":{"subagent":"worker"},"originator":"Codex Desktop"}}"#));
        let event = r#"{"type":"event_msg","payload":{"type":"task_complete","turn_id":"root","root_turn_id":"root","completed_at":100}}"#;
        assert_eq!(completion(event.as_bytes(), 0, 101), Some(100));
        assert_eq!(completion(event.as_bytes(), event.len(), 101), None);
        assert_eq!(completion(event.as_bytes(), 0, 130), None);
        assert_eq!(completion(event.replacen("root", "child", 1).as_bytes(), 0, 101), None);
        let next = format!("{}\n{}", event, r#"{"type":"event_msg","payload":{"type":"task_started"}}"#);
        assert_eq!(completion(next.as_bytes(), 0, 101), None);
    }

    #[test]
    fn slow_sources_cannot_undo_a_live_reading() {
        let mut r = Reader::default();
        let plan = |seen| Plan { id: "codex".into(), seen, ..Default::default() };
        r.accept(Update::Local(0, Some(100), Some(plan(130))), true).unwrap();
        let (all, found) = r.accept(Update::Sources(0, vec![plan(120)], Found::default()), true).unwrap();
        assert_eq!(all, [plan(130)]);
        assert_eq!(found.codex_since, Some(100));
        assert!(r.accept(Update::Sources(1, vec![], Found::default()), true).is_none());
        assert!(r.accept(Update::Local(1, None, None), true).is_none());
        r.accept(Update::Sources(0, vec![], Found::default()), true).unwrap();
        assert!(r.accept(Update::Local(0, Some(140), None), true).unwrap().0.is_empty());
        assert!(r.accept(Update::Local(0, Some(150), Some(plan(160))), false).unwrap().0.is_empty());
    }

    #[test]
    fn startup_and_idle_keep_a_bounded_working_set() {
        let root = std::env::temp_dir().join(format!("lunet-bounded-{}-{}", std::process::id(), lunet_platform::util::now()));
        std::fs::create_dir(&root).unwrap();
        let month = root.join("2025/04");
        for d in 1..=7 {
            let day = month.join(format!("{d:02}"));
            std::fs::create_dir_all(&day).unwrap();
            for n in 0..3 {
                let data = if d == 1 {
                    r#"{"timestamp":999,"payload":{"rate_limits":{"primary":{"used_percent":1}}}}"#
                } else {
                    r#"{"timestamp":200,"payload":{"rate_limits":{"primary":{"used_percent":1}}}}"#
                };
                std::fs::write(day.join(format!("{n}.jsonl")), data).unwrap();
            }
        }
        let mut cache = Sessions::default();
        assert!(cache.scan(&root, None).is_none());
        assert_eq!(cache.files.len(), HOT);
        assert_eq!(cache.latest.as_ref().unwrap().seen, 200);
        let before = cache.indexed;
        assert!(cache.scan(&root, None).is_none());
        assert_eq!(cache.indexed, before);
        drop(cache);
        for d in 1..=7 {
            let day = month.join(format!("{d:02}"));
            for n in 0..3 {
                std::fs::remove_file(day.join(format!("{n}.jsonl"))).unwrap();
            }
            std::fs::remove_dir(day).unwrap();
        }
        std::fs::remove_dir(&month).unwrap();
        std::fs::remove_dir(root.join("2025")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn appended_limits_update_without_waiting_for_file_close() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("lunet-quota-test-{}-{}", std::process::id(), lunet_platform::util::now()));
        std::fs::create_dir(&root).unwrap();
        let dir = root.join("2025/04/09");
        std::fs::create_dir_all(&dir).unwrap();
        let mut file = std::fs::File::create(dir.join("sample.jsonl")).unwrap();
        let mut cache = Sessions::default();
        for seen in [120, 135, 110] {
            writeln!(file, r#"{{"timestamp":{seen},"payload":{{"rate_limits":{{"primary":{{"used_percent":40}}}}}}}}"#).unwrap();
            file.flush().unwrap();
            cache.scan(&root, Some(115));
            assert_eq!(cache.latest.as_ref().unwrap().seen, if seen == 120 { 120 } else { 135 });
        }
        drop(file);
        drop(cache);
        std::fs::remove_file(dir.join("sample.jsonl")).unwrap();
        std::fs::remove_dir(&dir).unwrap();
        std::fs::remove_dir(root.join("2025/04")).unwrap();
        std::fs::remove_dir(root.join("2025")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
