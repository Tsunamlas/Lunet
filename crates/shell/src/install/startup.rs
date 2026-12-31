//! Autostart is an explicit choice for one interactive Windows account.
//! The ordinary Run entry and the zero-delay sign-in entry are alternatives.
use lunet_core::i18n::tr;
use super::{exe, wrong, Done, APPROVED, RUN};
use lunet_core::APP;
use lunet_platform::util;
use std::path::{Path, PathBuf};
use windows::core::{Interface, BSTR, PWSTR, Result};
use windows::Win32::Foundation::{CloseHandle, LocalFree, ERROR_FILE_NOT_FOUND, HANDLE, HLOCAL, VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::Security::{Authorization::ConvertSidToStringSidW, GetTokenInformation, TokenUser, SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::HKEY_CURRENT_USER as CU;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::Variant::VARIANT;

const SOURCE: &str = "Lunet";
const ARG: &str = "--logon";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Startup {
    #[default]
    Off,
    Normal,
    Immediate,
}

impl Startup {
    pub fn enabled(self) -> bool { self != Self::Off }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off),
            "normal" => Some(Self::Normal),
            "immediate" => Some(Self::Immediate),
            _ => None,
        }
    }
}

// Resolve the process owner, including an account with a non-ASCII or renamed display name.
fn sid() -> Result<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let mut storage = [0usize; (size_of::<TOKEN_USER>() + SECURITY_MAX_SID_SIZE as usize).div_ceil(size_of::<usize>())];
        let mut size = 0;
        let query = GetTokenInformation(token, TokenUser, Some(storage.as_mut_ptr().cast()), size_of_val(&storage) as u32, &mut size);
        let _ = CloseHandle(token);
        query?;
        let user = &*storage.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text)?;
        let value = text.to_string();
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        value.map_err(wrong)
    }
}

fn same(a: &Path, b: &Path) -> bool {
    !a.as_os_str().is_empty() && a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

fn normal_path() -> Option<PathBuf> {
    let line = util::reg_text(CU, RUN, APP)?;
    Some(PathBuf::from(line.trim().trim_matches('"')))
}

fn normal_for(path: &Path) -> bool {
    normal_path().is_some_and(|p| same(&p, path))
}

fn normal_enabled(path: &Path) -> bool {
    normal_for(path) && !util::reg_bytes(CU, APPROVED, APP).is_some_and(|b| b.first().is_some_and(|b| b & 1 != 0))
}

fn remove_normal(path: &Path) -> Done {
    if normal_for(path) {
        util::reg_delete(CU, RUN, APP);
        if normal_for(path) { return Err(wrong(tr("Could not remove the old Lunet startup entry."))); }
        util::reg_delete(CU, APPROVED, APP);
    }
    Ok(())
}

struct Entry {
    path: PathBuf,
    enabled: bool,
}

struct Account {
    id: String,
    name: BSTR,
    root: ITaskFolder,
    service: ITaskService,
}

impl Account {
    fn connect() -> Result<Self> {
        let id = sid()?;
        let name = BSTR::from(format!("{APP} - Sign in - {id}").as_str());
        unsafe {
            let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let empty = VARIANT::default();
            service.Connect(&empty, &empty, &empty, &empty)?;
            let root = service.GetFolder(&BSTR::from("\\"))?;
            Ok(Self { id, name, root, service })
        }
    }

    // An identically named entry owned by other software must never be repurposed.
    fn read(&self) -> Result<Option<Entry>> {
        unsafe {
            let task = match self.root.GetTask(&self.name) {
                Ok(t) => t,
                Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(None),
                Err(e) => return Err(e),
            };
            let def = task.Definition()?;
            let mut source = BSTR::default();
            def.RegistrationInfo()?.Source(&mut source)?;
            let actions = def.Actions()?;
            let mut count = 0;
            actions.Count(&mut count)?;
            if source != SOURCE || count != 1 {
                return Err(wrong(tr("The startup entry name is already in use.")));
            }
            let action: IExecAction = actions.get_Item(1)?.cast()?;
            let (mut path, mut args) = (BSTR::default(), BSTR::default());
            action.Path(&mut path)?;
            action.Arguments(&mut args)?;
            if args != ARG {
                return Err(wrong(tr("Unknown command in the Lunet startup entry.")));
            }
            Ok(Some(Entry { path: PathBuf::from(path.to_string()), enabled: task.Enabled()?.as_bool() }))
        }
    }

    fn register(&self, path: &Path, replace: bool) -> Done {
        let directory = path.parent().ok_or_else(|| wrong(tr("Unknown Lunet folder.")))?;
        unsafe {
            let id = BSTR::from(self.id.as_str());
            let def = self.service.NewTask(0)?;
            let info = def.RegistrationInfo()?;
            info.SetSource(&BSTR::from(SOURCE))?;
            info.SetAuthor(&BSTR::from(lunet_core::APP))?;
            info.SetDescription(&BSTR::from(tr("Starts Lunet immediately at sign-in. Turn it off in General settings.")))?;
            let user = def.Principal()?;
            user.SetUserId(&id)?;
            user.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
            user.SetRunLevel(TASK_RUNLEVEL_LUA)?;
            let trigger: ILogonTrigger = def.Triggers()?.Create(TASK_TRIGGER_LOGON)?.cast()?;
            trigger.SetUserId(&id)?;
            trigger.SetDelay(&BSTR::from("PT0S"))?;
            let policy = def.Settings()?;
            policy.SetEnabled(VARIANT_TRUE)?;
            policy.SetHidden(VARIANT_FALSE)?;
            policy.SetRunOnlyIfIdle(VARIANT_FALSE)?;
            policy.SetRunOnlyIfNetworkAvailable(VARIANT_FALSE)?;
            policy.SetDisallowStartIfOnBatteries(VARIANT_FALSE)?;
            policy.SetStopIfGoingOnBatteries(VARIANT_FALSE)?;
            policy.SetExecutionTimeLimit(&BSTR::from("PT0S"))?;
            policy.SetMultipleInstances(TASK_INSTANCES_IGNORE_NEW)?;
            policy.SetAllowDemandStart(VARIANT_TRUE)?;
            policy.SetAllowHardTerminate(VARIANT_FALSE)?;
            // Normal priority, including for the foreground rendering thread.
            policy.SetPriority(6)?;
            let action: IExecAction = def.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
            action.SetPath(&BSTR::from(path.to_string_lossy().as_ref()))?;
            action.SetWorkingDirectory(&BSTR::from(directory.to_string_lossy().as_ref()))?;
            action.SetArguments(&BSTR::from(ARG))?;
            let empty = VARIANT::default();
            let flags = if replace { TASK_UPDATE } else { TASK_CREATE };
            self.root.RegisterTaskDefinition(&self.name, &def, flags.0, &VARIANT::from(self.id.as_str()), &empty, TASK_LOGON_INTERACTIVE_TOKEN, &empty)?;
        }
        if !self.read()?.is_some_and(|e| e.enabled && same(&e.path, path)) {
            return Err(wrong(tr("Windows did not confirm immediate startup.")));
        }
        Ok(())
    }

    fn remove(&self) -> Done {
        unsafe { self.root.DeleteTask(&self.name, 0) }
    }
}

fn classify(normal: bool, early: Option<&Entry>, path: &Path) -> Startup {
    if early.is_some_and(|e| e.enabled && same(&e.path, path)) { Startup::Immediate }
    else if normal { Startup::Normal }
    else { Startup::Off }
}

pub fn current() -> Startup {
    let path = exe();
    let entry = Account::connect().and_then(|a| a.read()).ok().flatten();
    classify(normal_enabled(&path), entry.as_ref(), &path)
}

pub fn change(mode: Startup) -> Done { set_for(mode, &exe()) }

fn set_for(mode: Startup, path: &Path) -> Done {
    let account = Account::connect()?;
    let early = account.read()?;
    let own = early.as_ref().is_some_and(|e| same(&e.path, path));
    if mode == Startup::Off {
        if own { account.remove()?; }
        return remove_normal(path);
    }
    if early.as_ref().is_some_and(|e| e.enabled && !same(&e.path, path))
        || normal_path().is_some_and(|p| !same(&p, path) && p.exists())
    {
        return Err(wrong(tr("First turn off startup in the other copy of Lunet.")));
    }
    match mode {
        Startup::Immediate => {
            // Keep the original path active until the scheduler confirms the new one.
            account.register(path, early.is_some())?;
            if let Err(e) = remove_normal(path) {
                let _ = account.remove();
                return Err(e);
            }
        }
        Startup::Normal => {
            util::reg_set_text(CU, RUN, APP, &format!("\"{}\"", path.display()))?;
            util::reg_delete(CU, APPROVED, APP);
            if !normal_enabled(path) { return Err(wrong(tr("Windows did not confirm automatic startup."))); }
            if own {
                if let Err(e) = account.remove() {
                    let _ = remove_normal(path);
                    return Err(e);
                }
            }
        }
        Startup::Off => unreachable!(),
    }
    Ok(())
}

pub fn relocate(from: &Path, to: &Path) -> Done {
    if normal_for(from) {
        return util::reg_set_text(CU, RUN, APP, &format!("\"{}\"", to.display()));
    }
    if let Ok(account) = Account::connect() {
        if account.read()?.is_some_and(|e| e.enabled && same(&e.path, from)) {
            account.register(to, true)?;
        }
    }
    Ok(())
}

pub fn uninstall(path: &Path) -> Done { set_for(Startup::Off, path) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_is_for_this_copy_and_respects_a_disabled_entry() {
        let p = Path::new(r"D:\Моя папка\Lunet.exe");
        let mut item = Entry { path: PathBuf::from(r"D:\Моя папка\lunet.exe"), enabled: true };
        assert_eq!(classify(false, Some(&item), p), Startup::Immediate);
        assert_eq!(classify(false, Some(&item), Path::new(r"C:\Lunet.exe")), Startup::Off);
        item.enabled = false;
        assert_eq!(classify(false, Some(&item), p), Startup::Off);
        assert_eq!(classify(true, Some(&item), p), Startup::Normal);
        assert_eq!(classify(true, None, p), Startup::Normal);
    }

    #[test]
    fn command_requires_an_explicit_mode() {
        assert_eq!(Startup::parse(""), None);
        assert_eq!(Startup::parse("status"), None);
        assert_eq!(Startup::parse("immediate"), Some(Startup::Immediate));
        assert_eq!(Startup::parse("normal"), Some(Startup::Normal));
        assert_eq!(Startup::parse("off"), Some(Startup::Off));
    }
}
