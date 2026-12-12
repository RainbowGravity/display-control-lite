//! Rear RGB lighting — HID feature report 0x72, 168 bytes, protocol "V34"
//! (9 LEDs). Layout taken from GI; see docs/LIGHTING.md.
//!
//! The OSD register `RgbLighting` (086) must be 1, otherwise the LED output stays dark.

pub const REPORT_ID: u8 = 0x72;
pub const REPORT_LEN: usize = 168;
pub const LED_COUNT: usize = 9;

const MODE: usize = 12; // TOP_DOWN lighting mode = effect id
const LED_BASE: usize = 95; // TOP_DOWN per-LED colours, RGB
const STORE_TO_FLASH: usize = 167;

pub type Rgb = [u8; 3];

/// Effects GI offers for this monitor, in its UI order: (id, English name).
pub const EFFECTS: &[(u8, &str)] = &[
    (0, "Off"),
    (1, "Static"),
    (2, "Breathing"),
    (3, "Flashing"),
    (5, "Lightning"),
    (7, "Meteor"),
    (21, "Color Pulse"),
    (22, "Color Cycle"),
    (23, "Color Wave"),
    (24, "Marquee"),
    (26, "Rainbow"),
];

pub const MARQUEE: u8 = 24;

/// Build the frame exactly as GI does (constants included), with our effect and colours.
/// `save`: also store the state in the LED controller's flash (GI does this on every click;
/// we only do it once the user stops changing things).
pub fn frame(effect: u8, colors: &[Rgb; LED_COUNT], save: bool) -> [u8; REPORT_LEN] {
    let mut f = [0u8; REPORT_LEN];
    f[0] = REPORT_ID;
    // TOP_UP channel (unused on this model): static, speed 1, brightness 100
    f[1] = 0x01;
    f[5] = 1;
    f[6] = 100;
    // TOP_DOWN channel
    f[MODE] = effect;
    f[16] = 1; // speed (GI never changes it)
    f[17] = 100; // brightness (overall brightness is OSD register 074)
    // per-LED colour tables default to red, as in GI's template
    for i in (23..STORE_TO_FLASH).step_by(3) {
        f[i] = 0xFF;
    }
    for (n, c) in colors.iter().enumerate() {
        f[LED_BASE + 3 * n..LED_BASE + 3 * n + 3].copy_from_slice(c);
    }
    if effect == MARQUEE {
        f[2] = 0xFF;
        f[13] = 0xFF;
        f[21] = 0x80; // user-defined colours
    }
    f[STORE_TO_FLASH] = save as u8;
    f
}

/// Current effect id from a GetFeature reply (the controller doesn't echo colours).
pub fn effect_of(reply: &[u8]) -> Option<u8> {
    (reply.first() == Some(&REPORT_ID)).then(|| reply.get(MODE).copied()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_red_matches_gi_worked_example() {
        let f = frame(1, &[[0xFF, 0, 0]; LED_COUNT], true);
        assert_eq!(&f[..23], &[0x72, 1, 0, 0, 0, 1, 100, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 100, 0, 0, 0, 0, 0]);
        for i in (23..167).step_by(3) {
            assert_eq!(&f[i..i + 3], &[0xFF, 0, 0]);
        }
        assert_eq!(f[167], 1);
    }

    #[test]
    fn colours_land_on_leds() {
        let mut c = [[0xFF, 0, 0]; LED_COUNT];
        c[0] = [0, 0, 0xFF];
        c[8] = [1, 2, 3];
        let f = frame(26, &c, false);
        assert_eq!(f[12], 26);
        assert_eq!(&f[95..98], &[0, 0, 0xFF]);
        assert_eq!(&f[119..122], &[1, 2, 3]);
        assert_eq!(&f[122..125], &[0xFF, 0, 0]);
        assert_eq!(f[167], 0);
        assert_eq!(effect_of(&f), Some(26));
    }
}
