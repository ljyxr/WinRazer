// SPDX-License-Identifier: GPL-2.0-or-later
// MouseController: dispatches commands to whichever transport is connected,
// publishes device state, and owns the current polling rate. Mirrors the
// parts of MouseController.swift relevant to the ported feature set.

use crate::config::{LightingEffect, Profile};
use crate::protocol::commands::{self, Commands, Rgb};
use crate::protocol::devices;
use crate::transport::{send_with_retry, RazerTransport, TransportError, DEFAULT_ATTEMPTS};
use crate::protocol::RazerReport;

#[derive(Clone, Debug, Default)]
pub struct DeviceState {
    pub product_id: u16,
    pub product_name: String,
    pub battery_percent: u32,
    /// True while the mouse is charging (HID 0x07/0x84 arg[1] == 1).
    pub charging: bool,
    pub polling_hz: u32,
    pub dpi_stages: Vec<u32>,
    /// Y-axis DPI stages, for mice with independent X/Y sensitivity. Empty
    /// means "same as X"; a toggle enables separate Y values.
    pub dpi_y_stages: Vec<u32>,
    pub active_dpi_stage: usize,
    pub firmware: String,
    pub serial: Option<String>,
    pub brightness: u32,
    /// Whether the hardware actually supports lighting effects. Probed at
    /// refresh time by asking for brightness; devices without LEDs (e.g.
    /// DeathAdder V3 Pro) answer NotSupported. Defaults to true so the
    /// simulator and unknown devices keep their lighting controls.
    pub has_lighting: bool,
}

/// High-level controller over a transport. Generic so it works with both the
/// real Windows HID device and the simulator.
pub struct MouseController<T: RazerTransport> {
    transport: T,
    pub state: DeviceState,
    uses_rate2: bool,
}

impl<T: RazerTransport> MouseController<T> {
    pub fn new(transport: T, force_rate2: Option<bool>) -> Self {
        let uses_rate2 = force_rate2.unwrap_or_else(|| {
            devices::profile_for_pid(transport.product_id()).uses_polling_rate2
        });
        Self {
            transport,
            state: DeviceState::default(),
            uses_rate2,
        }
    }

    fn send(&mut self, report: RazerReport) -> Result<RazerReport, TransportError> {
        send_with_retry(&mut self.transport, report, DEFAULT_ATTEMPTS)
    }

    /// Read every capability once at startup.
    pub fn refresh(&mut self) -> Result<(), TransportError> {
        self.state.product_id = self.transport.product_id();
        self.state.product_name = self.transport.product_name();

        if let Ok(r) = self.send(Commands::get_firmware_version()) {
            self.state.firmware = Commands::parse_firmware_version(&r);
        }
        if let Ok(r) = self.send(Commands::get_serial()) {
            self.state.serial = Commands::parse_serial(&r);
        }
        self.refresh_battery()?;
        self.refresh_polling()?;
        // DPI / brightness are optional: some devices reject these reads.
        // A failure here must not invalidate the core (battery/poll) refresh.
        if let Err(e) = self.refresh_dpi() {
            log::warn!("DPI stages not available on this device: {e}");
        }
        // Lighting is an optional capability: probe it once. Devices with no
        // LEDs answer NotSupported / Failure here; we then hide lighting
        // controls in the UI rather than showing dead buttons.
        self.refresh_lighting();
        Ok(())
    }

    /// Probe whether the device supports RGB lighting. Never fails: any
    /// error or NotSupported status means "no lighting" and sets the flag
    /// false. We check both the transport-level Result and the report status,
    /// because the simulator returns status codes inside Ok() while real HID
    /// maps them into TransportError.
    pub fn refresh_lighting(&mut self) -> bool {
        let ok = match self.send(Commands::get_brightness(commands::consts::ZERO_LED)) {
            Ok(r) => {
                let supported = r.status == crate::protocol::RazerStatus::Successful as u8
                    || r.status == crate::protocol::RazerStatus::New as u8;
                if supported {
                    self.state.brightness = Commands::brightness_percent(r.arguments[2]);
                }
                supported
            }
            Err(_) => false,
        };
        self.state.has_lighting = ok;
        ok
    }

    pub fn refresh_battery(&mut self) -> Result<u32, TransportError> {
        let r = self.send(Commands::get_battery_level())?;
        self.state.battery_percent = Commands::battery_percent(r.arguments[1]);
        // Charging status is optional (wired / AA models may return
        // NotSupported); a failed probe must not fail the battery read.
        if let Ok(c) = self.send(Commands::get_charging_status()) {
            if c.status == crate::protocol::RazerStatus::Successful as u8
                || c.status == crate::protocol::RazerStatus::New as u8
            {
                self.state.charging = Commands::parse_charging_status(&c);
            }
        }
        Ok(self.state.battery_percent)
    }

    pub fn refresh_polling(&mut self) -> Result<u32, TransportError> {
        let report = Commands::polling_rate_read(self.uses_rate2);
        let result = self.send(report);
        let r = match result {
            Ok(r) => r,
            Err(TransportError::NotSupported) if !self.uses_rate2 => {
                // Newer mice (e.g. DeathAdder V3 Pro) answer the classic
                // polling command with NotSupported and require rate2.
                // Auto-detect and remember the choice for this session.
                log::info!(
                    "classic polling rate unsupported (pid {:#06x}); switching to polling_rate2",
                    self.transport.product_id()
                );
                self.uses_rate2 = true;
                self.send(Commands::polling_rate_read(true))?
            }
            Err(e) => return Err(e),
        };
        self.state.polling_hz = Commands::parse_polling_rate_auto(&r, self.uses_rate2);
        Ok(self.state.polling_hz)
    }

    pub fn refresh_dpi(&mut self) -> Result<Vec<u32>, TransportError> {
        let r = self.send(Commands::get_dpi_stages())?;
        let (xs, ys) = Commands::parse_dpi_stages_xy(&r);
        self.state.dpi_stages = xs;
        self.state.dpi_y_stages = ys;
        self.state.active_dpi_stage = Commands::parse_active_dpi_stage(&r) as usize;
        Ok(self.state.dpi_stages.clone())
    }

    pub fn get_polling_hz(&self) -> u32 {
        self.state.polling_hz
    }

    /// Set polling rate, write-through and read back to confirm. For rate2
    /// devices OpenRazer sends the write twice (argument 0x00 then 0x01).
    pub fn set_polling_hz(&mut self, hz: u32) -> Result<u32, TransportError> {
        if hz == 0 {
            return Err(TransportError::BadResponse);
        }
        let mut reports = Commands::set_polling_rate_reports(hz, self.uses_rate2);
        let write_result = (|| -> Result<(), TransportError> {
            for report in &reports {
                self.send(report.clone())?;
            }
            Ok(())
        })();
        if let Err(TransportError::NotSupported) = write_result {
            if !self.uses_rate2 {
                // Classic write rejected: retry with polling_rate2, the same
                // auto-detection the read path uses. Makes writes robust even
                // if the initial refresh did not complete.
                log::info!("classic polling write unsupported; retrying with rate2");
                self.uses_rate2 = true;
                reports = Commands::set_polling_rate_reports(hz, true);
                for report in &reports {
                    self.send(report.clone())?;
                }
            } else {
                return Err(TransportError::NotSupported);
            }
        } else {
            write_result?;
        }
        // Confirm by reading back; report what the mouse actually holds.
        self.refresh_polling()?;
        Ok(self.state.polling_hz)
    }

    pub fn set_dpi_stages(&mut self, stages: &[u32], active: usize) -> Result<(), TransportError> {
        let ys = self.state.dpi_y_stages.clone();
        self.set_dpi_stages_xy(stages, &ys, active)
    }

    pub fn set_dpi_stages_xy(
        &mut self,
        stages: &[u32],
        y_stages: &[u32],
        active: usize,
    ) -> Result<(), TransportError> {
        self.send(Commands::set_dpi_stages_xy(stages, y_stages, active))?;
        self.state.dpi_stages = stages.to_vec();
        // Normalize Y to X when the caller supplies no independent Y values.
        self.state.dpi_y_stages = if y_stages.is_empty() {
            stages.to_vec()
        } else {
            let mut ys = y_stages.to_vec();
            while ys.len() < stages.len() {
                let mirror = stages[ys.len()];
                ys.push(mirror);
            }
            ys.truncate(stages.len());
            ys
        };
        self.state.active_dpi_stage = active;
        Ok(())
    }

    pub fn cycle_dpi_stage(&mut self) -> Result<(), TransportError> {
        if self.state.dpi_stages.len() < 2 {
            return Ok(());
        }
        let next = (self.state.active_dpi_stage + 1) % self.state.dpi_stages.len();
        let xs = self.state.dpi_stages.clone();
        let ys = self.state.dpi_y_stages.clone();
        self.set_dpi_stages_xy(&xs, &ys, next)
    }

    pub fn set_lighting(&mut self, effect: LightingEffect, color: Rgb, brightness: u32) -> Result<(), TransportError> {
        if !self.state.has_lighting {
            return Err(TransportError::NotSupported);
        }
        let led = commands::consts::ZERO_LED;
        let report = Commands::effect(effect, color, led, commands::wave_speed::STANDARD);
        self.send(report)?;
        let raw = Commands::brightness_raw(brightness);
        self.send(Commands::set_brightness(raw, led))?;
        self.state.brightness = brightness;
        Ok(())
    }

    pub fn set_brightness(&mut self, percent: u32) -> Result<(), TransportError> {
        if !self.state.has_lighting {
            return Err(TransportError::NotSupported);
        }
        let raw = Commands::brightness_raw(percent);
        self.send(Commands::set_brightness(raw, commands::consts::ZERO_LED))?;
        self.state.brightness = percent;
        Ok(())
    }

    pub fn apply_profile(&mut self, profile: &Profile) -> Result<(), TransportError> {
        self.set_polling_hz(profile.polling_hz)?;
        self.set_dpi_stages(&profile.dpi_stages, profile.active_dpi_stage)?;
        self.set_lighting(profile.effect, profile.color, profile.brightness)?;
        Ok(())
    }

    pub fn set_idle_time(&mut self, seconds: u16) -> Result<(), TransportError> {
        self.send(Commands::set_idle_time(seconds))?;
        Ok(())
    }

    pub fn set_low_battery_threshold(&mut self, percent: u8) -> Result<(), TransportError> {
        self.send(Commands::set_low_battery_threshold(percent))?;
        Ok(())
    }

    /// Device mode 3 = driver mode (used by the DPI button remap feature).
    pub fn set_device_mode(&mut self, mode: u8) -> Result<(), TransportError> {
        let r = self.send(Commands::set_device_mode(mode))?;
        match Commands::parse_device_mode(&r) {
            Some(_) => Ok(()),
            None => Err(TransportError::CommandFailed),
        }
    }

    pub fn get_device_mode(&mut self) -> Result<u16, TransportError> {
        let r = self.send(Commands::get_device_mode())?;
        Commands::parse_device_mode(&r).ok_or(TransportError::BadResponse)
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::mock::MockTransport;

    #[test]
    fn controller_polling_roundtrip() {
        let mut c = MouseController::new(MockTransport::new(0x00DB), None);
        c.refresh().unwrap();
        assert_eq!(c.get_polling_hz(), 125);
        assert_eq!(c.set_polling_hz(1000).unwrap(), 1000);
        assert_eq!(c.get_polling_hz(), 1000);
    }

    #[test]
    fn controller_profile_application() {
        let mut c = MouseController::new(MockTransport::new(0x00DB), None);
        c.refresh().unwrap();
        let mut p = Profile::default();
        p.polling_hz = 500;
        p.dpi_stages = vec![800, 1600];
        c.apply_profile(&p).unwrap();
        assert_eq!(c.get_polling_hz(), 500);
        assert_eq!(c.state.dpi_stages, vec![800, 1600]);
    }

    #[test]
    fn controller_battery() {
        let mut c = MouseController::new(MockTransport::new(0x00DB), None);
        c.refresh().unwrap();
        assert_eq!(c.state.battery_percent, 78);
    }

    #[test]
    fn lighting_probe_detects_led_hardware() {
        // Default mock has LEDs -> probe succeeds, lighting enabled.
        let mut c = MouseController::new(MockTransport::new(0x00DB), None);
        c.refresh().unwrap();
        assert!(c.state.has_lighting, "LED-equipped device should report lighting support");
    }

    #[test]
    fn lighting_probe_detects_ledless_hardware() {
        // Simulate a device with no LEDs: brightness probe returns NotSupported.
        let transport = MockTransport::new(0x00C1);
        transport.state().lock().unwrap().has_lighting = false;
        let mut c = MouseController::new(transport, None);
        c.refresh().unwrap();
        assert!(!c.state.has_lighting, "LED-less device should not report lighting support");
        // Writes must be rejected instead of silently doing nothing.
        assert!(matches!(
            c.set_brightness(50),
            Err(TransportError::NotSupported)
        ));
    }
}
