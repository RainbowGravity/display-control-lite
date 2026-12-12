//! One-shot actions bound to keyboard shortcuts or the monitor's G (macro) key.
//!
//! The set mirrors the vendor utility's (GI) hotkey list for MPG321URX QD-OLED
//! (`HotkeyUnit.cs`, UART ≥ 21); semantics follow `MonitorCtrlUnit.cs`.

use mc_hid::{Cmd, Monitor};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    ShowWindow,
    BrightnessUp,
    BrightnessDown,
    NextGameMode,
    NextInput,
    InputHdmi1,
    InputHdmi2,
    InputDp,
    InputTypeC,
    FpsCounter,
    GameTimerOn,
    GameTimerOff,
    Crosshair,
    Magnifier,
    ScopeRatio,
    ScopeSize,
    KvmAuto,
    KvmUpstream,
    KvmTypeC,
    HdmiCec,
    DscOn,
    DscOff,
    Screen245,
    Screen27,
}

pub struct ActionInfo {
    pub action: Action,
    /// Stable id, used both in config.json and as the translation key.
    pub id: &'static str,
    pub icon: &'static str,
    /// Shown only when the monitor answers this command (`None` = always).
    pub probe: Option<Cmd>,
}

const fn a(action: Action, id: &'static str, icon: &'static str, probe: Option<Cmd>) -> ActionInfo {
    ActionInfo { action, id, icon, probe }
}

pub const ACTIONS: &[ActionInfo] = &[
    a(Action::ShowWindow, "action.show", "\u{E7F4}", None),
    a(Action::BrightnessUp, "action.brightness_up", "\u{E706}", Some(Cmd::Brightness)),
    a(Action::BrightnessDown, "action.brightness_down", "\u{EC8A}", Some(Cmd::Brightness)),
    a(Action::NextGameMode, "action.next_mode", "landscape", Some(Cmd::CurMode)),
    a(Action::NextInput, "action.next_input", "\u{E8AB}", Some(Cmd::InputSource)),
    a(Action::InputHdmi1, "action.input_hdmi1", "\u{E7F4}", Some(Cmd::InputSource)),
    a(Action::InputHdmi2, "action.input_hdmi2", "\u{E7F4}", Some(Cmd::InputSource)),
    a(Action::InputDp, "action.input_dp", "\u{E7F4}", Some(Cmd::InputSource)),
    a(Action::InputTypeC, "action.input_typec", "\u{E7F4}", Some(Cmd::InputSource)),
    a(Action::FpsCounter, "action.fps", "\u{E9D2}", Some(Cmd::FPSCounter)),
    a(Action::GameTimerOn, "action.timer_on", "\u{E916}", Some(Cmd::GameTimer)),
    a(Action::GameTimerOff, "action.timer_off", "\u{E916}", Some(Cmd::GameTimer)),
    a(Action::Crosshair, "action.crosshair", "\u{E8F0}", Some(Cmd::Crosshair)),
    a(Action::Magnifier, "action.scope", "\u{E71E}", Some(Cmd::Magnifier)),
    a(Action::ScopeRatio, "action.scope_ratio", "\u{E8A3}", Some(Cmd::MagnifierZoom)),
    a(Action::ScopeSize, "action.scope_size", "\u{E740}", Some(Cmd::MagnifierSize)),
    a(Action::KvmAuto, "action.kvm_auto", "\u{E765}", Some(Cmd::KVM)),
    a(Action::KvmUpstream, "action.kvm_upstream", "\u{E765}", Some(Cmd::KVM)),
    a(Action::KvmTypeC, "action.kvm_typec", "\u{E765}", Some(Cmd::KVM)),
    a(Action::HdmiCec, "action.cec", "\u{E7F3}", Some(Cmd::HDMICEC)),
    a(Action::DscOn, "action.dsc_on", "\u{E9D9}", Some(Cmd::DSC)),
    a(Action::DscOff, "action.dsc_off", "\u{E9D9}", Some(Cmd::DSC)),
    a(Action::Screen245, "action.size245", "\u{E740}", Some(Cmd::ScreenSize)),
    a(Action::Screen27, "action.size27", "\u{E740}", Some(Cmd::ScreenSize)),
];

pub fn info(action: Action) -> &'static ActionInfo {
    ACTIONS.iter().find(|i| i.action == action).expect("every action is listed")
}

pub fn by_id(id: &str) -> Option<Action> {
    ACTIONS.iter().find(|i| i.id == id).map(|i| i.action)
}

pub const BRIGHTNESS_STEP: u32 = 5;

/// Remembered between presses so the crosshair toggle restores the last style.
#[derive(Default)]
pub struct Memory {
    crosshair: Option<u32>,
}

/// Run an action against the monitor. Reads the current value first so the
/// result is right even if the setting was changed from the OSD meanwhile.
pub fn execute(mon: &Monitor, action: Action, mem: &mut Memory) -> mc_hid::Result<()> {
    use Action::*;
    let hdr = || mon.get(Cmd::HDR).map(|v| v != 0);
    let toggle = |c: Cmd| -> mc_hid::Result<()> {
        let v = mon.get(c)?;
        mon.set(c, (v == 0) as u32)
    };
    let cycle = |c: Cmd, n: u32| -> mc_hid::Result<()> {
        let v = mon.get(c)?;
        mon.set(c, (v + 1) % n)
    };
    match action {
        ShowWindow => Ok(()),
        BrightnessUp | BrightnessDown => {
            if hdr()? {
                return Ok(()); // brightness is locked in HDR
            }
            let b = mon.get(Cmd::Brightness)?;
            let nb = if action == BrightnessUp { (b + BRIGHTNESS_STEP).min(100) } else { b.saturating_sub(BRIGHTNESS_STEP) };
            if nb != b {
                mon.set(Cmd::Brightness, nb)?;
            }
            Ok(())
        }
        NextGameMode => {
            // game modes: CurMode 0..=5, written through GamingMode; from a pro mode start at 0
            let cur = mon.get(Cmd::CurMode)?;
            mon.set(Cmd::GamingMode, if cur <= 5 { (cur + 1) % 6 } else { 0 })
        }
        NextInput => cycle(Cmd::InputSource, 4),
        InputHdmi1 => mon.set(Cmd::InputSource, 0),
        InputHdmi2 => mon.set(Cmd::InputSource, 1),
        InputDp => mon.set(Cmd::InputSource, 2),
        InputTypeC => mon.set(Cmd::InputSource, 3),
        FpsCounter => toggle(Cmd::FPSCounter),
        GameTimerOn => mon.set(Cmd::GameTimer, 1),
        GameTimerOff => mon.set(Cmd::GameTimer, 0),
        Crosshair => {
            let v = mon.get(Cmd::Crosshair)?;
            if v == 0 {
                mon.set(Cmd::Crosshair, mem.crosshair.unwrap_or(1))
            } else {
                mem.crosshair = Some(v);
                mon.set(Cmd::Crosshair, 0)
            }
        }
        Magnifier => {
            if hdr()? {
                return Ok(());
            }
            toggle(Cmd::Magnifier)
        }
        ScopeRatio => cycle(Cmd::MagnifierZoom, 3),
        ScopeSize => cycle(Cmd::MagnifierSize, 3),
        KvmAuto => mon.set(Cmd::KVM, 0),
        KvmUpstream => mon.set(Cmd::KVM, 1),
        KvmTypeC => mon.set(Cmd::KVM, 2),
        HdmiCec => toggle(Cmd::HDMICEC),
        DscOn => mon.set(Cmd::DSC, 1),
        DscOff => mon.set(Cmd::DSC, 0),
        Screen245 | Screen27 => {
            if mon.get(Cmd::PIPPBPOff)? != 0 {
                return Ok(()); // GI allows this only with PIP/PBP off
            }
            mon.set(Cmd::ScreenSize, if action == Screen245 { 7 } else { 8 })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_resolvable() {
        for (i, a) in ACTIONS.iter().enumerate() {
            assert!(a.id.starts_with("action."));
            assert_eq!(by_id(a.id), Some(a.action));
            assert!(ACTIONS[..i].iter().all(|b| b.id != a.id && b.action != a.action));
        }
    }
}
