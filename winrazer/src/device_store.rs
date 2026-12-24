// SPDX-License-Identifier: GPL-2.0-or-later
//! Synapse-style per-device configuration store.
//!
//! Razer Synapse 4 does not keep a single monolithic config file. Its real
//! layout is three layers:
//!   1. The mouse's on-board memory / HID runtime state (authoritative).
//!   2. A per-device JSON cache in Chromium Local Storage, keyed
//!      `synapse_{pid}_{containerGuid}` with fields such as `version`,
//!      `vendorId`, `productId`, `schemaVersion`, `activeProfile`, `profiles`,
//!      `dpiStages`, `inGamePollingRate`, `indicatorLedStatus`, `mappings`,
//!      `appEngine`, `deviceMetadatas` and `defaultMappings`.
//!   3. Cloud sync tied to a Razer ID (optional).
//!
//! On device attach Synapse reads the live hardware state first, writes it into
//! the per-device cache, then the UI loads its fields from that cache. Edits
//! are staged in an UnsavedManager and committed back to the cache + hardware,
//! finally broadcasting a runtime snapshot to the other windows.
//!
//! This module reproduces layers 1 and 2 for WinRazer, plus an export/import
//! bundle as the portable stand-in for layer 3. Global UI preferences still
//! live in `Config::path()` so existing installations migrate without loss.

use crate::config::{ButtonBinding, ButtonConfig, Config, GameRule, Profile};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Razer USB VID in decimal, matching Synapse's `vendorId` field.
pub const VENDOR_ID_DEC: u16 = 5426;
pub const STORE_VERSION: u32 = 2;
pub const SCHEMA_VERSION: u32 = 14;

fn yes() -> bool {
    true
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn fnv1a32(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for b in bytes {
        h ^= *b as u32;
        h = h.wrapping_mul(0x01000193);
    }
    h
}

fn uuid_from(seed: &str) -> String {
    let a = fnv1a64(seed.as_bytes());
    let b = fnv1a64(format!("{seed}:winrazer-salt").as_bytes());
    let h = format!("{:016x}{:016x}", a, b);
    format!(
        "{}-{}-5{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..15],
        &h[15..19],
        &h[19..31]
    )
}

/// Stable Synapse-like container GUID for a physical mouse.
pub fn container_id(pid: u16, serial: Option<&str>) -> String {
    uuid_from(&format!(
        "{}:{}:{}:{}",
        VENDOR_ID_DEC,
        pid,
        serial.unwrap_or("SIMULATED"),
        "container"
    ))
}

/// Synapse Local Storage key: `synapse_{pid}_{containerGuid}`.
pub fn device_key(pid: u16, serial: Option<&str>) -> String {
    format!("synapse_{}_{}", pid, container_id(pid, serial))
}

/// Live snapshot read from the HID device, used to refresh the cache.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceRuntime {
    pub product_name: String,
    pub product_id: u16,
    pub firmware: String,
    pub serial: Option<String>,
    pub polling_hz: u32,
    pub dpi_stages: Vec<u32>,
    pub dpi_y_stages: Vec<u32>,
    pub active_dpi_stage: usize,
    pub brightness: u32,
    pub battery_percent: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DpiPair {
    pub x: u32,
    pub y: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DpiStage {
    pub id: usize,
    pub dpi: DpiPair,
    #[serde(default)]
    pub independent: bool,
    #[serde(default = "yes")]
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DpiStages {
    pub stages: Vec<DpiStage>,
    pub active: usize,
    #[serde(default = "yes")]
    pub enable: bool,
    pub count: usize,
}

/// Mirrors Synapse's `inGamePollingRate` object: `state` 0 = off, 1 = on.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InGamePollingRate {
    pub state: u8,
    pub wired: u32,
    pub wireless: u32,
    #[serde(default)]
    pub games: Vec<GameRule>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppEngineData {
    pub mappings: Vec<ButtonBinding>,
    pub hash: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceProfile {
    pub guid: String,
    pub name: String,
    pub dpi: DpiPair,
    pub dpi_stages: DpiStages,
    pub polling_rate: u32,
    pub polling_rate_wireless: u32,
    pub in_game_polling_rate: InGamePollingRate,
    pub low_power_mode: u32,
    pub indicator_led_status: String,
    pub effect: String,
    pub color: String,
    pub brightness: u32,
    pub mappings: ButtonConfig,
    pub app_engine: AppEngineData,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceMetadata {
    pub active_profile_guid: String,
    pub name: String,
}

/// One device's cached configuration, written as `synapse_{pid}_{guid}.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceConfigStore {
    pub version: u32,
    pub vendor_id: u16,
    pub product_id: u16,
    pub schema_version: u32,
    /// HID serial number, or "SIMULATED" for the virtual device.
    pub serial: String,
    pub device_container_id: String,
    pub active_profile: String,
    pub profiles: Vec<DeviceProfile>,
    pub device_metadatas: HashMap<String, DeviceMetadata>,
    pub default_mappings: ButtonConfig,
    #[serde(default)]
    pub updated_at: u64,
}

/// Hardware reports count=1 when Synapse's "sensitivity levels" switch is OFF,
/// but Synapse's background manager sometimes normalizes a count=1 write back
/// into 5 identical stages. Without an explicit user preference, identical
/// stages are also treated as OFF so the store keeps `enable:false, count:1`.
fn single_stage_dpi(runtime: &DeviceRuntime, cfg: &Config) -> bool {
    if let Some(on) = cfg.dpi_levels_enabled(runtime.serial.as_deref()) {
        return !on;
    }
    let xs = &runtime.dpi_stages;
    let ys = &runtime.dpi_y_stages;
    if xs.len() == 1 {
        return true;
    }
    !xs.is_empty()
        && xs.iter().all(|&v| v == xs[0])
        && (ys.is_empty() || ys.iter().all(|&v| v == xs[0]))
}

impl DeviceConfigStore {
    fn build(
        runtime: &DeviceRuntime,
        name: &str,
        cfg: &Config,
        container_id: &str,
    ) -> Self {
        let guid = uuid_from(&format!("profile:{container_id}:Default"));
        let base = cfg.profile_for("default");
        let single_stage = single_stage_dpi(runtime, cfg);
        let mut stages_x = if runtime.dpi_stages.len() >= 2 {
            runtime.dpi_stages.clone()
        } else if single_stage {
            vec![runtime.dpi_stages[0]; 5]
        } else {
            base.dpi_stages.clone()
        };
        while stages_x.len() < 5 {
            stages_x.push(*stages_x.last().unwrap_or(&800));
        }
        let stages_y = if runtime.dpi_y_stages.len() == stages_x.len() {
            runtime.dpi_y_stages.clone()
        } else if single_stage {
            vec![runtime.dpi_y_stages.first().copied().unwrap_or(stages_x[0]); 5]
        } else {
            stages_x.clone()
        };
        let dpi_stages = DpiStages {
            stages: stages_x
                .iter()
                .zip(stages_y.iter())
                .enumerate()
                .map(|(id, (x, y))| DpiStage {
                    id,
                    dpi: DpiPair { x: *x, y: *y },
                    independent: x != y,
                    visible: !single_stage || id == 0,
                })
                .collect(),
            active: runtime.active_dpi_stage.min(stages_x.len() - 1),
            enable: !single_stage,
            count: if single_stage { 1 } else { 5 },
        };
        let active_dpi = dpi_stages.stages[dpi_stages.active].dpi.clone();
        let sp = &cfg.smart_polling;
        let mappings = cfg.buttons.clone();
        let polling = if runtime.polling_hz > 0 {
            runtime.polling_hz
        } else {
            base.polling_hz
        };
        let profile = DeviceProfile {
            guid: guid.clone(),
            name: "Default".to_string(),
            dpi: active_dpi,
            dpi_stages,
            polling_rate: polling,
            polling_rate_wireless: polling,
            in_game_polling_rate: InGamePollingRate {
                state: u8::from(sp.enabled),
                wired: sp.idle_hz,
                wireless: sp.idle_hz,
                games: sp.games.clone(),
            },
            low_power_mode: 30,
            indicator_led_status: mappings.led_indicator.clone(),
            effect: effect_name(base.effect),
            color: format!("{:02x}{:02x}{:02x}", base.color.r, base.color.g, base.color.b),
            brightness: if runtime.brightness > 0 {
                runtime.brightness
            } else {
                base.brightness
            },
            app_engine: AppEngineData {
                mappings: mappings.standard.clone(),
                hash: config_hash(cfg),
            },
            mappings,
        };
        let mut metadatas = HashMap::new();
        metadatas.insert(
            runtime.serial.clone().unwrap_or_else(|| "SIMULATED".to_string()),
            DeviceMetadata {
                active_profile_guid: guid.clone(),
                name: name.to_string(),
            },
        );
        Self {
            version: STORE_VERSION,
            vendor_id: VENDOR_ID_DEC,
            product_id: runtime.product_id,
            schema_version: SCHEMA_VERSION,
            serial: runtime.serial.clone().unwrap_or_else(|| "SIMULATED".to_string()),
            device_container_id: container_id.to_string(),
            active_profile: guid,
            profiles: vec![profile],
            device_metadatas: metadatas,
            default_mappings: ButtonConfig::default(),
            updated_at: now_ms(),
        }
    }

    pub fn active(&self) -> Option<&DeviceProfile> {
        self.profiles
            .iter()
            .find(|p| p.guid == self.active_profile)
            .or_else(|| self.profiles.first())
    }

    fn active_mut(&mut self) -> Option<&mut DeviceProfile> {
        let guid = self.active_profile.clone();
        let idx = self
            .profiles
            .iter()
            .position(|p| p.guid == guid)
            .unwrap_or(0);
        self.profiles.get_mut(idx)
    }

    /// Merge authoritative live hardware state into the cache, like Synapse's
    /// MW `localStorageSetItem` on device attach / refresh.
    pub fn sync_runtime(&mut self, runtime: &DeviceRuntime, cfg: &Config) -> bool {
        let before = serde_json::to_string(self).unwrap_or_default();
        self.product_id = runtime.product_id;
        let meta_name = runtime.product_name.clone();
        let serial = runtime.serial.clone().unwrap_or_else(|| "SIMULATED".to_string());
        self.device_metadatas.insert(
            serial.clone(),
            DeviceMetadata {
                active_profile_guid: self.active_profile.clone(),
                name: meta_name,
            },
        );
        if let Some(p) = self.active_mut() {
            let single_stage = single_stage_dpi(runtime, cfg);
            let mut sx = if runtime.dpi_stages.len() >= 2 {
                runtime.dpi_stages.clone()
            } else if single_stage {
                vec![runtime.dpi_stages[0]; 5]
            } else {
                p.dpi_stages.stages.iter().map(|s| s.dpi.x).collect::<Vec<_>>()
            };
            while sx.len() < 5 {
                sx.push(*sx.last().unwrap_or(&800));
            }
            let sy = if runtime.dpi_y_stages.len() == sx.len() {
                runtime.dpi_y_stages.clone()
            } else if single_stage {
                vec![runtime.dpi_y_stages.first().copied().unwrap_or(sx[0]); 5]
            } else {
                sx.clone()
            };
            let stages = sx
                .iter()
                .zip(sy.iter())
                .enumerate()
                .map(|(id, (x, y))| DpiStage {
                    id,
                    dpi: DpiPair { x: *x, y: *y },
                    independent: x != y,
                    visible: !single_stage || id == 0,
                })
                .collect::<Vec<_>>();
            let active = runtime.active_dpi_stage.min(stages.len().saturating_sub(1));
            p.dpi = stages[active].dpi.clone();
            p.dpi_stages = DpiStages {
                stages,
                active,
                enable: !single_stage,
                count: if single_stage { 1 } else { 5 },
            };
            if runtime.polling_hz > 0 {
                p.polling_rate = runtime.polling_hz;
                p.polling_rate_wireless = runtime.polling_hz;
            }
            p.brightness = runtime.brightness;
        }
        let changed = serde_json::to_string(self).unwrap_or_default() != before;
        if changed {
            self.updated_at = now_ms();
        }
        changed
    }

    /// Mirror global UI settings and saved profiles into this device's cache
    /// and recompute the `appEngine.hash` change fingerprint.
    pub fn apply_config(&mut self, cfg: &Config, runtime: &DeviceRuntime) -> bool {
        let before = serde_json::to_string(self).unwrap_or_default();
        let hash = config_hash(cfg);
        // Keep existing device profiles, adding/updating any named profiles
        // defined in the global config file.
        for (key, legacy) in &cfg.profiles {
            let name = if key == "default" { "Default" } else { &legacy.name };
            if let Some(existing) = self.profiles.iter().find(|p| p.name == name) {
                let _ = existing;
            } else {
                let guid = uuid_from(&format!("profile:{}:{name}", self.device_container_id));
                self.profiles.push(profile_from_legacy(guid, legacy, cfg));
            }
        }
        if let Some(p) = self.active_mut() {
            let sp = &cfg.smart_polling;
            p.in_game_polling_rate = InGamePollingRate {
                state: u8::from(sp.enabled),
                wired: sp.idle_hz,
                wireless: sp.idle_hz,
                games: sp.games.clone(),
            };
            p.mappings = cfg.buttons.clone();
            p.indicator_led_status = cfg.buttons.led_indicator.clone();
            p.app_engine = AppEngineData {
                mappings: cfg.buttons.standard.clone(),
                hash: hash.clone(),
            };
            if runtime.polling_hz > 0 {
                p.polling_rate = runtime.polling_hz;
                p.polling_rate_wireless = runtime.polling_hz;
            }
        }
        let active_name = cfg
            .active_profile
            .get(&self.serial)
            .or_else(|| cfg.active_profile.get("default"))
            .cloned()
            .unwrap_or_else(|| "Default".to_string());
        if let Some(found) = self.profiles.iter().find(|p| p.name == active_name) {
            let guid = found.guid.clone();
            self.active_profile = guid.clone();
            if let Some(m) = self.device_metadatas.get_mut(&self.serial) {
                m.active_profile_guid = guid;
            }
        }
        let changed = serde_json::to_string(self).unwrap_or_default() != before;
        if changed {
            self.updated_at = now_ms();
        }
        changed
    }

    /// Rebuild a `Config` from this device's active profile (used on import).
    pub fn to_config(&self, base: &Config) -> Config {
        let mut out = base.clone();
        if let Some(p) = self.active() {
            out.smart_polling.enabled = p.in_game_polling_rate.state != 0;
            out.smart_polling.idle_hz = p.in_game_polling_rate.wired;
            if !p.in_game_polling_rate.games.is_empty() {
                out.smart_polling.games = p.in_game_polling_rate.games.clone();
            }
            out.buttons = p.mappings.clone();
            if let Some(prof) = out.profiles.get_mut("default") {
                prof.polling_hz = p.polling_rate;
                prof.dpi_stages = p.dpi_stages.stages.iter().map(|s| s.dpi.x).collect();
                prof.active_dpi_stage = p.dpi_stages.active;
            }
        }
        out
    }
}

fn config_hash(cfg: &Config) -> String {
    let payload = serde_json::to_string(&(&cfg.buttons, &cfg.smart_polling)).unwrap_or_default();
    format!("{:08x}", fnv1a32(payload.as_bytes()))
}

fn effect_name(effect: crate::config::LightingEffect) -> String {
    match effect {
        crate::config::LightingEffect::Off => "off",
        crate::config::LightingEffect::Static => "static",
        crate::config::LightingEffect::Breathing => "breathing",
        crate::config::LightingEffect::Spectrum => "spectrum",
        crate::config::LightingEffect::Wave => "wave",
    }
    .to_string()
}

fn profile_from_legacy(guid: String, legacy: &Profile, cfg: &Config) -> DeviceProfile {
    let stages = legacy
        .dpi_stages
        .iter()
        .enumerate()
        .map(|(id, x)| DpiStage {
            id,
            dpi: DpiPair { x: *x, y: *x },
            independent: false,
            visible: true,
        })
        .collect::<Vec<_>>();
    let active = legacy.active_dpi_stage.min(stages.len().saturating_sub(1));
    let dpi = stages.get(active).map(|s| s.dpi.clone()).unwrap_or(DpiPair { x: 800, y: 800 });
    DeviceProfile {
        guid,
        name: legacy.name.clone(),
        dpi,
        dpi_stages: DpiStages {
            stages,
            active,
            enable: true,
            count: 5,
        },
        polling_rate: legacy.polling_hz,
        polling_rate_wireless: legacy.polling_hz,
        in_game_polling_rate: InGamePollingRate {
            state: u8::from(cfg.smart_polling.enabled),
            wired: cfg.smart_polling.idle_hz,
            wireless: cfg.smart_polling.idle_hz,
            games: cfg.smart_polling.games.clone(),
        },
        low_power_mode: 30,
        indicator_led_status: cfg.buttons.led_indicator.clone(),
        effect: effect_name(legacy.effect),
        color: format!("{:02x}{:02x}{:02x}", legacy.color.r, legacy.color.g, legacy.color.b),
        brightness: legacy.brightness,
        mappings: cfg.buttons.clone(),
        app_engine: AppEngineData {
            mappings: cfg.buttons.standard.clone(),
            hash: config_hash(cfg),
        },
    }
}

/// Local Storage-like index across all devices seen by this installation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoreIndex {
    #[serde(default)]
    pub device_metadatas: HashMap<String, DeviceMetadata>,
    #[serde(default)]
    pub current_user_id: Option<String>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub legacy_migrated: bool,
}

impl Default for StoreIndex {
    fn default() -> Self {
        Self {
            device_metadatas: HashMap::new(),
            current_user_id: None,
            revision: 0,
            updated_at: 0,
            legacy_migrated: false,
        }
    }
}

/// Broadcast snapshot written on every commit so other GUI windows can detect
/// changes, equivalent to Synapse's `saveRuntimeDataToWindowStorage`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RuntimeBroadcast {
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub device_key: String,
    #[serde(default)]
    pub active_profile: String,
    #[serde(default)]
    pub polling_hz: u32,
    #[serde(default)]
    pub smart_enabled: bool,
    #[serde(default)]
    pub smart_games: usize,
    #[serde(default)]
    pub buttons_hash: String,
}

/// Summary exposed to the UI settings page.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StoreStatus {
    pub device_key: String,
    pub path: String,
    pub schema_version: u32,
    pub active_profile: String,
    pub profile_count: usize,
    pub revision: u64,
    pub updated_at: u64,
    pub devices: usize,
    pub runtime_revision: u64,
}

/// Portable bundle for cross-machine config transfer (cloud sync stand-in).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoreBundle {
    pub format: String,
    pub version: u32,
    pub exported_at: u64,
    pub global: Config,
    pub devices: Vec<DeviceConfigStore>,
    pub index: StoreIndex,
}

pub fn store_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("WinRazer").join("device-store")
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    std::fs::rename(&tmp, path)
}

/// Manages the per-device JSON files and the broadcast/index files.
pub struct DeviceStoreManager {
    pub base_dir: PathBuf,
    pub current_key: String,
    pub index: StoreIndex,
}

impl DeviceStoreManager {
    pub fn open(pid: u16, serial: Option<&str>) -> Self {
        let base_dir = store_dir();
        let current_key = device_key(pid, serial);
        let index = read_json(&base_dir.join("index.json")).unwrap_or_default();
        Self {
            base_dir,
            current_key,
            index,
        }
    }

    pub fn path(&self) -> PathBuf {
        self.base_dir.join(format!("{}.json", self.current_key))
    }

    pub fn runtime_path(&self) -> PathBuf {
        self.base_dir.join("runtime.json")
    }

    pub fn load_current(&self) -> Option<DeviceConfigStore> {
        read_json(&self.path())
    }

    pub fn load_runtime(&self) -> RuntimeBroadcast {
        read_json(&self.runtime_path()).unwrap_or_default()
    }

    pub fn save_current(&mut self, store: &DeviceConfigStore) -> std::io::Result<()> {
        write_json_atomic(&self.path(), store)?;
        self.index.device_metadatas = store.device_metadatas.clone();
        self.index.revision = self.index.revision.saturating_add(1);
        self.index.updated_at = now_ms();
        self.index.legacy_migrated = true;
        write_json_atomic(&self.base_dir.join("index.json"), &self.index)
    }

    /// Device-attach / refresh path: read hardware state first, then merge it
    /// into the per-device cache (creating/migrating the cache on first run).
    pub fn sync_from_hardware(
        &mut self,
        runtime: &DeviceRuntime,
        cfg: &Config,
    ) -> DeviceConfigStore {
        let container_id = container_id(runtime.product_id, runtime.serial.as_deref());
        let name = runtime.product_name.clone();
        if let Some(mut store) = self.load_current() {
            let mut changed = store.sync_runtime(runtime, cfg);
            changed |= store.apply_config(cfg, runtime);
            if changed {
                if let Err(e) = self.save_current(&store) {
                    log::warn!("device store save failed: {e}");
                }
            }
            store
        } else {
            let store = DeviceConfigStore::build(runtime, &name, cfg, &container_id);
            if let Err(e) = self.save_current(&store) {
                log::warn!("device store init failed: {e}");
            }
            store
        }
    }

    /// Publish a runtime snapshot after any configuration commit.
    pub fn broadcast(&mut self, runtime: &DeviceRuntime, cfg: &Config) -> RuntimeBroadcast {
        let store = self
            .load_current()
            .unwrap_or_else(|| self.sync_from_hardware(runtime, cfg));
        let b = RuntimeBroadcast {
            revision: self.index.revision,
            updated_at: now_ms(),
            device_key: self.current_key.clone(),
            active_profile: store.active_profile.clone(),
            polling_hz: runtime.polling_hz,
            smart_enabled: cfg.smart_polling.enabled,
            smart_games: cfg.smart_polling.games.len(),
            buttons_hash: store
                .active()
                .map(|p| p.app_engine.hash.clone())
                .unwrap_or_default(),
        };
        if let Err(e) = write_json_atomic(&self.runtime_path(), &b) {
            log::warn!("runtime broadcast failed: {e}");
        }
        b
    }

    pub fn status(&self, store: &DeviceConfigStore) -> StoreStatus {
        let runtime = self.load_runtime();
        StoreStatus {
            device_key: self.current_key.clone(),
            path: self.path().to_string_lossy().to_string(),
            schema_version: store.schema_version,
            active_profile: store.active().map(|p| p.name.clone()).unwrap_or_default(),
            profile_count: store.profiles.len(),
            revision: self.index.revision,
            updated_at: store.updated_at,
            devices: self
                .base_dir
                .read_dir()
                .map(|rd| {
                    rd.filter_map(|e| e.ok())
                        .filter(|e| {
                            e.file_name()
                                .to_string_lossy()
                                .starts_with("synapse_")
                        })
                        .count()
                })
                .unwrap_or(1),
            runtime_revision: runtime.revision,
        }
    }

    pub fn export_bundle(&self, cfg: &Config) -> StoreBundle {
        let mut devices = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.base_dir) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with("synapse_") && name.ends_with(".json") {
                    if let Some(store) = read_json::<DeviceConfigStore>(&entry.path()) {
                        devices.push(store);
                    }
                }
            }
        }
        if devices.is_empty() {
            if let Some(store) = self.load_current() {
                devices.push(store);
            }
        }
        devices.sort_by(|a, b| a.device_key().cmp(&b.device_key()));
        StoreBundle {
            format: "winrazer-device-store".to_string(),
            version: STORE_VERSION,
            exported_at: now_ms(),
            global: cfg.clone(),
            devices,
            index: self.index.clone(),
        }
    }

    pub fn import_bundle(
        &mut self,
        bundle: &StoreBundle,
    ) -> std::io::Result<(Config, usize)> {
        if bundle.format != "winrazer-device-store" {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "不支持的配置格式",
            ));
        }
        for store in &bundle.devices {
            write_json_atomic(&self.base_dir.join(format!("{}.json", store.device_key())), store)?;
        }
        write_json_atomic(&self.base_dir.join("index.json"), &bundle.index)?;
        self.index = bundle.index.clone();
        self.index.revision = self.index.revision.saturating_add(1);
        write_json_atomic(&self.base_dir.join("index.json"), &self.index)?;
        let cfg = bundle
            .devices
            .iter()
            .find(|d| d.device_key() == self.current_key)
            .or_else(|| bundle.devices.first())
            .map(|d| d.to_config(&bundle.global))
            .unwrap_or_else(|| bundle.global.clone());
        Ok((cfg, bundle.devices.len()))
    }
}

impl DeviceConfigStore {
    pub fn device_key(&self) -> String {
        device_key(self.product_id, Some(&self.serial))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container_id_is_stable_and_uuid_shaped() {
        let a = container_id(0x00C1, Some("PM2426H32902646"));
        let b = container_id(0x00C1, Some("PM2426H32902646"));
        assert_eq!(a, b);
        assert_eq!(a.len(), 36);
        assert_ne!(a, container_id(0x00C1, Some("OTHERSERIAL")));
        assert!(device_key(0x00C1, Some("PM2426H32902646")).starts_with("synapse_193_"));
    }

    #[test]
    fn build_and_sync_runtime() {
        let cfg = Config::default();
        let rt = DeviceRuntime {
            product_name: "Test Mouse".into(),
            product_id: 0x00C1,
            firmware: "1.0".into(),
            serial: Some("PM123".into()),
            polling_hz: 4000,
            dpi_stages: vec![400, 800, 1600, 3200, 6400],
            dpi_y_stages: vec![],
            active_dpi_stage: 2,
            brightness: 60,
            battery_percent: 90,
        };
        let cid = container_id(rt.product_id, rt.serial.as_deref());
        let mut store = DeviceConfigStore::build(&rt, "Test Mouse", &cfg, &cid);
        assert_eq!(store.version, STORE_VERSION);
        assert_eq!(store.schema_version, SCHEMA_VERSION);
        assert_eq!(store.vendor_id, VENDOR_ID_DEC);
        assert_eq!(store.active().unwrap().polling_rate, 4000);
        assert_eq!(store.active().unwrap().dpi_stages.active, 2);
        assert_eq!(store.active().unwrap().dpi_stages.stages.len(), 5);
        assert!(!store.sync_runtime(&rt, &cfg));
        let mut rt2 = rt.clone();
        rt2.polling_hz = 1000;
        assert!(store.sync_runtime(&rt2, &cfg));
        assert_eq!(store.active().unwrap().polling_rate, 1000);
    }

    #[test]
    fn normalized_identical_stages_stay_single_unless_levels_enabled() {
        let cfg = Config::default();
        let rt = DeviceRuntime {
            product_name: "Test Mouse".into(),
            product_id: 0x00C1,
            firmware: "1.0".into(),
            serial: Some("PM123".into()),
            polling_hz: 4000,
            dpi_stages: vec![1532; 5],
            dpi_y_stages: vec![1532; 5],
            active_dpi_stage: 0,
            brightness: 0,
            battery_percent: 90,
        };
        let cid = container_id(rt.product_id, rt.serial.as_deref());
        let store = DeviceConfigStore::build(&rt, "Test Mouse", &cfg, &cid);
        let p = store.active().unwrap();
        assert!(!p.dpi_stages.enable);
        assert_eq!(p.dpi_stages.count, 1);
        assert_eq!(p.dpi_stages.stages.iter().filter(|s| s.visible).count(), 1);

        let mut cfg_on = Config::default();
        cfg_on.set_dpi_levels_enabled(rt.serial.as_deref(), true);
        let on = DeviceConfigStore::build(&rt, "Test Mouse", &cfg_on, &cid);
        assert!(on.active().unwrap().dpi_stages.enable);
        assert_eq!(on.active().unwrap().dpi_stages.count, 5);
    }
}
