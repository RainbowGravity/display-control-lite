//! System-wide keyboard shortcuts (RegisterHotKey) on a dedicated message-loop thread,
//! plus capture and display of key combinations.

use std::sync::mpsc::{Receiver, Sender};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyNameTextW, MapVirtualKeyW, RegisterHotKey, UnregisterHotKey, MAPVK_VK_TO_VSC, MOD_ALT,
    MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_APP, WM_HOTKEY, WM_QUIT,
};

/// Modifier flags (MOD_*) + virtual-key code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotkey {
    pub mods: u32,
    pub vk: u32,
}

const WM_RELOAD: u32 = WM_APP + 1;

pub struct Registrar {
    thread: u32,
    tx: Sender<Vec<(usize, Hotkey)>>,
}

impl Registrar {
    /// `on_hotkey(id)` runs on the hotkey thread when a shortcut fires;
    /// `on_failed(ids)` reports shortcuts another program already owns.
    pub fn spawn(
        on_hotkey: impl Fn(usize) + Send + 'static,
        on_failed: impl Fn(Vec<usize>) + Send + 'static,
    ) -> Option<Self> {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<(usize, Hotkey)>>();
        let (tid_tx, tid_rx) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("hotkeys".into())
            .spawn(move || {
                let mut msg: MSG = unsafe { std::mem::zeroed() };
                // force creation of this thread's message queue before anyone posts to it
                unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), WM_APP, WM_APP, PM_NOREMOVE) };
                let _ = tid_tx.send(unsafe { GetCurrentThreadId() });
                message_loop(rx, on_hotkey, on_failed);
            })
            .ok()?;
        let thread = tid_rx.recv().ok()?;
        Some(Registrar { thread, tx })
    }

    /// Replace all registered shortcuts (an empty list suspends them).
    /// `repeat`: whether holding the keys fires repeatedly (otherwise MOD_NOREPEAT).
    pub fn set(&self, binds: Vec<(usize, Hotkey, bool)>) {
        let binds = binds
            .into_iter()
            .map(|(id, hk, repeat)| (id, Hotkey { mods: hk.mods | if repeat { 0 } else { MOD_NOREPEAT }, vk: hk.vk }))
            .collect();
        if self.tx.send(binds).is_ok() {
            unsafe { PostThreadMessageW(self.thread, WM_RELOAD, 0, 0) };
        }
    }
}

impl Drop for Registrar {
    fn drop(&mut self) {
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
    }
}

fn message_loop(rx: Receiver<Vec<(usize, Hotkey)>>, on_hotkey: impl Fn(usize), on_failed: impl Fn(Vec<usize>)) {
    let mut registered: Vec<i32> = Vec::new();
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        match msg.message {
            WM_HOTKEY => on_hotkey(msg.wParam),
            WM_RELOAD => {
                let Some(binds) = rx.try_iter().last() else { continue };
                for id in registered.drain(..) {
                    unsafe { UnregisterHotKey(std::ptr::null_mut(), id) };
                }
                let mut failed = Vec::new();
                for (id, hk) in binds {
                    let ok = unsafe { RegisterHotKey(std::ptr::null_mut(), id as i32, hk.mods, hk.vk) } != 0;
                    if ok {
                        registered.push(id as i32);
                    } else {
                        failed.push(id);
                    }
                }
                on_failed(failed);
            }
            _ => {}
        }
    }
    for id in registered {
        unsafe { UnregisterHotKey(std::ptr::null_mut(), id) };
    }
}

// ---------- capture ----------

const VK_BACK: u32 = 0x08;
const VK_ESCAPE: u32 = 0x1B;

fn down(vk: u32) -> bool {
    (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0
}

fn is_modifier(vk: u32) -> bool {
    matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C)
}

fn current_mods() -> u32 {
    let mut m = 0;
    if down(0x11) {
        m |= MOD_CONTROL;
    }
    if down(0x12) {
        m |= MOD_ALT;
    }
    if down(0x10) {
        m |= MOD_SHIFT;
    }
    if down(0x5B) || down(0x5C) {
        m |= MOD_WIN;
    }
    m
}

/// Keys that are fine as a shortcut without a modifier (they don't type text).
fn standalone(vk: u32) -> bool {
    matches!(vk, 0x70..=0x87 /* F1-F24 */ | 0xA6..=0xB7 /* browser/media */ | 0x13 /* Pause */ | 0x91 /* Scroll */)
}

pub enum Capture {
    /// Only modifiers so far, or a key that needs a modifier: keep waiting.
    Pending,
    Cancel,
    Clear,
    Key(Hotkey),
}

/// Called from a key-press event while recording: reads the physical keyboard state,
/// so the result doesn't depend on the active layout.
pub fn capture() -> Capture {
    let mods = current_mods();
    let Some(vk) = (0x08..=0xFE).find(|&vk| !is_modifier(vk) && down(vk)) else { return Capture::Pending };
    match (vk, mods) {
        (VK_ESCAPE, 0) => Capture::Cancel,
        (VK_BACK, 0) => Capture::Clear,
        _ if mods == 0 && !standalone(vk) => Capture::Pending,
        _ => Capture::Key(Hotkey { mods, vk }),
    }
}

// ---------- display ----------

fn key_name(vk: u32) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => return char::from(vk as u8).to_string(),
        0x70..=0x87 => return format!("F{}", vk - 0x6F),
        0x60..=0x69 => return format!("Num {}", vk - 0x60),
        0xAD => return "Mute".into(),
        0xAE => return "Volume −".into(),
        0xAF => return "Volume +".into(),
        0xB0 => return "Next track".into(),
        0xB1 => return "Previous track".into(),
        0xB2 => return "Stop".into(),
        0xB3 => return "Play/Pause".into(),
        _ => {}
    }
    let scan = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC) };
    let extended = matches!(vk, 0x21..=0x2E | 0x5B..=0x5D | 0x6F | 0x90);
    let lparam = ((scan << 16) | if extended { 1 << 24 } else { 0 }) as i32;
    let mut buf = [0u16; 64];
    let n = unsafe { GetKeyNameTextW(lparam, buf.as_mut_ptr(), buf.len() as i32) };
    if n > 0 {
        String::from_utf16_lossy(&buf[..n as usize])
    } else {
        format!("0x{vk:02X}")
    }
}

pub fn display(h: &Hotkey) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (flag, name) in [(MOD_CONTROL, "Ctrl"), (MOD_ALT, "Alt"), (MOD_SHIFT, "Shift"), (MOD_WIN, "Win")] {
        if h.mods & flag != 0 {
            parts.push(name.into());
        }
    }
    parts.push(key_name(h.vk));
    parts.join(" + ")
}
