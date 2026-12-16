//! Switches the keyboard layout of the focused window depending on which physical
//! keyboard sent the key. Only the keyboard identity is read, never the key itself.
#![windows_subsystem = "windows"]

mod config;
mod update;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::io::Write;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use config::{klid_from_simple_hkl, Config};
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ActivateKeyboardLayout, GetKeyboardLayout, GetKeyboardLayoutList, GetKeyboardLayoutNameW, HKL,
};
use windows_sys::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWINPUTDEVICE,
    RAWINPUTHEADER, RIDEV_INPUTSINK, RIDI_DEVICENAME, RID_HEADER,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO,
    NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo,
    GetMessageW, GetSystemMetrics, GetWindowThreadProcessId, LoadIconW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenu,
    TranslateMessage, GUITHREADINFO, HICON, IDI_APPLICATION, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    MSG, SM_REMOTESESSION, SW_SHOWNORMAL, TPM_RIGHTBUTTON, WM_APP, WM_COMMAND, WM_DESTROY,
    WM_INPUT, WM_INPUTLANGCHANGEREQUEST, WM_RBUTTONUP, WNDCLASSW,
};

const WM_TRAY: u32 = WM_APP + 1;
/// Test hook (`--test-hooks` only): wParam = fake keyboard id that "sent a key".
const WM_TEST_KEY: u32 = WM_APP + 2;
/// Sent by a second copy of the app to the running one before it exits.
const WM_ALREADY_RUNNING: u32 = WM_APP + 3;
/// Posted by the update check thread when its result is ready.
const WM_UPDATE_DONE: u32 = WM_APP + 4;
/// The user clicked the balloon of a notification (legacy tray callback value).
const NIN_BALLOONUSERCLICK: u32 = 0x0405;
static CHECKING: AtomicBool = AtomicBool::new(false);
static OUTCOME: Mutex<Option<update::Outcome>> = Mutex::new(None);
/// Message id of "TaskbarCreated": Explorer restarted and every tray icon must be added again.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
// Win32 values, declared here to avoid extra windows-sys features.
const WM_INPUT_DEVICE_CHANGE: u32 = 0x00FE;
const WM_POWERBROADCAST: u32 = 0x0218;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
const RIDEV_DEVNOTIFY: u32 = 0x0000_2000;
const NOTIFY_FOR_THIS_SESSION: u32 = 0;

const WTS_CURRENT_SESSION: u32 = 0xFFFF_FFFF;
const WTS_CLIENT_NAME: i32 = 10;

#[link(name = "wtsapi32")]
extern "system" {
    fn WTSRegisterSessionNotification(hwnd: HWND, flags: u32) -> i32;
    fn WTSQuerySessionInformationW(
        server: HANDLE,
        session: u32,
        class: i32,
        buffer: *mut *mut u16,
        bytes: *mut u32,
    ) -> i32;
    fn WTSFreeMemory(memory: *mut c_void);
}
#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(attrs: *const c_void, initial_owner: i32, name: PCWSTR) -> HANDLE;
}
const ID_LEARN: usize = 1;
const ID_CONFIG: usize = 2;
const ID_STARTUP: usize = 3;
const ID_EXIT: usize = 4;
const ID_UPDATE: usize = 5;
const ID_DOWNLOAD: usize = 6;
const TRAY_ID: u32 = 1;
const TIP: &str = "Keyboard Layout Per Device";
const TIP_LEARN: &str = "Switch the layout, then press a key on the keyboard to learn";
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "KeyboardLayoutPerDevice";

struct State {
    hwnd: usize,
    cfg: Config,
    cfg_path: PathBuf,
    cfg_mtime: Option<SystemTime>,
    /// Raw input device handle -> device path.
    names: HashMap<usize, String>,
    /// KLID -> installed keyboard layout handle (0 = not installed).
    hkls: HashMap<String, usize>,
    /// KLIDs already reported as not installed, so the warning shows once.
    warned: HashSet<String>,
    /// Device that sent the last key; layout is only touched when this changes.
    last_device: usize,
    /// Foreground window at the last key; a new window gets the layout checked again.
    last_fg: usize,
    learning: bool,
    /// Tag of a newer release found by "Check for updates".
    update_tag: Option<String>,
    /// `--test-hooks`: accept WM_TEST_KEY messages that play a fake keyboard.
    test_hooks: bool,
    /// `--test-hooks --fake-rdp=NAME`: behave as a Remote Desktop session from client NAME.
    fake_rdp: Option<String>,
    debug_log: Option<PathBuf>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn mtime(path: &PathBuf) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn log(s: &State, msg: &str) {
    if let Some(path) = &s.debug_log {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "{msg}");
        }
    }
}

/// Re-reads `layouts.ini` when it changed on disk (e.g. edited by hand).
fn reload_if_changed(s: &mut State) {
    let m = mtime(&s.cfg_path);
    if m != s.cfg_mtime {
        s.cfg = Config::parse(&std::fs::read_to_string(&s.cfg_path).unwrap_or_default());
        s.cfg_mtime = m;
    }
}

fn save(s: &mut State) {
    match std::fs::write(&s.cfg_path, s.cfg.render()) {
        Ok(()) => s.cfg_mtime = mtime(&s.cfg_path),
        Err(e) => {
            log(s, &format!("save failed: {e}"));
            let text = format!("Could not save {}: {e}", s.cfg_path.display());
            unsafe { notify(s.hwnd as HWND, "Keyboard not learned", &text) };
        }
    }
}

unsafe fn device_name(device: *mut c_void) -> String {
    let mut chars = 0u32;
    GetRawInputDeviceInfoW(device, RIDI_DEVICENAME, null_mut(), &mut chars);
    if chars == 0 {
        return String::new();
    }
    let mut buf = vec![0u16; chars as usize];
    let n = GetRawInputDeviceInfoW(device, RIDI_DEVICENAME, buf.as_mut_ptr().cast(), &mut chars);
    if n == u32::MAX {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)])
}

/// Name of the computer that is connected to this Remote Desktop session.
unsafe fn client_name() -> Option<String> {
    let mut buf: *mut u16 = null_mut();
    let mut bytes = 0u32;
    if WTSQuerySessionInformationW(
        null_mut(),
        WTS_CURRENT_SESSION,
        WTS_CLIENT_NAME,
        &mut buf,
        &mut bytes,
    ) == 0
        || buf.is_null()
    {
        return None;
    }
    let units = std::slice::from_raw_parts(buf, bytes as usize / 2);
    let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    let name = String::from_utf16_lossy(&units[..end]);
    WTSFreeMemory(buf.cast());
    Some(name)
}

fn test_hooks_on() -> bool {
    STATE.with(|c| c.borrow().as_ref().is_some_and(|s| s.test_hooks))
}

/// Makes the next key re-apply the layout. `devices`: also drop cached device paths,
/// because Windows may reuse a handle for another keyboard after a device change.
fn forget(devices: bool) {
    STATE.with(|c| {
        if let Some(s) = c.borrow_mut().as_mut() {
            s.last_device = 0;
            s.last_fg = 0;
            if devices {
                s.names.clear();
            }
            // The user may have installed or removed layouts meanwhile.
            s.hkls.clear();
            log(s, &format!("forget (devices: {devices})"));
        }
    });
}

/// Handle of an installed layout with this KLID, or 0. Unlike LoadKeyboardLayout,
/// this never adds a layout the user did not install to the language list.
unsafe fn installed_hkl(klid: &str) -> usize {
    let n = GetKeyboardLayoutList(0, null_mut());
    let mut list: Vec<HKL> = vec![null_mut(); n.max(0) as usize];
    let n = GetKeyboardLayoutList(n, list.as_mut_ptr());
    list.truncate(n.max(0) as usize);
    list.into_iter()
        .find(|&h| hkl_to_klid(h).as_deref() == Some(klid))
        .map_or(0, |h| h as usize)
}

/// Posts a layout change to the focused window, only if it is not already using it.
unsafe fn apply_layout(s: &mut State, klid: &str) {
    let hkl = *s
        .hkls
        .entry(klid.to_string())
        .or_insert_with(|| installed_hkl(klid));
    if hkl == 0 {
        log(s, &format!("layout {klid} is not installed"));
        if s.warned.insert(klid.to_string()) {
            let text = format!("Layout {klid} is in layouts.ini but not installed in Windows.");
            notify(s.hwnd as HWND, "Layout not installed", &text);
        }
        return;
    }
    let fg = GetForegroundWindow();
    if fg.is_null() {
        log(s, "skip: no foreground window");
        return;
    }
    let thread = GetWindowThreadProcessId(fg, null_mut());
    // The keyboard focus can be a child window owned by another thread than the
    // top-level one; the request must reach the window that has the focus.
    let mut gui: GUITHREADINFO = zeroed();
    gui.cbSize = size_of::<GUITHREADINFO>() as u32;
    let focus = if GetGUIThreadInfo(thread, &mut gui) != 0 && !gui.hwndFocus.is_null() {
        gui.hwndFocus
    } else {
        fg
    };
    let focus_thread = GetWindowThreadProcessId(focus, null_mut());
    let current = GetKeyboardLayout(focus_thread) as usize;
    log(s, &format!("current={current:#x} wanted={hkl:#x}"));
    if current != hkl {
        PostMessageW(focus, WM_INPUTLANGCHANGEREQUEST, 0, hkl as LPARAM);
    }
}

/// KLID (8 hex digits) of a layout handle.
unsafe fn hkl_to_klid(hkl: HKL) -> Option<String> {
    if let Some(k) = klid_from_simple_hkl(hkl as usize as u32) {
        return Some(k);
    }
    // Layouts like ABNT2 have no simple mapping: ask Windows through this thread.
    let prev = GetKeyboardLayout(0);
    if ActivateKeyboardLayout(hkl, 0).is_null() {
        return None;
    }
    let mut buf = [0u16; 9];
    let ok = GetKeyboardLayoutNameW(buf.as_mut_ptr());
    ActivateKeyboardLayout(prev, 0);
    (ok != 0).then(|| String::from_utf16_lossy(&buf[..8]))
}

unsafe fn learn(s: &mut State, name: &str) {
    s.learning = false;
    set_tip(s.hwnd as HWND, TIP);
    // The window the user is typing in right now: its layout is what the language
    // indicator shows. The foreground window when the menu was opened is the taskbar.
    let target = GetForegroundWindow();
    let thread = GetWindowThreadProcessId(target, null_mut());
    let klid = hkl_to_klid(GetKeyboardLayout(thread));
    log(s, &format!("learn {name} -> {klid:?}"));
    if let Some(klid) = klid {
        if s.cfg.set(name, &klid) {
            save(s);
        }
    } else {
        set_tip(s.hwnd as HWND, "Could not read the layout of that window");
    }
}

unsafe fn on_input(lparam: LPARAM) {
    let mut header: RAWINPUTHEADER = zeroed();
    let mut size = size_of::<RAWINPUTHEADER>() as u32;
    let r = GetRawInputData(
        lparam as HRAWINPUT,
        RID_HEADER,
        (&mut header as *mut RAWINPUTHEADER).cast(),
        &mut size,
        size_of::<RAWINPUTHEADER>() as u32,
    );
    if r == u32::MAX {
        return;
    }
    handle_key(header.hDevice as usize, false);
}

/// A key came from `device`. With `fake` (test hook only) the device path is made up
/// instead of asked from Windows, so tests can play two keyboards without hardware.
unsafe fn handle_key(device: usize, fake: bool) {
    STATE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(s) = guard.as_mut() else { return };
        let fg = GetForegroundWindow() as usize;
        // Same keyboard in the same window: nothing can have changed, skip.
        if !s.learning && device == s.last_device && fg == s.last_fg {
            return;
        }
        s.last_fg = fg;
        // In an RDP session Windows only shows one virtual keyboard, so the physical
        // keyboard of the client is unknown. The layout is chosen per client computer
        // instead: `rdp:<client name>`, or `rdp:*` for any client.
        let remote = s.fake_rdp.is_some() || GetSystemMetrics(SM_REMOTESESSION) != 0;
        let name = if remote {
            let client = s.fake_rdp.clone().or_else(|| client_name());
            format!("rdp:{}", client.unwrap_or_default().to_lowercase())
        } else {
            s.names
                .entry(device)
                .or_insert_with(|| {
                    if fake {
                        format!("fake-{device}")
                    } else {
                        device_name(device as *mut c_void)
                    }
                })
                .clone()
        };
        if s.learning {
            learn(s, &name);
            s.last_device = device;
            return;
        }
        reload_if_changed(s);
        let mut klid = s.cfg.get(&name).map(str::to_string);
        if remote && klid.is_none() {
            klid = s.cfg.get("rdp:*").map(str::to_string);
        }
        log(s, &format!("device {name} -> {klid:?}"));
        // Remote and no rule: forget the keyboard so the first key after the session
        // re-applies the physical keyboard's layout.
        s.last_device = if remote && klid.is_none() { 0 } else { device };
        if let Some(klid) = klid {
            apply_layout(s, &klid);
        }
    });
}

unsafe fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    nid
}

fn fill_tip(nid: &mut NOTIFYICONDATAW, text: &str) {
    // szTip holds 128 UTF-16 units including the final 0 that zeroed() already put there.
    for (dst, src) in nid.szTip.iter_mut().take(127).zip(text.encode_utf16()) {
        *dst = src;
    }
}

/// The icon embedded by build.rs (resource id 1), or the stock icon if it is missing.
unsafe fn app_icon() -> HICON {
    let icon = LoadIconW(GetModuleHandleW(null()), 1usize as PCWSTR);
    if icon.is_null() {
        LoadIconW(null_mut(), IDI_APPLICATION)
    } else {
        icon
    }
}

unsafe fn add_tray(hwnd: HWND) {
    let mut nid = tray_data(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = app_icon();
    fill_tip(&mut nid, TIP);
    Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn set_tip(hwnd: HWND, text: &str) {
    let mut nid = tray_data(hwnd);
    nid.uFlags = NIF_TIP;
    fill_tip(&mut nid, text);
    Shell_NotifyIconW(NIM_MODIFY, &nid);
}

/// Warning balloon from the tray icon. Not modal, safe while STATE is borrowed.
unsafe fn notify(hwnd: HWND, title: &str, text: &str) {
    notify_with(hwnd, title, text, NIIF_WARNING);
}

unsafe fn notify_with(hwnd: HWND, title: &str, text: &str, icon: u32) {
    let mut nid = tray_data(hwnd);
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = icon;
    // Both buffers keep their last unit as the 0 that zeroed() put there.
    for (dst, src) in nid
        .szInfoTitle
        .iter_mut()
        .take(63)
        .zip(title.encode_utf16())
    {
        *dst = src;
    }
    for (dst, src) in nid.szInfo.iter_mut().take(255).zip(text.encode_utf16()) {
        *dst = src;
    }
    Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn remove_tray(hwnd: HWND) {
    Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
}

unsafe fn open_run_key(access: u32) -> Option<HKEY> {
    let mut key: HKEY = null_mut();
    (RegOpenKeyExW(
        HKEY_CURRENT_USER,
        wide(RUN_KEY).as_ptr(),
        0,
        access,
        &mut key,
    ) == 0)
        .then_some(key)
}

unsafe fn startup_enabled() -> bool {
    let Some(key) = open_run_key(KEY_QUERY_VALUE) else {
        return false;
    };
    let r = RegQueryValueExW(
        key,
        wide(RUN_VALUE).as_ptr(),
        null(),
        null_mut(),
        null_mut(),
        null_mut(),
    );
    RegCloseKey(key);
    r == 0
}

unsafe fn set_startup(on: bool) {
    let Some(key) = open_run_key(KEY_SET_VALUE) else {
        return;
    };
    if on {
        if let Ok(exe) = std::env::current_exe() {
            let value = wide(&format!("\"{}\"", exe.display()));
            RegSetValueExW(
                key,
                wide(RUN_VALUE).as_ptr(),
                0,
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            );
        }
    } else {
        RegDeleteValueW(key, wide(RUN_VALUE).as_ptr());
    }
    RegCloseKey(key);
}

unsafe fn show_menu(hwnd: HWND) {
    // Copy what we need out of STATE: the menu below runs a modal loop that can
    // deliver WM_INPUT, which borrows STATE again.
    let learning = STATE.with(|c| c.borrow().as_ref().is_some_and(|s| s.learning));
    let update_tag = STATE.with(|c| c.borrow().as_ref().and_then(|s| s.update_tag.clone()));

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    let flag = |on: bool| {
        if on {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        }
    };
    let menu = CreatePopupMenu();
    AppendMenuW(
        menu,
        flag(learning),
        ID_LEARN,
        wide("Learn next keyboard").as_ptr(),
    );
    AppendMenuW(
        menu,
        MF_STRING,
        ID_CONFIG,
        wide("Open layouts.ini").as_ptr(),
    );
    AppendMenuW(
        menu,
        flag(startup_enabled()),
        ID_STARTUP,
        wide("Start with Windows").as_ptr(),
    );
    AppendMenuW(
        menu,
        MF_STRING,
        ID_UPDATE,
        wide("Check for updates").as_ptr(),
    );
    if let Some(tag) = update_tag {
        let label = wide(&format!("Download {tag}"));
        AppendMenuW(menu, MF_STRING, ID_DOWNLOAD, label.as_ptr());
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, ID_EXIT, wide("Exit").as_ptr());
    // Required so the menu closes when the user clicks elsewhere.
    SetForegroundWindow(hwnd);
    TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null());
    DestroyMenu(menu);
}

/// Starts the update check on a worker thread so the tray stays responsive.
/// The request itself runs in a child process (see update.rs), and only after a click.
unsafe fn start_update_check(hwnd: HWND) {
    if CHECKING.swap(true, Ordering::SeqCst) {
        return;
    }
    set_tip(hwnd, "Checking for updates...");
    let hwnd = hwnd as usize;
    std::thread::spawn(move || {
        let outcome = update::check();
        if let Ok(mut slot) = OUTCOME.lock() {
            *slot = Some(outcome);
        }
        CHECKING.store(false, Ordering::SeqCst);
        unsafe { PostMessageW(hwnd as HWND, WM_UPDATE_DONE, 0, 0) };
    });
}

unsafe fn on_update_done(hwnd: HWND) {
    set_tip(hwnd, TIP);
    let Some(outcome) = OUTCOME.lock().ok().and_then(|mut slot| slot.take()) else {
        return;
    };
    let current = update::CURRENT;
    let (title, text, summary, newer) = match outcome {
        update::Outcome::UpToDate(tag) => (
            "No update",
            format!("You have the latest version ({current})."),
            format!("latest={tag} (up to date)"),
            None,
        ),
        update::Outcome::Newer(tag) => (
            "Update available",
            format!(
                "{tag} is available, you have {current}. Click here to open the download page."
            ),
            format!("latest={tag} (newer)"),
            Some(tag),
        ),
        update::Outcome::Failed(e) => (
            "Could not check for updates",
            e.clone(),
            format!("error: {e}"),
            None,
        ),
    };
    STATE.with(|c| {
        if let Some(s) = c.borrow_mut().as_mut() {
            if newer.is_some() {
                s.update_tag = newer;
            }
            log(s, &format!("update check: current={current} {summary}"));
        }
    });
    notify_with(hwnd, title, &text, NIIF_INFO);
}

/// Opens the release page of the newer version found by the last check.
unsafe fn open_release_page() {
    let Some(tag) = STATE.with(|c| c.borrow().as_ref().and_then(|s| s.update_tag.clone())) else {
        return;
    };
    let url = wide(&format!("{}{tag}", update::RELEASE_PAGE));
    ShellExecuteW(
        null_mut(),
        wide("open").as_ptr(),
        url.as_ptr(),
        null(),
        null(),
        SW_SHOWNORMAL,
    );
}

unsafe fn on_command(hwnd: HWND, id: usize) {
    match id {
        ID_LEARN => {
            STATE.with(|c| {
                if let Some(s) = c.borrow_mut().as_mut() {
                    s.learning = !s.learning;
                    set_tip(hwnd, if s.learning { TIP_LEARN } else { TIP });
                }
            });
        }
        ID_CONFIG => {
            let path = STATE.with(|c| c.borrow().as_ref().map(|s| s.cfg_path.clone()));
            if let Some(path) = path {
                if !path.exists() {
                    let _ = std::fs::write(&path, Config::default().render());
                }
                let file = wide(&path.to_string_lossy());
                ShellExecuteW(
                    null_mut(),
                    wide("open").as_ptr(),
                    file.as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                );
            }
        }
        ID_STARTUP => set_startup(!startup_enabled()),
        ID_UPDATE => start_update_check(hwnd),
        ID_DOWNLOAD => open_release_page(),
        ID_EXIT => {
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let taskbar_created = TASKBAR_CREATED.load(Ordering::Relaxed);
    if taskbar_created != 0 && msg == taskbar_created {
        add_tray(hwnd);
        return 0;
    }
    match msg {
        WM_ALREADY_RUNNING => {
            notify(
                hwnd,
                "Already running",
                "Keyboard Layout Per Device is already running in the tray.",
            );
            0
        }
        WM_INPUT => {
            on_input(lp);
            // Raw input must always reach DefWindowProc for cleanup.
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        // Lock/unlock, sleep/resume and keyboards plugged in or out can all leave the
        // layout changed or the device handles reused: start fresh on the next key.
        WM_WTSSESSION_CHANGE => {
            forget(false);
            0
        }
        WM_POWERBROADCAST => {
            if wp == PBT_APMRESUMEAUTOMATIC {
                forget(true);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_INPUT_DEVICE_CHANGE => {
            forget(true);
            0
        }
        WM_TEST_KEY if test_hooks_on() => {
            handle_key(wp, true);
            0
        }
        WM_UPDATE_DONE => {
            on_update_done(hwnd);
            0
        }
        WM_TRAY if lp as u32 == NIN_BALLOONUSERCLICK => {
            open_release_page();
            0
        }
        WM_TRAY if lp as u32 == WM_RBUTTONUP => {
            show_menu(hwnd);
            0
        }
        WM_COMMAND => {
            on_command(hwnd, wp & 0xFFFF);
            0
        }
        WM_DESTROY => {
            remove_tray(hwnd);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn main() {
    // Child process of "Check for updates": does the network request and exits.
    if std::env::args().any(|a| a == "--check-update") {
        update::run_child();
        return;
    }
    let dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_default();
    let cfg_path = dir.join("layouts.ini");
    let debug = std::env::args().any(|a| a == "--debug");
    let test_hooks = std::env::args().any(|a| a == "--test-hooks");
    let fake_rdp = test_hooks
        .then(|| std::env::args().find_map(|a| a.strip_prefix("--fake-rdp=").map(str::to_string)))
        .flatten();

    unsafe {
        let hinst = GetModuleHandleW(null());
        let class = wide("KeyboardLayoutPerDevice");

        // One copy per user session. Tests use their own name so they can run next to
        // an installed copy.
        let mutex = if test_hooks {
            "Local\\KeyboardLayoutPerDevice-test"
        } else {
            "Local\\KeyboardLayoutPerDevice"
        };
        // Kept open until the process ends; Windows closes it then.
        let _mutex = CreateMutexW(null(), 0, wide(mutex).as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if !test_hooks {
                let running = FindWindowW(class.as_ptr(), null());
                if !running.is_null() {
                    PostMessageW(running, WM_ALREADY_RUNNING, 0, 0);
                }
            }
            return;
        }
        TASKBAR_CREATED.store(
            RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            Ordering::Relaxed,
        );

        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = hinst;
        wc.lpszClassName = class.as_ptr();
        if RegisterClassW(&wc) == 0 {
            return;
        }

        // A normal (never shown) window: message-only windows are not safe for tray callbacks.
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return;
        }

        STATE.with(|cell| {
            *cell.borrow_mut() = Some(State {
                hwnd: hwnd as usize,
                cfg: Config::parse(&std::fs::read_to_string(&cfg_path).unwrap_or_default()),
                cfg_mtime: mtime(&cfg_path),
                cfg_path,
                names: HashMap::new(),
                hkls: HashMap::new(),
                warned: HashSet::new(),
                last_device: 0,
                last_fg: 0,
                learning: false,
                update_tag: None,
                test_hooks,
                fake_rdp,
                debug_log: debug.then(|| dir.join("debug.log")),
            });
        });

        // Usage page 1 / usage 6 = keyboards. INPUTSINK: receive keys while not focused.
        let rid = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 6,
            dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
            hwndTarget: hwnd,
        };
        if RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
            DestroyWindow(hwnd);
            return;
        }
        add_tray(hwnd);
        // Unlock (fingerprint, PIN, password) and logon arrive as WM_WTSSESSION_CHANGE.
        WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
