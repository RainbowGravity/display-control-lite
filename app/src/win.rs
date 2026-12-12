//! Windows 11 integration: dark title bar matching the theme, Mica backdrop.

use slint::ComponentHandle;

use crate::MainWindow;

pub fn system_is_dark() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
        let key: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0".encode_utf16().collect();
        let val: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
        let mut data: u32 = 1;
        let mut size = 4u32;
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                val.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&mut data as *mut u32).cast(),
                &mut size,
            )
        };
        return r == 0 && data == 0;
    }
    #[allow(unreachable_code)]
    false
}

/// 0 = follow Windows, 1 = light, 2 = dark
pub fn resolve_dark(theme: i32) -> bool {
    match theme {
        1 => false,
        2 => true,
        _ => system_is_dark(),
    }
}

#[cfg(windows)]
fn hwnd(ui: &MainWindow) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = ui.window().window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

pub fn apply_theme(ui: &MainWindow, theme: i32) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE};
        let Some(h) = hwnd(ui) else { return };
        let dark = resolve_dark(theme) as i32;
        // 2 = DWMSBT_MAINWINDOW (Mica)
        let backdrop: i32 = 2;
        unsafe {
            DwmSetWindowAttribute(h as _, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&dark as *const i32).cast(), 4);
            DwmSetWindowAttribute(h as _, DWMWA_SYSTEMBACKDROP_TYPE as u32, (&backdrop as *const i32).cast(), 4);
        }
    }
}

pub fn setup(ui: &MainWindow, theme: i32) {
    apply_theme(ui, theme);
}

/// Show the window and bring it to the front, even when triggered from the
/// background (G key): borrow the foreground thread's input state for the switch.
pub fn bring_to_front(ui: &MainWindow) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, SetForegroundWindow, ShowWindow,
            SW_RESTORE,
        };
        let Some(h) = hwnd(ui) else { return };
        let h = h as windows_sys::Win32::Foundation::HWND;
        unsafe {
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
            let fg = GetForegroundWindow();
            let fg_thread = GetWindowThreadProcessId(fg, std::ptr::null_mut());
            let me = GetCurrentThreadId();
            let attach = fg_thread != 0 && fg_thread != me;
            if attach {
                AttachThreadInput(fg_thread, me, 1);
            }
            BringWindowToTop(h);
            SetForegroundWindow(h);
            if attach {
                AttachThreadInput(fg_thread, me, 0);
            }
        }
    }
}
