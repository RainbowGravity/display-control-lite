# Display Control Lite

[Русская версия](README.ru.md)

> [!IMPORTANT]
> **Display Control Lite is an independent, unofficial project.** It is not affiliated with,
> endorsed by, or supported by Micro-Star International Co., Ltd. (MSI). MSI is not responsible
> for this program, and questions about it should not be sent to MSI support. MSI, Gaming
> Intelligence and Mystic Light are trademarks of their respective owners and are used here
> only to describe compatibility.
>
> The program talks to the monitor over an independently reconstructed protocol. Use it at your
> own risk; no warranty is provided. This applies especially to saving lighting settings to
> flash and to starting OLED panel maintenance.

A lightweight alternative to the Gaming Intelligence (GI) utility. It works only with MSI
monitors that can be controlled over USB (the monitor's USB upstream cable must be connected
to the computer).

Written in Rust + Slint (Fluent / WinUI 3 style). No closed-source DLLs, no bundled Norton,
no telemetry, no OpenCV.

Tested on the MPG321URX QD-OLED (USB HID `1462:3FA4`, firmware 021).

| | Gaming Intelligence | Display Control Lite |
|---|---|---|
| Download | 1.19 GB | ~6 MB |
| RAM when idle | >100 MB | ~15 MB (private) |
| Dependencies | .NET Framework, VC++ x86, 30+ DLLs | none |

## Installation

Download `DisplayControlLite-<version>-setup.exe` from
[Releases](https://github.com/RainbowGravity/display-control-lite/releases) and run it.
No administrator rights are needed: the app installs to
`%LOCALAPPDATA%\Programs\Display Control Lite` and adds a Start menu shortcut. The installer
can also make it start with Windows (in the tray).

Uninstall it from Settings → Apps. Uninstalling removes autostart and shortcuts but keeps your
settings in `%APPDATA%\DisplayControlLite`, so a reinstall picks them up.

> Close GI completely before running Display Control Lite, including its background
> processes. If both programs run at the same time, they steal each other's replies from the
> monitor: GI then shows false OLED protection reminders and swallows some G key presses.

## Repository layout

```
crates/mc-hid    HID protocol (no I/O in protocol.rs) + transport; the command table is generated
crates/monctl    CLI: monctl info | get | set | dump | raw | led | commands
app/             GUI (Slint, Fluent), tray, autostart, shortcuts, G key, notifications
locales/         translations (JSON)
docs/            OSD and lighting protocol notes (in Russian)
installer/       Inno Setup script
tools/           command table generator, translation checker, installer build
```

## Building

```powershell
cargo build --release
```

Output: `target\release\DisplayControlLite.exe` and `target\release\monctl.exe`.

The installer is built with [Inno Setup 6](https://jrsoftware.org/isinfo.php)
(`winget install JRSoftware.InnoSetup`):

```powershell
.\tools\build_installer.ps1
```

It builds the release binaries and writes `target\installer\DisplayControlLite-<version>-setup.exe`;
the version comes from `Cargo.toml`.

## Languages

15 languages are built in. All translations were made for this project; no strings are taken
from GI. Features are named by what they do ("screen magnifier", "shadow boost", "RGB
lighting") rather than by marketing names. If a language lacks a string, the English text is
shown.

To add or fix a language without rebuilding, put `xx.json` into a `locales` folder next to the
exe or into `%APPDATA%\DisplayControlLite\locales`. The format is a flat
`{"key": "text"}` object; the language name goes in `"_name"`, and `locales/en.json` lists all
keys. After editing translations run `python -I tools/check_locales.py`: it checks that the
keys match English, placeholders such as `{n}` are intact, and no brand names slipped in.

## Sidebar

Under the monitor name there is a drawing of the monitor (vector `app/assets/monitor.svg`)
showing the desktop wallpaper of that monitor. The wallpaper is scaled down with WIC on a
background thread, and while the window is open the app checks every 5 seconds whether it has
changed.

On top of the picture's screen you see what the monitor itself draws:

- **Refresh rate and timer**: dark plates in the selected corner. As on the monitor, the
  refresh rate sits at the screen edge and the timer next to it, closer to the centre: below the
  refresh rate in the top corners, above it in the bottom ones. The timer countdown can't be
  read over USB, so its start value `15:00` is shown.
- **Signal info**: input and refresh rate at the right edge.
- **Crosshair**: the selected style (1–6, our own vector drawings) and colour. "Auto" is drawn
  dark blue on light wallpapers and white on dark ones, judged by the brightness of the
  wallpaper's centre.

Below the picture a row shows the picture mode, the HDR profile (only with an HDR signal),
brightness, contrast and sharpness; zero values are hidden. The RGB button always comes last:
with lighting on, the LED on its icon is filled and glowing and the effect is named next to
it; with lighting off, the LED is empty and struck through.

Above the picture is roughly how long is left until the panel refresh reminder. The monitor
doesn't report its own counter, so the app counts by itself: minutes while the monitor is
connected, against 4 or 24 hours (the "Refresh reminder" setting). The count restarts after a
refresh is started from the app or from the notification, and when the monitor was off for
more than 6 minutes after the deadline (it runs the cycle in standby). When the monitor itself
asks for a refresh, "Panel refresh is due" is shown.

The chips below the picture, the time line above it and everything drawn on the picture's
screen (refresh rate, timer, signal info, crosshair) are clickable: a click opens the page
where that is set, scrolls to the right row and briefly outlines it.

## Shortcuts and the G key

The "Shortcuts" page:

- **The G key on the monitor.** You can choose what it does; by default it opens the window,
  as in GI. The app polls register `110` every 300 ms; the monitor latches a press and clears
  it on read.
- **Keyboard shortcuts.** System-wide (`RegisterHotKey`). The set of actions is the same as
  GI's for this model: brightness ±5, game mode, input source, refresh rate counter, timer,
  crosshair, screen magnifier, KVM, HDMI CEC, DSC, image size.
  - Press the button, then the key combination. A modifier is required; without one only
    F1–F24 and media keys can be assigned.
  - Esc cancels, Backspace or ✕ removes the shortcut.
  - Keys are matched by physical position, so the keyboard layout doesn't matter.
  - If another program already uses the combination, a warning appears under it.

## OLED panel protection reminder

Like GI, the app polls event `6800;30` once a second. When the monitor asks for maintenance
(4 or 1500 hours of use, an interrupted cycle and so on), a high-priority Windows reminder
notification appears. It stays on screen until you choose "Run", "Later" or "Cancel", and the
answer is sent to the monitor (`5b00;3000X`).

- If nothing is chosen within 50 seconds, the answer follows GI: a regular event is
  cancelled, forced maintenance is started.
- For Windows to show pop-up banners, the app creates a `Display Control Lite` Start menu
  shortcut with the AppUserModelID `DisplayControlLite.Desktop`.
- To see the notification without a monitor, run
  `DisplayControlLite.exe --simulate-panel-protect 13`. In this mode the app doesn't talk to
  the monitor at all.

## Lighting

The "Lighting" page turns the lighting on and sets its brightness (registers 086/074), picks
one of 11 effects and the colour of each of the 9 LEDs (palette and R/G/B). The LEDs are driven
by the 168-byte HID feature report `0x72`, protocol V34 (see `docs/LIGHTING.md`).

- Changes apply immediately. The state is saved to the controller's flash once, 3 seconds
  after the last change.
- The controller reports only the current effect, so colours are kept in `config.json`.
- CLI: `monctl led`, `monctl led <effect> [RRGGBB] [save]`.

## How it works

The window never waits for USB: all communication with the monitor runs on a background
thread (`app/src/worker.rs`).

- **Writes are confirmed by reading back.** After each write the value is read every 25 ms,
  up to 8 times, until the monitor reports the new one. A switch flips only after this
  confirmation.
- **Repeats are collapsed.** If requests arrive while the monitor is busy, only the latest
  value is sent. Fast clicks and slider drags both behave this way.
- **Available settings are probed.** On first connection the app probes the monitor and saves
  the list of supported settings in `%APPDATA%\DisplayControlLite\features.json` (per model
  and firmware).

The app used to be called Monitor Control. On the first start under the new name it moves the
settings folder from `%APPDATA%\MonitorControl`, the autostart entry and the Start menu
shortcut by itself.

## License

MIT, see [LICENSE](LICENSE). The UI is built with [Slint](https://slint.dev) under its
Royalty-free License.
