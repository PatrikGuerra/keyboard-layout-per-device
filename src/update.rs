//! "Check for updates": asks GitHub for the latest release, only when the user clicks.
//!
//! The request runs in a short-lived child process (`--check-update`, this same exe).
//! WinHTTP cannot be unloaded cleanly (measured: `winhttp.dll` stays loaded and the
//! process keeps about 1 MB more), so the tray process never loads it: the child does,
//! and Windows takes all its memory back when the child exits.

use std::ffi::c_void;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::{null, null_mut};

use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::wide;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
pub const RELEASE_PAGE: &str =
    "https://github.com/PatrikGuerra/keyboard-layout-per-device/releases/tag/";
const HOST: &str = "api.github.com";
const PATH: &str = "/repos/PatrikGuerra/keyboard-layout-per-device/releases/latest";
const MAX_BODY: usize = 512 * 1024;

pub enum Outcome {
    UpToDate(String),
    Newer(String),
    Failed(String),
}

/// The `tag_name` of the release JSON. The tag ends up in a URL, so only characters
/// a version tag contains are accepted.
pub fn parse_tag(json: &str) -> Option<String> {
    let rest = json.split("\"tag_name\"").nth(1)?;
    let rest = rest.trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let tag = &rest[..rest.find('"')?];
    valid_tag(tag).then(|| tag.to_string())
}

fn valid_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 32
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

fn parts(v: &str) -> Vec<u64> {
    v.trim_start_matches('v')
        .split('.')
        .map(|p| {
            let digits: String = p.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().unwrap_or(0)
        })
        .collect()
}

/// True when `latest` is a higher version than `current` (both like "0.3.0" or "v0.3.0").
pub fn is_newer(current: &str, latest: &str) -> bool {
    let (a, b) = (parts(current), parts(latest));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (
            a.get(i).copied().unwrap_or(0),
            b.get(i).copied().unwrap_or(0),
        );
        if x != y {
            return y > x;
        }
    }
    false
}

/// Entry point of the child process (`--check-update`): prints `tag <tag>` or
/// `error <text>` and exits.
pub fn run_child() {
    let line = match unsafe { fetch_latest_tag() } {
        Ok(tag) => format!("tag {tag}"),
        Err(e) => format!("error {e}"),
    };
    let _ = std::io::stdout().write_all(line.as_bytes());
}

/// Runs the whole check in a child process. Blocks, so call it from a worker thread.
pub fn check() -> Outcome {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::env::current_exe().ok().and_then(|exe| {
        Command::new(exe)
            .arg("--check-update")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()
    });
    let Some(output) = output else {
        return Outcome::Failed("could not start the update check".into());
    };
    outcome_from(&String::from_utf8_lossy(&output.stdout), CURRENT)
}

/// Reads the child's one line of output.
fn outcome_from(text: &str, current: &str) -> Outcome {
    match text.trim().split_once(' ') {
        // The tag ends up in a URL: check it again here instead of trusting the child.
        Some(("tag", tag)) if valid_tag(tag) && is_newer(current, tag) => {
            Outcome::Newer(tag.to_string())
        }
        Some(("tag", tag)) if valid_tag(tag) => Outcome::UpToDate(tag.to_string()),
        Some(("error", e)) => Outcome::Failed(e.chars().take(200).collect()),
        _ => Outcome::Failed("the update check did not answer".into()),
    }
}

type Handle = *mut c_void;
type CloseFn = unsafe extern "system" fn(Handle) -> i32;

/// Closes a WinHTTP handle when it goes out of scope.
struct Guard(Handle, CloseFn);

impl Drop for Guard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { (self.1)(self.0) };
        }
    }
}

unsafe fn sym<T>(lib: HMODULE, name: &'static str) -> Result<T, String> {
    let c_name = format!("{name}\0");
    match GetProcAddress(lib, c_name.as_ptr()) {
        Some(f) => Ok(std::mem::transmute_copy(&f)),
        None => Err(format!("{name} not found in winhttp.dll")),
    }
}

unsafe fn fetch_latest_tag() -> Result<String, String> {
    let lib = LoadLibraryW(wide("winhttp.dll").as_ptr());
    if lib.is_null() {
        return Err("winhttp.dll is not available".into());
    }
    // Not freed: this only runs in the child process, which exits right after.
    fetch(lib)
}

unsafe fn fetch(lib: HMODULE) -> Result<String, String> {
    let open: unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, u32) -> Handle =
        sym(lib, "WinHttpOpen")?;
    let connect: unsafe extern "system" fn(Handle, PCWSTR, u16, u32) -> Handle =
        sym(lib, "WinHttpConnect")?;
    let open_request: unsafe extern "system" fn(
        Handle,
        PCWSTR,
        PCWSTR,
        PCWSTR,
        PCWSTR,
        *const PCWSTR,
        u32,
    ) -> Handle = sym(lib, "WinHttpOpenRequest")?;
    let send: unsafe extern "system" fn(
        Handle,
        PCWSTR,
        u32,
        *const c_void,
        u32,
        u32,
        usize,
    ) -> i32 = sym(lib, "WinHttpSendRequest")?;
    let receive: unsafe extern "system" fn(Handle, *mut c_void) -> i32 =
        sym(lib, "WinHttpReceiveResponse")?;
    let query_headers: unsafe extern "system" fn(
        Handle,
        u32,
        PCWSTR,
        *mut c_void,
        *mut u32,
        *mut u32,
    ) -> i32 = sym(lib, "WinHttpQueryHeaders")?;
    let read: unsafe extern "system" fn(Handle, *mut c_void, u32, *mut u32) -> i32 =
        sym(lib, "WinHttpReadData")?;
    let set_timeouts: unsafe extern "system" fn(Handle, i32, i32, i32, i32) -> i32 =
        sym(lib, "WinHttpSetTimeouts")?;
    let close: CloseFn = sym(lib, "WinHttpCloseHandle")?;

    let agent = wide(&format!("keyboard-layout-per-device/{CURRENT}"));
    let session = Guard(open(agent.as_ptr(), 0, null(), null(), 0), close);
    if session.0.is_null() {
        return Err("could not start the network session".into());
    }
    set_timeouts(session.0, 5000, 5000, 5000, 5000);

    let conn = Guard(connect(session.0, wide(HOST).as_ptr(), 443, 0), close);
    if conn.0.is_null() {
        return Err(format!("could not reach {HOST}"));
    }
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    let req = Guard(
        open_request(
            conn.0,
            wide("GET").as_ptr(),
            wide(PATH).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ),
        close,
    );
    if req.0.is_null() {
        return Err("could not create the request".into());
    }
    let headers = wide("Accept: application/vnd.github+json\r\n");
    // u32::MAX = the header string is null-terminated.
    if send(req.0, headers.as_ptr(), u32::MAX, null(), 0, 0, 0) == 0
        || receive(req.0, null_mut()) == 0
    {
        return Err("no answer from GitHub (is the network up?)".into());
    }

    // WINHTTP_QUERY_STATUS_CODE (19) | WINHTTP_QUERY_FLAG_NUMBER.
    let (mut status, mut len) = (0u32, 4u32);
    query_headers(
        req.0,
        19 | 0x2000_0000,
        null(),
        (&mut status as *mut u32).cast(),
        &mut len,
        null_mut(),
    );
    if status != 200 {
        return Err(format!("GitHub answered {status}"));
    }

    let mut body = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let mut got = 0u32;
        if read(
            req.0,
            chunk.as_mut_ptr().cast(),
            chunk.len() as u32,
            &mut got,
        ) == 0
            || got == 0
        {
            break;
        }
        body.extend_from_slice(&chunk[..got as usize]);
        if body.len() > MAX_BODY {
            return Err("answer from GitHub is too large".into());
        }
    }
    parse_tag(&String::from_utf8_lossy(&body)).ok_or_else(|| "no version in the answer".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tag_from_release_json() {
        let json = r#"{"url":"x","tag_name":"v0.3.0","name":"v0.3.0","assets":[]}"#;
        assert_eq!(parse_tag(json).as_deref(), Some("v0.3.0"));
        assert_eq!(
            parse_tag(r#"{"tag_name" : "v1.2.3-rc1"}"#).as_deref(),
            Some("v1.2.3-rc1")
        );
    }

    #[test]
    fn rejects_missing_or_unsafe_tag() {
        assert_eq!(parse_tag("{}"), None);
        assert_eq!(parse_tag(r#"{"tag_name":""}"#), None);
        assert_eq!(parse_tag(r#"{"tag_name":"v1 & calc"}"#), None);
        assert_eq!(parse_tag(r#"{"tag_name":"../../x"}"#), None);
    }

    #[test]
    fn reads_child_output() {
        assert!(matches!(outcome_from("tag v0.5.0", "0.4.0"), Outcome::Newer(t) if t == "v0.5.0"));
        assert!(matches!(
            outcome_from("tag v0.4.0", "0.4.0"),
            Outcome::UpToDate(_)
        ));
        assert!(matches!(
            outcome_from("error GitHub answered 403", "0.4.0"),
            Outcome::Failed(_)
        ));
        assert!(matches!(
            outcome_from("tag v1 & calc", "0.4.0"),
            Outcome::Failed(_)
        ));
        assert!(matches!(outcome_from("", "0.4.0"), Outcome::Failed(_)));
    }

    #[test]
    fn compares_versions_by_number() {
        assert!(is_newer("0.3.0", "v0.3.1"));
        assert!(is_newer("0.9.0", "v0.10.0"));
        assert!(is_newer("0.3", "0.3.1"));
        assert!(!is_newer("0.3.0", "v0.3.0"));
        assert!(!is_newer("0.4.0", "v0.3.9"));
        assert!(!is_newer("1.0.0", "v0.99.99"));
    }
}
