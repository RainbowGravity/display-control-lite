//! What the monitor shows on its screen (refresh rate, timer, signal info, crosshair),
//! drawn over the monitor picture in the sidebar, and the line of values under it.

use mc_hid::Cmd;
use slint::{Color, ModelRc, SharedString, VecModel};

use crate::schema::Row;
use crate::{Chip, ChipRow, OsdPreview, State};

fn get(st: &State, c: Cmd) -> Option<u32> {
    st.values.get(&c).copied()
}

/// Crosshair shapes in a 24×24 box centred on (12, 12): (stroked lines, filled dots).
/// Indexed by the style number shown in the monitor menu (1..=6).
fn crosshair_paths(style: u32) -> (&'static str, &'static str) {
    match style {
        // plus inside four corner brackets
        1 => ("M12 9.5 V14.5 M9.5 12 H14.5 M4 7 V4 H7 M17 4 H20 V7 M20 17 V20 H17 M7 20 H4 V17", ""),
        // dot, long lines with a gap
        2 => (
            "M12 1.5 V7 M12 17 V22.5 M1.5 12 H7 M17 12 H22.5",
            "M10.8 12 A1.2 1.2 0 1 0 13.2 12 A1.2 1.2 0 1 0 10.8 12 Z",
        ),
        // chevron, capped bars to the sides, stem with a cross bar and a foot
        3 => (
            "M1 7.25 H6.8 M1 5.6 V8.9 M6.8 5.6 V8.9 M17.2 7.25 H23 M17.2 5.6 V8.9 M23 5.6 V8.9 \
             M9.2 9.6 L12 7.5 L14.8 9.6 M12 10.2 V18.4 M10.3 13.7 H13.7 M10.7 18.4 H13.3",
            "",
        ),
        // dot with four dots on the diagonals
        4 => (
            "",
            "M10.7 12 A1.3 1.3 0 1 0 13.3 12 A1.3 1.3 0 1 0 10.7 12 Z \
             M5.2 6.5 A1.3 1.3 0 1 0 7.8 6.5 A1.3 1.3 0 1 0 5.2 6.5 Z \
             M16.2 6.5 A1.3 1.3 0 1 0 18.8 6.5 A1.3 1.3 0 1 0 16.2 6.5 Z \
             M5.2 17.5 A1.3 1.3 0 1 0 7.8 17.5 A1.3 1.3 0 1 0 5.2 17.5 Z \
             M16.2 17.5 A1.3 1.3 0 1 0 18.8 17.5 A1.3 1.3 0 1 0 16.2 17.5 Z",
        ),
        // dot inside four arcs of a circle (gaps on the diagonals)
        5 => (
            "M8.19 3.85 A9 9 0 0 1 15.81 3.85 M20.15 8.19 A9 9 0 0 1 20.15 15.81 \
             M15.81 20.15 A9 9 0 0 1 8.19 20.15 M3.85 15.81 A9 9 0 0 1 3.85 8.19",
            "M10.8 12 A1.2 1.2 0 1 0 13.2 12 A1.2 1.2 0 1 0 10.8 12 Z",
        ),
        // dot inside the three open corners of a triangle
        6 => (
            "M9.9 4.86 L12 1.36 L14.1 4.86 M4.5 14.3 L2.41 17.32 H6.75 M19.5 14.3 L21.59 17.32 H17.25",
            "M10.8 12 A1.2 1.2 0 1 0 13.2 12 A1.2 1.2 0 1 0 10.8 12 Z",
        ),
        _ => ("", ""),
    }
}

/// Register value → menu style number (values 5 and 6 are swapped in the menu order).
fn crosshair_style(value: u32) -> u32 {
    match value {
        5 => 6,
        6 => 5,
        v => v,
    }
}

pub fn osd(st: &State) -> OsdPreview {
    let on = |c| get(st, c) == Some(1);
    let hz = get(st, Cmd::RefreshRateHz).filter(|&h| h > 0);
    let mut p = OsdPreview::default();

    // each overlay opens the switch that turns it on
    p.fps_target = target(st, Cmd::FPSCounter);
    p.timer_target = target(st, Cmd::GameTimer);
    p.info_target = target(st, Cmd::Information);
    p.cross_target = target(st, Cmd::Crosshair);

    p.fps = on(Cmd::FPSCounter);
    p.fps_corner = get(st, Cmd::FPSCounterLoc).unwrap_or(0) as i32;
    p.fps_text = hz.map_or("--".to_string(), |h| h.to_string()).into();

    p.timer = on(Cmd::GameTimer);
    p.timer_corner = get(st, Cmd::GameTimerCounterLoc).unwrap_or(0) as i32;
    // the countdown itself can't be read back: show where it sits, at its starting value
    p.timer_text = "15:00".into();

    p.info = on(Cmd::Information);
    let mut info = Vec::new();
    if let Some(src) = get(st, Cmd::InputSource) {
        let key = match src {
            0 => "HDMI1",
            1 => "HDMI2",
            2 => "DisplayPort",
            3 => "TypeC",
            _ => "",
        };
        if !key.is_empty() {
            info.push(st.i18n.t(key));
        }
    }
    if let Some(h) = hz {
        info.push(format!("{h} {}", st.i18n.t("app.hz")));
    }
    if on(Cmd::HDR) {
        info.push("HDR".into());
    }
    p.info_text = info.join("\n").into();

    let style = get(st, Cmd::Crosshair).map_or(0, crosshair_style);
    let (stroke, fill) = crosshair_paths(style);
    p.cross = !(stroke.is_empty() && fill.is_empty());
    p.cross_stroke = stroke.into();
    p.cross_fill = fill.into();
    p.cross_color = match get(st, Cmd::CrosshairColor) {
        Some(1) => Color::from_rgb_u8(0xFF, 0x20, 0x20),
        // automatic: the monitor picks a colour that stands out from the picture
        Some(2) if st.wall_luma > 0.5 => Color::from_rgb_u8(0x24, 0x24, 0xC8),
        _ => Color::from_rgb_u8(0xFF, 0xFF, 0xFF),
    };
    p
}

fn mode_key(v: u32) -> Option<&'static str> {
    Some(match v {
        0 => "User",
        1 => "FPS",
        2 => "Racing",
        3 => "RTS",
        4 => "RPG",
        5 => "Vivid",
        11 => "Antiblue",
        12 => "Movie",
        13 => "Office",
        14 => "sRGB",
        15 => "AdobeRGB",
        16 => "DisplayP3",
        17 => "Eco",
        _ => return None,
    })
}

/// Id of the settings row that edits `cmd` (page * 1000 + row, as in the settings list), or -1.
pub fn target(st: &State, cmd: Cmd) -> i32 {
    for (p, page) in st.pages.iter().enumerate() {
        for (r, row) in page.rows.iter().enumerate() {
            if let Row::Setting(s) = row {
                if s.cmd == cmd && st.supported.contains(&s.probe) {
                    return (p * 1000 + r) as i32;
                }
            }
        }
    }
    -1
}

/// Values under the monitor picture, packed into rows that fit the pane.
/// Each one opens the page where it is set.
pub fn chips(st: &State) -> ModelRc<ChipRow> {
    let mut all: Vec<Chip> = Vec::new();
    let mut push = |icon: &str, text: String, cmd: Cmd| {
        all.push(Chip { icon: icon.into(), text: text.into(), target: target(st, cmd), led: 0 })
    };
    if let Some(m) = get(st, Cmd::CurMode).and_then(mode_key) {
        push("landscape", st.i18n.t(m), Cmd::CurMode);
    }
    if get(st, Cmd::HDR) == Some(1) {
        let mode = match get(st, Cmd::DisplayHDR) {
            Some(0) => Some("TrueBlack400"),
            Some(1) => Some("Peak1000Nits"),
            Some(2) => Some("EOTFBoost"),
            _ => None,
        };
        push("\u{E9A9}", mode.map_or("HDR".to_string(), |k| format!("HDR · {}", st.i18n.t(k))), Cmd::DisplayHDR);
    }
    // levels are listed only when they are not zero
    for (cmd, icon) in [(Cmd::Brightness, "\u{E706}"), (Cmd::Contrast, "\u{E793}"), (Cmd::Sharpness, "\u{E8B3}")] {
        if let Some(v) = get(st, cmd).filter(|&v| v > 0) {
            push(icon, v.to_string(), cmd);
        }
    }
    // lighting: always there as a way to its page; the LED drawing says on or off
    if let Some(on) = get(st, Cmd::RgbLighting) {
        let effect = st.cfg.led.effect;
        let lit = on != 0 && effect != 0;
        let text = if lit { format!("RGB · {}", st.i18n.t(&format!("led.effect.{effect}"))) } else { "RGB".to_string() };
        all.push(Chip { icon: "".into(), text: text.into(), target: target(st, Cmd::RgbLighting), led: if lit { 1 } else { 2 } });
    }

    // greedy wrap by an estimated width (12 px Segoe UI ≈ 6.5 px per character)
    const WIDTH: f32 = 248.0;
    let est = |c: &Chip| 12.0 + 4.0 + 13.0 + c.text.chars().count() as f32 * 6.5;
    let mut rows: Vec<Vec<Chip>> = Vec::new();
    let mut used = WIDTH + 1.0;
    for c in all {
        let w = est(&c);
        if used + 4.0 + w > WIDTH {
            rows.push(Vec::new());
            used = w;
        } else {
            used += 4.0 + w;
        }
        rows.last_mut().unwrap().push(c);
    }
    let rows: Vec<ChipRow> = rows.into_iter().map(|r| ChipRow { chips: ModelRc::new(VecModel::from(r)) }).collect();
    ModelRc::new(VecModel::from(rows))
}

/// Monitor-on time after which the monitor asks for a panel refresh.
pub fn panel_interval_secs(st: &State) -> u64 {
    if get(st, Cmd::ProtectNotice) == Some(1) {
        24 * 3600
    } else {
        4 * 3600
    }
}

/// "Panel refresh in ≈2 h 15 min" (an estimate: the monitor doesn't report its counter).
pub fn panel_text(st: &State) -> SharedString {
    if st.identity.is_none() || !st.supported.contains(&Cmd::ProtectNotice) {
        return SharedString::new();
    }
    let interval = panel_interval_secs(st);
    let used = st.cfg.panel_use_secs;
    if used >= interval {
        return st.t("pp.status.due");
    }
    let mins = (interval - used).div_ceil(60);
    let time = if mins >= 60 {
        st.i18n.t("time.hm").replace("{h}", &(mins / 60).to_string()).replace("{m}", &(mins % 60).to_string())
    } else {
        st.i18n.t("time.m").replace("{m}", &mins.to_string())
    };
    st.i18n.t("pp.status.in").replace("{time}", &time).into()
}

/// Is the colour light (0..1 luminance above one half)?
pub fn luma(r: u8, g: u8, b: u8) -> f32 {
    (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 255.0
}

/// Average luminance of the middle of a wallpaper (where the crosshair sits).
pub fn centre_luma(buf: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) -> f32 {
    let (w, h) = (buf.width() as usize, buf.height() as usize);
    let px = buf.as_slice();
    let (mut sum, mut n) = (0.0, 0usize);
    for y in h * 2 / 5..h * 3 / 5 {
        for x in w * 2 / 5..w * 3 / 5 {
            let p = px[y * w + x];
            sum += luma(p.r, p.g, p.b);
            n += 1;
        }
    }
    if n == 0 {
        0.0
    } else {
        sum / n as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_menu_style_has_a_shape() {
        for v in 1..=6 {
            let (s, f) = crosshair_paths(crosshair_style(v));
            assert!(!(s.is_empty() && f.is_empty()), "style value {v}");
        }
        assert_eq!(crosshair_paths(0), ("", ""));
    }
}
