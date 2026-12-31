//! Resolve the process behind a taskbar window only on explicit End task.
use super::{app_pid, hwnd, is_shell, Win};
use std::collections::HashMap;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;

#[derive(Debug, PartialEq, Eq)]
struct Identity {
    pid: u32,
    path: String,
    created: u64,
}

fn identity(pid: u32, handle: HANDLE) -> Option<Identity> {
    let (mut born, mut exit, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    let (mut name, mut n) = ([0u16; 1024], 1024u32);
    unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut n).ok()?;
        GetProcessTimes(handle, &mut born, &mut exit, &mut kernel, &mut user).ok()?;
    }
    let path = String::from_utf16(&name[..n as usize]).ok()?.to_ascii_lowercase();
    let created = (u64::from(born.dwHighDateTime) << 32) | u64::from(born.dwLowDateTime);
    Some(Identity { pid, path, created })
}

fn lookup(pid: u32) -> Option<Identity> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let info = identity(pid, handle);
        let _ = CloseHandle(handle);
        info
    }
}

fn parents() -> HashMap<u32, u32> {
    let mut ids = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return ids };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut e).is_ok();
        while more {
            ids.insert(e.th32ProcessID, e.th32ParentProcessID);
            more = Process32NextW(snapshot, &mut e).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    ids
}

// Steam owns the client, but its UI lives in a helper that Steam recreates
// on exit. Only follow that exact helper chain inside the same installation.
fn target(mut current: Identity, mut parent: impl FnMut(u32) -> Option<Identity>) -> Option<Identity> {
    if !current.path.ends_with(r"\steamwebhelper.exe") {
        return Some(current);
    }
    let (root, _) = current.path.rsplit_once(r"\bin\")?;
    if current.path.contains(r"\steamapps\") { return None; }
    let client = format!(r"{root}\steam.exe");
    for _ in 0..8 {
        let next = parent(current.pid)?;
        if next.created > current.created || next.pid == current.pid { return None; }
        if next.path == client { return Some(next); }
        if next.path != current.path { return None; }
        current = next;
    }
    None
}

fn resolve(current: Identity, tree: &mut Option<HashMap<u32, u32>>) -> Option<Identity> {
    target(current, |pid| lookup(*tree.get_or_insert_with(parents).get(&pid)?))
}

fn terminate(expected: &Identity) -> bool {
    if is_shell(expected.pid) || expected.pid == std::process::id() { return false; }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, false, expected.pid) else { return false };
        // Recheck the creation time and path on the very handle we will use.
        let ok = identity(expected.pid, handle).as_ref() == Some(expected) && TerminateProcess(handle, 1).is_ok();
        let _ = CloseHandle(handle);
        ok
    }
}

pub fn end_task(pid: u32) -> bool {
    lookup(pid).and_then(|i| resolve(i, &mut None)).is_some_and(|i| terminate(&i))
}

pub fn end_window_tasks<'a>(windows: impl Iterator<Item = &'a Win>) -> bool {
    let mut tree = None;
    let mut targets = HashMap::new();
    for w in windows {
        let Some(i) = lookup(w.pid) else { continue };
        if app_pid(hwnd(w.hwnd)) != w.pid || !i.path.eq_ignore_ascii_case(&w.exe) { continue; }
        let Some(root) = resolve(i, &mut tree) else { return false };
        targets.insert(root.pid, root);
    }
    !targets.is_empty() && targets.values().filter(|i| !terminate(i)).count() == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELPER: &str = r"c:\steam\bin\cef\cef.win64\steamwebhelper.exe";
    fn process(pid: u32, path: &str) -> Identity {
        Identity { pid, path: path.into(), created: u64::from(pid) }
    }

    #[test]
    fn end_task_follows_only_the_original_steam_client() {
        let app = process(1, r"c:\steam\steam.exe");
        let actual = target(process(3, HELPER), |pid| match pid {
            3 => Some(process(2, HELPER)),
            2 => Some(process(1, r"c:\steam\steam.exe")),
            _ => None,
        });
        assert_eq!(actual, Some(app));
        for path in [r"c:\steam\steamapps\common\game\game.exe", r"c:\steam\steam.exe", r"c:\other\helper.exe"] {
            assert_eq!(target(process(2, path), |_| panic!("unrelated task")), Some(process(2, path)));
        }
        assert!(target(process(3, HELPER), |_| None).is_none());
        assert!(target(process(3, HELPER), |_| Some(process(1, r"d:\steam\steam.exe"))).is_none());
        assert!(target(process(3, HELPER), |_| Some(process(4, r"c:\steam\steam.exe"))).is_none());
        assert!(target(process(3, HELPER), |_| Some(process(2, r"c:\other\helper.exe"))).is_none());
    }

    #[test]
    #[ignore = "requires a running Steam client, read-only"]
    fn resolves_running_steam_helper_without_terminating() {
        let tree = parents();
        let helper = tree.keys().filter_map(|&pid| lookup(pid)).find(|i| i.path.ends_with(r"\steamwebhelper.exe")).expect("running Steam UI");
        let pid = helper.pid;
        let client = resolve(helper, &mut Some(tree)).expect("verified client");
        assert_ne!(client.pid, pid);
        assert!(client.path.ends_with(r"\steam.exe"));
        eprintln!("Steam UI PID {pid} -> client PID {}", client.pid);
    }
}
