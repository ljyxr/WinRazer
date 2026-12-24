// SPDX-License-Identifier: GPL-2.0-or-later
// Command builders - direct ports of MacRazer's RazerCommands.swift, which are
// ports of OpenRazer's razerchromacommon.c. The per-model transaction id is
// stamped by the transport, so builders here are model-agnostic.

use super::report::RazerReport;
use crate::config::LightingEffect;

/// Razer constants (from OpenRazer razercommon.h).
pub mod consts {
    pub const VENDOR_ID: u16 = 0x1532;
    pub const VARSTORE: u8 = 0x01;
    pub const NOSTORE: u8 = 0x00;

    pub const BACKLIGHT_LED: u8 = 0x05;
    pub const LOGO_LED: u8 = 0x04;
    pub const SCROLL_LED: u8 = 0x01;
    pub const RIGHT_SIDE_LED: u8 = 0x10;
    pub const LEFT_SIDE_LED: u8 = 0x11;
    pub const UNDERGLOW_LED: u8 = 0x0A;
    pub const ZERO_LED: u8 = 0x00;

    pub const MAX_DPI_STAGES: usize = 5;

    // Cobra HyperSpeed product IDs (OpenRazer PR #2583)
    pub const PID_HYPERSPEED_WIRED: u16 = 0x00DA;
    pub const PID_HYPERSPEED_WIRELESS: u16 = 0x00DB;
    pub const PID_COBRA: u16 = 0x00A3;
    pub const PID_COBRA_PRO_WIRED: u16 = 0x00AF;
    pub const PID_COBRA_PRO_WIRELESS: u16 = 0x00B0;
}

/// RGB triple.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Parse "#rrggbb" or "rrggbb".
    pub fn from_hex(s: &str) -> Option<Self> {
        let s = s.trim_start_matches('#');
        if s.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some(Self::new(r, g, b))
    }

    pub fn to_hex(&self) -> String {
        format!("{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

/// Wave speed byte helpers (geometric slider: 0xC8 slowest .. 0x08 fastest).
pub mod wave_speed {
    pub const STANDARD: u8 = 0x28;
    pub const SLOWEST: u8 = 0xC8;
    pub const FASTEST: u8 = 0x08;

    pub fn byte_from_fraction(fraction: f64) -> u8 {
        let f = fraction.clamp(0.0, 1.0);
        let b = (SLOWEST as f64) * ((FASTEST as f64) / (SLOWEST as f64)).powf(f);
        b.round() as u8
    }

    pub fn fraction_from_byte(byte: u8) -> f64 {
        let b = byte.clamp(FASTEST, SLOWEST) as f64;
        ((SLOWEST as f64) / b).ln() / ((SLOWEST as f64) / (FASTEST as f64)).ln()
    }
}

/// The polling-rate2 codes OpenRazer uses (one bit per rate).
pub const POLLING_RATE2_CODES: [(u32, u8); 7] = [
    (8000, 0x01),
    (4000, 0x02),
    (2000, 0x04),
    (1000, 0x08),
    (500, 0x10),
    (250, 0x20),
    (125, 0x40),
];

pub struct Commands;

impl Commands {
    // --- Identity / power ---

    /// razer_chroma_misc_get_battery_level() -> (0x07, 0x80, 0x02).
    /// Response args[1] is a 0-255 value. Times out on some dongles; use retries.
    pub fn get_battery_level() -> RazerReport {
        RazerReport::new(0x07, 0x80, 0x02)
    }

    /// razer_chroma_misc_get_charging_status() -> (0x07, 0x84, 0x02).
    /// Response args[1] is 0 when discharging and 1 when charging.
    pub fn get_charging_status() -> RazerReport {
        RazerReport::new(0x07, 0x84, 0x02)
    }

    pub fn parse_charging_status(resp: &RazerReport) -> bool {
        resp.arguments[1] == 1
    }

    /// razer_chroma_standard_get_serial() -> (0x00, 0x82, 0x16).
    pub fn get_serial() -> RazerReport {
        RazerReport::new(0x00, 0x82, 0x16)
    }

    /// Decode a serial response into a sanitized string.
    pub fn parse_serial(resp: &RazerReport) -> Option<String> {
        let bytes: Vec<u8> = resp.arguments[..22]
            .iter()
            .copied()
            .take_while(|&b| b != 0)
            .collect();
        let raw = String::from_utf8_lossy(&bytes);
        let s: String = raw.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        if s.len() >= 4 && s.chars().collect::<std::collections::HashSet<_>>().len() > 1 {
            Some(s)
        } else {
            None
        }
    }

    /// razer_chroma_standard_get_firmware_version() -> (0x00, 0x81, 0x02).
    pub fn get_firmware_version() -> RazerReport {
        RazerReport::new(0x00, 0x81, 0x02)
    }

    pub fn parse_firmware_version(resp: &RazerReport) -> String {
        format!("v{}.{}", resp.arguments[0], resp.arguments[1])
    }

    /// Convert a raw 0-255 battery byte to 0-100 percent.
    pub fn battery_percent(raw: u8) -> u32 {
        ((raw as f64 * 100.0 / 255.0).round()) as u32
    }

    // --- Device mode (DPI button driver mode) ---

    pub fn get_device_mode() -> RazerReport {
        RazerReport::new(0x00, 0x84, 0x02)
    }

    pub fn set_device_mode(mode: u8) -> RazerReport {
        let mut r = RazerReport::new(0x00, 0x04, 0x02);
        r.arguments[0] = mode;
        r.arguments[1] = 0x00;
        r
    }

    pub fn parse_device_mode(resp: &RazerReport) -> Option<u16> {
        if resp.status == 2
            && resp.command_class == 0x00
            && (resp.command_id == 0x84 || resp.command_id == 0x04)
        {
            Some(resp.arguments[0] as u16 | ((resp.arguments[1] as u16) << 8))
        } else {
            None
        }
    }

    // --- Polling rate ---

    /// razer_chroma_misc_set_polling_rate -> (0x00, 0x05, 0x01).
    /// 1000->0x01, 500->0x02, 250->0x04, 125->0x08.
    pub fn set_polling_rate(hz: u32) -> RazerReport {
        let mut r = RazerReport::new(0x00, 0x05, 0x01);
        r.arguments[0] = match hz {
            1000 => 0x01,
            500 => 0x02,
            250 => 0x04,
            125 => 0x08,
            _ => 0x02, // driver default is 500 Hz
        };
        r
    }

    /// razer_chroma_misc_get_polling_rate -> (0x00, 0x85, 0x01).
    pub fn get_polling_rate() -> RazerReport {
        RazerReport::new(0x00, 0x85, 0x01)
    }

    pub fn parse_polling_rate(resp: &RazerReport) -> u32 {
        match resp.arguments[0] {
            0x01 => 1000,
            0x02 => 500,
            0x04 => 250,
            0x08 => 125,
            _ => 0,
        }
    }

    /// get_polling_rate2 -> (0x00, 0xC0, 0x01). Used by 4K/8K mice.
    pub fn get_polling_rate2() -> RazerReport {
        RazerReport::new(0x00, 0xC0, 0x01)
    }

    /// set_polling_rate2 -> (0x00, 0x40, 0x02), args [argument, code].
    pub fn set_polling_rate2(hz: u32, argument: u8) -> RazerReport {
        let mut r = RazerReport::new(0x00, 0x40, 0x02);
        r.arguments[0] = argument;
        r.arguments[1] = POLLING_RATE2_CODES
            .iter()
            .find(|(rate, _)| *rate == hz)
            .map(|(_, code)| *code)
            .unwrap_or(0x08);
        r
    }

    pub fn parse_polling_rate2(resp: &RazerReport) -> u32 {
        POLLING_RATE2_CODES
            .iter()
            .find(|(_, code)| *code == resp.arguments[1])
            .map(|(rate, _)| *rate)
            .unwrap_or(0)
    }

    /// OpenRazer sends polling_rate2 writes twice (argument 0x00 then 0x01).
    pub fn set_polling_rate_reports(hz: u32, uses_rate2: bool) -> Vec<RazerReport> {
        if uses_rate2 {
            vec![
                Self::set_polling_rate2(hz, 0x00),
                Self::set_polling_rate2(hz, 0x01),
            ]
        } else {
            vec![Self::set_polling_rate(hz)]
        }
    }

    /// The read report plus a decoder, selected by device capability.
    pub fn polling_rate_read(uses_rate2: bool) -> RazerReport {
        if uses_rate2 {
            Self::get_polling_rate2()
        } else {
            Self::get_polling_rate()
        }
    }

    pub fn parse_polling_rate_auto(resp: &RazerReport, uses_rate2: bool) -> u32 {
        if uses_rate2 {
            Self::parse_polling_rate2(resp)
        } else {
            Self::parse_polling_rate(resp)
        }
    }

    // --- DPI ---

    /// razer_chroma_misc_get_dpi_stages(VARSTORE) -> (0x04, 0x86, 0x26).
    /// Response: args[1]=active stage id, args[2]=count, then each stage is a
    /// 7-byte record from args[3]: [stage id, x_hi, x_lo, y_hi, y_lo, 0, 0].
    pub fn get_dpi_stages() -> RazerReport {
        let mut r = RazerReport::new(0x04, 0x86, 0x26);
        r.arguments[0] = consts::VARSTORE;
        r
    }

    /// Write DPI stages with the same value on both axes (legacy behaviour).
    pub fn set_dpi_stages(stages: &[u32], active_stage: usize) -> RazerReport {
        Self::set_dpi_stages_xy(stages, stages, active_stage)
    }

    /// Write DPI stages with independent X and Y values. Each 7-byte stage
    /// record is `[id, x_hi, x_lo, y_hi, y_lo, 0, 0]`. If `y_stages` is empty
    /// or shorter than `stages`, missing Y values mirror X.
    pub fn set_dpi_stages_xy(stages: &[u32], y_stages: &[u32], active_stage: usize) -> RazerReport {
        let mut r = RazerReport::new(0x04, 0x06, 0x26);
        let count = stages.len().min(consts::MAX_DPI_STAGES);
        let clamp = |v: u32| v.clamp(100, 45000) as u16;
        r.arguments[0] = consts::VARSTORE;
        // Hardware uses a 1-based active stage id (1..=count); writing 0 is
        // rejected with CommandFailed. Callers pass 0-based indices, matching
        // parse_active_dpi_stage() which subtracts 1 on readback.
        r.arguments[1] = (active_stage.min(count.saturating_sub(1)) + 1) as u8;
        r.arguments[2] = count as u8;
        let mut offset = 3;
        for i in 0..count {
            let x = clamp(stages[i]);
            let y = y_stages.get(i).copied().map(clamp).unwrap_or(x);
            r.arguments[offset] = i as u8;
            r.arguments[offset + 1] = (x >> 8) as u8;
            r.arguments[offset + 2] = x as u8;
            r.arguments[offset + 3] = (y >> 8) as u8;
            r.arguments[offset + 4] = y as u8;
            offset += 7;
        }
        r
    }

    /// Parse only the X axis (legacy view of the DPI stage table).
    pub fn parse_dpi_stages(resp: &RazerReport) -> Vec<u32> {
        Self::parse_dpi_stages_xy(resp).0
    }

    /// Parse both axes from a DPI stage reply. Returns `(x_stages, y_stages)`.
    /// Firmware that doesn't support independent axes reports 0 for Y; in that
    /// case Y mirrors X so callers always get a usable pair.
    pub fn parse_dpi_stages_xy(resp: &RazerReport) -> (Vec<u32>, Vec<u32>) {
        let count = resp.arguments[2] as usize;
        if count == 0 || count > consts::MAX_DPI_STAGES {
            return (Vec::new(), Vec::new());
        }
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        for i in 0..count {
            let base = 3 + i * 7; // stage record: [id, x_hi, x_lo, y_hi, y_lo, 0, 0]
            if base + 4 >= resp.arguments.len() {
                break;
            }
            let x = ((resp.arguments[base + 1] as u32) << 8) | (resp.arguments[base + 2] as u32);
            let y_raw = ((resp.arguments[base + 3] as u32) << 8) | (resp.arguments[base + 4] as u32);
            if x > 0 {
                xs.push(x);
                ys.push(if y_raw > 0 { y_raw } else { x });
            }
        }
        (xs, ys)
    }

    /// Active stage as a 0-based index. Devices report a 1-based stage id.
    pub fn parse_active_dpi_stage(resp: &RazerReport) -> u8 {
        resp.arguments[1].saturating_sub(1)
    }

    // --- Idle / low battery ---

    pub fn get_idle_time() -> RazerReport {
        RazerReport::new(0x07, 0x83, 0x02)
    }

    pub fn set_idle_time(seconds: u16) -> RazerReport {
        let mut r = RazerReport::new(0x07, 0x03, 0x02);
        let s = seconds.clamp(1, 900);
        r.arguments[0] = (s >> 8) as u8;
        r.arguments[1] = s as u8;
        r
    }

    pub fn parse_idle_time(resp: &RazerReport) -> u16 {
        ((resp.arguments[0] as u16) << 8) | (resp.arguments[1] as u16)
    }

    pub fn get_low_battery_threshold() -> RazerReport {
        RazerReport::new(0x07, 0x81, 0x01)
    }

    pub fn set_low_battery_threshold(percent: u8) -> RazerReport {
        let mut r = RazerReport::new(0x07, 0x01, 0x01);
        let byte = ((percent as u16 * 255 / 100) as u8).clamp(0x0C, 0x3F);
        r.arguments[0] = byte;
        r
    }

    pub fn parse_low_battery_threshold(resp: &RazerReport) -> u32 {
        Self::battery_percent(resp.arguments[0])
    }

    // --- Lighting ---

    fn effect_base(arg_size: u8, led: u8, effect: u8) -> RazerReport {
        let mut r = RazerReport::new(0x0F, 0x02, arg_size);
        r.arguments[0] = consts::VARSTORE;
        r.arguments[1] = led;
        r.arguments[2] = effect;
        r
    }

    pub fn set_static(led: u8, rgb: Rgb) -> RazerReport {
        let mut r = Self::effect_base(0x09, led, 0x01);
        r.arguments[5] = 0x01;
        r.arguments[6] = rgb.r;
        r.arguments[7] = rgb.g;
        r.arguments[8] = rgb.b;
        r
    }

    pub fn set_breathing_single(led: u8, rgb: Rgb) -> RazerReport {
        let mut r = Self::effect_base(0x09, led, 0x02);
        r.arguments[3] = 0x01;
        r.arguments[5] = 0x01;
        r.arguments[6] = rgb.r;
        r.arguments[7] = rgb.g;
        r.arguments[8] = rgb.b;
        r
    }

    pub fn set_breathing_dual(led: u8, first: Rgb, second: Rgb) -> RazerReport {
        let mut r = Self::effect_base(0x0C, led, 0x02);
        r.arguments[3] = 0x02;
        r.arguments[5] = 0x02;
        r.arguments[6] = first.r;
        r.arguments[7] = first.g;
        r.arguments[8] = first.b;
        r.arguments[9] = second.r;
        r.arguments[10] = second.g;
        r.arguments[11] = second.b;
        r
    }

    pub fn set_breathing_random(led: u8) -> RazerReport {
        Self::effect_base(0x06, led, 0x02)
    }

    pub fn set_spectrum(led: u8) -> RazerReport {
        Self::effect_base(0x06, led, 0x03)
    }

    pub fn set_wave(led: u8, direction: u8, speed: u8) -> RazerReport {
        let mut r = Self::effect_base(0x06, led, 0x04);
        r.arguments[3] = direction.min(0x02);
        r.arguments[4] = speed;
        r
    }

    pub fn set_none(led: u8) -> RazerReport {
        Self::effect_base(0x06, led, 0x00)
    }

    /// Build the report for a LightingEffect on one LED group.
    pub fn effect(effect: LightingEffect, color: Rgb, led: u8, wave_speed: u8) -> RazerReport {
        match effect {
            LightingEffect::Off => Self::set_none(led),
            LightingEffect::Static => Self::set_static(led, color),
            LightingEffect::Breathing => Self::set_breathing_single(led, color),
            LightingEffect::Spectrum => Self::set_spectrum(led),
            LightingEffect::Wave => Self::set_wave(led, 0x01, wave_speed),
        }
    }

    pub fn set_brightness(value: u8, led: u8) -> RazerReport {
        let mut r = RazerReport::new(0x0F, 0x04, 0x03);
        r.arguments[0] = consts::VARSTORE;
        r.arguments[1] = led;
        r.arguments[2] = value;
        r
    }

    pub fn get_brightness(led: u8) -> RazerReport {
        let mut r = RazerReport::new(0x0F, 0x84, 0x03);
        r.arguments[0] = consts::VARSTORE;
        r.arguments[1] = led;
        r
    }

    pub fn brightness_percent(raw: u8) -> u32 {
        ((raw as f64 * 100.0 / 255.0).round()) as u32
    }

    pub fn brightness_raw(percent: u32) -> u8 {
        (percent.clamp(0, 100) as f64 * 255.0 / 100.0).round() as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polling_rate_values_match_openrazer() {
        assert_eq!(Commands::set_polling_rate(1000).arguments[0], 0x01);
        assert_eq!(Commands::set_polling_rate(500).arguments[0], 0x02);
        assert_eq!(Commands::set_polling_rate(250).arguments[0], 0x04);
        assert_eq!(Commands::set_polling_rate(125).arguments[0], 0x08);
    }

    #[test]
    fn polling_rate_get_is_0x85() {
        let r = Commands::get_polling_rate();
        assert_eq!((r.command_class, r.command_id, r.data_size), (0x00, 0x85, 0x01));
    }

    #[test]
    fn polling_rate2_codes() {
        let r = Commands::set_polling_rate2(8000, 0x00);
        assert_eq!((r.command_class, r.command_id, r.data_size), (0x00, 0x40, 0x02));
        assert_eq!(r.arguments[1], 0x01);
        let mut resp = RazerReport::new(0, 0xC0, 1);
        resp.arguments[1] = 0x01;
        assert_eq!(Commands::parse_polling_rate2(&resp), 8000);
    }

    #[test]
    fn battery_percent_scaling() {
        assert_eq!(Commands::battery_percent(255), 100);
        assert_eq!(Commands::battery_percent(0), 0);
        assert_eq!(Commands::battery_percent(128), 50);
    }

    #[test]
    fn charging_status_report() {
        let r = Commands::get_charging_status();
        assert_eq!((r.command_class, r.command_id, r.data_size), (0x07, 0x84, 0x02));
        let mut resp = RazerReport::new(0x07, 0x84, 0x02);
        resp.arguments[1] = 1;
        assert!(Commands::parse_charging_status(&resp));
        resp.arguments[1] = 0;
        assert!(!Commands::parse_charging_status(&resp));
    }

    #[test]
    fn dpi_stages_layout() {
        let r = Commands::set_dpi_stages(&[400, 800, 1600], 1);
        assert_eq!(r.arguments[0], 0x01); // VARSTORE
        assert_eq!(r.arguments[1], 2); // active stage 1 (0-based) -> 1-based id 2
        assert_eq!(r.arguments[2], 3);
        assert_eq!(r.arguments[3], 0);    // stage 0 id (0-based on write)
        assert_eq!(r.arguments[4], 0x01); // 400 hi (0x0190)
        assert_eq!(r.arguments[5], 0x90); // 400 lo
    }

    #[test]
    fn single_stage_dpi_report_uses_active_id_1() {
        // Synapse disables DPI stages by writing count=1; active id is 1-based.
        let r = Commands::set_dpi_stages(&[1600], 0);
        assert_eq!(r.arguments[1], 1);
        assert_eq!(r.arguments[2], 1);
        assert_eq!(&r.arguments[3..8], &[0, 0x06, 0x40, 0x06, 0x40]);
    }

    #[test]
    fn get_dpi_stages_is_0x86_with_varstore() {
        let r = Commands::get_dpi_stages();
        assert_eq!((r.command_class, r.command_id, r.data_size), (0x04, 0x86, 0x26));
        assert_eq!(r.arguments[0], consts::VARSTORE);
    }

    #[test]
    fn parse_dpi_stages_skips_stage_id_bytes() {
        // Mirror a real device reply: [varstore, active id, count, then
        // (id, x_hi, x_lo, y_hi, y_lo, 0, 0) records].
        let mut resp = RazerReport::new(0x04, 0x86, 0x26);
        resp.arguments[1] = 3; // active stage id (1-based)
        resp.arguments[2] = 3; // count
        for (i, dpi) in [400u32, 800, 1600].iter().enumerate() {
            let base = 3 + i * 7;
            resp.arguments[base] = (i + 1) as u8;
            resp.arguments[base + 1] = (dpi >> 8) as u8;
            resp.arguments[base + 2] = *dpi as u8;
        }
        assert_eq!(Commands::parse_dpi_stages(&resp), vec![400, 800, 1600]);
        assert_eq!(Commands::parse_active_dpi_stage(&resp), 2); // 1-based id -> 0-based idx
    }

    #[test]
    fn dpi_stages_xy_layout_and_parse() {
        let r = Commands::set_dpi_stages_xy(&[400, 800], &[500, 1600], 0);
        // stage 0 record at arguments[3..10]: [id, x_hi, x_lo, y_hi, y_lo, 0, 0]
        assert_eq!(&r.arguments[3..8], &[0, 0x01, 0x90, 0x01, 0xF4]);
        // stage 1 record at arguments[10..15]
        assert_eq!(&r.arguments[10..15], &[1, 0x03, 0x20, 0x06, 0x40]);

        let mut resp = RazerReport::new(0x04, 0x86, 0x26);
        resp.arguments[1] = 1;
        resp.arguments[2] = 2;
        for (i, (x, y)) in [(400u32, 500u32), (800, 1600)].iter().enumerate() {
            let base = 3 + i * 7;
            resp.arguments[base + 1] = (x >> 8) as u8;
            resp.arguments[base + 2] = *x as u8;
            resp.arguments[base + 3] = (y >> 8) as u8;
            resp.arguments[base + 4] = *y as u8;
        }
        assert_eq!(
            Commands::parse_dpi_stages_xy(&resp),
            (vec![400, 800], vec![500, 1600])
        );
    }

    #[test]
    fn static_effect_layout() {
        let r = Commands::set_static(0x00, Rgb::new(0xff, 0x00, 0x00));
        assert_eq!((r.command_class, r.command_id, r.data_size), (0x0F, 0x02, 0x09));
        assert_eq!(&r.arguments[0..3], &[0x01, 0x00, 0x01]);
        assert_eq!(&r.arguments[6..9], &[0xff, 0x00, 0x00]);
    }

    #[test]
    fn rgb_hex_roundtrip() {
        let c = Rgb::from_hex("#1a2b3c").unwrap();
        assert_eq!(c.to_hex(), "1a2b3c");
    }
}
