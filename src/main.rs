//! Switches the keyboard layout of the focused window depending on which physical
//! keyboard sent the key. Only the keyboard identity is read, never the key itself.
#![windows_subsystem = "windows"]

mod config;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::io::Write;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::time::SystemTime;

use config::{klid_from_simple_hkl, Config};
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ActivateKeyboardLayout, GetKeyboardLayout, GetKeyboardLayoutNameW, LoadKeyboardLayoutW, HKL,
};
use windows_sys::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWINPUTDEVICE,
    RAWINPUTHEADER, RIDEV_INPUTSINK, RIDI_DEVICENAME, RID_HEADER,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetMessageW,
    GetSystemMetrics, GetWindowThreadProcessId, LoadIconW, PostMessageW, PostQuitMessage,
    RegisterClassW, SetForegroundWindow, TrackPopupMenu, TranslateMessage, GUITHREADINFO, HICON,
    IDI_APPLICATION, MF_CHECKED, MF_SEPARATOR, MF_STRING, MSG, SM_REMOTESESSION, SW_SHOWNORMAL,
    TPM_RIGHTBUTTON, WM_APP, WM_COMMAND, WM_DESTROY, WM_INPUT, WM_INPUTLANGCHANGEREQUEST,
    WM_RBUTTONUP, WNDCLASSW,
};

const WM_TRAY: u32 = WM_APP + 1;
/// Test hook (`--test-hooks` only): wParam = fake keyboard id that "sent a key".
const WM_TEST_KEY: u32 = WM_APP + 2;
// Win32 values, declared here to avoid extra windows-sys features.
const WM_INPUT_DEVICE_CHANGE: u32 = 0x00FE;
const WM_POWERBROADCAST: u32 = 0x0218;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
const RIDEV_DEVNOTIFY: u32 = 0x0000_2000;
const NOTIFY_FOR_THIS_SESSION: u32 = 0;

#[link(name = "wtsapi32")]
extern "system" {
    fn WTSRegisterSessionNotification(hwnd: HWND, flags: u32) -> i32;
}
const ID_LEARN: usize = 1;
const ID_CONFIG: usize = 2;
const ID_STARTUP: usize = 3;
const ID_EXIT: usize = 4;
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
    /// KLID -> loaded keyboard layout handle (0 = not installed).
    hkls: HashMap<String, usize>,
    /// Device that sent the last key; layout is only touched when this changes.
    last_device: usize,
    /// Foreground window at the last key; a new window gets the layout checked again.
    last_fg: usize,
    learning: bool,
    /// `--test-hooks`: accept WM_TEST_KEY messages that play a fake keyboard.
    test_hooks: bool,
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
    if std::fs::write(&s.cfg_path, s.cfg.render()).is_ok() {
        s.cfg_mtime = mtime(&s.cfg_path);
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
            log(s, &format!("forget (devices: {devices})"));
        }
    });
}

/// Posts a layout change to the focused window, only if it is not already using it.
unsafe fn apply_layout(s: &mut State, klid: &str) {
    let hkl = *s
        .hkls
        .entry(klid.to_string())
        .or_insert_with(|| LoadKeyboardLayoutW(wide(klid).as_ptr(), 0) as usize);
    let fg = GetForegroundWindow();
    if hkl == 0 || fg.is_null() {
        log(s, &format!("skip: hkl={hkl:#x} foreground={fg:?}"));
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
        // In an RDP session the layout follows the remote client: never touch it.
        // Forget the last keyboard so the first key after the session re-applies the layout.
        if GetSystemMetrics(SM_REMOTESESSION) != 0 {
            s.last_device = 0;
            return;
        }
        let name = s
            .names
            .entry(device)
            .or_insert_with(|| {
                if fake {
                    format!("fake-{device}")
                } else {
                    device_name(device as *mut c_void)
                }
            })
            .clone();
        if s.learning {
            learn(s, &name);
            s.last_device = device;
            return;
        }
        s.last_device = device;
        reload_if_changed(s);
        let klid = s.cfg.get(&name).map(str::to_string);
        log(s, &format!("device {name} -> {klid:?}"));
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
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, ID_EXIT, wide("Exit").as_ptr());
    // Required so the menu closes when the user clicks elsewhere.
    SetForegroundWindow(hwnd);
    TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null());
    DestroyMenu(menu);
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
        ID_EXIT => {
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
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
    let dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_default();
    let cfg_path = dir.join("layouts.ini");
    let debug = std::env::args().any(|a| a == "--debug");
    let test_hooks = std::env::args().any(|a| a == "--test-hooks");

    unsafe {
        let hinst = GetModuleHandleW(null());
        let class = wide("KeyboardLayoutPerDevice");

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
                last_device: 0,
                last_fg: 0,
                learning: false,
                test_hooks,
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
