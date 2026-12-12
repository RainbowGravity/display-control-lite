//! Declarative description of the OSD settings the app shows.
//!
//! A row is shown only if the connected monitor answers its probe command.
//! Option values and dependency rules follow the vendor utility (GI)
//! (see docs/FEATURES.md §2, model 111 = MPG321URX/321UX QD-OLED).

use std::collections::HashMap;

use mc_hid::Cmd;

pub type Values = HashMap<Cmd, u32>;

pub enum Kind {
    Slider { min: u32, max: u32 },
    /// (device value, translation key)
    Choice(Vec<(u32, &'static str)>),
    Toggle,
    /// One-shot action; the frame is the command's fixed template. Needs a second click to confirm.
    Button { label: &'static str },
}

pub struct Setting {
    pub cmd: Cmd,
    pub key: &'static str,
    pub desc: &'static str,
    pub icon: &'static str,
    pub kind: Kind,
    /// Shown only when this command is readable (defaults to `cmd`).
    pub probe: Cmd,
    /// Map a UI value to the command actually written (picture mode uses two registers).
    pub write: Option<fn(u32) -> (Cmd, u32)>,
    /// Grey-out rule evaluated against current monitor values.
    pub enabled: Option<fn(&Values) -> bool>,
}

pub enum Row {
    Header(&'static str),
    Setting(Setting),
}

pub struct Page {
    pub key: &'static str,
    pub icon: &'static str,
    pub rows: Vec<Row>,
}

impl Setting {
    pub fn is_enabled(&self, v: &Values) -> bool {
        self.enabled.map_or(true, |f| f(v))
    }
}

// ---------- builder helpers ----------

fn row(cmd: Cmd, key: &'static str, icon: &'static str, kind: Kind) -> Setting {
    Setting { cmd, key, desc: "", icon, kind, probe: cmd, write: None, enabled: None }
}

impl Setting {
    fn desc(mut self, d: &'static str) -> Self {
        self.desc = d;
        self
    }
    fn when(mut self, f: fn(&Values) -> bool) -> Self {
        self.enabled = Some(f);
        self
    }
    fn probe(mut self, c: Cmd) -> Self {
        self.probe = c;
        self
    }
    fn write(mut self, f: fn(u32) -> (Cmd, u32)) -> Self {
        self.write = Some(f);
        self
    }
    fn r(self) -> Row {
        Row::Setting(self)
    }
}

fn slider(min: u32, max: u32) -> Kind {
    Kind::Slider { min, max }
}
fn choice(o: &[(u32, &'static str)]) -> Kind {
    Kind::Choice(o.to_vec())
}

// ---------- dependency rules (OSDBehavior.MPG271QRX_QD_OLED, applied to 111) ----------

fn get(v: &Values, c: Cmd) -> u32 {
    v.get(&c).copied().unwrap_or(0)
}
fn hdr_off(v: &Values) -> bool {
    get(v, Cmd::HDR) == 0
}
/// sRGB / Adobe RGB / Display P3 lock contrast, low blue light and colour temperature.
fn not_color_space_mode(v: &Values) -> bool {
    !matches!(get(v, Cmd::CurMode), 14..=16)
}
fn image_editable(v: &Values) -> bool {
    hdr_off(v) && not_color_space_mode(v)
}
fn custom_color(v: &Values) -> bool {
    image_editable(v) && get(v, Cmd::ColorTemperature) == 3
}
fn pip_allowed(v: &Values) -> bool {
    hdr_off(v) && get(v, Cmd::DSC) == 0
}
fn pip_on(v: &Values) -> bool {
    pip_allowed(v) && get(v, Cmd::PIPPBPOff) == 1
}
fn pbp_on(v: &Values) -> bool {
    pip_allowed(v) && get(v, Cmd::PIPPBPOff) == 2
}

// ---------- shared option lists ----------

const SOURCES: &[(u32, &str)] = &[(0, "HDMI1"), (1, "HDMI2"), (2, "DisplayPort"), (3, "TypeC")];
const CORNERS: &[(u32, &str)] = &[(0, "LeftTop"), (1, "RightTop"), (2, "LeftBottom"), (3, "RightBottom")];
const NAVI: &[(u32, &str)] = &[
    (0, "OFF"),
    (1, "Brightness"),
    (2, "GamingModeSwitch"),
    (3, "CrosshairStyle"),
    (4, "AlarmClock"),
    (5, "InputSource"),
    (6, "PIPPBPMode"),
    (7, "RefreshRate"),
    (8, "InformationOnScreen"),
    (9, "ShadowBoost"),
    (10, "Magnifier"),
    (11, "KVM"),
];

/// Picture mode: CurMode reads 0..5 (game modes) or 11..17 (pro modes).
fn write_mode(v: u32) -> (Cmd, u32) {
    if v >= 10 {
        (Cmd::Perfessional, v - 10)
    } else {
        (Cmd::GamingMode, v)
    }
}

pub fn pages() -> Vec<Page> {
    vec![
        Page {
            key: "page.picture",
            icon: "\u{E7F4}",
            rows: vec![
                Row::Header("section.mode"),
                row(
                    Cmd::CurMode,
                    "mode.picture",
                    "landscape",
                    choice(&[
                        (5, "Vivid"),
                        (0, "User"),
                        (1, "FPS"),
                        (2, "Racing"),
                        (3, "RTS"),
                        (4, "RPG"),
                        (11, "Antiblue"),
                        (12, "Movie"),
                        (13, "Office"),
                        (14, "sRGB"),
                        (15, "AdobeRGB"),
                        (16, "DisplayP3"),
                        (17, "Eco"),
                    ]),
                )
                .desc("mode.picture.desc")
                .write(write_mode)
                .r(),
                row(Cmd::DisplayHDR, "DisplayHDR", "\u{E9A9}", choice(&[(0, "TrueBlack400"), (1, "Peak1000Nits"), (2, "EOTFBoost")]))
                    .desc("DisplayHDR.desc")
                    .when(|v| get(v, Cmd::PIPPBPOff) == 0)
                    .r(),
                Row::Header("section.image"),
                row(Cmd::Brightness, "Brightness", "\u{E706}", slider(0, 100)).when(hdr_off).r(),
                row(Cmd::Contrast, "Contrast", "\u{E793}", slider(0, 100)).when(image_editable).r(),
                row(Cmd::Sharpness, "Sharpness", "\u{E8B3}", slider(0, 5)).r(),
                row(Cmd::ContrastEnhance, "ImageEnhancement", "\u{E9F5}", choice(&[(0, "OFF"), (1, "Weak"), (2, "Medium"), (3, "Strong"), (4, "Strongest")]))
                    .r(),
                row(Cmd::EyeCare, "LowBlueLight", "\u{E708}", Kind::Toggle).desc("LowBlueLight.desc").when(image_editable).r(),
                Row::Header("section.color"),
                row(Cmd::ColorTemperature, "ColorTemperature", "\u{E790}", choice(&[(0, "Cool"), (1, "Normal"), (2, "Warm"), (3, "Customization")]))
                    .when(image_editable)
                    .r(),
                row(Cmd::ColorR, "ColorRed", "\u{E91F}", slider(0, 100)).when(custom_color).r(),
                row(Cmd::ColorG, "ColorGreen", "\u{E91F}", slider(0, 100)).when(custom_color).r(),
                row(Cmd::ColorB, "ColorBlue", "\u{E91F}", slider(0, 100)).when(custom_color).r(),
                Row::Header("section.geometry"),
                row(
                    Cmd::ScreenSize,
                    "ScreenSize",
                    "\u{E740}",
                    choice(&[(0, "Auto"), (1, "4:3"), (2, "16:9"), (5, "16:10"), (3, "pixel1_1"), (7, "size245Pixel"), (8, "size27Pixel")]),
                )
                .when(|v| get(v, Cmd::PIPPBPOff) != 2)
                .r(),
            ],
        },
        Page {
            key: "page.gaming",
            icon: "\u{E7FC}",
            rows: vec![
                Row::Header("section.sync"),
                row(Cmd::AdaptiveSync, "AdaptiveSync", "\u{E895}", Kind::Toggle).desc("AdaptiveSync.desc").r(),
                row(Cmd::DSC, "DSC", "\u{E9D9}", Kind::Toggle).desc("DSC.desc").r(),
                Row::Header("section.visibility"),
                row(Cmd::ShadowBoost, "ShadowBoost", "\u{E708}", choice(&[(0, "OFF"), (1, "Normal"), (2, "Strong"), (3, "Strongest"), (4, "AI")]))
                    .desc("ShadowBoost.desc")
                    .when(|v| hdr_off(v) && get(v, Cmd::DarkSceneBoost) == 0)
                    .r(),
                row(Cmd::DarkSceneBoost, "DarkSceneBoost", "\u{E7B3}", choice(&[(0, "OFF"), (1, "Level1"), (2, "Level2"), (3, "Level3")]))
                    .desc("DarkSceneBoost.desc")
                    .when(hdr_off)
                    .r(),
                Row::Header("section.crosshair"),
                row(
                    Cmd::Crosshair,
                    "CrosshairStyle",
                    "\u{E8B0}",
                    choice(&[(0, "OFF"), (1, "Crosshair1"), (2, "Crosshair2"), (3, "Crosshair3"), (4, "Crosshair4"), (6, "Crosshair5"), (5, "Crosshair6")]),
                )
                .r(),
                row(Cmd::CrosshairColor, "CrosshairColour", "\u{E790}", choice(&[(0, "White"), (1, "Red"), (2, "Auto")])).r(),
                row(Cmd::Magnifier, "Magnifier", "\u{E71E}", Kind::Toggle).desc("Magnifier.desc").when(hdr_off).r(),
                row(Cmd::MagnifierSize, "ScopeSize", "\u{E740}", choice(&[(0, "ScopeSizeSmall"), (1, "ScopeSizeMedium"), (2, "ScopeSizeLarge")]))
                    .when(|v| hdr_off(v) && get(v, Cmd::Magnifier) == 1)
                    .r(),
                row(Cmd::MagnifierZoom, "ScopeRatio", "\u{E71E}", choice(&[(0, "×1.5"), (1, "×2"), (2, "×3")]))
                    .when(|v| hdr_off(v) && get(v, Cmd::Magnifier) == 1)
                    .r(),
                Row::Header("section.onscreen"),
                row(Cmd::FPSCounter, "RefreshRateOnScreen", "\u{E9D2}", Kind::Toggle).r(),
                row(Cmd::FPSCounterLoc, "Position", "\u{E8A0}", choice(CORNERS)).when(|v| get(v, Cmd::FPSCounter) == 1).r(),
                row(Cmd::GameTimer, "AlarmClock", "\u{E916}", Kind::Toggle).r(),
                row(Cmd::GameTimerCounterLoc, "Position", "\u{E8A0}", choice(CORNERS)).when(|v| get(v, Cmd::GameTimer) == 1).r(),
            ],
        },
        Page {
            key: "page.oled",
            icon: "\u{EA18}",
            rows: vec![
                Row::Header("section.oled.manual"),
                row(Cmd::PanelProtect, "PanelProtect", "\u{E72C}", Kind::Button { label: "PanelProtect.run" })
                    .desc("PanelProtect.desc")
                    .probe(Cmd::PixelShift)
                    .r(),
                row(Cmd::ProtectNotice, "ProtectNotice", "\u{EA8F}", choice(&[(0, "Auto"), (1, "Usage24")])).desc("ProtectNotice.desc").r(),
                Row::Header("section.oled.auto"),
                row(Cmd::PixelShift, "PixelShift", "\u{E7C2}", choice(&[(0, "Slow"), (1, "Normal"), (2, "Fast")])).desc("PixelShift.desc").r(),
                row(Cmd::StaticScreenDetection, "StaticScreenDetection", "\u{E7B3}", Kind::Toggle).desc("StaticScreenDetection.desc").r(),
                row(Cmd::StaticScreenDetectionStartin, "StartingIn", "\u{E916}", choice(&[(0, "sec50"), (1, "sec100")]))
                    .when(|v| get(v, Cmd::StaticScreenDetection) == 1)
                    .r(),
                row(Cmd::StaticScreenDetectionTimerequired, "TimeRequired", "\u{E916}", choice(&[(0, "sec120"), (1, "sec240")]))
                    .when(|v| get(v, Cmd::StaticScreenDetection) == 1)
                    .r(),
                row(Cmd::StaticScreenDetectionReducingLevel, "ReducingLevel", "\u{E706}", choice(&[(0, "1"), (1, "2"), (2, "3"), (3, "4"), (4, "5"), (5, "6"), (6, "7")]))
                    .when(|v| get(v, Cmd::StaticScreenDetection) == 1)
                    .r(),
                row(Cmd::MultiLogoDetection, "MultiLogoDetection", "\u{E8B9}", Kind::Toggle).desc("MultiLogoDetection.desc").r(),
                row(Cmd::MultiLogoDetectionReducingLevel, "ReducingLevel", "\u{E706}", choice(&[(0, "Level1"), (1, "Level2")]))
                    .when(|v| get(v, Cmd::MultiLogoDetection) == 1)
                    .r(),
                row(Cmd::TaskbarDetection, "TaskbarDetection", "\u{E75B}", Kind::Toggle).desc("TaskbarDetection.desc").r(),
                row(Cmd::TaskbarDetectionReducingLevel, "ReducingLevel", "\u{E706}", choice(&[(0, "Level1"), (1, "Level2"), (2, "Level3")]))
                    .when(|v| get(v, Cmd::TaskbarDetection) == 1)
                    .r(),
                row(Cmd::BoundaryDetection, "BoundaryDetection", "\u{E9A6}", Kind::Toggle).desc("BoundaryDetection.desc").r(),
                row(Cmd::BoundaryDetectionReducingLevel, "ReducingLevel", "\u{E706}", choice(&[(0, "Level1"), (1, "Level2"), (2, "Level3")]))
                    .when(|v| get(v, Cmd::BoundaryDetection) == 1)
                    .r(),
            ],
        },
        Page {
            key: "page.pip",
            icon: "\u{E737}",
            rows: vec![
                row(Cmd::PIPPBPOff, "PIPPBPMode", "\u{E737}", choice(&[(0, "OFF"), (1, "PIP"), (2, "PBP")])).desc("PIPPBPMode.desc").when(pip_allowed).r(),
                Row::Header("PIP"),
                row(Cmd::PIPSource, "Source", "\u{E7F4}", choice(SOURCES)).when(pip_on).r(),
                row(Cmd::PIPSize, "PIPSize", "\u{E740}", choice(&[(0, "SmallSize"), (1, "MediumSize"), (2, "LargeSize")])).when(pip_on).r(),
                row(Cmd::PIPLoc, "Position", "\u{E8A0}", choice(CORNERS)).when(pip_on).r(),
                Row::Header("PBP"),
                row(Cmd::PBPMode, "PBPLayout", "\u{E8A9}", choice(&[(0, "Mode1"), (1, "Mode2")])).when(pbp_on).r(),
                row(Cmd::PBPSource1, "Source1", "\u{E7F4}", choice(SOURCES)).when(pbp_on).r(),
                row(Cmd::PBPSource2, "Source2", "\u{E7F4}", choice(SOURCES)).when(pbp_on).r(),
            ],
        },
        Page {
            key: "page.input",
            icon: "\u{E8EA}",
            rows: vec![
                Row::Header("section.input"),
                row(Cmd::InputSource, "InputSource", "\u{E7F4}", choice(SOURCES)).r(),
                row(Cmd::AutoScan, "AutoScan", "\u{E895}", Kind::Toggle).desc("AutoScan.desc").r(),
                Row::Header("section.usb"),
                row(Cmd::KVM, "KVM", "\u{E765}", choice(&[(0, "Auto"), (1, "Upstream"), (2, "TypeC")])).desc("KVM.desc").r(),
                row(Cmd::TypeCPDCharge, "TypeCPDCharge", "\u{E83E}", Kind::Toggle).desc("TypeCPDCharge.desc").r(),
                row(Cmd::HDMICEC, "HDMICEC", "\u{E7F3}", Kind::Toggle).desc("HDMICEC.desc").when(|v| get(v, Cmd::PIPPBPOff) == 0).r(),
            ],
        },
        Page {
            key: "page.joystick",
            icon: "\u{E8B5}",
            rows: vec![
                Row::Header("joystick.desc"),
                row(Cmd::JoystickUp, "navi.up", "\u{E70E}", choice(NAVI)).r(),
                row(Cmd::JoystickDown, "navi.down", "\u{E70D}", choice(NAVI)).r(),
                row(Cmd::JoystickLeft, "navi.left", "\u{E76B}", choice(NAVI)).r(),
                row(Cmd::JoystickRight, "navi.right", "\u{E76C}", choice(NAVI)).r(),
            ],
        },
        Page {
            key: "page.light",
            icon: "\u{E781}",
            rows: vec![
                Row::Header("section.light"),
                row(Cmd::RgbLighting, "RGBLED", "\u{E781}", Kind::Toggle).desc("RGBLED.desc").r(),
                row(Cmd::RGBBrightness, "RGBBrightness", "\u{E706}", slider(0, 100)).when(|v| get(v, Cmd::RgbLighting) != 0).r(),
                // effect, LED colours: app-side rows added by main.rs (feature report 0x72)
            ],
        },
        Page {
            key: "page.system",
            icon: "\u{E770}",
            rows: vec![
                Row::Header("OSDMenu"),
                row(
                    Cmd::OSDTimeOut,
                    "OSDTimeout",
                    "\u{E916}",
                    choice(&[(5, "sec5"), (10, "sec10"), (15, "sec15"), (20, "sec20"), (25, "sec25"), (30, "sec30")]),
                )
                .r(),
                row(Cmd::Transparency, "Transparency", "\u{EF1F}", slider(0, 5)).r(),
                row(Cmd::Information, "InformationOnScreen", "\u{E946}", Kind::Toggle).desc("InformationOnScreen.desc").r(),
                Row::Header("section.power"),
                row(Cmd::DeepSleep, "PowerButton", "\u{E7E8}", choice(&[(0, "OFF"), (1, "Standby")])).desc("PowerButton.desc").r(),
                row(Cmd::PowerLED, "PowerLED", "\u{E781}", Kind::Toggle).r(),
                Row::Header("section.reset"),
                row(Cmd::Reset, "Reset", "\u{E777}", Kind::Button { label: "Reset.run" }).desc("Reset.desc").probe(Cmd::OSDTimeOut).r(),
            ],
        },
    ]
}

/// Read-only registers polled for rules and the header line.
pub const STATUS: &[Cmd] = &[Cmd::HDR, Cmd::CurMode, Cmd::RefreshRateHz, Cmd::PanelResolutionType];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_mode_writes_the_right_register() {
        assert_eq!(write_mode(0), (Cmd::GamingMode, 0));
        assert_eq!(write_mode(5), (Cmd::GamingMode, 5));
        assert_eq!(write_mode(16), (Cmd::Perfessional, 6));
        assert_eq!(write_mode(17), (Cmd::Perfessional, 7));
    }

    #[test]
    fn color_space_modes_lock_contrast() {
        let mut v = Values::new();
        v.insert(Cmd::CurMode, 16);
        assert!(!image_editable(&v));
        v.insert(Cmd::CurMode, 1);
        assert!(image_editable(&v));
        v.insert(Cmd::HDR, 1);
        assert!(!hdr_off(&v));
    }

    #[test]
    fn choice_values_are_unique() {
        for p in pages() {
            for r in &p.rows {
                if let Row::Setting(Setting { kind: Kind::Choice(o), key, .. }) = r {
                    let mut vals: Vec<u32> = o.iter().map(|x| x.0).collect();
                    vals.sort();
                    vals.dedup();
                    assert_eq!(vals.len(), o.len(), "{key}");
                }
            }
        }
    }
}
