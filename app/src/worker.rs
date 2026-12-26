//! Background thread that owns the HID device. The UI never blocks on USB I/O.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use mc_hid::{Cmd, Identity, Monitor, PanelProtectAnswer};

use crate::actions::{self, Action};

pub enum Request {
    /// Write a value. `seq` orders the UI's edits (see [`Event::Values`]); `verify` is the
    /// register and value that show the write took effect (read back until they match).
    Set { cmd: Cmd, value: u32, seq: u64, verify: Option<(Cmd, u32)> },
    Action(Action),
    /// Poll the monitor's G (macro) key.
    WatchMacroKey(bool),
    /// Poll the OLED panel-protect prompt (OLED models).
    WatchPanelProtect(bool),
    AnswerPanelProtect(PanelProtectAnswer),
    /// RGB lighting feature report (latest wins).
    Led(Box<[u8; mc_hid::led::REPORT_LEN]>),
    /// Commands whose values the UI wants to track.
    Watch(Vec<Cmd>),
    Shutdown,
}

pub enum Event {
    Connected(Identity, Vec<Cmd>),
    Disconnected,
    /// Values read from the monitor, after every edit up to the given number was written.
    Values(Vec<(Cmd, u32)>, u64),
    WriteFailed(Cmd),
    /// A written value could not be read back at all: the UI stops waiting for it.
    Unconfirmed(Cmd),
    MacroKey,
    /// Panel-protect code changed (0 = nothing new; it does not withdraw an earlier prompt).
    PanelProtect(u32),
    /// RGB lighting effect currently running on the LED controller.
    LedEffect(u8),
}

const POLL: Duration = Duration::from_secs(4);
/// GI polls the key once a second; a bit faster feels instant and costs one tiny HID read.
const KEY_POLL: Duration = Duration::from_millis(300);
/// Same rate as GI's panel-protect detector.
const OLED_POLL: Duration = Duration::from_secs(1);
const RECONNECT: Duration = Duration::from_secs(2);
/// The scaler acknowledges a write at once but applies it afterwards, and commands sent in
/// that window can be lost. A write is therefore confirmed by reading the value back every
/// VERIFY_STEP, at most VERIFY_TRIES times (200 ms in all, GI's fixed pause after a write).
const VERIFY_STEP: Duration = Duration::from_millis(25);
const VERIFY_TRIES: usize = 8;
/// Pause after a write that cannot be read back (buttons, actions).
const SETTLE: Duration = Duration::from_millis(200);

pub fn run(rx: Receiver<Request>, emit: impl Fn(Event)) {
    let mut watch: Vec<Cmd> = Vec::new();
    let mut macro_key = false;
    let mut oled = false;
    let mut mem = actions::Memory::default();
    let mut applied: u64 = 0;
    'outer: loop {
        // ---- wait for a monitor ----
        let mon = loop {
            match Monitor::open_first() {
                Ok(m) => break m,
                Err(_) => match rx.recv_timeout(RECONNECT) {
                    Ok(Request::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
                    Ok(Request::Watch(w)) => watch = w,
                    Ok(Request::WatchMacroKey(on)) => macro_key = on,
                    Ok(Request::WatchPanelProtect(on)) => oled = on,
                    _ => {}
                },
            }
        };
        let supported = discover(&mon);
        emit(Event::Connected(mon.identity.clone(), supported.clone()));
        if supported.contains(&Cmd::RgbLighting) {
            if let Ok(e) = mon.led_effect() {
                emit(Event::LedEffect(e));
            }
        }
        let mut last_poll = Instant::now() - POLL;
        let mut last_key = Instant::now();
        let mut last_oled = Instant::now() - OLED_POLL;
        let mut oled_event: Option<u32> = None;

        // ---- connected loop ----
        loop {
            if last_poll.elapsed() >= POLL {
                match read_values(&mon, &watch, &supported) {
                    Some(v) => emit(Event::Values(v, applied)),
                    None => {
                        emit(Event::Disconnected);
                        continue 'outer;
                    }
                }
                last_poll = Instant::now();
            }
            if macro_key && last_key.elapsed() >= KEY_POLL {
                last_key = Instant::now();
                let r = mon.macro_key_pressed();
                if debug() && !matches!(r, Ok(false)) {
                    eprintln!("[io] macro key: {r:?}");
                }
                if let Ok(true) = r {
                    emit(Event::MacroKey);
                }
            }
            if oled && last_oled.elapsed() >= OLED_POLL {
                last_oled = Instant::now();
                if let Ok(code) = mon.panel_protect_event() {
                    if oled_event != Some(code) {
                        if debug() {
                            eprintln!("[io] panel protect event {code}");
                        }
                        oled_event = Some(code);
                        emit(Event::PanelProtect(code));
                    }
                }
            }
            let mut wait = POLL.saturating_sub(last_poll.elapsed());
            if macro_key {
                wait = wait.min(KEY_POLL.saturating_sub(last_key.elapsed()));
            }
            if oled {
                wait = wait.min(OLED_POLL.saturating_sub(last_oled.elapsed()));
            }
            let first = match rx.recv_timeout(wait) {
                Ok(r) => r,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            // coalesce bursts (slider drags): keep only the latest value per command
            let mut sets: BTreeMap<Cmd, (u32, u64, Option<(Cmd, u32)>)> = BTreeMap::new();
            let mut order: Vec<Cmd> = Vec::new();
            let mut acts: Vec<Action> = Vec::new();
            let mut led: Option<Box<[u8; mc_hid::led::REPORT_LEN]>> = None;
            let mut seq = applied;
            let mut handle = |r: Request, sets: &mut BTreeMap<Cmd, (u32, u64, Option<(Cmd, u32)>)>| match r {
                Request::Set { cmd, value, seq: n, verify } => {
                    if sets.insert(cmd, (value, n, verify)).is_none() {
                        order.push(cmd);
                    }
                    seq = seq.max(n);
                    false
                }
                Request::Action(a) => {
                    acts.push(a);
                    false
                }
                Request::Led(f) => {
                    led = Some(f);
                    false
                }
                Request::Watch(w) => {
                    watch = w;
                    last_poll = Instant::now() - POLL;
                    false
                }
                Request::WatchMacroKey(on) => {
                    macro_key = on;
                    false
                }
                Request::WatchPanelProtect(on) => {
                    oled = on;
                    false
                }
                Request::AnswerPanelProtect(a) => {
                    if debug() {
                        eprintln!("[io] panel protect answer {a:?}");
                    }
                    let _ = mon.answer_panel_protect(a);
                    false
                }
                Request::Shutdown => true,
            };
            if handle(first, &mut sets) {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
            while let Ok(r) = rx.try_recv() {
                if handle(r, &mut sets) {
                    return;
                }
            }
            // quick toggles arrive as several requests: only the latest value per command
            // is written, each followed by a settle pause
            for c in order {
                let (value, n, verify) = sets[&c];
                if debug() {
                    eprintln!("[io] set {} = {value}", c.spec().name);
                }
                let wrote = mon.set(c, value).is_ok();
                match verify {
                    Some((rc, want)) => {
                        // report what the monitor really has, even when the write failed:
                        // the UI moves the control only on this answer
                        let mut got = None;
                        for i in 0..VERIFY_TRIES {
                            std::thread::sleep(VERIFY_STEP);
                            if let Ok(v) = mon.get(rc) {
                                got = Some(v);
                                if v == want {
                                    if debug() {
                                        eprintln!("[io] confirmed {} = {v} after {} ms", rc.spec().name, (i + 1) * 25);
                                    }
                                    break;
                                }
                            }
                        }
                        if debug() && got != Some(want) {
                            eprintln!("[io] not confirmed {}: {got:?}, wanted {want}", rc.spec().name);
                        }
                        // a slow change (picture mode) may land later: the page re-read below
                        // picks it up, so only a failed write is an error
                        if !wrote {
                            emit(Event::WriteFailed(c));
                        }
                        emit(Event::Values(got.map(|v| vec![(rc, v)]).unwrap_or_default(), n));
                        if got.is_none() {
                            emit(Event::Unconfirmed(rc));
                        }
                    }
                    None => {
                        if !wrote {
                            emit(Event::WriteFailed(c));
                        }
                        std::thread::sleep(SETTLE);
                    }
                }
            }
            applied = seq;
            if let Some(f) = &led {
                if debug() {
                    eprintln!("[io] led effect {} save {}", f[12], f[167]);
                }
                let _ = mon.set_led(f);
            }
            for a in &acts {
                if debug() {
                    eprintln!("[io] action {a:?}");
                }
                if let Err(e) = actions::execute(&mon, *a, &mut mem) {
                    if debug() {
                        eprintln!("[io] action {a:?} failed: {e}");
                    }
                }
                std::thread::sleep(SETTLE);
            }
            if !sets.is_empty() || !acts.is_empty() {
                // a mode change alters many other values: re-read the page
                last_poll = Instant::now() - POLL;
            }
        }
    }
}

/// Which readable commands does this monitor answer? Cached per model + firmware.
fn discover(mon: &Monitor) -> Vec<Cmd> {
    let id = &mon.identity;
    let key = format!("{}-{}", id.model_index, id.firmware);
    let path = crate::config::data_dir().join("features.json");
    let mut cache: BTreeMap<String, Vec<String>> =
        std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    if let Some(names) = cache.get(&key) {
        let known: Vec<Cmd> = names.iter().filter_map(|n| Cmd::from_name(n)).collect();
        // a name this build doesn't know means the cache is from an older build: probe again
        if known.len() == names.len() {
            return known;
        }
    }
    let found: Vec<Cmd> = Cmd::ALL.iter().copied().filter(|c| mon.probe(*c).is_some()).collect();
    cache.insert(key, found.iter().map(|c| c.spec().name.to_string()).collect());
    let _ = std::fs::create_dir_all(crate::config::data_dir());
    let _ = std::fs::write(&path, serde_json::to_string_pretty(&cache).unwrap_or_default());
    found
}

fn read_values(mon: &Monitor, watch: &[Cmd], supported: &[Cmd]) -> Option<Vec<(Cmd, u32)>> {
    let mut out = Vec::with_capacity(watch.len());
    let mut failures = 0;
    for &c in watch.iter().filter(|c| supported.contains(c)) {
        match mon.get(c) {
            Ok(v) => out.push((c, v)),
            Err(mc_hid::Error::Hid(_)) => return None,
            Err(_) => failures += 1,
        }
    }
    if failures > 0 && out.is_empty() {
        return None;
    }
    Some(out)
}

pub fn spawn(emit: impl Fn(Event) + Send + 'static) -> Sender<Request> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("monitor-io".into()).spawn(move || run(rx, emit)).expect("spawn io thread");
    tx
}

fn debug() -> bool {
    std::env::var_os("MC_DEBUG").is_some()
}
