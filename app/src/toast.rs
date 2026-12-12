//! Windows toast notifications (WinRT) for an unpackaged app.
//!
//! The app registers an AppUserModelID under HKCU so Windows shows its name and icon,
//! and handles button clicks in-process via the toast's `Activated` event
//! (the app always runs in the tray, so no COM activator is needed).

use std::path::Path;

use windows::core::{Interface, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{
    ToastActivatedEventArgs, ToastNotification, ToastNotificationManager, ToastNotificationPriority, ToastNotifier,
};

pub const AUMID: &str = "DisplayControlLite.Desktop";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Register the AppUserModelID (display name + icon) for this user and adopt it for the process.
pub fn register(icon_png: &Path) {
    use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    let key = wide(&format!("Software\\Classes\\AppUserModelId\\{AUMID}"));
    let set = |name: &str, value: &str| {
        let v = wide(value);
        unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), wide(name).as_ptr(), REG_SZ, v.as_ptr().cast(), (v.len() * 2) as u32);
        }
    };
    set("DisplayName", "Display Control Lite");
    set("IconUri", &icon_png.display().to_string());
    unsafe { SetCurrentProcessExplicitAppUserModelID(wide(AUMID).as_ptr()) };
}

/// Banners need a Start-menu shortcut carrying the AppUserModelID (registry alone only
/// lands toasts in the notification centre). Creates/updates
/// `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Display Control Lite.lnk`.
pub fn ensure_shortcut() -> windows::core::Result<()> {
    use std::mem::ManuallyDrop;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
    use windows::Win32::System::Com::CoTaskMemAlloc;
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ};
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    let Ok(exe) = std::env::current_exe() else { return Ok(()) };
    let Some(appdata) = std::env::var_os("APPDATA") else { return Ok(()) };
    let lnk = std::path::PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs\\Display Control Lite.lnk");
    let lnk_w = wide(&lnk.display().to_string());
    let exe_w = wide(&exe.display().to_string());
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        if lnk.exists() && file.Load(PCWSTR(lnk_w.as_ptr()), STGM_READ).is_ok() {
            let mut buf = [0u16; 1024];
            if link.GetPath(&mut buf, std::ptr::null_mut(), 0).is_ok() {
                let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
                let same_exe = String::from_utf16_lossy(&buf[..n]).eq_ignore_ascii_case(&exe.display().to_string());
                // the AppUserModelID must match too, or banners stop showing
                let same_id = link.cast::<IPropertyStore>().ok().and_then(|st| st.GetValue(&PKEY_AppUserModel_ID).ok()).map_or(false, |mut pv| {
                    let ok = pv.Anonymous.Anonymous.vt == VT_LPWSTR
                        && pv.Anonymous.Anonymous.Anonymous.pwszVal.to_string().map_or(false, |s| s == AUMID);
                    let _ = PropVariantClear(&mut pv);
                    ok
                });
                if same_exe && same_id {
                    return Ok(()); // already ours and up to date
                }
            }
        }
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(PCWSTR(exe_w.as_ptr()))?;
        if let Some(dir) = exe.parent() {
            link.SetWorkingDirectory(PCWSTR(wide(&dir.display().to_string()).as_ptr()))?;
        }
        let store: IPropertyStore = link.cast()?;
        // VT_LPWSTR PROPVARIANT; the string is CoTaskMem-allocated so PropVariantClear can free it
        let id = wide(AUMID);
        let mem = CoTaskMemAlloc(id.len() * 2) as *mut u16;
        if mem.is_null() {
            return Ok(());
        }
        std::ptr::copy_nonoverlapping(id.as_ptr(), mem, id.len());
        let mut pv = PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_LPWSTR,
                    Anonymous: PROPVARIANT_0_0_0 { pwszVal: PWSTR(mem) },
                    ..Default::default()
                }),
            },
        };
        let r = store.SetValue(&PKEY_AppUserModel_ID, &pv);
        let _ = PropVariantClear(&mut pv);
        r?;
        store.Commit()?;
        link.cast::<IPersistFile>()?.Save(PCWSTR(lnk_w.as_ptr()), true)?;
    }
    Ok(())
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub struct Button {
    pub arg: &'static str,
    pub label: String,
}

pub struct Toaster {
    notifier: ToastNotifier,
    current: Option<ToastNotification>,
}

impl Toaster {
    pub fn new() -> windows::core::Result<Self> {
        Ok(Toaster { notifier: ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?, current: None })
    }

    /// Show a persistent, high-priority reminder (replaces the previous one).
    /// `on_action` gets the clicked button's `arg`, or "open" for a click on the body.
    pub fn show(
        &mut self,
        title: &str,
        body: &[String],
        buttons: &[Button],
        on_action: impl Fn(String) + Send + Sync + 'static,
    ) -> windows::core::Result<()> {
        self.hide();
        let texts: String = std::iter::once(title)
            .chain(body.iter().map(String::as_str))
            .take(3) // ToastGeneric shows at most three text lines
            .map(|t| format!("<text>{}</text>", escape(t)))
            .collect();
        let actions: String = buttons
            .iter()
            .map(|b| format!(r#"<action content="{}" arguments="{}" activationType="foreground"/>"#, escape(&b.label), b.arg))
            .collect();
        // "reminder" keeps the toast on screen until the user answers
        let xml = format!(
            r#"<toast scenario="reminder" launch="open"><visual><binding template="ToastGeneric">{texts}</binding></visual><actions>{actions}</actions><audio src="ms-winsoundevent:Notification.Reminder"/></toast>"#
        );
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        toast.SetTag(&HSTRING::from("panel-protect"))?;
        let _ = toast.SetPriority(ToastNotificationPriority::High);
        toast.Activated(&TypedEventHandler::new(move |_, args: windows::core::Ref<windows::core::IInspectable>| {
            let arg = args
                .as_ref()
                .and_then(|a| a.cast::<ToastActivatedEventArgs>().ok())
                .and_then(|a| a.Arguments().ok())
                .map(|h| h.to_string())
                .unwrap_or_default();
            on_action(if arg.is_empty() { "open".into() } else { arg });
            Ok(())
        }))?;
        self.notifier.Show(&toast)?;
        self.current = Some(toast);
        Ok(())
    }

    pub fn hide(&mut self) {
        if let Some(t) = self.current.take() {
            let _ = self.notifier.Hide(&t);
        }
    }
}
