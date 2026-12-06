# Keyboard Layout Per Device

[PortuguÃªs](README.pt-BR.md)

A tiny Windows tray app that switches the keyboard layout depending on **which physical keyboard** you type on.

Example: your laptop keyboard is Portuguese (ABNT2) and the USB keyboard is US. Press a key on the USB keyboard and the layout becomes US. Press a key on the laptop and it goes back to ABNT2.

Windows cannot do this alone: it only remembers a layout per language or per window.

- Single `.exe`, about 170 KB, about 1.5 MB of private memory, no installer, no runtime, no admin rights, no network.
- Only the **identity** of the keyboard is read (Windows Raw Input). Keys you type are never read or stored.
- Changes the layout of the focused window only. The Windows default language is not touched.
- Does nothing inside a Remote Desktop (RDP) session, where the layout follows the remote client.

## Install

1. Download `keyboard-layout-per-device.exe` from the [latest release](../../releases/latest) (or from a CI run's artifacts).
2. Put it in a folder you can write to (for example `C:\Tools\KeyboardLayoutPerDevice`). `layouts.ini` is saved next to it.
3. Run it. A tray icon appears. The exe is not code signed, so Windows SmartScreen may warn you.

## Set up each keyboard

You need every layout you want already installed in Windows (Settings > Time & language > Language & region).

1. On the first keyboard, switch to the layout you want for it (for example with `Win+Space`).
2. Right-click the tray icon and choose **Learn next keyboard**.
3. Press any key on that keyboard. The pair (keyboard, layout) is saved.
4. Repeat for the other keyboards.

From then on the layout follows the keyboard you use. Right-click the tray icon for **Start with Windows**.

### `layouts.ini`

```ini
# keyboard device path = layout KLID (8 hex digits)
\\?\hid#vid_046d&pid_c31c#7&2a3f&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd} = 00010416
\\?\hid#vid_04d9&pid_0169#7&1c8d&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd} = 00000409
```

`00010416` is Portuguese (Brazil ABNT2) and `00000409` is US. Edits are picked up when you change keyboard. Run the exe with `--debug` to write `debug.log` next to it.

## Limits

- The first key typed right after changing keyboard may still use the old layout. Windows delivers the key before the layout change is processed.
- Some windows ignore layout change requests (some games, windows running as administrator when this app is not).
- A keyboard that has no line in `layouts.ini` is left alone.
- When you change the layout by hand, it stays until you start typing on another keyboard.

## Build

```
cargo build --release
```

CI (GitHub Actions) runs `cargo fmt`, `clippy`, `cargo test` and builds the exe on Windows. Pushing a tag like `v0.1.0` publishes a release.

Design notes: [PLAN.md](PLAN.md) (Portuguese). License: [MIT](LICENSE).
