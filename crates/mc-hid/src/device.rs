//! USB HID transport.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice};

use crate::protocol::{self, ProtocolError, FRAME_LEN};
use crate::{model_name, Cmd};

/// VID/PID pairs GI treats as monitor scalers (MonitorHelper.supportDevList).
pub const SUPPORTED_IDS: &[(u16, u16)] = &[(0x1462, 0x3FA4), (0x1462, 0x3FA3), (0x0416, 0x5020), (0x1038, 0x1126)];

/// EDID manufacturer code of the supported monitors (bytes 8–9 of the EDID block).
pub const EDID_VENDOR: u16 = 0x3669;

/// Three-letter PnP id packed in an EDID manufacturer code (5 bits per letter, 1 = 'A').
/// Windows puts it in a monitor's device path (`\\?\DISPLAY#<id><product>#...`).
pub fn pnp_id(code: u16) -> String {
    [10u16, 5, 0].iter().map(|s| char::from(b'@' + ((code >> s) & 0x1f) as u8)).collect()
}

const REPORT_ID: u8 = 1;
const READ_TIMEOUT: Duration = Duration::from_millis(500);
const RETRIES: usize = 3;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("HID: {0}")]
    Hid(#[from] hidapi::HidError),
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error("monitor did not answer")]
    Timeout,
    #[error("no supported monitor found")]
    NotFound,
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    pub serial: String,
}

/// Static identity read once on connect.
#[derive(Debug, Clone, Default)]
pub struct Identity {
    pub model_index: u32,
    pub model: String,
    pub uart_version: u32,
    pub firmware: String,
    pub panel: String,
    pub serial: String,
}

pub fn enumerate() -> Result<Vec<DeviceInfo>> {
    let api = HidApi::new()?;
    let mut out: Vec<DeviceInfo> = api
        .device_list()
        .filter(|d| SUPPORTED_IDS.contains(&(d.vendor_id(), d.product_id())))
        // composite devices: GI only uses interface 0 (MI_00) or non-composite
        .filter(|d| d.interface_number() <= 0)
        .map(|d| DeviceInfo {
            path: d.path().to_string_lossy().into_owned(),
            vid: d.vendor_id(),
            pid: d.product_id(),
            serial: d.serial_number().unwrap_or_default().to_string(),
        })
        .collect();
    out.dedup_by(|a, b| a.path == b.path);
    Ok(out)
}

pub struct Monitor {
    dev: Mutex<HidDevice>,
    pub info: DeviceInfo,
    pub identity: Identity,
}

impl Monitor {
    /// Open the first supported monitor.
    pub fn open_first() -> Result<Self> {
        let info = enumerate()?.into_iter().next().ok_or(Error::NotFound)?;
        Self::open(info)
    }

    pub fn open(info: DeviceInfo) -> Result<Self> {
        let api = HidApi::new()?;
        let path = std::ffi::CString::new(info.path.clone()).map_err(|_| Error::NotFound)?;
        let dev = api.open_path(&path)?;
        let mut m = Monitor { dev: Mutex::new(dev), info, identity: Identity::default() };
        m.identity = m.read_identity()?;
        Ok(m)
    }

    fn read_identity(&self) -> Result<Identity> {
        let model_index = self.get(Cmd::Model)?;
        let uart = self.raw(Cmd::UARTVersion.spec().get.unwrap())?;
        let uart_version = match protocol::value_chars(&uart) {
            Some([b'V', a, b]) => std::str::from_utf8(&[a, b]).ok().and_then(|s| s.parse().ok()).unwrap_or(0),
            _ => 0,
        };
        let firmware = self
            .raw(Cmd::GetFWVersion.spec().get.unwrap())
            .ok()
            .and_then(|r| protocol::value_chars(&r))
            .map(|c| String::from_utf8_lossy(&c).into_owned())
            .unwrap_or_default();
        let panel = self
            .raw(Cmd::PanelName.spec().get.unwrap())
            .ok()
            .and_then(|r| protocol::decode_pstring(&r))
            .unwrap_or_default();
        let serial = [Cmd::FactorySN, Cmd::EDID]
            .iter()
            .filter_map(|c| self.raw(c.spec().get?).ok())
            .map(|r| String::from_utf8_lossy(&r[7..20.min(r.len())]).into_owned())
            .find(|s| s.chars().all(|c| c.is_ascii_alphanumeric()) && !s.chars().all(|c| c == '0'))
            .unwrap_or_default();
        Ok(Identity {
            model_index,
            model: model_name(model_index).unwrap_or("Unknown").replace('_', " "),
            uart_version,
            firmware,
            panel,
            serial,
        })
    }

    /// Send one ASCII frame and return the reply frame (report id stripped).
    pub fn raw(&self, frame: &[u8]) -> Result<Vec<u8>> {
        self.raw_with(frame, RETRIES, READ_TIMEOUT)
    }

    /// Does the monitor answer this read? One short attempt — used to discover features.
    pub fn probe(&self, cmd: Cmd) -> Option<u32> {
        let spec = cmd.spec();
        let reply = self.raw_with(spec.get?, 1, Duration::from_millis(150)).ok()?;
        protocol::decode_value(&spec, &reply).ok()
    }

    pub fn raw_with(&self, frame: &[u8], retries: usize, timeout: Duration) -> Result<Vec<u8>> {
        let dev = self.dev.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = [0u8; FRAME_LEN + 1];
        out[0] = REPORT_ID;
        let n = frame.len().min(FRAME_LEN);
        out[1..1 + n].copy_from_slice(&frame[..n]);
        // drain stale input reports
        let mut buf = [0u8; FRAME_LEN + 1];
        while dev.read_timeout(&mut buf, 0)? > 0 {}

        for _ in 0..retries {
            dev.write(&out)?;
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                let ms = deadline.saturating_duration_since(Instant::now()).as_millis() as i32;
                let got = dev.read_timeout(&mut buf, ms.max(1))?;
                if got == 0 {
                    continue;
                }
                let payload = if buf[0] == REPORT_ID { &buf[1..got] } else { &buf[..got] };
                // Other readers of the device (GI) cause replies we didn't ask for;
                // a write is acknowledged with `5600+`, a read echoes its header byte
                // (`58`→`5b`, `68`→`6b`) and the register at [4..7].
                let is_write = frame.get(1) == Some(&b'b');
                let matches = if is_write {
                    payload.starts_with(b"56")
                } else {
                    payload.first() == frame.first() && payload.get(4..7) == frame.get(4..7)
                };
                if matches {
                    return Ok(payload.to_vec());
                }
            }
        }
        Err(Error::Timeout)
    }

    pub fn get(&self, cmd: Cmd) -> Result<u32> {
        let spec = cmd.spec();
        let reply = self.raw(&protocol::encode_get(&spec)?)?;
        Ok(protocol::decode_value(&spec, &reply)?)
    }

    pub fn set(&self, cmd: Cmd, value: u32) -> Result<()> {
        let spec = cmd.spec();
        self.raw(&protocol::encode_set(&spec, value)?)?;
        Ok(())
    }

    /// Was the monitor's macro (G) key pressed since the last call?
    /// The scaler latches a press in register `110` (`5b00110001`) and clears it on read.
    pub fn macro_key_pressed(&self) -> Result<bool> {
        let reply = self.raw_with(b"5800110\r", 1, Duration::from_millis(200))?;
        Ok(reply.get(9) == Some(&b'1'))
    }

    /// OLED panel protect: pending panel-protect prompt raised by the scaler (`6800;30` → `6b00;3000N`).
    /// 0 = nothing new; other values are GI's `OLEDCareEventType` (see [`PanelProtectEvent`]).
    /// A code may be reported only once, so a later 0 doesn't mean the prompt was withdrawn.
    pub fn panel_protect_event(&self) -> Result<u32> {
        let reply = self.raw_with(b"6800;30\r", 1, Duration::from_millis(200))?;
        match reply.get(9) {
            Some(c) if c.is_ascii_digit() || (b':'..=b'?').contains(c) => Ok((c - b'0') as u32),
            _ => Err(Error::Timeout),
        }
    }

    /// Answer the scaler's panel-protect prompt.
    pub fn answer_panel_protect(&self, answer: PanelProtectAnswer) -> Result<()> {
        let frame: &[u8] = match answer {
            PanelProtectAnswer::Cancel => b"5b00;30000\r",
            PanelProtectAnswer::Execute => b"5b00;30001\r",
            PanelProtectAnswer::Later => b"5b00;30002\r",
        };
        self.raw(frame)?;
        Ok(())
    }

    /// RGB lighting: send a 168-byte feature report built by [`crate::led::frame`].
    pub fn set_led(&self, frame: &[u8; crate::led::REPORT_LEN]) -> Result<()> {
        let dev = self.dev.lock().unwrap_or_else(|e| e.into_inner());
        dev.send_feature_report(frame)?;
        Ok(())
    }

    /// RGB lighting: current effect id (the controller doesn't report colours).
    pub fn led_effect(&self) -> Result<u8> {
        let dev = self.dev.lock().unwrap_or_else(|e| e.into_inner());
        let mut buf = [0u8; crate::led::REPORT_LEN];
        buf[0] = crate::led::REPORT_ID;
        let n = dev.get_feature_report(&mut buf)?;
        crate::led::effect_of(&buf[..n]).ok_or(Error::Timeout)
    }

    pub fn set_packed(&self, frame: Vec<u8>) -> Result<()> {
        self.raw(&frame)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelProtectAnswer {
    Cancel,
    Execute,
    Later,
}

/// Prompt kinds reported by `panel_protect_event` (GI `OLEDCareEventType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelProtectEvent {
    /// 4 h of use: offer the short cycle.
    ShortTime,
    /// 1 500 h of use: offer the long cycle.
    LongTime,
    /// Will run on its own unless cancelled.
    ForcedShortTime,
    ForcedLongTime,
    /// A cycle started from the OSD didn't finish (informational).
    ManualShortNotFinished,
    ManualLongNotFinished,
    /// A cycle was interrupted with the power button.
    ShortInterrupted,
    LongInterrupted,
    ForcedShortInterrupted,
    ForcedLongInterrupted,
    ShortTimeWithLater,
    ShortInterruptedWithLater,
    InterruptedNoLater,
}

impl PanelProtectEvent {
    pub fn from_code(code: u32) -> Option<Self> {
        use PanelProtectEvent::*;
        Some(match code {
            1 => ShortTime,
            2 => LongTime,
            3 => ForcedShortTime,
            4 => ForcedLongTime,
            5 => ManualShortNotFinished,
            6 => ManualLongNotFinished,
            7 => ShortInterrupted,
            8 => LongInterrupted,
            9 => ForcedShortInterrupted,
            10 => ForcedLongInterrupted,
            // 11, 12 are GI-internal (prompts it raises itself for manual runs)
            13 => ShortTimeWithLater,
            14 => ShortInterruptedWithLater,
            15 => InterruptedNoLater,
            _ => return None,
        })
    }

    pub fn is_long(self) -> bool {
        use PanelProtectEvent::*;
        matches!(self, LongTime | ForcedLongTime | ManualLongNotFinished | LongInterrupted | ForcedLongInterrupted)
    }

    /// Runs by itself after the timeout unless cancelled.
    pub fn is_forced(self) -> bool {
        use PanelProtectEvent::*;
        matches!(self, ForcedShortTime | ForcedLongTime | ForcedShortInterrupted | ForcedLongInterrupted)
    }

    /// Only an "OK" button (nothing to run).
    pub fn is_info(self) -> bool {
        matches!(self, PanelProtectEvent::ManualShortNotFinished | PanelProtectEvent::ManualLongNotFinished)
    }

    pub fn offers_later(self) -> bool {
        matches!(self, PanelProtectEvent::ShortTimeWithLater | PanelProtectEvent::ShortInterruptedWithLater)
    }

    /// What GI answers when nobody reacts within 50 s.
    pub fn timeout_answer(self) -> PanelProtectAnswer {
        if self.is_forced() { PanelProtectAnswer::Execute } else { PanelProtectAnswer::Cancel }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pnp_id_unpacks_edid_code() {
        assert_eq!(super::pnp_id(0x10AC), "DEL");
        assert_eq!(super::pnp_id(super::EDID_VENDOR).len(), 3);
    }
}
