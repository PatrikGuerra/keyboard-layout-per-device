<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
  <img src="assets/logo-light.svg" alt="Keyboard Layout Per Device" width="480">
</picture>

**Each keyboard gets its own layout. Automatically.**

[![CI](https://github.com/PatrikGuerra/keyboard-layout-per-device/actions/workflows/ci.yml/badge.svg)](https://github.com/PatrikGuerra/keyboard-layout-per-device/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/PatrikGuerra/keyboard-layout-per-device?color=4338CA)](https://github.com/PatrikGuerra/keyboard-layout-per-device/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-7C3AED.svg)](LICENSE)
![Platform: Windows](https://img.shields.io/badge/platform-Windows-0078D4)
![Made with Rust](https://img.shields.io/badge/made%20with-Rust-DEA584)

[Download](https://github.com/PatrikGuerra/keyboard-layout-per-device/releases/latest) · [Setup](#setup) · [Português](README.pt-BR.md)

</div>

---

## The problem

You use more than one keyboard. The laptop is Portuguese (ABNT2), the USB one is US. Windows keeps a single layout per language or per window, so you switch by hand, every time. Remote Desktop (RDP) and reboots make it worse.

## The fix

Keyboard Layout Per Device watches **which physical keyboard** sends a key and switches the layout of the focused window to the one you chose for that keyboard.

| You press a key on | The layout becomes |
|---|---|
| Laptop keyboard | Portuguese (Brazil ABNT2) |
| USB keyboard | English (US) |

## Highlights

| | |
|---|---|
| **Tiny** | One `.exe`, about 170 KB and 1.5 MB of memory |
| **Zero setup cost** | No installer, no runtime, no admin rights |
| **Private** | Reads only the keyboard's identity, never the keys. No network, except when you click **Check for updates** |
| **Polite** | Changes the focused window only. The Windows default language stays as it is |
| **RDP aware** | Does nothing inside a Remote Desktop session, where the layout follows the remote client |
| **Any layout** | Works with two layouts of the same language, such as ABNT and ABNT2 |

## Setup

1. Download `keyboard-layout-per-device-vX.Y.Z-x86_64-pc-windows-msvc.exe` from the [latest release](https://github.com/PatrikGuerra/keyboard-layout-per-device/releases/latest). A `.sha256` file next to it lets you check the download.
2. Put it in a folder you can write to, for example `C:\Tools\KeyboardLayoutPerDevice`, and rename it to `keyboard-layout-per-device.exe`. A fixed name keeps **Start with Windows** working after updates. The `layouts.ini` file is saved next to it.
3. Run it. A tray icon appears. The exe is not code signed, so SmartScreen may warn you.

Every layout you want must already be installed in Windows (Settings > Time & language > Language & region).

### Teach it your keyboards

1. On the first keyboard, switch to the layout you want for it (for example `Win+Space`).
2. Right-click the tray icon and choose **Learn next keyboard**.
3. Press any key on that keyboard.
4. Repeat for the other keyboards.

Done. Right-click the tray icon and choose **Start with Windows** to keep it running after a reboot.

### Tray menu

| Item | What it does |
|---|---|
| Learn next keyboard | Saves the current layout for the next keyboard you type on |
| Open layouts.ini | Opens the settings file. Changes apply when you switch keyboard |
| Start with Windows | Adds or removes the app from your user startup |
| Check for updates | Asks GitHub for the latest release, only when you click. A balloon says if you are up to date. If a newer version exists, click the balloon or **Download vX.Y.Z** in this menu to open the release page |
| Exit | Closes the app |

## Configuration

`layouts.ini` has one line per keyboard: the device path, then the layout code (KLID, 8 hex digits).

```ini
# keyboard device path = layout KLID
\\?\hid#vid_046d&pid_c31c#7&2a3f&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd} = 00010416
\\?\hid#vid_04d9&pid_0169#7&1c8d&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd} = 00000409
```

| KLID | Layout |
|---|---|
| `00010416` | Portuguese (Brazil ABNT2) |
| `00000416` | Portuguese (Brazil ABNT) |
| `00000409` | English (US) |
| `00020409` | English (US International) |

The file is easy to copy to another PC, but device paths differ between machines. Use **Learn next keyboard** there.

Run the exe with `--debug` to write `debug.log` next to it. It lists each keyboard it sees and the layout it picked.

### Remote Desktop (RDP)

In a Remote Desktop session Windows shows a single virtual keyboard, so the physical keyboard of the client is not visible. The layout is chosen **per client computer** instead. A line starts with `rdp:` and the client computer name (lower case), or `rdp:*` for any client:

```ini
rdp:laptop-a = 00000409
rdp:* = 00010416
```

- Connect with RDP, then use **Learn next keyboard** and press a key. The line `rdp:<client name>` is saved with the layout you have at that moment.
- With no matching line, the app does nothing in the RDP session and the layout follows the client, as Windows does by default.
- Keys typed at the physical keyboard of this PC keep using the device lines.
- This was tested with a simulated client name, not with a real RDP connection.

## How it works

```
key pressed
  -> Windows sends WM_INPUT (Raw Input) with the keyboard's handle
  -> the app resolves the keyboard's device path
  -> looks up its layout in layouts.ini
  -> if the focused window uses another layout,
     it posts WM_INPUTLANGCHANGEREQUEST to that window
```

Design notes and phases: [PLAN.md](PLAN.md) (Portuguese).

## Known limits

- The first key typed right after changing keyboard may still use the old layout. Windows delivers the key before the change is processed.
- A keyboard with no line in `layouts.ini` is left alone. A layout that is in `layouts.ini` but not installed in Windows is skipped, with a one-time warning.
- If you change the layout by hand, it stays until you type on another keyboard or switch window.
- Only one copy runs per user. Opening it again shows an "Already running" notice.

### Cases the app cannot fix

| Case | What happens | What to do |
|---|---|---|
| A USB keyboard moved to another port | Many keyboards get a new device path | Learn it again on the new port |
| A Bluetooth keyboard paired again | The device path may change | Learn it again |
| Two keyboards on one wireless receiver | They may look like a single keyboard | Use one layout for both |
| Keys sent by software (Synergy, Input Leap, Mouse Without Borders, AutoHotkey, on-screen keyboard) | No physical keyboard sends them, so nothing switches | Switch by hand |
| Windows running as administrator | Windows blocks the request from a normal app | Run this app as administrator too |
| Games, mostly in full screen | Many ignore layout requests | Switch before starting the game |
| Start menu, search, Store apps, consoles and terminals | Not tested | Report what you see |
| Antivirus | May flag an app that watches keyboards | The source is open. The only network call is the update check you click, to `api.github.com`, and it sends no data about you |
| Two keyboards on the same RDP client computer | Windows shows one virtual keyboard in a Remote Desktop session, so they get the same layout | Use one layout per client computer |

## Build from source

```
cargo build --release
```

The binary is `target/release/keyboard-layout-per-device.exe`. CI on GitHub Actions runs `cargo fmt`, `clippy` and `cargo test`, builds the exe on Windows and reports its size and memory. Pushing a tag like `v0.2.0` publishes a release.

## Prior art

Inspired by [RightKeyboard](https://github.com/gmcouto/RightKeyboard) and the [CodeProject article](http://www.codeproject.com/Articles/20994/Using-multiple-keyboards-with-different-layouts-on) it is based on. This project is a new implementation in Rust.

## License

[MIT](LICENSE) © 2026 Patrik Guerra
