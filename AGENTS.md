# AGENTS.md

Guide for AI coding agents and humans working on **Display Control Lite**: an open-source (MIT),
unofficial Windows replacement for the vendor's monitor utility ("GI" in code comments). It controls
MSI monitors over USB HID: 64-byte reports (Report ID 1) carrying ASCII OSD frames, e.g. read
`5800RRR\r`, write `5b00RRRVVV\r`. Rust + Slint 1.19 (Fluent / WinUI 3 look), 15 UI languages.
`README.md` is in English with a Russian twin `README.ru.md` (keep both in step); code, comments,
commits and this file are in English. Windows only.

## Layout

```
crates/mc-hid/      protocol library
  src/protocol.rs   frame encoding/decoding, no I/O
  src/device.rs     hidapi transport, Monitor, Identity, panel-protect prompt
  src/led.rs        RGB lighting: 168-byte feature report 0x72
  src/models.rs     model index -> name
  src/commands.rs   GENERATED (Cmd enum + CommandSpec table), do not edit by hand
crates/monctl/      CLI: list | info | get | set | dump | raw | led | commands
app/                GUI, binary DisplayControlLite.exe
  ui/main.slint     the whole Slint UI (compiled by build.rs with the "fluent" style)
  src/main.rs       State, page/item models, UI callbacks; app-side row ids (APP_ID, HK_ID, LED_*)
  src/schema.rs     declarative pages/rows of monitor settings and their enable rules
  src/worker.rs     background thread that owns the HID device (UI never blocks on USB)
  src/preview.rs    monitor picture overlays (refresh rate, timer, crosshair) and value chips
  src/actions.rs    one-shot actions for hotkeys and the monitor's G key
  src/hotkeys.rs    RegisterHotKey thread, key capture
  src/shell.rs      tray, autostart (HKCU Run), single instance, migration from the old name
  src/toast.rs      WinRT toast notifications (AUMID DisplayControlLite.Desktop)
  src/i18n.rs       embedded + user-supplied locales, fallback to English
  src/config.rs     config.json; wallpaper.rs, win.rs: desktop wallpaper, window helpers
  assets/           app.ico, icon.png, monitor.svg (our own artwork)
locales/*.json      15 languages, flat {"key": "text"}; en.json is the reference
tools/              gen_commands.py, check_locales.py, build_installer.ps1
installer/          Inno Setup script for the per-user setup exe
docs/               PROTOCOL.md (OSD frames), LIGHTING.md (LED report) - in Russian
```

## Build, test, check

```powershell
cargo build --release          # target\release\DisplayControlLite.exe and monctl.exe
cargo test --release           # unit tests in mc-hid, schema.rs, preview.rs, actions.rs
python -I tools/check_locales.py   # every locale must print "ok"
```

- The running app locks `target\release\DisplayControlLite.exe`. If you started it, stop that
  instance (only that one) before rebuilding. Do not kill a copy the user is running.
- Debug builds keep the console window; setting `MC_DEBUG` logs worker I/O (writes,
  G key, panel-protect events) and wallpaper errors to stderr.
- Useful flags: `--minimized`, `--page N`, `--simulate-panel-protect N` (shows the OLED prompt
  toast without touching the monitor at all - use this to test notifications).
- The vendor utility must be fully closed while testing: both programs read the same HID replies.

## Where to add things

**A monitor setting.** Add a `row(Cmd::X, "key", icon, kind)` to the right `Page` in
`app/src/schema.rs` (`Kind::Slider`, `Choice` of `(device value, translation key)`, `Toggle`,
`Button`). Use `.desc()`, `.when(rule)` for grey-out rules, `.probe(cmd)` if visibility depends on
another register, `.write(f)` if the UI value maps to a different register (see `write_mode`).
Rows appear only if the monitor answers the probe; the supported set is cached per model and
firmware in `%APPDATA%\DisplayControlLite\features.json` (delete it to re-probe). The `Cmd`
must already exist in `mc-hid` (`monctl commands` lists them). App-side rows (language, hotkeys,
LED) are built in `main.rs`, not in the schema.

**Commands.** `commands.rs` is produced by
`python -I tools/gen_commands.py <Nuvoton.cs> <CommandType.cs> crates/mc-hid/src/commands.rs`
from decompiled vendor sources. Those sources live outside the repo and must never be added,
quoted or copied into it. Command names that are vendor marketing terms are mapped to neutral
names via the `RENAME` table in that script; add to it rather than editing the output.

**UI strings.** Every key must exist in all 15 `locales/*.json` files, in the same order as
`en.json`, non-empty, with the same `{placeholders}`, and without vendor brand/feature names
(`check_locales.py` enforces all of this; its `BANNED` regex is rot13-encoded on purpose).
Write real translations, never copy strings from the vendor utility. A new built-in language
also needs an entry in `BUILTIN` in `app/src/i18n.rs`; it needs a `"_name"` key.

**Icons.** Icon strings are Segoe Fluent Icons glyphs (`"\u{E706}"` etc., font set in
`Theme.icon-font`). A few icons are our own drawings selected by a word; the `Icon` component in
`main.slint` handles `"landscape"` (picture mode) and `"hdr"`. To add one, extend its `drawn`
condition, `preferred-width` and add an `if root.text == "...": Path { ... }` branch.

## Legal and naming rules

- No vendor code, binaries, DLLs, assets, icons, translations or marketing names in the repo.
  Use neutral functional names ("magnifier", "shadow boost", "RGB lighting").
- `locales/gi/` is git-ignored third-party text. Never commit it, never `git add -f` it.
- Don't imitate the vendor's branding (logos, colours, product naming). The README's
  "independent, unofficial" disclaimer must stay.

## Hardware safety (testing on a real monitor)

- Prefer tests, `--simulate-panel-protect` and read-only commands (`monctl info/get/dump`).
- If you must write, change a setting briefly and restore the user's previous value right after
  (read it first). Don't leave the monitor in a different mode, input or KVM state.
- Never send the panel-protect `Execute` answer (`5b00;30001`) or press the PanelProtect /
  Reset buttons: they start the ~6-minute OLED refresh cycle or reset the monitor's
  menu settings to factory defaults.
- Avoid repeated writes to state stored in flash. LED frames with byte 167 = 1 (`monctl led ... save`)
  write the controller's flash; the app sends 0 while editing and 1 once, 3 s after the last change.
- Use `monctl raw` only with ASCII OSD frames from `docs/PROTOCOL.md`: the same channel accepts
  binary firmware/bootloader commands.
- Writes are confirmed by reading back (every 25 ms, up to 8 tries, `worker.rs`); keep all HID
  traffic (OSD and LED) on the worker thread.

## Releases

- `.\tools\build_installer.ps1` builds release binaries and runs Inno Setup 6 on
  `installer/DisplayControlLite.iss`; output: `target\installer\DisplayControlLite-<ver>-setup.exe`.
  The version comes from `[workspace.package]` in `Cargo.toml`: bump it there, nowhere else.
- The installer is per-user (no admin). Its Run value name, AUMID and shortcut name must stay in
  step with `RUN_VALUE` (shell.rs), `AUMID` and the shortcut path (toast.rs).
- Tag `vX.Y.Z` and attach the setup exe to the GitHub release.

## Slint gotchas (1.19)

- In `Flickable`/`ScrollView` use `content-y` / `content-height`; `viewport-*` are deprecated aliases.
- `Rectangle` (and `Window`) have a deprecated `color` alias of `background`. A custom component
  that needs its own `color` property (like `Icon`) must not inherit `Rectangle`.
- `build.rs` compiles with the `fluent` style; the software renderer is used (no GPU backend).

## Data and config

All app data is in `%APPDATA%\DisplayControlLite\` (`config.json`, `features.json`, optional
`locales\`). Extra/override locales are also read from `locales\` next to the exe. The app was
previously named "Monitor Control": `shell::migrate_from_old_name()` moves
`%APPDATA%\MonitorControl`, the old autostart value, Start-menu shortcut and AUMID registration
on start; it is a no-op once those are gone. Keep it.

## Commits

Short imperative subject in English describing the user-visible change, no prefix tags, e.g.
"Add an RGB lighting button under the monitor picture",
"Open a setting by clicking its overlay on the monitor picture". Optional body explains why.
Commit only when asked; never commit `target/`, logs or `locales/gi/`.
