#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod config;
mod hotkeys;
mod i18n;
mod preview;
mod schema;
mod shell;
mod toast;
mod wallpaper;
mod win;
mod worker;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use mc_hid::{Cmd, Identity, PanelProtectAnswer, PanelProtectEvent};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::schema::{Kind, Page, Row};
use crate::worker::{Event, Request};

slint::include_modules!();

/// Ids >= APP_ID are app settings, not monitor commands.
const APP_ID: i32 = 10_000;
const ID_LANGUAGE: i32 = APP_ID;
const ID_THEME: i32 = APP_ID + 1;
const ID_AUTOSTART: i32 = APP_ID + 2;
const ID_GKEY: i32 = APP_ID + 3;
/// Shortcut rows: HK_ID + index into actions::ACTIONS.
const HK_ID: i32 = APP_ID + 100;
/// RGB lighting rows (feature report 0x72, not OSD registers).
const LED_EFFECT: i32 = APP_ID + 200;
const LED_STRIP: i32 = APP_ID + 201;
const LED_PALETTE: i32 = APP_ID + 202;
const LED_R: i32 = APP_ID + 203;
const LED_G: i32 = APP_ID + 204;
const LED_B: i32 = APP_ID + 205;

const PALETTE: [mc_hid::led::Rgb; 12] = [
    [0xFF, 0x00, 0x00],
    [0xFF, 0x60, 0x00],
    [0xFF, 0xC8, 0x00],
    [0x80, 0xFF, 0x00],
    [0x00, 0xFF, 0x00],
    [0x00, 0xFF, 0xC0],
    [0x00, 0xC0, 0xFF],
    [0x00, 0x00, 0xFF],
    [0x80, 0x00, 0xFF],
    [0xFF, 0x00, 0xFF],
    [0xFF, 0x00, 0x80],
    [0xFF, 0xFF, 0xFF],
];

fn rgb(c: mc_hid::led::Rgb) -> slint::Color {
    slint::Color::from_rgb_u8(c[0], c[1], c[2])
}

struct State {
    cfg: config::Config,
    i18n: i18n::I18n,
    pages: Vec<Page>,
    identity: Option<Identity>,
    supported: Vec<Cmd>,
    values: HashMap<Cmd, u32>,
    /// Edits not yet confirmed by the monitor: command → number of the latest edit.
    /// Older readings of these are ignored, so a fast toggle never flips back on screen.
    pending: HashMap<Cmd, u64>,
    edit_seq: u64,
    /// Switches waiting for the monitor to confirm a click; they move only on its answer.
    confirming: HashMap<Cmd, std::time::Instant>,
    /// 0..pages.len() = monitor pages, then the hotkeys page, then app settings.
    page: usize,
    tx: std::sync::mpsc::Sender<Request>,
    hotkeys: Option<hotkeys::Registrar>,
    /// Shortcut row being recorded (index into ACTIONS).
    recording: Option<usize>,
    /// Shortcuts another program already owns.
    hotkey_failed: Vec<usize>,
    toaster: Option<toast::Toaster>,
    /// Panel-protect prompt currently shown, and GI's 50 s auto-answer.
    panel_prompt: Option<PanelProtectEvent>,
    panel_timer: slint::Timer,
    /// `--simulate-panel-protect N`: show the prompt without talking to the monitor.
    simulate: bool,
    /// LED edited on its own (None = all LEDs).
    led_selected: Option<usize>,
    /// Stores the LED state in the controller's flash once edits settle.
    led_save_timer: slint::Timer,
    /// Luminance (0..1) of the middle of the wallpaper: the automatic crosshair colour follows it.
    wall_luma: f32,
    /// When the monitor went away (to tell a power-off from a short USB hiccup).
    off_since: Option<std::time::Instant>,
}

impl State {
    fn t(&self, k: &str) -> SharedString {
        self.i18n.t(k).into()
    }

    fn is_app_page(&self) -> bool {
        self.page >= self.pages.len()
    }

    fn hotkeys_page(&self) -> usize {
        self.pages.len()
    }

    fn settings_page(&self) -> usize {
        self.pages.len() + 1
    }

    fn page_title(&self) -> SharedString {
        match self.page {
            p if p == self.hotkeys_page() => self.t("page.hotkeys"),
            p if p == self.settings_page() => self.t("app.settings"),
            p => self.t(self.pages[p].key),
        }
    }

    /// Actions offered for the G key and shortcuts: those the monitor supports
    /// (all of them while no monitor is connected, so shortcuts can be set up).
    fn available_actions(&self) -> Vec<usize> {
        (0..actions::ACTIONS.len())
            .filter(|&i| {
                actions::ACTIONS[i].probe.is_none_or(|c| self.identity.is_none() || self.supported.contains(&c))
            })
            .collect()
    }

    /// Options of the G-key list: "do nothing" followed by the available actions.
    fn gkey_options(&self) -> Vec<Option<usize>> {
        std::iter::once(None).chain(self.available_actions().into_iter().map(Some)).collect()
    }

    fn hotkey_binds(&self) -> Vec<(usize, hotkeys::Hotkey, bool)> {
        self.cfg
            .hotkeys
            .iter()
            .filter_map(|(id, hk)| {
                let i = actions::ACTIONS.iter().position(|a| a.id == id)?;
                let repeat = matches!(actions::ACTIONS[i].action, actions::Action::BrightnessUp | actions::Action::BrightnessDown);
                Some((i, *hk, repeat))
            })
            .collect()
    }

    /// (Re)register shortcuts; suspended while one is being recorded.
    fn apply_hotkeys(&self) {
        if let Some(r) = &self.hotkeys {
            r.set(if self.recording.is_some() { vec![] } else { self.hotkey_binds() });
        }
    }

    fn led_items(&self) -> Vec<SettingItem> {
        use mc_hid::led::EFFECTS;
        let led = &self.cfg.led;
        let on = self.identity.is_some() && self.values.get(&Cmd::RgbLighting) == Some(&1);
        let colors_on = on && led.effect != 0;
        let names: Vec<SharedString> = EFFECTS.iter().map(|(id, _)| self.t(&format!("led.effect.{id}"))).collect();
        let current = self.led_selected.map_or(led.colors[0], |i| led.colors[i]);
        let slider = |id: i32, key: &str, v: u8| SettingItem {
            id,
            kind: 0,
            icon: "\u{E790}".into(),
            title: self.t(key),
            value: v as i32,
            minimum: 0,
            maximum: 255,
            enabled: colors_on,
            ..Default::default()
        };
        vec![
            SettingItem {
                id: LED_EFFECT,
                kind: 1,
                icon: "\u{E945}".into(),
                title: self.t("led.effect"),
                value: EFFECTS.iter().position(|e| e.0 == led.effect).map_or(-1, |i| i as i32),
                options: ModelRc::new(VecModel::from(names)),
                enabled: on,
                ..Default::default()
            },
            SettingItem { kind: 3, title: self.t("section.led_colors"), ..Default::default() },
            SettingItem {
                id: LED_STRIP,
                kind: 7,
                icon: "\u{E781}".into(),
                title: self.t("led.leds"),
                description: match self.led_selected {
                    Some(i) => self.i18n.t("led.leds.one").replace("{n}", &(i + 1).to_string()).into(),
                    None => self.t("led.leds.all"),
                },
                value: self.led_selected.map_or(-1, |i| i as i32),
                colors: ModelRc::new(VecModel::from(led.colors.iter().map(|&c| rgb(c)).collect::<Vec<_>>())),
                enabled: colors_on,
                ..Default::default()
            },
            SettingItem {
                id: LED_PALETTE,
                kind: 8,
                icon: "\u{E2B1}".into(),
                title: self.t("led.palette"),
                value: -1,
                colors: ModelRc::new(VecModel::from(PALETTE.iter().map(|&c| rgb(c)).collect::<Vec<_>>())),
                enabled: colors_on,
                ..Default::default()
            },
            slider(LED_R, "ColorRed", current[0]),
            slider(LED_G, "ColorGreen", current[1]),
            slider(LED_B, "ColorBlue", current[2]),
        ]
    }

    /// Send the LED state now (RAM only) and store it in flash once edits settle.
    fn apply_led(&self) {
        let led = &self.cfg.led;
        let _ = self.tx.send(Request::Led(Box::new(mc_hid::led::frame(led.effect, &led.colors, false))));
        self.cfg.save();
        let tx = self.tx.clone();
        let (effect, colors) = (led.effect, led.colors);
        self.led_save_timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_secs(3), move || {
            let _ = tx.send(Request::Led(Box::new(mc_hid::led::frame(effect, &colors, true))));
        });
    }

    fn hotkey_items(&self) -> Vec<SettingItem> {
        let mut v = vec![SettingItem { kind: 3, title: self.t("section.gkey"), ..Default::default() }];
        let opts = self.gkey_options();
        let current = actions::by_id(&self.cfg.gkey).map(actions::info);
        let idx = opts
            .iter()
            .position(|o| match (o, current) {
                (None, None) => true,
                (Some(i), Some(c)) => actions::ACTIONS[*i].id == c.id,
                _ => false,
            })
            .unwrap_or(0);
        let names: Vec<SharedString> =
            opts.iter().map(|o| o.map_or_else(|| self.t("action.none"), |i| self.t(actions::ACTIONS[i].id))).collect();
        v.push(SettingItem {
            id: ID_GKEY,
            kind: 1,
            icon: "\u{E765}".into(),
            title: self.t("gkey.action"),
            description: self.t("gkey.action.desc"),
            value: idx as i32,
            options: ModelRc::new(VecModel::from(names)),
            enabled: true,
            ..Default::default()
        });
        v.push(SettingItem { kind: 3, title: self.t("section.shortcuts"), ..Default::default() });
        for i in self.available_actions() {
            let a = &actions::ACTIONS[i];
            let bound = self.cfg.hotkeys.get(a.id);
            let recording = self.recording == Some(i);
            v.push(SettingItem {
                id: HK_ID + i as i32,
                kind: 6,
                icon: a.icon.into(),
                title: self.t(a.id),
                description: if recording {
                    self.t("hotkey.hint")
                } else if self.hotkey_failed.contains(&i) {
                    self.t("hotkey.busy")
                } else {
                    "".into()
                },
                value: recording as i32,
                maximum: bound.is_some() as i32,
                text: if recording {
                    self.t("hotkey.press")
                } else {
                    bound.map_or_else(|| self.t("hotkey.none"), |h| hotkeys::display(h).into())
                },
                enabled: true,
                ..Default::default()
            });
        }
        v
    }

    fn visible(&self, page: &Page) -> bool {
        page.rows.iter().any(|r| matches!(r, Row::Setting(s) if self.supported.contains(&s.probe)))
    }

    /// Pages shown in the nav pane (only those with at least one supported setting).
    fn nav_pages(&self) -> Vec<usize> {
        (0..self.pages.len()).filter(|&i| self.visible(&self.pages[i])).collect()
    }

    fn items(&self) -> Vec<SettingItem> {
        if self.page == self.hotkeys_page() {
            return self.hotkey_items();
        }
        if self.is_app_page() {
            return self.app_items();
        }
        let led_page = self.pages[self.page].key == "page.light";
        let mut out = Vec::new();
        let page = &self.pages[self.page];
        let mut pending_header: Option<&str> = None;
        for (idx, row) in page.rows.iter().enumerate() {
            match row {
                Row::Header(k) => pending_header = Some(k),
                Row::Setting(s) => {
                    if !self.supported.contains(&s.probe) {
                        continue;
                    }
                    if let Some(h) = pending_header.take() {
                        out.push(SettingItem { kind: 3, title: self.t(h), ..Default::default() });
                    }
                    let raw = self.values.get(&s.cmd).copied();
                    let is_button = matches!(s.kind, Kind::Button { .. });
                    let (kind, value, min, max, options) = match &s.kind {
                        Kind::Button { .. } => (5, 0, 0, 0, vec![]),
                        Kind::Slider { min, max } => (0, raw.unwrap_or(*min) as i32, *min as i32, *max as i32, vec![]),
                        Kind::Toggle => (2, raw.unwrap_or(0).min(1) as i32, 0, 1, vec![]),
                        Kind::Choice(opts) => {
                            let idx = raw.and_then(|v| opts.iter().position(|(ov, _)| *ov == v)).map_or(-1, |i| i as i32);
                            (1, idx, 0, 0, opts.iter().map(|(_, k)| self.t(k)).collect())
                        }
                    };
                    out.push(SettingItem {
                        id: (self.page * 1000 + idx) as i32,
                        kind,
                        icon: s.icon.into(),
                        title: self.t(s.key),
                        description: if s.desc.is_empty() { "".into() } else { self.t(s.desc) },
                        value,
                        minimum: min,
                        maximum: max,
                        options: ModelRc::new(VecModel::from(options)),
                        text: match &s.kind {
                            Kind::Button { label } => self.t(label),
                            _ => "".into(),
                        },
                        enabled: (raw.is_some() || is_button) && self.identity.is_some() && s.is_enabled(&self.values),
                        ..Default::default()
                    });
                }
            }
        }
        if led_page && self.supported.contains(&Cmd::RgbLighting) {
            out.extend(self.led_items());
        }
        out
    }

    fn app_items(&self) -> Vec<SettingItem> {
        let langs: Vec<SharedString> = self.i18n.languages().iter().map(|l| l.name.clone().into()).collect();
        let themes = vec![self.t("app.theme.system"), self.t("app.theme.light"), self.t("app.theme.dark")];
        let mut v = vec![
            SettingItem { kind: 3, title: self.t("app.section.appearance"), ..Default::default() },
            SettingItem {
                id: ID_LANGUAGE,
                kind: 1,
                icon: "\u{E774}".into(),
                title: self.t("app.language"),
                description: self.t("app.language.desc"),
                value: self.i18n.current_index() as i32,
                options: ModelRc::new(VecModel::from(langs)),
                enabled: true,
                ..Default::default()
            },
            SettingItem {
                id: ID_THEME,
                kind: 1,
                icon: "\u{E790}".into(),
                title: self.t("app.theme"),
                description: self.t("app.theme.desc"),
                value: self.cfg.theme,
                options: ModelRc::new(VecModel::from(themes)),
                enabled: true,
                ..Default::default()
            },
            SettingItem { kind: 3, title: self.t("app.section.startup"), ..Default::default() },
            SettingItem {
                id: ID_AUTOSTART,
                kind: 2,
                icon: "\u{E7E8}".into(),
                title: self.t("app.autostart"),
                description: self.t("app.autostart.desc"),
                value: shell::autostart_enabled() as i32,
                enabled: true,
                ..Default::default()
            },
            SettingItem { kind: 3, title: self.t("app.section.about"), ..Default::default() },
        ];
        let info = |icon: &str, k: &str, text: String| SettingItem {
            kind: 4,
            icon: icon.into(),
            title: self.t(k),
            text: text.into(),
            enabled: true,
            ..Default::default()
        };
        if let Some(id) = &self.identity {
            v.push(info("\u{E7F4}", "app.about.model", id.model.clone()));
            v.push(info("\u{E8F1}", "app.about.firmware", format!("{} (UART V{})", id.firmware, id.uart_version)));
            v.push(info("\u{E7F8}", "app.about.panel", id.panel.clone()));
            v.push(info("\u{E8EC}", "app.about.serial", id.serial.clone()));
        }
        v.push(info("\u{E946}", "app.about.version", env!("CARGO_PKG_VERSION").into()));
        v
    }
}

fn refresh(ui: &MainWindow, st: &State) {
    let nav_pages = st.nav_pages();
    let nav: Vec<NavItem> =
        nav_pages.iter().map(|&i| NavItem { icon: st.pages[i].icon.into(), label: st.t(st.pages[i].key) }).collect();
    ui.set_nav(ModelRc::new(VecModel::from(nav)));
    ui.set_nav_footer(ModelRc::new(VecModel::from(vec![
        NavItem { icon: "\u{E765}".into(), label: st.t("page.hotkeys") },
        NavItem { icon: "\u{E713}".into(), label: st.t("app.settings") },
    ])));
    let nav_index = if st.is_app_page() {
        nav_pages.len() + (st.page - st.pages.len())
    } else {
        nav_pages.iter().position(|&p| p == st.page).unwrap_or(0)
    };
    ui.set_current_page(nav_index as i32);
    ui.set_page_title(st.page_title());
    ui.set_items(ModelRc::new(VecModel::from(st.items())));
    ui.invoke_scroll_to_top();
    match &st.identity {
        Some(id) => {
            ui.set_connected(true);
            ui.set_monitor_name(id.model.clone().into());
            ui.set_monitor_detail(header_detail(st, id).into());
        }
        None => {
            ui.set_connected(false);
            ui.set_monitor_name(st.t("app.no_monitor"));
            ui.set_monitor_detail(st.t("app.no_monitor.desc"));
        }
    }
    refresh_preview(ui, st);
    ui.set_dark(win::resolve_dark(st.cfg.theme));
    ui.set_confirm_text(st.t("app.confirm"));
    ui.set_capturing(st.recording.is_some());
}

fn header_detail(st: &State, id: &Identity) -> String {
    let mut parts = vec![format!("{} {}", st.i18n.t("app.firmware"), id.firmware)];
    if let Some(hz) = st.values.get(&Cmd::RefreshRateHz).filter(|&&hz| hz > 0) {
        parts.push(format!("{hz} {}", st.i18n.t("app.hz")));
    }
    if st.values.get(&Cmd::HDR) == Some(&1) {
        parts.push("HDR".into());
    }
    parts.join(" · ")
}

/// Monitor-screen overlays, the values under the picture and the panel-refresh estimate.
fn refresh_preview(ui: &MainWindow, st: &State) {
    ui.set_panel_target(preview::target(st, Cmd::ProtectNotice));
    ui.set_osd(preview::osd(st));
    ui.set_chip_rows(preview::chips(st));
    ui.set_panel_text(preview::panel_text(st));
}

/// A panel refresh just ran (or was started): the monitor's counter starts over.
fn panel_refreshed(s: &mut State) {
    if s.cfg.panel_use_secs != 0 {
        s.cfg.panel_use_secs = 0;
        s.cfg.save();
    }
}

/// Update only values of the visible list (keeps ComboBox popups and slider drags stable).
fn refresh_values(ui: &MainWindow, st: &State) {
    ui.set_capturing(st.recording.is_some());
    refresh_preview(ui, st);
    let model = ui.get_items();
    let fresh = st.items();
    if model.row_count() != fresh.len() {
        ui.set_items(ModelRc::new(VecModel::from(fresh)));
        return;
    }
    for (i, item) in fresh.into_iter().enumerate() {
        if let Some(old) = model.row_data(i) {
            if old.value != item.value
                || old.enabled != item.enabled
                || old.text != item.text
                || old.description != item.description
                || old.maximum != item.maximum
                || !old.colors.iter().eq(item.colors.iter())
            {
                model.set_row_data(i, item);
            }
        }
    }
}

use slint::Model;

fn main() -> Result<(), slint::PlatformError> {
    if !shell::claim_single_instance() {
        return Ok(());
    }
    let start_hidden = std::env::args().any(|a| a == "--minimized");
    let cfg = config::Config::load();
    let mut i18n = i18n::I18n::load();
    i18n.select(&cfg.language);

    let ui = MainWindow::new()?;
    let weak = ui.as_weak();
    let simulate_pp: Option<u32> =
        std::env::args().skip_while(|a| a != "--simulate-panel-protect").nth(1).and_then(|c| c.parse().ok());
    let tx = if simulate_pp.is_some() {
        // simulation never touches the monitor (other apps sharing the HID device misread our traffic)
        std::sync::mpsc::channel().0
    } else {
        worker::spawn(move |ev| {
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    on_event(&ui, ev);
                }
            });
        })
    };

    let pages = schema::pages();
    let watch: Vec<Cmd> = pages
        .iter()
        .flat_map(|p| p.rows.iter())
        .filter_map(|r| match r {
            Row::Setting(s) if !matches!(s.kind, Kind::Button { .. }) => Some(s.cmd),
            _ => None,
        })
        .chain(schema::STATUS.iter().copied())
        .collect();
    let _ = tx.send(Request::Watch(watch));

    let st = Rc::new(RefCell::new(State {
        cfg,
        i18n,
        pages,
        identity: None,
        supported: vec![],
        values: HashMap::new(),
        pending: HashMap::new(),
        edit_seq: 0,
        confirming: HashMap::new(),
        page: std::env::args().skip_while(|a| a != "--page").nth(1).and_then(|p| p.parse().ok()).unwrap_or(0),
        tx,
        hotkeys: None,
        recording: None,
        hotkey_failed: vec![],
        toaster: None,
        panel_prompt: None,
        panel_timer: slint::Timer::default(),
        simulate: false,
        led_selected: None,
        led_save_timer: slint::Timer::default(),
        wall_luma: 0.0,
        off_since: None,
    }));
    {
        let icon = config::data_dir().join("icon.png");
        if !icon.exists() {
            let _ = std::fs::create_dir_all(config::data_dir());
            let _ = std::fs::write(&icon, include_bytes!("../assets/icon.png"));
        }
        toast::register(&icon);
        let _ = toast::ensure_shortcut();
        st.borrow_mut().toaster = toast::Toaster::new().ok();
    }
    // desktop wallpaper inside the monitor picture; re-checked while the window is open
    let check_wallpaper = {
        let weak = ui.as_weak();
        let last: std::cell::RefCell<Option<wallpaper::Source>> = Default::default();
        let wall_st = st.clone();
        std::rc::Rc::new(move |force: bool| {
            let Some(ui) = weak.upgrade() else { return };
            if !force && !ui.window().is_visible() {
                return;
            }
            let src = wallpaper::current();
            if last.borrow().as_ref() == Some(&src) {
                return;
            }
            *last.borrow_mut() = Some(src.clone());
            match src {
                wallpaper::Source::Color(r, g, b) => {
                    ui.set_wallpaper(slint::Image::default());
                    ui.set_wallpaper_color(slint::Color::from_rgb_u8(r, g, b));
                    let mut s = wall_st.borrow_mut();
                    s.wall_luma = preview::luma(r, g, b);
                    refresh_preview(&ui, &s);
                }
                wallpaper::Source::File(path, _) => {
                    let weak = ui.as_weak();
                    std::thread::spawn(move || match wallpaper::load(&path) {
                        Ok(buf) => {
                            let luma = preview::centre_luma(&buf);
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = weak.upgrade() {
                                    ui.set_wallpaper(slint::Image::from_rgba8(buf));
                                    if let Some(st) = STATE.with(|s| s.borrow().clone()) {
                                        let mut s = st.borrow_mut();
                                        s.wall_luma = luma;
                                        refresh_preview(&ui, &s);
                                    }
                                }
                            });
                        }
                        Err(e) => {
                            if std::env::var_os("MC_DEBUG").is_some() {
                                eprintln!("[ui] wallpaper {}: {e}", path.display());
                            }
                        }
                    });
                }
            }
        })
    };
    check_wallpaper(true);
    let wallpaper_timer = slint::Timer::default();
    {
        let check = check_wallpaper.clone();
        wallpaper_timer.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(5), move || check(false));
    }
    // the monitor counts its on-time towards the next panel refresh; count along while it's connected
    let panel_tick = slint::Timer::default();
    {
        let weak = ui.as_weak();
        let st = st.clone();
        let last = std::cell::Cell::new(std::time::Instant::now());
        panel_tick.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(60), move || {
            let gap = last.replace(std::time::Instant::now()).elapsed();
            let Some(ui) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if s.identity.is_none() || s.simulate || !s.supported.contains(&Cmd::ProtectNotice) {
                return;
            }
            // after sleep the timer fires late: that gap wasn't monitor time
            s.cfg.panel_use_secs += gap.as_secs().min(60);
            s.cfg.save();
            refresh_preview(&ui, &s);
        });
    }
    {
        let weak = ui.as_weak();
        let weak2 = ui.as_weak();
        let registrar = hotkeys::Registrar::spawn(
            move |id| {
                let weak = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let (Some(ui), Some(a)) = (weak.upgrade(), actions::ACTIONS.get(id)) {
                        run_action(&ui, a.action);
                    }
                });
            },
            move |failed| {
                let weak = weak2.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else { return };
                    let Some(st) = STATE.with(|s| s.borrow().clone()) else { return };
                    let mut s = st.borrow_mut();
                    if s.recording.is_none() && s.hotkey_failed != failed {
                        s.hotkey_failed = failed;
                        refresh_values(&ui, &s);
                    }
                });
            },
        );
        let mut s = st.borrow_mut();
        s.hotkeys = registrar;
        s.apply_hotkeys();
        let _ = s.tx.send(Request::WatchMacroKey(!s.cfg.gkey.is_empty()));
    }
    STATE.with(|s| *s.borrow_mut() = Some(st.clone()));
    ui.set_status_text(st.borrow().t("app.connecting"));
    refresh(&ui, &st.borrow());

    {
        let st = st.clone();
        let weak = ui.as_weak();
        ui.on_page_selected(move |nav_index| {
            let ui = weak.unwrap();
            let mut s = st.borrow_mut();
            let nav = s.nav_pages();
            let i = nav_index.max(0) as usize;
            s.page = nav.get(i).copied().unwrap_or(s.pages.len() + i.saturating_sub(nav.len()).min(1));
            if s.recording.take().is_some() {
                s.apply_hotkeys();
            }
            refresh(&ui, &s);
        });
    }
    {
        // a value under the monitor picture: open its page and point at the setting
        let st = st.clone();
        let weak = ui.as_weak();
        ui.on_go_to_setting(move |id| {
            let ui = weak.unwrap();
            let mut s = st.borrow_mut();
            let page = (id / 1000) as usize;
            if id < 0 || id >= APP_ID || page >= s.pages.len() || !s.visible(&s.pages[page]) {
                return;
            }
            s.page = page;
            if s.recording.take().is_some() {
                s.apply_hotkeys();
            }
            refresh(&ui, &s);
            ui.invoke_focus_setting(id);
        });
    }
    {
        let st = st.clone();
        let weak = ui.as_weak();
        ui.on_setting_changed(move |id, v| {
            let ui = weak.unwrap();
            let mut s = st.borrow_mut();
            match id {
                ID_LANGUAGE => {
                    s.i18n.select_index(v as usize);
                    s.cfg.language = s.i18n.current_code().to_string();
                    s.cfg.save();
                    TRAY.with(|t| {
                        if let Some(t) = t.borrow().as_ref() {
                            t.relabel(&s.i18n.t("app.tray.open"), &s.i18n.t("app.tray.quit"));
                        }
                    });
                    refresh(&ui, &s);
                }
                ID_AUTOSTART => {
                    shell::set_autostart(v != 0);
                    refresh(&ui, &s);
                }
                ID_GKEY => {
                    let opt = s.gkey_options().get(v.max(0) as usize).copied().flatten();
                    s.cfg.gkey = opt.map_or(String::new(), |i| actions::ACTIONS[i].id.to_string());
                    s.cfg.save();
                    let _ = s.tx.send(Request::WatchMacroKey(!s.cfg.gkey.is_empty()));
                }
                _ if (HK_ID..HK_ID + actions::ACTIONS.len() as i32).contains(&id) => {
                    let i = (id - HK_ID) as usize;
                    if v == 2 {
                        // clear button
                        s.cfg.hotkeys.remove(actions::ACTIONS[i].id);
                        s.cfg.save();
                        s.hotkey_failed.retain(|&f| f != i);
                        s.recording = None;
                    } else if s.recording == Some(i) {
                        s.recording = None; // second click cancels
                    } else {
                        s.recording = Some(i);
                    }
                    s.apply_hotkeys();
                    refresh_values(&ui, &s);
                    if s.recording.is_some() {
                        ui.invoke_focus_capture();
                    }
                }
                LED_EFFECT => {
                    if let Some(e) = mc_hid::led::EFFECTS.get(v.max(0) as usize) {
                        s.cfg.led.effect = e.0;
                        s.apply_led();
                        refresh_values(&ui, &s);
                    }
                }
                LED_STRIP => {
                    let i = v.max(0) as usize;
                    s.led_selected = if s.led_selected == Some(i) { None } else { Some(i) };
                    refresh_values(&ui, &s);
                }
                LED_PALETTE | LED_R | LED_G | LED_B => {
                    let sel = s.led_selected;
                    let targets: Vec<usize> = sel.map_or((0..mc_hid::led::LED_COUNT).collect(), |i| vec![i]);
                    for t in targets {
                        let c = &mut s.cfg.led.colors[t];
                        match id {
                            LED_PALETTE => *c = PALETTE[v.clamp(0, PALETTE.len() as i32 - 1) as usize],
                            LED_R => c[0] = v.clamp(0, 255) as u8,
                            LED_G => c[1] = v.clamp(0, 255) as u8,
                            _ => c[2] = v.clamp(0, 255) as u8,
                        }
                    }
                    s.apply_led();
                    refresh_values(&ui, &s);
                }
                ID_THEME => {
                    s.cfg.theme = v;
                    s.cfg.save();
                    win::apply_theme(&ui, v);
                    refresh(&ui, &s);
                }
                _ if id >= 0 && id < APP_ID => {
                    let (p, r) = (id as usize / 1000, id as usize % 1000);
                    let Some(Row::Setting(set)) = s.pages.get(p).and_then(|pg| pg.rows.get(r)) else { return };
                    let raw = match &set.kind {
                        Kind::Choice(opts) => match opts.get(v as usize) {
                            Some((val, _)) => *val,
                            None => return,
                        },
                        Kind::Button { .. } => 0,
                        _ => v.max(0) as u32,
                    };
                    let cmd = set.cmd;
                    let is_button = matches!(set.kind, Kind::Button { .. });
                    if !is_button && s.values.get(&cmd) == Some(&raw) {
                        return;
                    }
                    let (wcmd, wval) = set.write.map_or((cmd, raw), |f| f(raw));
                    let readable = cmd.spec().get.is_some();
                    // the monitor is read back until it shows the new value
                    let verify = (!is_button && readable).then_some((cmd, raw));
                    // a switch moves only when the monitor confirms; clicks meanwhile are ignored
                    let wait = matches!(set.kind, Kind::Toggle) && readable;
                    if wait {
                        if s.confirming.get(&cmd).is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(2)) {
                            return;
                        }
                        s.confirming.insert(cmd, std::time::Instant::now());
                    } else if !is_button {
                        s.values.insert(cmd, raw);
                    }
                    s.edit_seq += 1;
                    let n = s.edit_seq;
                    s.pending.insert(cmd, n);
                    s.pending.insert(wcmd, n);
                    let _ = s.tx.send(Request::Set { cmd: wcmd, value: wval, seq: n, verify });
                    if cmd == Cmd::PanelProtect {
                        panel_refreshed(&mut s);
                        refresh_preview(&ui, &s);
                    }
                    refresh_values(&ui, &s);
                }
                _ => {}
            }
        });
    }

    {
        let st = st.clone();
        let weak = ui.as_weak();
        ui.on_hotkey_key(move || {
            let ui = weak.unwrap();
            let mut s = st.borrow_mut();
            let Some(i) = s.recording else { return };
            let id = actions::ACTIONS[i].id;
            match hotkeys::capture() {
                hotkeys::Capture::Pending => return,
                hotkeys::Capture::Cancel => {}
                hotkeys::Capture::Clear => {
                    s.cfg.hotkeys.remove(id);
                    s.cfg.save();
                }
                hotkeys::Capture::Key(hk) => {
                    // one shortcut, one action
                    s.cfg.hotkeys.retain(|_, h| *h != hk);
                    s.cfg.hotkeys.insert(id.to_string(), hk);
                    s.cfg.save();
                }
            }
            s.recording = None;
            s.hotkey_failed.retain(|&f| f != i);
            s.apply_hotkeys();
            refresh_values(&ui, &s);
        });
    }

    // closing the window hides it to the tray; the app keeps running
    ui.window().on_close_requested(|| slint::CloseRequestResponse::HideWindow);
    let tray = {
        let s = st.borrow();
        shell::Tray::new(shell::WINDOW_TITLE, &s.i18n.t("app.tray.open"), &s.i18n.t("app.tray.quit"))
    };
    if let Some(t) = &tray {
        let weak = ui.as_weak();
        shell::on_tray(t.open_id.clone(), t.quit_id.clone(), move |a| {
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || match a {
                shell::TrayAction::Show => {
                    if let Some(ui) = weak.upgrade() {
                        show_window(&ui);
                    }
                }
                shell::TrayAction::Quit => {
                    let _ = slint::quit_event_loop();
                }
            });
        });
    }
    TRAY.with(|t| *t.borrow_mut() = tray);
    if let Some(code) = simulate_pp {
        st.borrow_mut().simulate = true;
        on_event(&ui, Event::PanelProtect(code));
        // like the monitor: the code is reported once, the next poll reads 0
        let weak = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_secs(1), move || {
            if let Some(ui) = weak.upgrade() {
                on_event(&ui, Event::PanelProtect(0));
            }
        });
    }
    if !start_hidden || TRAY.with(|t| t.borrow().is_none()) {
        ui.show()?;
        win::setup(&ui, st.borrow().cfg.theme);
    }
    slint::run_event_loop_until_quit()?;
    let _ = st.borrow().tx.send(Request::Shutdown);
    Ok(())
}

thread_local! {
    static TRAY: RefCell<Option<shell::Tray>> = const { RefCell::new(None) };
    static STATE: RefCell<Option<Rc<RefCell<State>>>> = const { RefCell::new(None) };
}

fn show_window(ui: &MainWindow) {
    let _ = ui.show();
    let theme = STATE.with(|s| s.borrow().as_ref().map(|s| s.borrow().cfg.theme)).unwrap_or(0);
    win::setup(ui, theme);
    win::bring_to_front(ui);
}

/// Run a shortcut / G-key action. Monitor actions go to the I/O thread.
fn run_action(ui: &MainWindow, action: actions::Action) {
    if action == actions::Action::ShowWindow {
        show_window(ui);
        return;
    }
    let Some(st) = STATE.with(|s| s.borrow().clone()) else { return };
    let s = st.borrow();
    if s.recording.is_none() {
        let _ = s.tx.send(Request::Action(action));
    }
}

/// The prompt to put up after the monitor reported `code`, if anything has to change.
///
/// Code 0 means "nothing new", not "withdrawn": the monitor reports a prompt and may read 0 on
/// the very next poll while it still waits for the answer. An open prompt therefore stays until
/// it is answered, times out or the monitor disconnects (GI ignores 0 as well).
fn prompt_to_show(open: Option<PanelProtectEvent>, code: u32) -> Option<PanelProtectEvent> {
    PanelProtectEvent::from_code(code).filter(|&ev| open != Some(ev))
}

/// GI's panel-protect popup, as a Windows reminder toast.
fn show_panel_prompt(ui: &MainWindow, s: &mut State, ev: PanelProtectEvent) {
    use PanelProtectEvent::*;
    let t = |k: &str| s.i18n.t(k).to_string();
    let mut title = t("pp.title");
    if ev.is_long() {
        title = format!("{title} — {}", t("pp.long"));
    }
    let unfinished = if ev.is_long() { t("pp.long_unfinished") } else { t("pp.short_unfinished") };
    let used = if ev.is_long() { t("pp.over1500h") } else { t("pp.over4h") };
    let body = match ev {
        ShortTime | LongTime | ShortTimeWithLater => vec![used, t("pp.run_now")],
        ForcedShortTime | ForcedLongTime => vec![used, t("pp.auto")],
        ManualShortNotFinished | ManualLongNotFinished => vec![unfinished, t("pp.later_from_menu")],
        ForcedShortInterrupted | ForcedLongInterrupted => vec![unfinished, t("pp.auto")],
        ShortInterrupted | LongInterrupted | ShortInterruptedWithLater | InterruptedNoLater => {
            vec![unfinished, t("pp.press_run")]
        }
    };
    let mut buttons = Vec::new();
    if ev.is_info() {
        buttons.push(toast::Button { arg: "ok", label: t("pp.ok") });
    } else {
        buttons.push(toast::Button { arg: "execute", label: t("pp.run") });
        if ev.offers_later() {
            buttons.push(toast::Button { arg: "later", label: t("pp.later") });
        }
        buttons.push(toast::Button { arg: "cancel", label: t("pp.cancel") });
    }
    s.panel_prompt = Some(ev);
    let weak = ui.as_weak();
    let shown = s.toaster.as_mut().map(|toaster| {
        toaster.show(&title, &body, &buttons, move |arg| {
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    answer_panel_prompt(&ui, &arg);
                }
            });
        })
    });
    if !matches!(shown, Some(Ok(()))) {
        // notifications unavailable: fall back to the window
        ui.set_status_text(format!("{title}: {}", body.join(" ")).into());
        show_window(ui);
    }
    let weak = ui.as_weak();
    s.panel_timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_secs(50), move || {
        if let Some(ui) = weak.upgrade() {
            answer_panel_prompt(&ui, "timeout");
        }
    });
}

fn answer_panel_prompt(ui: &MainWindow, arg: &str) {
    let Some(st) = STATE.with(|s| s.borrow().clone()) else { return };
    let mut s = st.borrow_mut();
    let Some(ev) = s.panel_prompt else { return };
    let answer = match arg {
        "execute" => PanelProtectAnswer::Execute,
        "later" => PanelProtectAnswer::Later,
        "cancel" | "ok" => PanelProtectAnswer::Cancel,
        "timeout" => ev.timeout_answer(),
        _ => {
            // click on the toast body: open the app, keep waiting for an answer
            drop(s);
            show_window(ui);
            return;
        }
    };
    s.panel_prompt = None;
    s.panel_timer.stop();
    if let Some(t) = s.toaster.as_mut() {
        t.hide();
    }
    if s.simulate {
        ui.set_status_text(format!("[simulation] {ev:?} → {answer:?}").into());
    } else {
        let _ = s.tx.send(Request::AnswerPanelProtect(answer));
        if answer == PanelProtectAnswer::Execute && !ev.is_long() {
            panel_refreshed(&mut s);
            refresh_preview(ui, &s);
        }
    }
}

fn clear_panel_prompt(s: &mut State) {
    s.panel_prompt = None;
    s.panel_timer.stop();
    if let Some(t) = s.toaster.as_mut() {
        t.hide();
    }
}

fn on_event(ui: &MainWindow, ev: Event) {
    let Some(st) = STATE.with(|s| s.borrow().clone()) else { return };
    let mut s = st.borrow_mut();
    match ev {
        Event::Connected(id, supported) => {
            s.identity = Some(id);
            s.supported = supported;
            // a monitor that was off for longer than a refresh cycle (~6 min) after it asked
            // for one has run it while in standby
            let was_off = s.off_since.take().is_some_and(|t| t.elapsed() >= std::time::Duration::from_secs(6 * 60));
            if was_off && s.cfg.panel_use_secs >= 4 * 3600 {
                panel_refreshed(&mut s);
            }
            // panel-protect prompts: OLED models (they answer ProtectNotice)
            let _ = s.tx.send(Request::WatchPanelProtect(s.supported.contains(&Cmd::ProtectNotice)));
            if !s.is_app_page() && !s.visible(&s.pages[s.page]) {
                s.page = s.nav_pages().first().copied().unwrap_or(s.pages.len());
            }
            ui.set_status_text("".into());
            refresh(ui, &s);
        }
        Event::Disconnected => {
            if s.identity.is_some() {
                s.off_since = Some(std::time::Instant::now());
            }
            s.identity = None;
            s.supported.clear();
            if !s.simulate {
                clear_panel_prompt(&mut s);
            }
            s.values.clear();
            s.pending.clear();
            s.confirming.clear();
            ui.set_status_text(s.t("app.connecting"));
            refresh(ui, &s);
        }
        Event::Values(vals, applied) => {
            for (c, v) in vals {
                match s.pending.get(&c) {
                    // read before the user's latest edit of it was written
                    Some(&n) if n > applied => continue,
                    Some(_) => {
                        s.pending.remove(&c);
                    }
                    None => {}
                }
                s.confirming.remove(&c);
                s.values.insert(c, v);
            }
            if let Some(id) = &s.identity {
                ui.set_monitor_detail(header_detail(&s, id).into());
            }
            refresh_values(ui, &s);
        }
        Event::PanelProtect(code) => {
            // the monitor asks for the short refresh: its counter has run out
            let short_due = matches!(
                PanelProtectEvent::from_code(code),
                Some(PanelProtectEvent::ShortTime | PanelProtectEvent::ForcedShortTime | PanelProtectEvent::ShortTimeWithLater)
            );
            if short_due && !s.simulate {
                let due = preview::panel_interval_secs(&s);
                if s.cfg.panel_use_secs < due {
                    s.cfg.panel_use_secs = due;
                    s.cfg.save();
                    refresh_preview(ui, &s);
                }
            }
            if let Some(ev) = prompt_to_show(s.panel_prompt, code) {
                show_panel_prompt(ui, &mut s, ev);
            }
        }
        Event::LedEffect(e) => {
            if s.cfg.led.effect != e {
                s.cfg.led.effect = e;
                s.cfg.save();
                refresh_values(ui, &s);
            }
        }
        Event::MacroKey => {
            let action = actions::by_id(&s.cfg.gkey);
            drop(s);
            if let Some(a) = action {
                run_action(ui, a);
            }
        }
        Event::Unconfirmed(cmd) => {
            s.confirming.remove(&cmd);
            s.pending.remove(&cmd);
        }
        Event::WriteFailed(cmd) => {
            ui.set_status_text(format!("{}: {}", s.i18n.t("app.write_failed"), cmd.spec().name).into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_survives_the_monitor_going_back_to_zero() {
        let open = prompt_to_show(None, 13);
        assert_eq!(open, Some(PanelProtectEvent::ShortTimeWithLater));
        // following polls: nothing new, and the same code again
        assert_eq!(prompt_to_show(open, 0), None);
        assert_eq!(prompt_to_show(open, 13), None);
        // a different request replaces the open one
        assert_eq!(prompt_to_show(open, 3), Some(PanelProtectEvent::ForcedShortTime));
        // unknown and GI-internal codes don't open anything
        assert_eq!(prompt_to_show(None, 0), None);
        assert_eq!(prompt_to_show(None, 11), None);
    }
}
