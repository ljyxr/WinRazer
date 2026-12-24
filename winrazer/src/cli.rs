// SPDX-License-Identifier: GPL-2.0-or-later
// Command-line diagnostics, analogous to MacRazer's CLI subcommands.
// All commands work against either the real HID device or --simulate.

use winrazer::config::{Config, LightingEffect};
use winrazer::controller::MouseController;
use winrazer::protocol::commands::{self, Rgb};
use winrazer::transport::mock::MockTransport;
use winrazer::transport::{hidwin, TransportError};
use winrazer::VENDOR_ID;
use std::process::Command as ProcessCommand;

type BoxError = Box<dyn std::error::Error>;

/// Build a controller over the real device, or the simulator if requested.
/// Returns an enum so we can hold either concrete type.
enum AnyController {
    Real(MouseController<hidwin::WindowsHidDevice>),
    Mock(MouseController<MockTransport>),
}

impl AnyController {
    fn refresh(&mut self) -> Result<(), TransportError> {
        match self {
            Self::Real(c) => c.refresh(),
            Self::Mock(c) => c.refresh(),
        }
    }
    fn info(&self) -> String {
        match self {
            Self::Real(c) => format!(
                "{}  PID {:#06x}  firmware {}  battery {}%  polling {} Hz  DPI {:?}",
                c.state.product_name, c.state.product_id, c.state.firmware,
                c.state.battery_percent, c.state.polling_hz, c.state.dpi_stages
            ),
            Self::Mock(c) => format!(
                "{}  PID {:#06x}  battery {}%  polling {} Hz  DPI {:?}",
                c.state.product_name, c.state.product_id,
                c.state.battery_percent, c.state.polling_hz, c.state.dpi_stages
            ),
        }
    }
    fn set_polling(&mut self, hz: u32) -> Result<u32, TransportError> {
        match self {
            Self::Real(c) => c.set_polling_hz(hz),
            Self::Mock(c) => c.set_polling_hz(hz),
        }
    }
    fn set_dpi(&mut self, stages: Vec<u32>) -> Result<(), TransportError> {
        // Preserve the currently active DPI stage when rewriting the table,
        // so users don't silently lose their selected stage. Clamp in case
        // the new table has fewer entries than the old active index.
        let keep_active = match self {
            Self::Real(c) => c.state.active_dpi_stage,
            Self::Mock(c) => c.state.active_dpi_stage,
        }
        .min(stages.len().saturating_sub(1));
        match self {
            Self::Real(c) => c.set_dpi_stages(&stages, keep_active),
            Self::Mock(c) => c.set_dpi_stages(&stages, keep_active),
        }
    }
    fn set_lighting(&mut self, effect: LightingEffect, color: Rgb) -> Result<(), TransportError> {
        match self {
            Self::Real(c) => c.set_lighting(effect, color, c.state.brightness),
            Self::Mock(c) => c.set_lighting(effect, color, c.state.brightness),
        }
    }
    fn set_brightness(&mut self, pct: u32) -> Result<(), TransportError> {
        match self {
            Self::Real(c) => c.set_brightness(pct),
            Self::Mock(c) => c.set_brightness(pct),
        }
    }
    fn polling(&self) -> u32 {
        match self {
            Self::Real(c) => c.get_polling_hz(),
            Self::Mock(c) => c.get_polling_hz(),
        }
    }
    fn battery(&self) -> u32 {
        match self {
            Self::Real(c) => c.state.battery_percent,
            Self::Mock(c) => c.state.battery_percent,
        }
    }
}

fn open(simulate: bool) -> Result<AnyController, BoxError> {
    let cfg = Config::load_or_default();
    if simulate {
        Ok(AnyController::Mock(MouseController::new(
            MockTransport::new(commands::consts::PID_HYPERSPEED_WIRELESS),
            cfg.force_polling_rate2,
        )))
    } else {
        let device = hidwin::open_best(VENDOR_ID)?;
        Ok(AnyController::Real(MouseController::new(device, cfg.force_polling_rate2)))
    }
}

pub fn hidprobe() -> Result<(), BoxError> {
    println!("HID collection capabilities (VID {:#06x}):", VENDOR_ID);
    hidwin::probe(VENDOR_ID).map_err(|e| Box::new(e) as BoxError)
}

pub fn discover() -> Result<(), BoxError> {
    println!("Scanning for Razer HID devices (VID {:#06x})...", VENDOR_ID);
    match hidwin::discover(VENDOR_ID) {
        Ok(devices) if devices.is_empty() => {
            println!("No Razer devices found. Try --simulate to test without hardware.");
            Ok(())
        }
        Ok(devices) => {
            for d in devices {
                let pid = d.pid;
                println!(
                    "  VID {:#06x} PID {:#06x}  {}  [{}]",
                    d.vid,
                    pid,
                    winrazer::protocol::devices::profile_for_pid(pid).name,
                    d.path.to_string_lossy()
                );
            }
            Ok(())
        }
        Err(e) => Err(Box::new(e)),
    }
}

pub fn info(simulate: bool) -> Result<(), BoxError> {
    let mut c = open(simulate)?;
    c.refresh()?;
    println!("{}", c.info());
    Ok(())
}

pub fn poll(simulate: bool, hz: Option<u32>) -> Result<(), BoxError> {
    let mut c = open(simulate)?;
    c.refresh()?;
    match hz {
        Some(hz) => {
            let actual = c.set_polling(hz)?;
            println!("Polling rate set to {} Hz (readback: {} Hz)", hz, actual);
        }
        None => println!("Polling rate: {} Hz", c.polling()),
    }
    Ok(())
}

pub fn dpi(simulate: bool, stages: Vec<u32>) -> Result<(), BoxError> {
    let mut c = open(simulate)?;
    c.refresh()?;
    if stages.is_empty() {
        println!("DPI stages: {:?}", {
            match &mut c {
                AnyController::Real(x) => x.state.dpi_stages.clone(),
                AnyController::Mock(x) => x.state.dpi_stages.clone(),
            }
        });
    } else {
        c.set_dpi(stages.clone())?;
        println!("DPI stages set to {:?}", stages);
    }
    Ok(())
}

pub fn battery(simulate: bool) -> Result<(), BoxError> {
    let mut c = open(simulate)?;
    c.refresh()?;
    println!("Battery: {}%", c.battery());
    Ok(())
}

pub fn rgb(simulate: bool, effect: &str, color: Option<&str>) -> Result<(), BoxError> {
    let effect = match effect.to_lowercase().as_str() {
        "off" => LightingEffect::Off,
        "static" => LightingEffect::Static,
        "breathing" => LightingEffect::Breathing,
        "spectrum" => LightingEffect::Spectrum,
        "wave" => LightingEffect::Wave,
        other => return Err(format!("unknown effect '{other}'; use off|static|breathing|spectrum|wave").into()),
    };
    let color = match color {
        Some(s) => Rgb::from_hex(s).ok_or_else(|| format!("invalid colour '{s}', use rrggbb"))?,
        None => Rgb::new(0x00, 0xff, 0x00),
    };
    let mut c = open(simulate)?;
    c.refresh()?;
    c.set_lighting(effect, color)?;
    println!("Lighting set to {effect:?} #{:02x}{:02x}{:02x}", color.r, color.g, color.b);
    Ok(())
}

pub fn brightness(simulate: bool, percent: Option<u32>) -> Result<(), BoxError> {
    let mut c = open(simulate)?;
    c.refresh()?;
    match percent {
        Some(p) => {
            c.set_brightness(p)?;
            println!("Brightness set to {}%", p);
        }
        None => {
            let b = match &c {
                AnyController::Real(x) => x.state.brightness,
                AnyController::Mock(x) => x.state.brightness,
            };
            println!("Brightness: {}%", b);
        }
    }
    Ok(())
}

pub fn smartpoll(simulate: bool, action: Option<&str>) -> Result<(), BoxError> {
    let cfg = Config::load_or_default();
    let sp = &cfg.smart_polling;
    match action.unwrap_or("status").to_lowercase().as_str() {
        "status" => {
            println!("Smart polling: {}", if sp.enabled { "enabled" } else { "disabled" });
            println!("  Idle rate: {} Hz", sp.idle_hz);
            println!("  Scan interval: {} ms", sp.scan_interval_ms);
            println!("  Foreground only: {}", sp.foreground_only);
            println!("  Games:");
            for g in &sp.games {
                println!("    - {} -> {} Hz", g.label.as_deref().unwrap_or(&g.process), g.polling_hz);
            }
        }
        "on" | "off" => {
            let mut cfg = cfg;
            cfg.smart_polling.enabled = action == Some("on") || action == Some("ON");
            cfg.save()?;
            println!("Smart polling {}", if cfg.smart_polling.enabled { "enabled" } else { "disabled" });
        }
        other => return Err(format!("unknown action '{other}'; use status|on|off").into()),
    }
    let _ = simulate;
    Ok(())
}

pub fn open_config() -> Result<(), BoxError> {
    let path = Config::path();
    if !path.exists() {
        Config::default().save()?;
    }
    println!("Config: {}", path.display());
    ProcessCommand::new("notepad").arg(&path).spawn()?;
    Ok(())
}

pub fn selftest() -> Result<(), BoxError> {
    println!("Running self-test against simulated mouse...\n");
    let mut c = MouseController::new(
        MockTransport::new(commands::consts::PID_HYPERSPEED_WIRELESS),
        None,
    );
    c.refresh()?;
    println!("[ok] Device identified: {}", c.state.product_name);
    println!("[ok] Battery: {}%", c.state.battery_percent);
    println!("[ok] Firmware: {}", c.state.firmware);
    println!("[ok] Initial polling: {} Hz", c.get_polling_hz());

    for hz in [125, 500, 1000] {
        let actual = c.set_polling_hz(hz)?;
        assert_eq!(actual, hz, "polling rate readback mismatch");
        println!("[ok] Polling set/readback: {} Hz", hz);
    }
    c.set_dpi_stages(&[400, 800, 1600, 3200], 0)?;
    println!("[ok] DPI stages: {:?}", c.state.dpi_stages);
    c.set_lighting(LightingEffect::Static, Rgb::new(0xff, 0x00, 0x00), 80)?;
    println!("[ok] Lighting static red @ 80%");
    c.set_brightness(50)?;
    println!("[ok] Brightness 50%");
    c.set_low_battery_threshold(15)?;
    println!("[ok] Low-battery threshold 15%");
    c.set_idle_time(300)?;
    println!("[ok] Idle time 300s");
    println!("\nSelf-test passed.");
    Ok(())
}
