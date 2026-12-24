# WinRazer

A **Windows 11** Razer mouse control app with **game-aware smart polling**, ported from
[MacRazer](https://github.com/ljyxr/MacRazer) (Swift/IOKit) to pure Rust. The HID protocol
is an exact port of MacRazer's `RazerReport` / `RazerCommands`, which themselves come from
OpenRazer's Linux driver.

> Unofficial. Not affiliated with, authorized by, or endorsed by Razer Inc.
> Protocol code is GPL-2.0-or-later (derived from OpenRazer / MacRazer).

## What it does

- **Game-aware smart polling** (the headlining feature): when one of your configured
  games starts, the mouse switches to that game's polling rate (up to 8000 Hz);
  when the game closes, the previous rate is restored automatically.
- Polling-rate read/write: 125 / 250 / 500 / 1000 Hz (classic) and up to 8000 Hz
  (`polling_rate2` capable mice).
- DPI stages, per-device profiles, RGB effects (off / static / breathing / spectrum /
  wave), brightness, device mode for the DPI button, idle time and low-battery threshold.
- Battery level, firmware/serial discovery, device enumeration.
- System tray app with live status, and a CLI for diagnostics.
- Button remap / gesture recognition scaffolding (low-level mouse hook).

## Why it is fast and lightweight

- **No polling of the device in the hot path.** HID writes happen only on state changes.
- Game detection scans process names once per second (configurable) via a single
  `CreateToolhelp32Snapshot` - typically well under 1 ms.
- Release profile: `opt-level="z"`, LTO, single codegen unit, panic=abort, stripped symbols.
  The binary is small and has no C runtime dependency (pure-Rust `windows` crate bindings).
- No kernel driver, no Synapse, no background updater.

## Architecture

```
src/
  protocol/report.rs    90-byte razer_report: wire layout, CRC, parse/serialize
  protocol/commands.rs  command builders (poll, DPI, RGB, battery, brightness, ...)
  protocol/devices.rs   PID registry, transaction ids, rate2 capability
  transport/hidwin.rs   Win32 SetupAPI + hid.dll transport (real mouse)
  transport/mock.rs     in-memory simulator (no hardware needed)
  controller.rs         MouseController: high-level device API + state
  smart_poll/mod.rs     game-aware state machine + debounce (the switching logic)
  smart_poll/game_detect.rs  Toolhelp32 process scan / foreground window
  config.rs             JSON settings, game rules, profiles, themes
  input.rs              button actions + gesture recognition
  tray.rs               system tray + background daemon threads
  cli.rs / main.rs      command-line diagnostics
```

### Polling protocol (ported exactly)

| Action | class | id (get/set) | data_size | value bytes |
|---|---|---|---|---|
| Get poll | 0x00 | 0x85 | 0x01 | - |
| Set poll | 0x00 | 0x05 | 0x01 | 1000→0x01, 500→0x02, 250→0x04, 125→0x08 |
| Get poll2 | 0x00 | 0xC0 | 0x01 | 8000→0x01, 4000→0x02, ... 125→0x40 |
| Set poll2 | 0x00 | 0x40 | 0x02 | [argument, code], sent twice (0x00 then 0x01) |

Wire: 90-byte feature report (id 0), transaction id 0x1f for Cobra/HyperSpeed,
CRC = XOR of bytes 2..87, SetFeature → 31 ms → GetFeature, retry busy status.

## Build

Requires Rust (stable) on Windows. `stable-x86_64-pc-windows-gnu` is the tested toolchain (see `rust-toolchain.toml`); with GNU, set `LIBRARY_PATH` to the Rust sysroot `self-contained` directory when linking.

```powershell
cargo build --release
cargo test
```

## Usage

```powershell
# See connected Razer mice
winrazer discover

# Run the tray app with smart polling (default; no subcommand)
winrazer

# Everything works without hardware via --simulate
winrazer --simulate info
winrazer --simulate poll            # read
winrazer --simulate poll 1000       # set
winrazer --simulate dpi 400 800 1600 3200
winrazer --simulate battery
winrazer --simulate rgb static ff0000
winrazer --simulate brightness 80

# Smart polling management
winrazer smartpoll status
winrazer smartpoll on
winrazer smartpoll off
winrazer config                     # open config.json in Notepad

# Full self-test on the simulator
winrazer selftest
```

## Configuration

Config lives at `%APPDATA%\WinRazer\config.json` (created on first run). The default
game rules cover CS2 and VALORANT; add your own:

```json
{
  "smart_polling": {
    "enabled": true,
    "idle_hz": 125,
    "scan_interval_ms": 1000,
    "enter_debounce": 1,
    "leave_debounce": 2,
    "foreground_only": false,
    "games": [
      { "process": "cs2.exe", "label": "Counter-Strike 2", "polling_hz": 1000 },
      { "process": "*valorant*", "label": "VALORANT", "polling_hz": 1000 },
      { "process": "eldenring.exe", "label": "Elden Ring", "polling_hz": 500 }
    ]
  }
}
```

Process names are matched case-insensitively. Patterns with `*` use wildcard
substring matching. Prioritised top-to-bottom (first match wins). Set
`foreground_only` to `true` to switch only when the game is the active window.

## Status / limitations

- Validated on physical hardware: Razer DeathAdder V3 Pro (PID `0x00c1`) — HID discovery, polling rate (classic → rate2 fallback up to 4000 Hz), DPI stages, battery/charging status, and game-aware smart polling.
- Button remapping and gestures currently provide the recognition/action data model;
  wiring the `WH_MOUSE_LL` callback into the tray loop is the remaining integration step.
- Bluetooth LE support (present in MacRazer for battery/DPI only) is not ported;
  polling-rate changes require a cable or 2.4 GHz dongle anyway.
