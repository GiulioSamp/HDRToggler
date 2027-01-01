#![windows_subsystem = "windows"]

mod hdr;
mod ui;

use std::cell::RefCell;
use std::mem::size_of;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcess, INFINITE, SetEvent, SetProcessWorkingSetSize};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use hdr::Monitor;
use ui::{Gfx, ItemState};

const WM_TRAY: u32 = WM_APP + 1;
const ID_COLLAPSE: i32 = 50;
const MENU_OPEN: usize = 1;
const MENU_QUIT: usize = 2;
const ID_MONITOR: i32 = 100;
const TRAY_ID: u32 = 1;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1; // NINF_KEY

struct App {
    hwnd: HWND,
    /// Only alive while the panel is visible.
    gfx: Option<Gfx>,
    monitors: Vec<Monitor>,
    buttons: Vec<HWND>,
    collapse: HWND,
    hot: HWND,
    busy: Option<usize>,
    dpi: u32,
    anchor: POINT,
    hidden_at: u32,
    taskbar_created: u32,
    icon: HICON,
    bg_brush: HBRUSH,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Short borrow of the app state. Never call into Win32 from `f`: many calls re-enter the window procedure.
fn with<R>(f: impl FnOnce(&mut App) -> R) -> R {
    APP.with_borrow_mut(|a| f(a.as_mut().expect("app not initialised")))
}

fn lo(v: usize) -> u32 {
    (v & 0xFFFF) as u32
}

fn hi(v: usize) -> u32 {
    ((v >> 16) & 0xFFFF) as u32
}

fn main() {
    unsafe {
        // Single instance: a second launch asks the running one to show its panel, then exits.
        let Ok(show_signal) = CreateEventW(None, false, false, w!("HDRToggler.ShowPanel")) else { return };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = SetEvent(show_signal);
            return;
        }

        let instance = GetModuleHandleW(None).unwrap_or_default();
        let icon = LoadIconMetric(Some(instance.into()), PCWSTR(1 as _), LIM_SMALL).unwrap_or_default();
        let big_icon = LoadIconMetric(Some(instance.into()), PCWSTR(1 as _), LIM_LARGE).unwrap_or_default();

        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hIcon: big_icon,
            hIconSm: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("HDRTogglerPanel"),
            ..Default::default()
        };
        RegisterClassExW(&class);

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("HDRTogglerPanel"),
            w!("HDR Toggler"),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        ) else {
            return;
        };

        // Windows 11: rounded corners, dark frame, rust-tinted border. Ignored on Windows 10.
        let set = |attr: DWMWINDOWATTRIBUTE, value: u32| {
            let _ = DwmSetWindowAttribute(hwnd, attr, &value as *const u32 as _, 4);
        };
        set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0 as u32);
        set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
        set(DWMWA_BORDER_COLOR, 0x00222E3D); // COLORREF is 0x00BBGGRR

        let collapse = create_button(hwnd, ID_COLLAPSE, "Collapse to tray");

        APP.set(Some(App {
            hwnd,
            gfx: None,
            monitors: Vec::new(),
            buttons: Vec::new(),
            collapse,
            hot: HWND::default(),
            busy: None,
            dpi: 96,
            anchor: POINT::default(),
            hidden_at: 0,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            icon,
            bg_brush: CreateSolidBrush(COLORREF(rgb_to_colorref(ui::BG))),
        }));

        add_tray_icon();
        // Starts in the tray; pass --panel to open the panel on launch.
        refresh();
        if std::env::args().any(|a| a == "--panel") {
            show_panel(None);
        }

        let mut msg = MSG::default();
        loop {
            let wait = MsgWaitForMultipleObjects(Some(&[show_signal]), false, INFINITE, QS_ALLINPUT);
            if wait == WAIT_OBJECT_0 {
                show_panel(None);
                continue;
            }
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return;
                }
                if IsWindowVisible(hwnd).as_bool() && IsDialogMessageW(hwnd, &msg).as_bool() {
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

fn rgb_to_colorref(rgb: u32) -> u32 {
    ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF)
}

unsafe fn create_button(parent: HWND, id: i32, text: &str) -> HWND {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_NOPARENTNOTIFY,
            w!("BUTTON"),
            PCWSTR(text.as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(id as isize as _)),
            None,
            None,
        )
        .unwrap_or_default();
        let _ = SetWindowSubclass(hwnd, Some(button_proc), 1, 0);
        hwnd
    }
}

/// Hover tracking and hand cursor for the owner-drawn buttons.
unsafe extern "system" fn button_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEMOVE => {
                let previous = with(|a| std::mem::replace(&mut a.hot, hwnd));
                if previous != hwnd {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut track);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    if !previous.is_invalid() {
                        let _ = InvalidateRect(Some(previous), None, false);
                    }
                }
            }
            WM_MOUSELEAVE => {
                if with(|a| a.hot == hwnd && std::mem::take(&mut a.hot) == hwnd) {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            WM_SETCURSOR => {
                SetCursor(LoadCursorW(None, IDC_HAND).ok());
                return LRESULT(1);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

fn tray_data() -> NOTIFYICONDATAW {
    let (hwnd, icon) = with(|a| (a.hwnd, a.icon));
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon,
        Anonymous: NOTIFYICONDATAW_0 { uVersion: NOTIFYICON_VERSION_4 },
        ..Default::default()
    }
}

fn add_tray_icon() {
    let mut data = tray_data();
    fill_tip(&mut data);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &data);
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
    }
}

fn update_tray_tip() {
    let mut data = tray_data();
    data.uFlags = NIF_TIP | NIF_SHOWTIP;
    fill_tip(&mut data);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

fn fill_tip(data: &mut NOTIFYICONDATAW) {
    let text = with(|a| {
        let mut t = String::from("HDR Toggler");
        for m in &a.monitors {
            t.push_str(&format!("\n{}: {}", m.name, if m.hdr { "on" } else { "off" }));
        }
        t
    });
    // szTip holds 127 characters plus the terminator.
    for (slot, c) in data.szTip.iter_mut().zip(text.encode_utf16().take(127)) {
        *slot = c;
    }
}

/// Re-reads HDR state and syncs buttons, tray tooltip and paint.
fn refresh() {
    let monitors = hdr::monitors();
    let names: Vec<String> = monitors.iter().map(|m| format!("{}, {}", m.name, m.status())).collect();
    let (hwnd, old, count_changed) = with(|a| {
        let changed = a.monitors.len() != monitors.len();
        a.monitors = monitors;
        (a.hwnd, a.buttons.clone(), changed)
    });

    unsafe {
        if count_changed {
            let focused = old.contains(&GetFocus());
            for b in &old {
                let _ = DestroyWindow(*b);
            }
            let buttons: Vec<HWND> =
                names.iter().enumerate().map(|(i, n)| create_button(hwnd, ID_MONITOR + i as i32, n)).collect();
            with(|a| {
                a.hot = HWND::default();
                a.buttons = buttons;
            });
            layout();
            if focused {
                focus_first();
            }
        }
        // Window text doubles as the accessible name read by screen readers.
        let buttons = with(|a| a.buttons.clone());
        for (b, n) in buttons.iter().zip(&names) {
            let n: Vec<u16> = n.encode_utf16().chain([0]).collect();
            let _ = SetWindowTextW(*b, PCWSTR(n.as_ptr()));
            let _ = InvalidateRect(Some(*b), None, false);
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    update_tray_tip();
}

/// Sizes the panel and positions the buttons for the current DPI. Keeps the bottom-right corner fixed.
fn layout() {
    let (hwnd, dpi, n, buttons, collapse) = with(|a| (a.hwnd, a.dpi, a.monitors.len(), a.buttons.clone(), a.collapse));
    let size = ui::to_px((0.0, 0.0, ui::WIDTH, ui::panel_height(n)), dpi);
    unsafe {
        let _ = SetWindowPos(hwnd, None, 0, 0, size.right, size.bottom, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        for (i, b) in buttons.iter().enumerate() {
            let r = ui::to_px(ui::card_rect(i), dpi);
            let _ = MoveWindow(*b, r.left, r.top, r.right - r.left, r.bottom - r.top, true);
        }
        let r = ui::to_px(ui::collapse_rect(n), dpi);
        let _ = MoveWindow(collapse, r.left, r.top, r.right - r.left, r.bottom - r.top, true);
    }
    place();
}

/// Moves the panel next to the anchor point, kept inside that monitor's work area.
fn place() {
    let (hwnd, anchor, dpi) = with(|a| (a.hwnd, a.anchor, a.dpi));
    unsafe {
        let monitor = MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let work = info.rcWork;
        let mut r = RECT::default();
        let _ = GetWindowRect(hwnd, &mut r);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let m = (ui::EDGE_MARGIN * dpi as f32 / 96.0) as i32;
        let x = (anchor.x - w / 2).clamp(work.left + m, (work.right - w - m).max(work.left + m));
        let y = (anchor.y - h / 2).clamp(work.top + m, (work.bottom - h - m).max(work.top + m));
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Tray icon centre, or the cursor if the icon sits in the overflow area.
fn tray_anchor() -> POINT {
    let hwnd = with(|a| a.hwnd);
    unsafe {
        let id = NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: hwnd, uID: TRAY_ID, ..Default::default() };
        if let Ok(r) = Shell_NotifyIconGetRect(&id) {
            return POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        p
    }
}

fn show_panel(anchor: Option<POINT>) {
    let anchor = anchor.unwrap_or_else(tray_anchor);
    unsafe {
        let mut dpi = (96u32, 96u32);
        let _ = GetDpiForMonitor(MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut dpi.0, &mut dpi.1);
        let gfx = if with(|a| a.gfx.is_none()) { Gfx::new() } else { None };
        let hwnd = with(|a| {
            a.anchor = anchor;
            a.dpi = dpi.0;
            if gfx.is_some() {
                a.gfx = gfx;
            }
            a.hwnd
        });
        refresh();
        layout();
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        focus_first();
        // Focus rings appear only if the panel was opened from the keyboard.
        SendMessageW(hwnd, WM_CHANGEUISTATE, Some(WPARAM(UIS_INITIALIZE as usize)), None);
    }
}

fn focus_first() {
    let target = with(|a| a.buttons.first().copied().unwrap_or(a.collapse));
    unsafe {
        let _ = SetFocus(Some(target));
    }
}

fn hide_panel() {
    let hwnd = with(|a| {
        a.hidden_at = unsafe { GetTickCount() };
        a.hwnd
    });
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    // Idle in the tray with no graphics stack and a trimmed working set.
    let gfx = with(|a| a.gfx.take());
    drop(gfx);
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

fn toggle_monitor(i: usize) {
    let Some((m, button)) = with(|a| {
        if a.busy.is_some() {
            return None;
        }
        let m = a.monitors.get(i)?.clone();
        a.busy = Some(i);
        Some((m, a.buttons[i]))
    }) else {
        return;
    };
    unsafe {
        // Paint "Switching…" now: the mode change blocks for a moment.
        let _ = InvalidateRect(Some(button), None, false);
        let _ = UpdateWindow(button);
    }
    hdr::set_hdr(&m, !m.hdr);
    with(|a| a.busy = None);
    // Refreshed on failure too, so the panel always shows the real state.
    refresh();
}

/// Right-click menu on the tray icon: the only way to exit.
fn tray_menu(at: POINT) {
    let hwnd = with(|a| a.hwnd);
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open panel"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit HDR Toggler"));
        // Without the foreground the menu would not close when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RIGHTALIGN;
        let choice = TrackPopupMenu(menu, flags, at.x, at.y, None, hwnd, None).0 as usize;
        let _ = DestroyMenu(menu);
        match choice {
            MENU_OPEN => show_panel(Some(at)),
            MENU_QUIT => quit(),
            _ => {}
        }
    }
}

fn quit() {
    let data = tray_data();
    let hwnd = with(|a| a.hwnd);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        let _ = DestroyWindow(hwnd);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let ready = APP.with_borrow(|a| a.is_some());
        if !ready {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        match msg {
            WM_TRAY => {
                let event = lo(lp.0 as usize);
                let anchor = POINT { x: lo(wp.0) as i16 as i32, y: hi(wp.0) as i16 as i32 };
                if event == WM_CONTEXTMENU {
                    tray_menu(anchor);
                } else if event == NIN_SELECT || event == NIN_KEYSELECT {
                    let just_hidden = with(|a| GetTickCount().wrapping_sub(a.hidden_at) < 300);
                    if IsWindowVisible(hwnd).as_bool() {
                        hide_panel();
                    } else if !just_hidden {
                        // A click on the icon first deactivates the open panel; don't reopen it.
                        show_panel(Some(anchor));
                    }
                }
                LRESULT(0)
            }
            WM_ACTIVATE => {
                if lo(wp.0) == WA_INACTIVE {
                    hide_panel();
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                let (id, code) = (lo(wp.0) as i32, hi(wp.0));
                match id {
                    _ if code != BN_CLICKED => {}
                    1 => {
                        // IDOK from Enter: click whichever button has focus.
                        let focused = GetFocus();
                        if !focused.is_invalid() && focused != hwnd {
                            SendMessageW(focused, BM_CLICK, None, None);
                        }
                    }
                    2 => hide_panel(), // IDCANCEL from Escape
                    ID_COLLAPSE => hide_panel(),
                    id if id >= ID_MONITOR => toggle_monitor((id - ID_MONITOR) as usize),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_DRAWITEM => {
                let item = &*(lp.0 as *const DRAWITEMSTRUCT);
                let id = item.CtlID as i32;
                with(|a| {
                    let st = ItemState {
                        hot: a.hot == item.hwndItem,
                        pressed: item.itemState.0 & ODS_SELECTED.0 != 0,
                        focus: item.itemState.0 & ODS_FOCUS.0 != 0 && item.itemState.0 & ODS_NOFOCUSRECT.0 == 0,
                    };
                    let Some(gfx) = a.gfx.as_mut() else { return };
                    if id == ID_COLLAPSE {
                        gfx.paint_collapse(item.hDC, &item.rcItem, a.dpi, &st);
                    } else if let Some(m) = a.monitors.get((id - ID_MONITOR) as usize) {
                        let busy = a.busy == Some((id - ID_MONITOR) as usize);
                        gfx.paint_card(item.hDC, &item.rcItem, a.dpi, m, busy, &st);
                    }
                });
                LRESULT(1)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                with(|a| {
                    if let Some(gfx) = a.gfx.as_mut() {
                        gfx.paint_panel(hdc, &rc, a.dpi, &a.monitors);
                    }
                });
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_CTLCOLORBTN => LRESULT(with(|a| a.bg_brush.0 as isize)),
            WM_DISPLAYCHANGE => {
                // HDR toggled elsewhere (Win+Alt+B, Settings) or a monitor plugged in or out.
                refresh();
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let dpi = hi(wp.0);
                if with(|a| std::mem::replace(&mut a.dpi, dpi) != dpi) {
                    layout();
                    let _ = InvalidateRect(Some(hwnd), None, true);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ if msg == with(|a| a.taskbar_created) => {
                // Explorer restarted: the tray icon is gone, add it back.
                add_tray_icon();
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
