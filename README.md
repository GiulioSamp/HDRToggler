# HDR Toggler

A tiny Windows system tray utility that lets you toggle HDR on and off **per monitor**.

Now in the **Rust Treatment Edition**: rewritten from C#/WPF to Rust and raw Win32. A ~200 KB exe with no runtime, using about 3 MB of memory while it sits in the tray.

## The problem

The Windows 10 and 11 Xbox Game Bar shortcut (Win+Alt+B) only toggles HDR globally: enable it and it turns on for every display at once. This is frustrating in multi-monitor setups where one screen is HDR-capable and another is not, or where you only want HDR on a specific display.

Existing tools like *Quick HDR* only support the primary monitor.

## What HDR Toggler does

- Sits quietly in the system tray
- Detects all HDR-capable monitors on your system
- Lets you toggle HDR independently on each display with a single click
- Follows HDR changes made elsewhere (Win+Alt+B, Settings, plugging monitors in or out)
- Tray tooltip lists each display and its HDR state

## Requirements

- Windows 10 (version 1803+) or Windows 11
- At least one HDR-capable monitor

## Usage

Download `HDRToggler.zip` from the [latest release](https://github.com/GiulioSamp/HDRToggler/releases/latest), unzip it and run `HDRToggler.exe`. Nothing to install. The app starts in the system tray; left-click the icon to open the panel. Launch with `--panel` to open the panel immediately.

| Action | Result |
|---|---|
| Run the exe | Starts in the system tray (or shows the panel, if already running) |
| Run with `--panel` | Opens the panel immediately |
| Left-click the tray icon | Opens or closes the panel |
| Click a monitor card | Toggles HDR on that display |
| Tab / arrow keys, Space or Enter | Move between cards and toggle |
| Collapse button, Esc or click elsewhere | Collapses the panel back to the tray |
| Right-click the tray icon | Menu with Open panel and Quit |

## Building

Requires the Rust MSVC toolchain and the Windows SDK (for `rc.exe`).

```
cargo build --release
```

The exe lands in `target\release\HDRToggler.exe`.

## Stack

- Rust, [`windows`](https://crates.io/crates/windows) crate
- Raw Win32 window and owner-drawn buttons, painted with GDI+
- Win32 `DisplayConfig` API (`DisplayConfigGetDeviceInfo` / `DisplayConfigSetDeviceInfo`)
