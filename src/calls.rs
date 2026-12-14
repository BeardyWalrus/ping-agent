//! Whether the PC is in a call, judged by which apps are using the microphone
//! right now, so the desk box can keep its drink reminder quiet (no chime,
//! just the robot's screen and lights) while you're in a meeting.
//!
//! Windows keeps a record of microphone use per app under
//! `...\CapabilityAccessManager\ConsentStore\microphone`, in the user's hive
//! and the machine's. Packaged apps (new Teams is `MSTeams_8wekyb3d8bbwe`)
//! have a subkey straight under `microphone`; desktop apps sit under
//! `microphone\NonPackaged`, one subkey per exe, named by its path with `#`
//! for `\`. Each has `LastUsedTimeStart` and `LastUsedTimeStop`: an app is
//! using the microphone now when Stop is 0 and Start isn't.
//!
//! This needs no sign-in, no Teams setting and no admin rights, and it covers
//! Teams, Zoom, Meet in a browser and the rest. Teams keeps the microphone
//! open while you're muted, so a muted call still counts. Only the app's name
//! leaves the PC; never a meeting title, a name or any audio.
//!
//! An app that crashes mid-call can leave Stop at 0. So a desktop app only
//! counts while a process with its exe name is running.

/// How often the microphone is looked at.
pub const CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// One app's record of microphone use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MicUse {
    /// The subkey's name: a package family name, or an exe path with `#`
    /// for `\`.
    pub key: String,
    /// True for a desktop app (under `NonPackaged`).
    pub desktop: bool,
    pub start: u64,
    pub stop: u64,
}

impl MicUse {
    /// Using the microphone now.
    pub fn active(&self) -> bool {
        self.stop == 0 && self.start != 0
    }

    /// The name to show and to match the ignore list against: the exe's file
    /// name for a desktop app (`ms-teams.exe`), the package name before its
    /// `_` for a packaged one (`MSTeams`).
    pub fn name(&self) -> String {
        if self.desktop {
            self.key
                .rsplit(['#', '\\', '/'])
                .next()
                .unwrap_or(&self.key)
                .to_string()
        } else {
            self.key.split('_').next().unwrap_or(&self.key).to_string()
        }
    }
}

/// True when `name` is on the ignore list. Case doesn't matter, and an entry
/// matches with or without `.exe`.
pub fn ignored(name: &str, ignore: &[String]) -> bool {
    let bare = |s: &str| {
        let s = s.trim().to_ascii_lowercase();
        s.strip_suffix(".exe").map(str::to_string).unwrap_or(s)
    };
    let name = bare(name);
    ignore
        .iter()
        .map(|i| bare(i))
        .any(|i| !i.is_empty() && i == name)
}

/// The app in a call, if any: the first one using the microphone now that
/// isn't ignored and, for a desktop app, is still running. `running` is asked
/// with the exe's file name.
pub fn in_call(
    uses: &[MicUse],
    ignore: &[String],
    running: impl Fn(&str) -> bool,
) -> Option<String> {
    uses.iter()
        .filter(|u| u.active())
        .map(|u| (u, u.name()))
        .filter(|(_, name)| !name.is_empty() && !ignored(name, ignore))
        .find(|(u, name)| !u.desktop || running(name))
        .map(|(_, name)| name)
}

/// The app in a call on this PC now, or `None`. Any read that fails counts as
/// no call, which errs towards the reminder chiming.
#[cfg(windows)]
pub fn detect(ignore: &[String]) -> Option<String> {
    let uses = sys::mic_uses();
    if !uses.iter().any(MicUse::active) {
        return None;
    }
    let procs = sys::process_names();
    in_call(&uses, ignore, |exe| {
        procs.iter().any(|p| p.eq_ignore_ascii_case(exe))
    })
}

/// Off Windows there's no microphone record to read.
#[cfg(not(windows))]
pub fn detect(_ignore: &[String]) -> Option<String> {
    None
}

#[cfg(windows)]
mod sys {
    use super::MicUse;
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_QWORD,
    };

    const MIC: &str =
        "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Every app's record, from the user's hive and the machine's.
    pub fn mic_uses() -> Vec<MicUse> {
        let mut out = Vec::new();
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            read(root, MIC, false, &mut out);
            read(root, &format!("{MIC}\\NonPackaged"), true, &mut out);
        }
        out
    }

    fn read(root: HKEY, path: &str, desktop: bool, out: &mut Vec<MicUse>) {
        let mut key: HKEY = std::ptr::null_mut();
        let path_w = wide(path);
        if unsafe { RegOpenKeyExW(root, path_w.as_ptr(), 0, KEY_READ, &mut key) } != ERROR_SUCCESS {
            return;
        }
        let mut index = 0;
        loop {
            let mut name = [0u16; 512];
            let mut len = name.len() as u32;
            let rc = unsafe {
                RegEnumKeyExW(
                    key,
                    index,
                    name.as_mut_ptr(),
                    &mut len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if rc != ERROR_SUCCESS {
                break;
            }
            index += 1;
            let sub = String::from_utf16_lossy(&name[..len as usize]);
            if !desktop && sub.eq_ignore_ascii_case("NonPackaged") {
                continue;
            }
            let start = qword(key, &sub, "LastUsedTimeStart");
            let stop = qword(key, &sub, "LastUsedTimeStop");
            if let (Some(start), Some(stop)) = (start, stop) {
                out.push(MicUse {
                    key: sub,
                    desktop,
                    start,
                    stop,
                });
            }
        }
        unsafe { RegCloseKey(key) };
    }

    fn qword(key: HKEY, sub: &str, value: &str) -> Option<u64> {
        let (sub_w, value_w) = (wide(sub), wide(value));
        let mut data: u64 = 0;
        let mut size = std::mem::size_of::<u64>() as u32;
        let rc = unsafe {
            RegGetValueW(
                key,
                sub_w.as_ptr(),
                value_w.as_ptr(),
                RRF_RT_REG_QWORD,
                std::ptr::null_mut(),
                (&mut data as *mut u64).cast(),
                &mut size,
            )
        };
        (rc == ERROR_SUCCESS).then_some(data)
    }

    /// The exe file names of the running processes.
    pub fn process_names() -> Vec<String> {
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = unsafe { Process32FirstW(snap, &mut entry) } != 0;
        while ok {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            out.push(String::from_utf16_lossy(&entry.szExeFile[..len]));
            ok = unsafe { Process32NextW(snap, &mut entry) } != 0;
        }
        unsafe { CloseHandle(snap) };
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desktop(path: &str, start: u64, stop: u64) -> MicUse {
        MicUse {
            key: path.into(),
            desktop: true,
            start,
            stop,
        }
    }

    fn packaged(name: &str, start: u64, stop: u64) -> MicUse {
        MicUse {
            key: name.into(),
            desktop: false,
            start,
            stop,
        }
    }

    const TEAMS_DESKTOP: &str = "C:#Users#phil#AppData#Local#Microsoft#Teams#current#Teams.exe";
    const CHROME: &str = "C:#Program Files#Google#Chrome#Application#chrome.exe";

    #[test]
    fn names_come_from_the_exe_or_the_package() {
        assert_eq!(desktop(CHROME, 1, 0).name(), "chrome.exe");
        assert_eq!(packaged("MSTeams_8wekyb3d8bbwe", 1, 0).name(), "MSTeams");
    }

    #[test]
    fn only_start_without_stop_is_in_use() {
        assert!(packaged("MSTeams_8wekyb3d8bbwe", 5, 0).active());
        assert!(!packaged("MSTeams_8wekyb3d8bbwe", 5, 9).active());
        assert!(!packaged("MSTeams_8wekyb3d8bbwe", 0, 0).active());
    }

    #[test]
    fn new_teams_holding_the_mic_is_a_call() {
        let uses = [
            desktop(CHROME, 10, 20),
            packaged("MSTeams_8wekyb3d8bbwe", 30, 0),
        ];
        assert_eq!(in_call(&uses, &[], |_| false).as_deref(), Some("MSTeams"));
    }

    #[test]
    fn nobody_on_the_mic_is_no_call() {
        let uses = [
            desktop(CHROME, 10, 20),
            packaged("MSTeams_8wekyb3d8bbwe", 30, 40),
        ];
        assert_eq!(in_call(&uses, &[], |_| true), None);
        assert_eq!(in_call(&[], &[], |_| true), None);
    }

    #[test]
    fn a_desktop_app_counts_only_while_it_runs() {
        let uses = [desktop(TEAMS_DESKTOP, 30, 0)];
        assert_eq!(
            in_call(&uses, &[], |exe| exe == "Teams.exe").as_deref(),
            Some("Teams.exe")
        );
        // Crashed mid-call: Stop never got written.
        assert_eq!(in_call(&uses, &[], |_| false), None);
    }

    #[test]
    fn ignored_apps_dont_count() {
        let uses = [
            desktop(CHROME, 30, 0),
            packaged("MSTeams_8wekyb3d8bbwe", 30, 0),
        ];
        let ignore = vec!["Chrome".to_string()];
        assert_eq!(
            in_call(&uses, &ignore, |_| true).as_deref(),
            Some("MSTeams")
        );
        let ignore = vec!["chrome.exe".into(), " msteams ".into()];
        assert_eq!(in_call(&uses, &ignore, |_| true), None);
        // A blank entry ignores nothing.
        assert!(!ignored("chrome.exe", &["".into()]));
    }
}
