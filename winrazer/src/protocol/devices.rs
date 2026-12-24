// SPDX-License-Identifier: GPL-2.0-or-later
// Device registry. Ported from MacRazer's RazerDevices.swift / OpenRazer.
// Each entry: (product_id, name, transaction_id, uses_polling_rate2, max_dpi).

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceProfile {
    pub pid: u16,
    pub name: &'static str,
    pub transaction_id: u8,
    pub uses_polling_rate2: bool,
    pub max_dpi: u32,
}

impl DeviceProfile {
    pub fn new(
        pid: u16,
        name: &'static str,
        transaction_id: u8,
        uses_polling_rate2: bool,
        max_dpi: u32,
    ) -> Self {
        Self {
            pid,
            name,
            transaction_id,
            uses_polling_rate2,
            max_dpi,
        }
    }
}

/// Known Razer mouse PIDs. Transaction ids default to 0x1f (Cobra Pro /
/// HyperSpeed family); OpenRazer uses 0x00 for many older devices. Unknown
/// devices still work with the 0x1f default - MacRazer's rule is that an
/// unverified mouse is not a broken one.
pub fn registry() -> &'static HashMap<u16, DeviceProfile> {
    static REGISTRY: OnceLock<HashMap<u16, DeviceProfile>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let entries: Vec<DeviceProfile> = vec![
            // Cobra family (the primary developed devices)
            DeviceProfile::new(0x00DA, "Razer Cobra HyperSpeed (wired)", 0x1f, false, 30000),
            DeviceProfile::new(0x00DB, "Razer Cobra HyperSpeed (dongle)", 0x1f, false, 30000),
            DeviceProfile::new(0x00A3, "Razer Cobra", 0x1f, false, 12000),
            DeviceProfile::new(0x00AF, "Razer Cobra Pro (wired)", 0x1f, false, 30000),
            DeviceProfile::new(0x00B0, "Razer Cobra Pro (wireless)", 0x1f, false, 30000),
            // Viper family - several support 8000 Hz
            DeviceProfile::new(0x0078, "Razer Viper", 0x1f, false, 16000),
            DeviceProfile::new(0x0084, "Razer Viper Mini", 0x1f, false, 8500),
            DeviceProfile::new(0x0067, "Razer Viper Ultimate", 0x1f, false, 20000),
            DeviceProfile::new(0x007A, "Razer Viper 8KHz", 0x1f, true, 20000),
            DeviceProfile::new(0x00B6, "Razer Viper V3 Pro", 0x1f, true, 35000),
            DeviceProfile::new(0x00F5, "Razer Viper V4 Pro", 0x1f, true, 40000),
            // DeathAdder family
            DeviceProfile::new(0x0004, "Razer DeathAdder", 0x00, false, 6400),
            DeviceProfile::new(0x0080, "Razer DeathAdder V2", 0x1f, false, 20000),
            DeviceProfile::new(0x0096, "Razer DeathAdder V3", 0x1f, false, 30000),
            DeviceProfile::new(0x00C1, "Razer DeathAdder V3 Pro", 0x1f, false, 30000),
            DeviceProfile::new(0x00FA, "Razer DeathAdder V4 Pro", 0x1f, true, 40000),
            // Basilisk family
            DeviceProfile::new(0x0064, "Razer Basilisk", 0x00, false, 12000),
            DeviceProfile::new(0x0071, "Razer Basilisk V2", 0x1f, false, 20000),
            DeviceProfile::new(0x00A0, "Razer Basilisk V3", 0x1f, false, 26000),
            DeviceProfile::new(0x00AF, "Razer Basilisk V3 Pro", 0x1f, true, 30000),
            DeviceProfile::new(0x00CD, "Razer Basilisk V3 X HyperSpeed", 0x1f, false, 18000),
            DeviceProfile::new(0x00F6, "Razer Basilisk V4 Pro", 0x1f, true, 40000),
            // Naga family
            DeviceProfile::new(0x0015, "Razer Naga", 0x00, false, 5600),
            DeviceProfile::new(0x0050, "Razer Naga Trinity", 0x1f, false, 16000),
            DeviceProfile::new(0x007E, "Razer Naga Pro", 0x1f, false, 20000),
            DeviceProfile::new(0x00A9, "Razer Naga V2 Pro", 0x1f, false, 30000),
            // Other mice / accessories
            DeviceProfile::new(0x002E, "Razer Atheris", 0x00, false, 7200),
            DeviceProfile::new(0x0083, "Razer Pro Click", 0x1f, false, 16000),
            DeviceProfile::new(0x00C6, "Razer Pro Click V2", 0x1f, false, 30000),
            DeviceProfile::new(0x00E1, "Razer Mouse Dock Pro", 0x1f, true, 0),
            DeviceProfile::new(0x00F4, "Razer Mouse Dock V2 Pro", 0x1f, true, 0),
        ];
        entries.into_iter().map(|p| (p.pid, p)).collect()
    })
}

/// Look up a device by PID. Unknown PIDs get a safe generic profile.
pub fn profile_for_pid(pid: u16) -> DeviceProfile {
    registry()
        .get(&pid)
        .cloned()
        .unwrap_or_else(|| DeviceProfile::new(pid, "Unknown Razer device", 0x1f, false, 26000))
}

/// The transaction id used when the transport stamps a report.
pub fn transaction_id(pid: u16) -> u8 {
    profile_for_pid(pid).transaction_id
}

pub fn is_8k_capable(pid: u16) -> bool {
    profile_for_pid(pid).uses_polling_rate2
}
