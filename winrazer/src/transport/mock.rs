// SPDX-License-Identifier: GPL-2.0-or-later
// Simulated transport so the whole app (including smart polling) can be
// exercised and tested without a physical Razer mouse attached.

use super::{RazerTransport, TransportError, RECEIVER_WAIT};
use crate::protocol::{commands::Commands, devices, RazerReport, RazerStatus};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct MockState {
    pub battery_raw: u8,
    pub charging: bool,
    pub polling_hz: u32,
    pub dpi_stages: Vec<u32>,
    pub dpi_y_stages: Vec<u32>,
    pub active_stage: usize,
    pub brightness: u8,
    /// Set false to emulate hardware with no LEDs (brightness probe -> NotSupported).
    pub has_lighting: bool,
    pub led_color: crate::protocol::commands::Rgb,
    pub firmware: (u8, u8),
    pub writes: Vec<(u8, u8)>, // log of (class, id) writes for assertions
}

impl Default for MockState {
    fn default() -> Self {
        Self {
            battery_raw: 200,
            charging: true,
            polling_hz: 125,
            dpi_stages: vec![400, 800, 1600, 3200],
            dpi_y_stages: vec![],
            active_stage: 1,
            brightness: 180,
            has_lighting: true,
            led_color: crate::protocol::commands::Rgb::new(0x00, 0xff, 0x00),
            firmware: (1, 3),
            writes: Vec::new(),
        }
    }
}

/// A transport backed by shared in-memory device state.
pub struct MockTransport {
    pid: u16,
    state: Arc<Mutex<MockState>>,
}

impl MockTransport {
    pub fn new(pid: u16) -> Self {
        Self {
            pid,
            state: Arc::new(Mutex::new(MockState::default())),
        }
    }

    pub fn with_state(pid: u16, state: Arc<Mutex<MockState>>) -> Self {
        Self { pid, state }
    }

    pub fn state(&self) -> Arc<Mutex<MockState>> {
        self.state.clone()
    }

    /// Convenience: read the current polling rate directly from mock state.
    pub fn polling_hz(&self) -> u32 {
        self.state.lock().unwrap().polling_hz
    }
}

impl RazerTransport for MockTransport {
    fn product_id(&self) -> u16 {
        self.pid
    }

    fn product_name(&self) -> String {
        format!("{} [SIMULATED]", devices::profile_for_pid(self.pid).name)
    }

    fn send(&mut self, report: RazerReport) -> Result<RazerReport, TransportError> {
        std::thread::sleep(RECEIVER_WAIT);
        let mut state = self.state.lock().unwrap();
        let mut resp = RazerReport::new(report.command_class, report.command_id | 0x80, report.data_size);
        resp.status = RazerStatus::Successful as u8;
        resp.transaction_id = report.transaction_id;

        let uses_rate2 = devices::profile_for_pid(self.pid).uses_polling_rate2;

        match (report.command_class, report.command_id) {
            // Get polling rate
            (0x00, 0x85) => {
                resp.arguments[0] = match state.polling_hz {
                    1000 => 0x01,
                    500 => 0x02,
                    250 => 0x04,
                    125 => 0x08,
                    _ => 0x08,
                };
            }
            (0x00, 0xC0) => {
                resp.arguments[1] = Commands::set_polling_rate2(state.polling_hz, 0)
                    .arguments[1];
            }
            // Set polling rate (standard)
            (0x00, 0x05) => {
                state.polling_hz = Commands::parse_polling_rate(&report);
                state.writes.push((0x00, 0x05));
            }
            // Set polling rate 2
            (0x00, 0x40) => {
                state.polling_hz = Commands::parse_polling_rate2(&report);
                state.writes.push((0x00, 0x40));
            }
            (0x00, 0x81) => {
                resp.arguments[0] = state.firmware.0;
                resp.arguments[1] = state.firmware.1;
            }
            (0x00, 0x82) => {
                let serial = b"CRAZERSIM0001";
                resp.arguments[..serial.len()].copy_from_slice(serial);
            }
            (0x00, 0x84) => {
                resp.arguments[0] = 0x00;
            }
            (0x00, 0x04) => {
                state.writes.push((0x00, 0x04));
            }
            (0x07, 0x80) => {
                resp.arguments[1] = state.battery_raw;
            }
            (0x07, 0x84) => {
                resp.arguments[1] = u8::from(state.charging);
            }
            (0x07, 0x83) => {
                resp.arguments[0] = 0x00;
                resp.arguments[1] = 0x3C;
            }
            (0x07, 0x81) => {
                resp.arguments[0] = 0x26;
            }
            (0x04, 0x86) => {
                let count = state.dpi_stages.len().min(5);
                resp.arguments[1] = state.active_stage as u8 + 1; // active stage id is 1-based
                resp.arguments[2] = count as u8;
                for (i, &dpi) in state.dpi_stages.iter().take(count).enumerate() {
                    // get_dpi_stages response: [id, x_hi, x_lo, y_hi, y_lo, 0, 0] per record
                    let base = 3 + i * 7;
                    let dpi_y = state.dpi_y_stages.get(i).copied().unwrap_or(dpi);
                    resp.arguments[base] = (i + 1) as u8; // stage id, 1-based
                    resp.arguments[base + 1] = (dpi >> 8) as u8;
                    resp.arguments[base + 2] = dpi as u8;
                    resp.arguments[base + 3] = (dpi_y >> 8) as u8;
                    resp.arguments[base + 4] = dpi_y as u8;
                }
            }
            (0x04, 0x06) => {
                state.active_stage = report.arguments[1] as usize;
                let count = report.arguments[2] as usize;
                state.dpi_stages.clear();
                state.dpi_y_stages.clear();
                for i in 0..count {
                    let base = 3 + i * 7;
                    let dpi = ((report.arguments[base + 1] as u32) << 8)
                        | report.arguments[base + 2] as u32;
                    let dpi_y = ((report.arguments[base + 3] as u32) << 8)
                        | report.arguments[base + 4] as u32;
                    state.dpi_stages.push(dpi);
                    state.dpi_y_stages.push(if dpi_y > 0 { dpi_y } else { dpi });
                }
                state.writes.push((0x04, 0x06));
            }
            (0x0F, 0x02) => {
                let effect = report.arguments[2];
                if effect == 0x01 && report.data_size >= 9 {
                    state.led_color = crate::protocol::commands::Rgb::new(
                        report.arguments[6],
                        report.arguments[7],
                        report.arguments[8],
                    );
                }
                state.writes.push((0x0F, 0x02));
            }
            (0x0F, 0x04) => {
                state.brightness = report.arguments[2];
                state.writes.push((0x0F, 0x04));
            }
            (0x0F, 0x84) => {
                if state.has_lighting {
                    resp.arguments[2] = state.brightness;
                } else {
                    resp.status = RazerStatus::NotSupported as u8;
                }
            }
            _ => {
                // Unknown command: emulate a successful no-op like a permissive mouse.
            }
        }

        // Standard get reports echo the request id; set reports echo the base id.
        if report.command_id & 0x80 != 0 {
            resp.command_id = report.command_id;
        } else {
            resp.command_id = report.command_id;
        }
        let _ = uses_rate2; // keep field for future parity checks
        Ok(resp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::commands::Commands;

    #[test]
    fn mock_polling_roundtrip() {
        let mut t = MockTransport::new(0x00DB);
        let r = Commands::set_polling_rate(1000);
        let _ = t.send(r).unwrap();
        assert_eq!(t.polling_hz(), 1000);
        let resp = t.send(Commands::get_polling_rate()).unwrap();
        assert_eq!(Commands::parse_polling_rate(&resp), 1000);
    }

    #[test]
    fn mock_battery_scaling() {
        let mut t = MockTransport::new(0x00DB);
        let resp = t.send(Commands::get_battery_level()).unwrap();
        assert_eq!(Commands::battery_percent(resp.arguments[1]), 78);
    }
}
