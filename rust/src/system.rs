//! The small things every part needs: git, quiet programs, time, text ends.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

// A window-less program started by another would open a console window of its own.
pub const NO_WINDOW: u32 = 0x0800_0000;
pub const BELOW_NORMAL: u32 = 0x0000_4000;

pub fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    command.creation_flags(NO_WINDOW);
    command
}

pub fn git(args: &[&str], cwd: &Path) -> Result<String, String> {
    let done = quiet("git").args(args).current_dir(cwd).output().map_err(|error| error.to_string())?;
    if done.status.success() {
        return Ok(String::from_utf8_lossy(&done.stdout).into_owned());
    }
    let (err, out) = (String::from_utf8_lossy(&done.stderr), String::from_utf8_lossy(&done.stdout));
    Err(if err.trim().is_empty() { out.trim().to_owned() } else { err.trim().to_owned() })
}

/// git's answer, or "" when it has none (an unset config key).
pub fn git_value(args: &[&str], cwd: &Path) -> String {
    git(args, cwd).map(|text| text.trim().to_owned()).unwrap_or_default()
}

pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn random_hex() -> String {
    format!("{:04x}", RandomState::new().build_hasher().finish() & 0xffff)
}

pub fn random_id() -> String {
    format!("{:08x}", RandomState::new().build_hasher().finish() & 0xffff_ffff)
}

/// 1106-213015-a4f2: sorted by time, and readable in a branch name.
pub fn new_ident() -> String {
    // SAFETY: GetLocalTime only fills the structure it is given.
    let time = unsafe {
        let mut time = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time);
        time
    };
    format!("{:02}{:02}-{:02}{:02}{:02}-{}", time.wMonth, time.wDay, time.wHour, time.wMinute, time.wSecond, random_hex())
}

/// Today's day of the month, on the player's clock.
pub fn local_day() -> u32 {
    // SAFETY: GetLocalTime only fills the structure it is given.
    let time = unsafe {
        let mut time = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time);
        time
    };
    u32::from(time.wDay)
}

/// A moment given in UTC (year, month, day, hour, minute, second), on the
/// player's clock as it will be then, summer time included: (day, hour, minute).
pub fn utc_to_local(utc: [u16; 6]) -> Option<(u32, u32, u32)> {
    on_the_players_clock(utc).map(|[_, _, day, hour, minute]| (u32::from(day), u32::from(hour), u32::from(minute)))
}

/// A moment in seconds since 1970, on the player's clock: year, month, day, hour, minute.
pub fn local_time(at: f64) -> Option<[u16; 5]> {
    // Days to a date, the years counted from March: Howard Hinnant's civil_from_days.
    let (days, rest) = ((at / 86400.0).floor() as i64 + 719_468, at.rem_euclid(86400.0) as u32);
    let (era, of_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let (day, month) = (of_year - (153 * shifted + 2) / 5 + 1, if shifted < 10 { shifted + 3 } else { shifted - 9 });
    let year = year + era * 400 + i64::from(month <= 2);
    on_the_players_clock([year as u16, month as u16, day as u16, (rest / 3600) as u16, (rest / 60 % 60) as u16, (rest % 60) as u16])
}

/// Seconds since 1970 of a moment given in UTC: year, month, day, hour, minute, second.
pub fn unix_time([year, month, day, hour, minute, second]: [u16; 6]) -> f64 {
    let (year, month) = (i64::from(year) - i64::from(month <= 2), i64::from(month));
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let days = year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + of_year - 719_468;
    (days * 86400 + i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second)) as f64
}

fn on_the_players_clock(utc: [u16; 6]) -> Option<[u16; 5]> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    let [year, month, day, hour, minute, second] = utc;
    let given = SYSTEMTIME { wYear: year, wMonth: month, wDayOfWeek: 0, wDay: day, wHour: hour, wMinute: minute, wSecond: second, wMilliseconds: 0 };
    // SAFETY: both structures live for the call; no time zone given means the PC's own.
    let mut local: SYSTEMTIME = unsafe { std::mem::zeroed() };
    let done = unsafe { windows_sys::Win32::System::Time::SystemTimeToTzSpecificLocalTime(std::ptr::null(), &given, &mut local) };
    (done != 0).then_some([local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute])
}

/// The last `count` characters: never cuts a character in two.
pub fn tail(text: &str, count: usize) -> &str {
    match text.char_indices().rev().nth(count.saturating_sub(1)) {
        Some((at, _)) if count > 0 => &text[at..],
        _ if count == 0 => "",
        _ => text,
    }
}

pub fn head(text: &str, count: usize) -> &str {
    match text.char_indices().nth(count) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// A program on PATH, as `where` would find it.
/// (idle, total) time of all the processors since the PC started. Windows
/// counts idle time inside kernel time.
pub fn processor_times() -> Option<(u64, u64)> {
    use windows_sys::Win32::Foundation::FILETIME;
    let empty = || FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut idle, mut kernel, mut user) = (empty(), empty(), empty());
    // SAFETY: the three pointers are valid for the call.
    let done = unsafe { windows_sys::Win32::System::Threading::GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    let value = |time: FILETIME| (time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64;
    (done != 0).then(|| (value(idle), value(kernel) + value(user)))
}

/// How busy the processors were between two readings of processor_times, in percent.
pub fn processor_percent(before: (u64, u64), after: (u64, u64)) -> Option<f64> {
    let idle = after.0.checked_sub(before.0)?;
    let total = after.1.checked_sub(before.1)?;
    if total == 0 {
        return None;
    }
    Some((100.0 * total.saturating_sub(idle) as f64 / total as f64).round())
}

pub fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for folder in std::env::split_paths(&path) {
        for extension in ["", ".exe", ".cmd", ".bat"] {
            let candidate = folder.join(format!("{name}{extension}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Git Bash's bash.exe, or None (WSL's bash in system32 is not it).
pub fn git_bash() -> Option<PathBuf> {
    let standard = PathBuf::from(r"C:\Program Files\Git\bin\bash.exe");
    [Some(standard), on_path("bash")]
        .into_iter()
        .flatten()
        .find(|bash| bash.is_file() && !bash.to_string_lossy().to_lowercase().contains("system32"))
}

/// A Claude Code session leaves markers for its children: a nested session
/// would not save its conversations.
pub fn forget_parent_session() {
    let markers: Vec<_> = std::env::vars_os()
        .map(|(key, _)| key)
        .filter(|key| {
            let key = key.to_string_lossy();
            key.starts_with("CLAUDE_CODE_") || key == "CLAUDECODE"
        })
        .collect();
    for key in markers {
        // SAFETY: called first thing in main, before any other thread exists.
        unsafe { std::env::remove_var(key) };
    }
}

/// Antigravity checks for a new version each time it starts, at most every
/// 15 minutes, and its updater opens a console window of its own: one that
/// flashes on the player's screen. The app starts agy often (its usage), so
/// its updates are left to the player.
pub const AGY_NO_UPDATE: &str = "AGY_CLI_DISABLE_AUTO_UPDATE";

pub fn keep_updaters_quiet() {
    // SAFETY: called first thing in main, before any other thread exists.
    unsafe { std::env::set_var(AGY_NO_UPDATE, "true") };
}

/// Hides or shows what this thread's windows draw, while Windows takes them for shown. A window
/// that opens maximized is shown small, grows, then loses its title bar: under this veil, nothing
/// of it is seen.
pub fn veil(on: bool) {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::EnumThreadWindows;
    unsafe extern "system" fn set(window: HWND, on: LPARAM) -> i32 {
        let on = on as i32;
        for what in [DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_CLOAK] {
            unsafe { DwmSetWindowAttribute(window, what as u32, (&raw const on).cast(), size_of::<i32>() as u32) };
        }
        1
    }
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(set), on as LPARAM) };
}

/// Without its title bar, a maximized window covers the whole screen, and Windows would take it
/// for a game: a taskbar that hides itself would no longer come up over it. This says it is not one.
/// For the windows of this thread, before they show.
pub fn keep_taskbar_reachable() {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, SetPropW};
    unsafe extern "system" fn mark(window: HWND, _: LPARAM) -> i32 {
        let name: Vec<u16> = "NonRudeHWND\0".encode_utf16().collect();
        unsafe { SetPropW(window, name.as_ptr(), 1 as _) };
        1
    }
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(mark), 0) };
}

#[cfg(test)]
mod tests {
    #[test]
    fn antigravity_started_by_the_app_never_updates_itself() {
        super::keep_updaters_quiet();
        // "1" leaves the updater on: agy only reads "true".
        assert_eq!(std::env::var(super::AGY_NO_UPDATE).as_deref(), Ok("true"));
        let child = super::quiet("cmd").args(["/c", "echo", "%AGY_CLI_DISABLE_AUTO_UPDATE%"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&child.stdout).trim(), "true", "the programs the app starts inherit it");
    }
    #[test]
    fn the_processor_load_between_two_readings() {
        use super::processor_percent as load;
        assert_eq!(load((100, 1000), (150, 1100)), Some(50.0));
        assert_eq!(load((100, 1000), (200, 1100)), Some(0.0), "all idle");
        assert_eq!(load((100, 1000), (100, 1100)), Some(100.0), "all busy");
        assert_eq!(load((100, 1000), (100, 1000)), None, "no time passed");
        assert_eq!(load((100, 1000), (90, 1100)), None, "a counter going back");
        assert_eq!(load((100, 1000), (300, 1100)), Some(0.0), "idle over total never goes negative");
    }

    #[test]
    fn the_processor_counters_are_real() {
        let (idle, total) = super::processor_times().unwrap();
        assert!(total > 0 && idle <= total);
    }

    use super::*;

    #[test]
    fn text_ends_keep_whole_characters() {
        assert_eq!(tail("héllo", 4), "éllo");
        assert_eq!(tail("héllo", 99), "héllo");
        assert_eq!(tail("héllo", 0), "");
        assert_eq!(head("héllo", 2), "hé");
        assert_eq!(head("hé", 9), "hé");
    }

    #[test]
    fn idents_read_as_a_time() {
        let ident = new_ident();
        let parts: Vec<_> = ident.split('-').collect();
        assert_eq!((parts[0].len(), parts[1].len(), parts[2].len()), (4, 6, 4), "{ident}");
    }

    #[test]
    fn git_bash_is_never_wsl() {
        if let Some(bash) = git_bash() {
            assert!(!bash.to_string_lossy().to_lowercase().contains("system32"));
            assert!(bash.is_file());
        }
    }
}

/// Waits until the process `pid` is gone, or `limit` has passed.
pub fn wait_for_exit(pid: u32, limit: std::time::Duration) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    // SAFETY: the handle is checked, waited on, then closed; nothing else uses it.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if process.is_null() {
            return; // already gone
        }
        WaitForSingleObject(process, limit.as_millis().min(u32::MAX as u128 - 1) as u32);
        CloseHandle(process);
    }
}
