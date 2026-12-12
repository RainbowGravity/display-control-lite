//! Gaming monitor control over USB HID: the scaler's "UART over HID" OSD protocol, as used by
//! the vendor's utility (GI), reimplemented without its native DLLs.

mod commands;
pub mod device;
pub mod led;
mod models;
pub mod protocol;

pub use commands::Cmd;
pub use device::{enumerate, pnp_id, DeviceInfo, EDID_VENDOR, Error, Identity, Monitor, PanelProtectAnswer, PanelProtectEvent, Result};
pub use models::model_name;

impl Cmd {
    /// Look up a command by its GI name, case-insensitively.
    pub fn from_name(name: &str) -> Option<Cmd> {
        Cmd::ALL.iter().copied().find(|c| c.spec().name.eq_ignore_ascii_case(name))
    }
}
