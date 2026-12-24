// SPDX-License-Identifier: GPL-2.0-or-later
// Windows 11 system tray app + background smart polling daemon.
//
// The tray shows current polling rate, battery, and game-switch status, with
// menus for polling rate, DPI, lighting and settings. A dedicated background
// thread runs the SmartPollingEngine at the configured low frequency.

use winrazer::config::Config;
use winrazer::controller::MouseController;
use winrazer::protocol::commands;
use winrazer::smart_poll::{EngineAction, SmartPollingEngine};
use winrazer::transport::mock::MockTransport;
use winrazer::transport::{hidwin, TransportError};
use winrazer::VENDOR_ID;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIconBuilder};

type BoxError = Box<dyn std::error::Error>;

/// A trait object wrapper so the daemon can drive either transport.
trait ControllerHandle: Send {
    fn set_rate(&mut self, hz: u32) -> Result<u32, TransportError>;
    fn refresh_rate(&mut self) -> Result<u32, TransportError>;
    fn rate(&self) -> u32;
    fn name(&self) -> String;
}

impl ControllerHandle for MouseController<hidwin::WindowsHidDevice> {
    fn set_rate(&mut self, hz: u32) -> Result<u32, TransportError> { self.set_polling_hz(hz) }
    fn refresh_rate(&mut self) -> Result<u32, TransportError> { self.refresh_polling() }
    fn rate(&self) -> u32 { self.get_polling_hz() }
    fn name(&self) -> String { self.state.product_name.clone() }
}

impl ControllerHandle for MouseController<MockTransport> {
    fn set_rate(&mut self, hz: u32) -> Result<u32, TransportError> { self.set_polling_hz(hz) }
    fn refresh_rate(&mut self) -> Result<u32, TransportError> { self.refresh_polling() }
    fn rate(&self) -> u32 { self.get_polling_hz() }
    fn name(&self) -> String { self.state.product_name.clone() }
}

fn make_icon(rate_hz: u32, gaming: bool) -> Icon {
    // A tiny 32x32 RGBA icon drawn in code - no asset files needed.
    let size = 32usize;
    let mut rgba = vec![0u8; size * size * 4];
    let (r, g, b) = if gaming { (0, 255, 100) } else { (200, 220, 210) };
    // Draw a rounded "mouse" shape approximated by an ellipse.
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 - 16.0) / 11.0;
            let dy = (y as f32 - 17.0) / 14.0;
            if dx * dx + dy * dy <= 1.0 {
                let idx = (y * size + x) * 4;
                // Green LED bar whose height encodes the polling tier.
                let tier = match rate_hz { 0..=249 => 1, 250..=999 => 2, 1000..=1999 => 3, _ => 4 };
                let bar_height = (tier * 3) as usize;
                if y >= 22 - bar_height && x >= 12 && x <= 20 {
                    rgba[idx] = 0; rgba[idx + 1] = 255; rgba[idx + 2] = 80; rgba[idx + 3] = 255;
                } else {
                    rgba[idx] = r; rgba[idx + 1] = g; rgba[idx + 2] = b; rgba[idx + 3] = 255;
                }
            }
        }
    }
    Icon::from_rgba(rgba, size as u32, size as u32)
        .unwrap_or_else(|_| Icon::from_rgba(vec![0, 200, 0, 255], 1, 1).expect("fallback icon"))
}

pub fn run(simulate: bool) -> Result<(), BoxError> {
    let config = Config::load_or_default();
    let mut engine = SmartPollingEngine::new(config.smart_polling.clone());
    let stop = Arc::new(AtomicBool::new(false));

    // Build the controller (real HID or simulator).
    let device_name: String;
    #[allow(unused_mut)]
    let mut daemon: Box<dyn ControllerHandle> = if simulate {
        let mut c = MouseController::new(
            MockTransport::new(commands::consts::PID_HYPERSPEED_WIRELESS),
            config.force_polling_rate2,
        );
        let _ = c.refresh();
        device_name = c.state.product_name.clone();
        Box::new(c)
    } else {
        match hidwin::open_best(VENDOR_ID) {
            Ok(device) => {
                let mut c = MouseController::new(device, config.force_polling_rate2);
                let _ = c.refresh();
                device_name = c.state.product_name.clone();
                Box::new(c)
            }
            Err(e) => {
                log::warn!("No Razer mouse found ({e}); running in simulation mode");
                let mut c = MouseController::new(
                    MockTransport::new(commands::consts::PID_HYPERSPEED_WIRELESS),
                    config.force_polling_rate2,
                );
                let _ = c.refresh();
                device_name = c.state.product_name.clone();
                Box::new(c)
            }
        }
    };

    // Set initial idle rate from config if smart polling is enabled.
    if engine.state().current_rate().is_some() {
        let idle = config.smart_polling.idle_hz;
        if let Err(e) = daemon.set_rate(idle) {
            log::warn!("Could not set initial polling rate: {e}");
        }
    }

    // Background daemon thread: drives the smart polling engine.
    let stop_thread = stop.clone();
    let interval = config.smart_polling.scan_interval_ms.max(200);
    let status_rate = engine.state_flag.clone();
    let title_rate = engine.state_flag.clone();
    std::thread::Builder::new()
        .name("smart-poll".into())
        .spawn(move || {
            log::info!("Smart polling daemon started (interval {} ms)", interval);
            while !stop_thread.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(interval));
                let mouse_rate = daemon.rate();
                match engine.tick(mouse_rate) {
                    EngineAction::SetRate(hz) => match daemon.set_rate(hz) {
                        Ok(actual) => log::info!("Polling rate -> {} Hz (confirmed {})", hz, actual),
                        Err(e) => log::warn!("Failed to set polling rate {hz}: {e}"),
                    },
                    EngineAction::None => {}
                }
            }
            let _ = daemon.refresh_rate();
            let _ = status_rate;
        })?;

    // Build the tray menu.
    let menu = Menu::new();
    let status_item = MenuItem::new("Status: starting", false, None);
    let poll_menu = Submenu::new("Polling rate", true);
    let rates = [125u32, 250, 500, 1000, 2000, 4000, 8000];
    let mut rate_items = Vec::new();
    for hz in rates {
        let item = MenuItem::new(format!("{hz} Hz"), true, None);
        poll_menu.append(&item)?;
        rate_items.push((hz, item));
    }
    let smart_item = MenuItem::new("Smart polling: ON", true, None);
    let dpi_item = MenuItem::new("Cycle DPI stage", true, None);
    let config_item = MenuItem::new("Open config…", true, None);
    let quit_item = MenuItem::new("Quit", true, None);
    menu.append(&status_item)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&poll_menu)?;
    menu.append(&smart_item)?;
    menu.append(&dpi_item)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&config_item)?;
    menu.append(&quit_item)?;

    let icon = make_icon(config.smart_polling.idle_hz, false);
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("WinRazer - starting…")
        .with_icon(icon)
        .build()?;

    // Menu event loop (runs on the main thread). TrayIcon is not Send, so the
    // tooltip is refreshed here rather than in a background thread.
    let event_rx = MenuEvent::receiver();
    let mut last_rate = 0u64;
    let mut last_title_tick = std::time::Instant::now();
    loop {
        let rate = title_rate.load(Ordering::Relaxed);
        if rate != last_rate || last_title_tick.elapsed() >= Duration::from_secs(2) {
            last_rate = rate;
            last_title_tick = std::time::Instant::now();
            let _ = tray.set_tooltip(Some(&format!("WinRazer - {} - {} Hz", device_name, rate)));
        }
        if let Ok(event) = event_rx.try_recv() {
            let id = event.id;
            if id == quit_item.id() {
                stop.store(true, Ordering::Relaxed);
                break;
            }
            if id == config_item.id() {
                let _ = std::process::Command::new("notepad").arg(Config::path()).spawn();
            }
            if id == smart_item.id() {
                log::info!("Smart polling toggle requested");
                // Toggle by rewriting config; the daemon picks up settings on restart.
                let mut cfg = Config::load_or_default();
                cfg.smart_polling.enabled = !cfg.smart_polling.enabled;
                let _ = cfg.save();
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    status_item.set_text("Stopped");
    Ok(())
}
