//! A program run with low rights: Windows' "low" integrity level. It reads
//! as the user does, but writes only where a folder was marked low for it:
//! the rest of the user's files, the registry and the other programs are out
//! of its reach. Its output goes to one file, and nothing else of the
//! Ai-telier is handed to it. It stops after a while, with all it started.

use std::ffi::c_void;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation, WAIT_TIMEOUT};
use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows_sys::Win32::Security::{
    DuplicateTokenEx, GetLengthSid, SID_AND_ATTRIBUTES, SecurityImpersonation, SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY,
    TOKEN_DUPLICATE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel, TokenPrimary,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetCurrentProcess, GetExitCodeProcess, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

/// The group attribute that makes a SID an integrity level.
const SE_GROUP_INTEGRITY: u32 = 0x20;
/// Windows' low integrity level.
const LOW: &str = "S-1-16-4096";

pub struct Ran {
    /// Its exit code; -1 when it was stopped or never started.
    pub code: i32,
    pub output: String,
    pub stopped: bool,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// One argument as Windows programs read them back (the rules of CommandLineToArgvW).
pub fn quote(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '\n', '"']) {
        return argument.to_owned();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in argument.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(slashes));
                out.push(c);
                slashes = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(slashes * 2));
    out.push('"');
    out
}

/// Marks a folder, what is in it and what will be, as writable at low integrity.
/// Its other rights do not change.
pub fn mark_low(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let done = crate::system::quiet("icacls")
        .arg(folder)
        .args(["/setintegritylevel", "(OI)(CI)low", "/T", "/C", "/Q"])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if done.status.success() {
        Ok(())
    } else {
        Err(format!("icacls: {}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr)))
    }
}

/// This process's rights, lowered to the low integrity level.
fn low_token() -> Result<HANDLE, String> {
    // SAFETY: plain Win32 calls on handles and buffers owned here; each is checked.
    unsafe {
        let mut own: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ADJUST_DEFAULT | TOKEN_ASSIGN_PRIMARY, &mut own) == 0 {
            return Err(format!("OpenProcessToken: {}", GetLastError()));
        }
        let mut low: HANDLE = std::ptr::null_mut();
        let copied = DuplicateTokenEx(own, TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ADJUST_DEFAULT | TOKEN_ASSIGN_PRIMARY,
                                      std::ptr::null(), SecurityImpersonation, TokenPrimary, &mut low);
        CloseHandle(own);
        if copied == 0 {
            return Err(format!("DuplicateTokenEx: {}", GetLastError()));
        }
        let mut sid = std::ptr::null_mut();
        if ConvertStringSidToSidW(wide(LOW).as_ptr(), &mut sid) == 0 {
            CloseHandle(low);
            return Err(format!("ConvertStringSidToSidW: {}", GetLastError()));
        }
        let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: sid, Attributes: SE_GROUP_INTEGRITY } };
        let size = std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(sid);
        let set = SetTokenInformation(low, TokenIntegrityLevel, &label as *const _ as *const c_void, size);
        LocalFree(sid as *mut c_void);
        if set == 0 {
            CloseHandle(low);
            return Err(format!("SetTokenInformation: {}", GetLastError()));
        }
        Ok(low)
    }
}

/// The environment block CreateProcess takes: this one, with some values changed.
fn environment(changes: &[(String, String)]) -> Vec<u16> {
    let mut all: Vec<(String, String)> = std::env::vars().filter(|(key, _)| !changes.iter().any(|(k, _)| k.eq_ignore_ascii_case(key))).collect();
    all.extend(changes.iter().cloned());
    all.sort_by_key(|(key, _)| key.to_uppercase());
    let mut block: Vec<u16> = Vec::new();
    for (key, value) in all {
        block.extend(format!("{key}={value}").encode_utf16());
        block.push(0);
    }
    block.push(0);
    block
}

/// Runs a program at low integrity in a folder, its output in `log`, stopped
/// with everything it started after `limit`.
pub fn run(program: &Path, args: &[String], folder: &Path, env: &[(String, String)], log: &Path, limit: Duration) -> Result<Ran, String> {
    let file = std::fs::File::create(log).map_err(|e| format!("{}: {e}", log.display()))?;
    let handle = file.as_raw_handle() as HANDLE;
    let mut line = quote(&program.to_string_lossy());
    for arg in args {
        line.push(' ');
        line.push_str(&quote(arg));
    }
    let mut line = wide(&line);
    let folder_wide = wide(&folder.to_string_lossy());
    let mut block = environment(env);
    let token = low_token()?;
    // SAFETY: Win32 calls on structures and handles owned by this function; each result is checked,
    // and every handle is closed on the way out.
    let result: Result<(i32, bool), String> = unsafe {
        SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
        // Only the output file is handed down: none of the Ai-telier's other handles.
        let mut size = 0usize;
        InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size);
        let mut list_room = vec![0u8; size];
        let list = list_room.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
        if InitializeProcThreadAttributeList(list, 1, 0, &mut size) == 0 {
            CloseHandle(token);
            return Err(format!("InitializeProcThreadAttributeList: {}", GetLastError()));
        }
        let handed = [handle];
        let updated = UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize, handed.as_ptr() as *const c_void,
                                                std::mem::size_of_val(&handed), std::ptr::null_mut(), std::ptr::null());
        let mut info: STARTUPINFOEXW = std::mem::zeroed();
        info.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        info.StartupInfo.hStdInput = std::ptr::null_mut();
        info.StartupInfo.hStdOutput = handle;
        info.StartupInfo.hStdError = handle;
        info.lpAttributeList = list;
        let mut process: PROCESS_INFORMATION = std::mem::zeroed();
        let started = updated != 0 && CreateProcessAsUserW(
            token, std::ptr::null(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 1,
            CREATE_NO_WINDOW | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
            block.as_mut_ptr() as *const c_void, folder_wide.as_ptr(), &info.StartupInfo, &mut process) != 0;
        let error = GetLastError();
        DeleteProcThreadAttributeList(list);
        CloseHandle(token);
        if !started {
            return Err(format!("the program did not start at low integrity (error {error})"));
        }
        // What it starts stops with it.
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if !job.is_null() {
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits as *const _ as *const c_void,
                                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
            AssignProcessToJobObject(job, process.hProcess);
        }
        ResumeThread(process.hThread);
        let waited = WaitForSingleObject(process.hProcess, limit.as_millis().min(u32::MAX as u128 - 1) as u32);
        let stopped = waited == WAIT_TIMEOUT;
        if stopped {
            TerminateProcess(process.hProcess, 1);
            WaitForSingleObject(process.hProcess, 5000);
        }
        let mut code = 0u32;
        GetExitCodeProcess(process.hProcess, &mut code);
        CloseHandle(process.hThread);
        CloseHandle(process.hProcess);
        if !job.is_null() {
            CloseHandle(job);
        }
        Ok((if stopped { -1 } else { code as i32 }, stopped))
    };
    drop(file);
    let (code, stopped) = result?;
    let bytes = std::fs::read(log).unwrap_or_default();
    Ok(Ran { code, output: String::from_utf8_lossy(&bytes).into_owned(), stopped })
}

/// Where low programs keep what they must write for themselves (their temporary files).
pub fn scratch(data: &Path) -> Result<PathBuf, String> {
    let folder = data.join("confined");
    let temp = folder.join("tmp");
    std::fs::create_dir_all(&temp).map_err(|e| e.to_string())?;
    mark_low(&folder)?;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_come_back_as_given() {
        assert_eq!(quote("plain"), "plain");
        assert_eq!(quote("two words"), "\"two words\"");
        assert_eq!(quote(""), "\"\"");
        assert_eq!(quote("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(quote("C:\\a b\\"), "\"C:\\a b\\\\\"");
    }

    #[test]
    fn a_low_program_writes_only_where_it_may() {
        let top = std::env::temp_dir().join(format!("atelier-confined-{}", crate::system::random_id()));
        let open = top.join("open");
        let closed = top.join("closed");
        std::fs::create_dir_all(&closed).unwrap();
        mark_low(&open).unwrap();
        let log = top.join("out.log");
        // cmd reads its line as it likes: no quotes in it (the temporary folder has no spaces).
        let script = format!("echo yes> {}\\a.txt & echo no> {}\\b.txt & echo done", open.display(), closed.display());
        let cmd = PathBuf::from(std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".to_owned()));
        let ran = run(&cmd, &["/d".to_owned(), "/c".to_owned(), script], &top, &[("ATELIER_LOW".to_owned(), "1".to_owned())], &log, Duration::from_secs(20)).unwrap();
        assert!(ran.output.contains("done"), "{}", ran.output);
        assert!(open.join("a.txt").is_file(), "its own folder: {}", ran.output);
        assert!(!closed.join("b.txt").exists(), "nowhere else");
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn a_low_program_is_stopped_in_time() {
        let top = std::env::temp_dir().join(format!("atelier-confined-{}", crate::system::random_id()));
        std::fs::create_dir_all(&top).unwrap();
        let cmd = PathBuf::from(std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".to_owned()));
        let started = std::time::Instant::now();
        let ran = run(&cmd, &["/d".to_owned(), "/c".to_owned(), "ping -n 30 127.0.0.1".to_owned()], &top, &[], &top.join("out.log"), Duration::from_secs(1)).unwrap();
        assert!(ran.stopped && ran.code == -1);
        assert!(started.elapsed() < Duration::from_secs(10));
        let _ = std::fs::remove_dir_all(&top);
    }
}
