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

use config::Config;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, LoadKeyboardLayoutW};
use windows_sys::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWINPUTDEVICE,
    RAWINPUTHEADER, RIDEV_INPUTSINK, RIDI_DEVICENAME, RID_HEADER,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetForegroundWindow, GetMessageW, GetSystemMetrics,
    GetWindowThreadProcessId, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW,
    SetForegroundWindow, TrackPopupMenu, TranslateMessage, IDI_APPLICATION, MF_STRING, MSG,
    SM_REMOTESESSION, TPM_RIGHTBUTTON, WM_APP, WM_COMMAND, WM_DESTROY, WM_INPUT,
    WM_INPUTLANGCHANGEREQUEST, WM_RBUTTONUP, WNDCLASSW,
};

const WM_TRAY: u32 = WM_APP + 1;
const ID_EXIT: usize = 1;
const TRAY_ID: u32 = 1;

struct State {
    cfg: Config,
    /// Raw input device handle -> device path.
    names: HashMap<usize, String>,
    /// KLID -> loaded keyboard layout handle (0 = not installed).
    hkls: HashMap<String, usize>,
    /// Device that sent the last key; layout is only touched when this changes.
    last_device: usize,
    debug_log: Option<PathBuf>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_default()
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

/// Posts a layout change to the focused window, only if it is not already using it.
unsafe fn apply_layout(s: &mut State, klid: &str) {
    let hkl = *s
        .hkls
        .entry(klid.to_string())
        .or_insert_with(|| LoadKeyboardLayoutW(wide(klid).as_ptr(), 0) as usize);
    let fg = GetForegroundWindow();
    if hkl == 0 || fg.is_null() {
        return;
    }
    let thread = GetWindowThreadProcessId(fg, null_mut());
    if GetKeyboardLayout(thread) as usize != hkl {
        PostMessageW(fg, WM_INPUTLANGCHANGEREQUEST, 0, hkl as LPARAM);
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
    let device = header.hDevice as usize;
    STATE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(s) = guard.as_mut() else { return };
        if device == s.last_device {
            return;
        }
        s.last_device = device;
        // In an RDP session the layout follows the remote client: never touch it.
        if GetSystemMetrics(SM_REMOTESESSION) != 0 {
            return;
        }
        let name = s
            .names
            .entry(device)
            .or_insert_with(|| device_name(header.hDevice))
            .clone();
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

unsafe fn add_tray(hwnd: HWND) {
    let mut nid = tray_data(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
    for (dst, src) in nid.szTip.iter_mut().zip(wide("Keyboard Layout Per Device")) {
        *dst = src;
    }
    Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn remove_tray(hwnd: HWND) {
    Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
}

unsafe fn show_menu(hwnd: HWND) {
    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, ID_EXIT, wide("Exit").as_ptr());
    // Required so the menu closes when the user clicks elsewhere.
    SetForegroundWindow(hwnd);
    TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null());
    DestroyMenu(menu);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_INPUT => {
            on_input(lp);
            // Raw input must always reach DefWindowProc for cleanup.
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_TRAY if lp as u32 == WM_RBUTTONUP => {
            show_menu(hwnd);
            0
        }
        WM_COMMAND if (wp & 0xFFFF) == ID_EXIT => {
            DestroyWindow(hwnd);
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
    let dir = exe_dir();
    let cfg = std::fs::read_to_string(dir.join("layouts.ini")).unwrap_or_default();
    let debug = std::env::args().any(|a| a == "--debug");
    STATE.with(|cell| {
        *cell.borrow_mut() = Some(State {
            cfg: Config::parse(&cfg),
            names: HashMap::new(),
            hkls: HashMap::new(),
            last_device: 0,
            debug_log: debug.then(|| dir.join("debug.log")),
        });
    });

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

        // Usage page 1 / usage 6 = keyboards. INPUTSINK: receive keys while not focused.
        let rid = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 6,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        };
        if RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
            DestroyWindow(hwnd);
            return;
        }
        add_tray(hwnd);

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
