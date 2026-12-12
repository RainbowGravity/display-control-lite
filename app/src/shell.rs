//! Tray icon, autostart (HKCU Run key) and single-instance guard.

use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "DisplayControlLite";
pub const WINDOW_TITLE: &str = "Display Control Lite";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub struct Tray {
    _icon: TrayIcon,
    pub open_id: tray_icon::menu::MenuId,
    pub quit_id: tray_icon::menu::MenuId,
    open: MenuItem,
    quit: MenuItem,
}

impl Tray {
    pub fn new(tooltip: &str, open_label: &str, quit_label: &str) -> Option<Self> {
        let open = MenuItem::new(open_label, true, None);
        let quit = MenuItem::new(quit_label, true, None);
        let menu = Menu::new();
        menu.append(&open).ok()?;
        menu.append(&quit).ok()?;
        let icon = Icon::from_resource(1, Some((32, 32))).ok()?;
        let tray = TrayIconBuilder::new()
            .with_tooltip(tooltip)
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .ok()?;
        Some(Tray { _icon: tray, open_id: open.id().clone(), quit_id: quit.id().clone(), open, quit })
    }

    pub fn relabel(&self, open_label: &str, quit_label: &str) {
        self.open.set_text(open_label);
        self.quit.set_text(quit_label);
    }
}

pub enum TrayAction {
    Show,
    Quit,
}

/// Route tray + menu events to `f` (called on the tray's thread; marshal to the UI thread yourself).
pub fn on_tray(open: tray_icon::menu::MenuId, quit: tray_icon::menu::MenuId, f: impl Fn(TrayAction) + Send + Sync + Clone + 'static) {
    let g = f.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            g(TrayAction::Show);
        }
    }));
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        if e.id == open {
            f(TrayAction::Show);
        } else if e.id == quit {
            f(TrayAction::Quit);
        }
    })));
}

pub fn autostart_enabled() -> bool {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let mut size = 0u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide(RUN_VALUE).as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        )
    };
    r == 0
}

pub fn set_autostart(on: bool) -> bool {
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return false };
            let cmd = wide(&format!("\"{}\" --minimized", exe.display()));
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide(RUN_KEY).as_ptr(),
                wide(RUN_VALUE).as_ptr(),
                REG_SZ,
                cmd.as_ptr().cast(),
                (cmd.len() * 2) as u32,
            ) == 0
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(RUN_VALUE).as_ptr()) == 0
        }
    }
}

/// Returns false (after focusing the running window) if another instance is already running.
pub fn claim_single_instance() -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW};
    unsafe {
        let _ = CreateMutexW(std::ptr::null(), 0, wide("Local\\DisplayControlLite.SingleInstance").as_ptr());
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return true; // keep the mutex for the life of the process
        }
        let hwnd = FindWindowW(std::ptr::null(), wide(WINDOW_TITLE).as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_SHOW);
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
        false
    }
}

/// One-time move from the app's previous name ("Monitor Control"): settings folder,
/// autostart entry, Start-menu shortcut and notification registration. Safe to call on
/// every start; does nothing once the old traces are gone.
pub fn migrate_from_old_name() {
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    const OLD_RUN_VALUE: &str = "MonitorControl";
    let Some(appdata) = std::env::var_os("APPDATA").map(std::path::PathBuf::from) else { return };

    let (old_dir, new_dir) = (appdata.join("MonitorControl"), crate::config::data_dir());
    if old_dir.is_dir() && !new_dir.exists() {
        let _ = std::fs::rename(&old_dir, &new_dir);
    }
    let _ = std::fs::remove_file(appdata.join("Microsoft\\Windows\\Start Menu\\Programs\\Monitor Control.lnk"));
    unsafe {
        let mut size = 0u32;
        let run = wide(RUN_KEY);
        let old = wide(OLD_RUN_VALUE);
        let had_autostart = RegGetValueW(HKEY_CURRENT_USER, run.as_ptr(), old.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) == 0;
        if had_autostart {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, run.as_ptr(), old.as_ptr());
            set_autostart(true);
        }
        RegDeleteTreeW(HKEY_CURRENT_USER, wide("Software\\Classes\\AppUserModelId\\MonitorControl.Desktop").as_ptr());
    }
}
