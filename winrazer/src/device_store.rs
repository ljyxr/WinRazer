// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
//! Synapse-style per-device configuration store.                  // 雷云风格的按设备隔离配置存储
//!
//! Razer Synapse 4 does not keep a single monolithic config file. Its real    // 雷云 4 不使用单一大配置文件，真实结构分三层
//! layout is three layers:                                        // 三层结构说明
//!   1. The mouse's on-board memory / HID runtime state (authoritative).      // 1. 鼠标板载内存 / HID 运行时状态（权威来源）
//!   2. A per-device JSON cache in Chromium Local Storage, keyed              // 2. Chromium Local Storage 中的按设备 JSON 缓存，键名
//!      `synapse_{pid}_{containerGuid}` with fields such as `version`,        //    synapse_{pid}_{containerGuid}，含 version
//!      `vendorId`, `productId`, `schemaVersion`, `activeProfile`, `profiles`, //    vendorId/productId/schemaVersion/activeProfile/profiles
//!      `dpiStages`, `inGamePollingRate`, `indicatorLedStatus`, `mappings`,   //    dpiStages/inGamePollingRate/indicatorLedStatus/mappings
//!      `appEngine`, `deviceMetadatas` and `defaultMappings`.                //    appEngine/deviceMetadatas/defaultMappings
//!   3. Cloud sync tied to a Razer ID (optional).                  // 3. 绑定雷蛇 ID 的云同步（可选）
//!
//! On device attach Synapse reads the live hardware state first, writes it into // 设备插入时雷云先读硬件实时状态，写入按设备缓存
//! the per-device cache, then the UI loads its fields from that cache. Edits   // 再由 UI 从缓存加载；编辑先暂存于 UnsavedManager
//! are staged in an UnsavedManager and committed back to the cache + hardware, // 提交时写回缓存与硬件，并向其他窗口广播运行时快照
//! finally broadcasting a runtime snapshot to the other windows.
//!
//! This module reproduces layers 1 and 2 for WinRazer, plus an export/import  // 本模块复现第 1、2 层，并以导出/导入包替代第 3 层
//! bundle as the portable stand-in for layer 3. Global UI preferences still   // 全局 UI 偏好仍保存在 Config::path()，保证旧安装平滑迁移
//! live in `Config::path()` so existing installations migrate without loss.

use crate::config::{ButtonBinding, ButtonConfig, Config, GameRule, Profile}; // 引入全局配置类型
use serde::{Deserialize, Serialize};                              // 引入 JSON 序列化派生宏
use std::collections::HashMap;                                    // 引入哈希表
use std::path::{Path, PathBuf};                                   // 引入路径类型

/// Razer USB VID in decimal, matching Synapse's `vendorId` field. // 雷蛇 VID 十进制形式，对齐雷云的 vendorId 字段
pub const VENDOR_ID_DEC: u16 = 5426;                              // 0x1532 = 5426
pub const STORE_VERSION: u32 = 2;                                 // 设备存储格式版本
pub const SCHEMA_VERSION: u32 = 14;                               // 对齐雷云 schemaVersion 值

fn yes() -> bool {                                                // serde 默认值：true
    true                                                          // 恒返回 true
}                                                                 // yes 结束

fn now_ms() -> u64 {                                              // 当前 Unix 时间戳（毫秒）
    std::time::SystemTime::now()                                  // 取系统当前时间
        .duration_since(std::time::UNIX_EPOCH)                    // 计算距 Unix 纪元的时长
        .map(|d| d.as_millis() as u64)                            // 转毫秒
        .unwrap_or(0)                                             // 时钟异常时返回 0
}                                                                 // now_ms 结束

fn fnv1a64(bytes: &[u8]) -> u64 {                                 // FNV-1a 64 位哈希，用于确定性生成 GUID
    let mut h: u64 = 0xcbf29ce484222325;                          // FNV-1a 64 位偏移基值
    for b in bytes {                                              // 逐字节处理
        h ^= *b as u64;                                           // 异或当前字节
        h = h.wrapping_mul(0x100000001b3);                        // 乘以 FNV 素数（环绕防溢出）
    }                                                             // 循环结束
    h                                                             // 返回哈希值
}                                                                 // fnv1a64 结束

fn fnv1a32(bytes: &[u8]) -> u32 {                                 // FNV-1a 32 位哈希，用于配置变更指纹
    let mut h: u32 = 0x811c9dc5;                                  // FNV-1a 32 位偏移基值
    for b in bytes {                                              // 逐字节处理
        h ^= *b as u32;                                           // 异或当前字节
        h = h.wrapping_mul(0x01000193);                           // 乘以 FNV 素数
    }                                                             // 循环结束
    h                                                             // 返回哈希值
}                                                                 // fnv1a32 结束

fn uuid_from(seed: &str) -> String {                              // 由稳定种子派生 UUID v5 风格的 36 字符串
    let a = fnv1a64(seed.as_bytes());                             // 第一段 64 位哈希
    let b = fnv1a64(format!("{seed}:winrazer-salt").as_bytes());  // 加盐得第二段，降低碰撞
    let h = format!("{:016x}{:016x}", a, b);                      // 拼成 32 位十六进制串
    format!(                                                      // 按 8-4-4-4-12 格式加连字符，版本位设为 5
        "{}-{}-5{}-{}-{}",                                        // 格式串（第 3 段首位固定 5 表示 v5）
        &h[0..8],                                                 // 第 1 段
        &h[8..12],                                                // 第 2 段
        &h[12..15],                                               // 第 3 段（去掉版本位 5）
        &h[15..19],                                               // 第 4 段
        &h[19..31]                                                // 第 5 段（12 字符）
    )                                                             // 格式化结束
}                                                                 // uuid_from 结束

/// Stable Synapse-like container GUID for a physical mouse.       // 为物理鼠标生成稳定的类雷云容器 GUID
pub fn container_id(pid: u16, serial: Option<&str>) -> String {   // 由 VID/PID/序列号共同决定
    uuid_from(&format!(                                           // 用冒号分隔的组合串作为种子
        "{}:{}:{}:{}",                                            // 格式串
        VENDOR_ID_DEC,                                            // 厂商 ID
        pid,                                                      // 产品 ID
        serial.unwrap_or("SIMULATED"),                            // 序列号，无则用 SIMULATED
        "container"                                               // 用途标签
    ))                                                            // 派生 UUID
}                                                                 // container_id 结束

/// Synapse Local Storage key: `synapse_{pid}_{containerGuid}`.    // 雷云 Local Storage 风格的按设备缓存键
pub fn device_key(pid: u16, serial: Option<&str>) -> String {     // 组合 PID 与容器 GUID
    format!("synapse_{}_{}", pid, container_id(pid, serial))      // 拼接键名
}                                                                 // device_key 结束

/// Live snapshot read from the HID device, used to refresh the cache. // 从 HID 设备读取的实时快照，用于刷新缓存
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 派生克隆、调试与 JSON 序列化
pub struct DeviceRuntime {                                        // 硬件当前状态摘要
    pub product_name: String,                                     // 产品名称
    pub product_id: u16,                                          // USB 产品 ID
    pub firmware: String,                                         // 固件版本字符串
    pub serial: Option<String>,                                   // HID 序列号
    pub polling_hz: u32,                                          // 当前轮询率
    pub dpi_stages: Vec<u32>,                                     // X 轴 DPI 档位表
    pub dpi_y_stages: Vec<u32>,                                   // Y 轴 DPI 档位表
    pub active_dpi_stage: usize,                                  // 当前生效档位下标
    pub brightness: u32,                                          // 亮度百分比
    pub battery_percent: u32,                                     // 电量百分比
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]   // X/Y 一对 DPI 值
pub struct DpiPair {                                              // 单档的 X 与 Y 灵敏度
    pub x: u32,                                                   // X 轴 DPI
    pub y: u32,                                                   // Y 轴 DPI
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]   // 单档 DPI 配置
pub struct DpiStage {                                             // 对应雷云 dpiStages 数组中的一项
    pub id: usize,                                                // 档位下标（0-based）
    pub dpi: DpiPair,                                             // 该档 X/Y 值
    #[serde(default)]                                             // 缺省不独立
    pub independent: bool,                                        // X/Y 是否独立设置
    #[serde(default = "yes")]                                     // 缺省可见
    pub visible: bool,                                            // 等级关闭时仅当前档可见
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]   // 多档 DPI 结构
pub struct DpiStages {                                            // 对应雷云 dpiStages 对象
    pub stages: Vec<DpiStage>,                                    // 档位列表（固定 5 项）
    pub active: usize,                                            // 生效档下标
    #[serde(default = "yes")]                                     // 缺省启用等级
    pub enable: bool,                                             // "灵敏度等级"开关
    pub count: usize,                                             // 硬件写入档位数（1 或 5）
}

/// Mirrors Synapse's `inGamePollingRate` object: `state` 0 = off, 1 = on. // 对齐雷云的 inGamePollingRate 对象
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 智能轮询配置镜像
pub struct InGamePollingRate {                                    // state 0 关闭，1 开启
    pub state: u8,                                                // 智能轮询开关
    pub wired: u32,                                               // 有线空闲轮询率
    pub wireless: u32,                                            // 无线空闲轮询率
    #[serde(default)]                                             // 缺省空规则
    pub games: Vec<GameRule>,                                     // 游戏规则列表
}

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 按键映射与配置指纹
pub struct AppEngineData {                                        // 对应雷云 appEngine
    pub mappings: Vec<ButtonBinding>,                             // 标准层按键映射
    pub hash: String,                                             // 配置变更指纹（FNV-1a 32）
}

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 单个设备档案（雷云风格）
pub struct DeviceProfile {                                        // 对应雷云 profiles 数组元素
    pub guid: String,                                             // 档案 GUID
    pub name: String,                                             // 档案名称
    pub dpi: DpiPair,                                             // 当前生效 DPI
    pub dpi_stages: DpiStages,                                    // 多档 DPI 配置
    pub polling_rate: u32,                                        // 有线轮询率
    pub polling_rate_wireless: u32,                               // 无线轮询率
    pub in_game_polling_rate: InGamePollingRate,                  // 智能轮询配置
    pub low_power_mode: u32,                                      // 低功耗模式阈值
    pub indicator_led_status: String,                             // 接收器指示灯模式
    pub effect: String,                                           // 灯效名称
    pub color: String,                                            // 十六进制颜色
    pub brightness: u32,                                          // 亮度百分比
    pub mappings: ButtonConfig,                                   // 标准层 + Hypershift 层按键
    pub app_engine: AppEngineData,                                // 按键映射与变更指纹
}

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 设备元数据条目
pub struct DeviceMetadata {                                       // 对应 deviceMetadatas 的值
    pub active_profile_guid: String,                              // 当前激活档案 GUID
    pub name: String,                                             // 设备显示名
}

/// One device's cached configuration, written as `synapse_{pid}_{guid}.json`. // 单设备缓存文件对应结构
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 落盘为 synapse_{pid}_{guid}.json
pub struct DeviceConfigStore {                                    // 顶层按设备缓存结构
    pub version: u32,                                             // 存储版本
    pub vendor_id: u16,                                           // 厂商 ID（十进制 5426）
    pub product_id: u16,                                          // 产品 ID
    pub schema_version: u32,                                      // 雷云 schema 版本
    /// HID serial number, or "SIMULATED" for the virtual device. // HID 序列号，虚拟设备为 SIMULATED
    pub serial: String,                                           // 用于隔离同名 PID 的多只鼠标
    pub device_container_id: String,                              // 容器 GUID
    pub active_profile: String,                                   // 当前激活档案 GUID
    pub profiles: Vec<DeviceProfile>,                             // 档案列表
    pub device_metadatas: HashMap<String, DeviceMetadata>,        // 按序列号索引的设备元数据
    pub default_mappings: ButtonConfig,                           // 默认按键映射
    #[serde(default)]                                             // 缺省 0
    pub updated_at: u64,                                          // 最后更新时间戳（毫秒）
}

/// Hardware reports count=1 when Synapse's "sensitivity levels" switch is OFF, // 等级关闭时硬件上报 count=1
/// but Synapse's background manager sometimes normalizes a count=1 write back   // 但雷云后台有时会把 count=1 归一化为 5 个相同档位
/// into 5 identical stages. Without an explicit user preference, identical      // 因此在无显式用户偏好时，全同档位也视为等级关闭
/// stages are also treated as OFF so the store keeps `enable:false, count:1`.
fn single_stage_dpi(runtime: &DeviceRuntime, cfg: &Config) -> bool { // 判定是否处于单档（等级关闭）模式
    if let Some(on) = cfg.dpi_levels_enabled(runtime.serial.as_deref()) { // 服务端持久化的开关优先且权威
        return !on;                                               // 开关关闭 → 单档模式
    }                                                             // 显式偏好判断结束
    let xs = &runtime.dpi_stages;                                 // X 档位表
    let ys = &runtime.dpi_y_stages;                               // Y 档位表
    if xs.len() == 1 {                                            // 硬件只报 1 档
        return true;                                              // 单档
    }                                                             // 单档判断结束
    !xs.is_empty()                                                // 非空
        && xs.iter().all(|&v| v == xs[0])                         // 所有 X 相同
        && (ys.is_empty() || ys.iter().all(|&v| v == xs[0]))      // Y 为空或全部等于 X
}                                                                 // single_stage_dpi 结束

impl DeviceConfigStore {                                          // 缓存构建与同步
    fn build(                                                     // 从硬件运行时快照构建初始缓存
        runtime: &DeviceRuntime,                                  // 硬件运行时状态
        name: &str,                                               // 设备显示名
        cfg: &Config,                                             // 全局配置
        container_id: &str,                                       // 容器 GUID
    ) -> Self {                                                   // 返回新建缓存
        let guid = uuid_from(&format!("profile:{container_id}:Default")); // 派生默认档案 GUID
        let base = cfg.profile_for("default");                    // 取全局默认档案作为兜底
        let single_stage = single_stage_dpi(runtime, cfg);        // 判定等级是否关闭
        let mut stages_x = if runtime.dpi_stages.len() >= 2 {     // 硬件有 2 档以上
            runtime.dpi_stages.clone()                            // 直接用硬件档位
        } else if single_stage {                                  // 单档模式：补足 5 项以便重新启用等级
            vec![runtime.dpi_stages[0]; 5]                        // 用当前 DPI 填满 5 档
        } else {                                                  // 硬件读失败且非单档
            base.dpi_stages.clone()                               // 用全局配置默认档
        };                                                        // X 表确定
        while stages_x.len() < 5 {                                // 不足 5 档时补齐
            stages_x.push(*stages_x.last().unwrap_or(&800));      // 复制末值，空表回退 800
        }                                                         // 补齐结束
        let stages_y = if runtime.dpi_y_stages.len() == stages_x.len() { // 硬件 Y 表长度匹配
            runtime.dpi_y_stages.clone()                          // 使用硬件 Y 表
        } else if single_stage {                                  // 单档模式
            vec![runtime.dpi_y_stages.first().copied().unwrap_or(stages_x[0]); 5] // 用当前 Y 填满
        } else {                                                  // 无独立 Y
            stages_x.clone()                                      // Y 镜像 X
        };                                                        // Y 表确定
        let dpi_stages = DpiStages {                              // 构造多档 DPI 结构
            stages: stages_x                                      // 配对 X/Y
                .iter()                                           // 遍历 X
                .zip(stages_y.iter())                             // 配对 Y
                .enumerate()                                      // 附上档位下标
                .map(|(id, (x, y))| DpiStage {                    // 生成每档
                    id,                                           // 档位下标
                    dpi: DpiPair { x: *x, y: *y },                // X/Y 值
                    independent: x != y,                          // 两者不等即独立
                    visible: !single_stage || id == 0,            // 等级关闭时只显示第 0 档
                })                                                // 映射结束
                .collect(),                                       // 收集为 Vec
            active: runtime.active_dpi_stage.min(stages_x.len() - 1), // 夹紧生效档下标
            enable: !single_stage,                                // 等级开关取反
            count: if single_stage { 1 } else { 5 },              // 硬件档位数
        };                                                        // DPI 结构结束
        let active_dpi = dpi_stages.stages[dpi_stages.active].dpi.clone(); // 取当前生效档 X/Y
        let sp = &cfg.smart_polling;                              // 借用智能轮询配置
        let mappings = cfg.buttons.clone();                       // 克隆按键配置
        let polling = if runtime.polling_hz > 0 {                 // 有效硬件轮询率
            baseline_polling_hz(runtime, cfg)                     // 采用空闲基准，避免游戏态瞬时速率污染档案
        } else {                                                  // 硬件值为 0
            base.polling_hz                                       // 回退全局默认
        };                                                        // 轮询率确定
        let profile = DeviceProfile {                             // 构造默认设备档案
            guid: guid.clone(),                                   // 档案 GUID
            name: "Default".to_string(),                          // 档案名
            dpi: active_dpi,                                      // 当前 DPI
            dpi_stages,                                           // 多档 DPI
            polling_rate: polling,                                // 有线轮询率
            polling_rate_wireless: polling,                       // 无线轮询率
            in_game_polling_rate: InGamePollingRate {             // 智能轮询镜像
                state: u8::from(sp.enabled),                      // 开关转 0/1
                wired: sp.idle_hz,                                // 有线空闲率
                wireless: sp.idle_hz,                             // 无线空闲率
                games: sp.games.clone(),                          // 规则表副本
            },                                                    // 智能轮询结束
            low_power_mode: 30,                                   // 默认低功耗阈值 30%
            indicator_led_status: mappings.led_indicator.clone(), // 接收器指示灯模式
            effect: effect_name(base.effect),                     // 灯效枚举转名称
            color: format!("{:02x}{:02x}{:02x}", base.color.r, base.color.g, base.color.b), // RGB 转十六进制
            brightness: if runtime.brightness > 0 {               // 有效硬件亮度
                runtime.brightness                                // 采用硬件值
            } else {                                              // 硬件亮度为 0
                base.brightness                                   // 回退默认亮度
            },                                                    // 亮度确定
            app_engine: AppEngineData {                           // 按键映射与指纹
                mappings: mappings.standard.clone(),              // 标准层映射
                hash: config_hash(cfg),                           // 计算配置指纹
            },                                                    // appEngine 结束
            mappings,                                             // 完整按键配置
        };                                                        // 档案构造结束
        let mut metadatas = HashMap::new();                       // 元数据表
        metadatas.insert(                                         // 按序列号插入元数据
            runtime.serial.clone().unwrap_or_else(|| "SIMULATED".to_string()), // 序列号键
            DeviceMetadata {                                      // 元数据值
                active_profile_guid: guid.clone(),                // 激活档案 GUID
                name: name.to_string(),                           // 设备显示名
            },                                                    // 元数据结束
        );                                                        // 插入结束
        Self {                                                    // 构造顶层缓存
            version: STORE_VERSION,                               // 存储版本
            vendor_id: VENDOR_ID_DEC,                             // 厂商 ID
            product_id: runtime.product_id,                       // 产品 ID
            schema_version: SCHEMA_VERSION,                       // schema 版本
            serial: runtime.serial.clone().unwrap_or_else(|| "SIMULATED".to_string()), // 序列号
            device_container_id: container_id.to_string(),        // 容器 GUID
            active_profile: guid,                                 // 激活档案 GUID
            profiles: vec![profile],                              // 档案列表
            device_metadatas: metadatas,                          // 元数据表
            default_mappings: ButtonConfig::default(),            // 默认按键映射
            updated_at: now_ms(),                                 // 当前时间戳
        }                                                         // 返回缓存
    }                                                             // build 结束

    pub fn active(&self) -> Option<&DeviceProfile> {              // 返回当前激活档案
        self.profiles                                             // 档案列表
            .iter()                                               // 遍历
            .find(|p| p.guid == self.active_profile)              // 按激活 GUID 查找
            .or_else(|| self.profiles.first())                    // 找不到则回退首个档案
    }                                                             // active 结束

    fn active_mut(&mut self) -> Option<&mut DeviceProfile> {      // 返回当前激活档案的可变引用
        let guid = self.active_profile.clone();                   // 克隆 GUID 避免借用冲突
        let idx = self                                            // 在档案列表中定位
            .profiles                                             // 档案列表
            .iter()                                               // 遍历
            .position(|p| p.guid == guid)                         // 查找下标
            .unwrap_or(0);                                        // 找不到则用下标 0
        self.profiles.get_mut(idx)                                // 返回可变引用
    }                                                             // active_mut 结束

    /// Merge authoritative live hardware state into the cache, like Synapse's // 将权威硬件状态合并进缓存
    /// MW `localStorageSetItem` on device attach / refresh.        // 对应雷云设备插入/刷新时的 localStorageSetItem
    pub fn sync_runtime(&mut self, runtime: &DeviceRuntime, cfg: &Config) -> bool { // 返回缓存是否发生变化
        let before = serde_json::to_string(self).unwrap_or_default(); // 序列化修改前的快照用于比对
        self.product_id = runtime.product_id;                     // 同步 PID
        let meta_name = runtime.product_name.clone();             // 产品名称副本
        let serial = runtime.serial.clone().unwrap_or_else(|| "SIMULATED".to_string()); // 归一化序列号
        self.device_metadatas.insert(                             // 更新设备元数据
            serial.clone(),                                       // 键为序列号
            DeviceMetadata {                                      // 值为元数据
                active_profile_guid: self.active_profile.clone(), // 当前激活档案
                name: meta_name,                                  // 设备名
            },                                                    // 元数据结束
        );                                                        // 插入结束
        if let Some(p) = self.active_mut() {                      // 取得当前档案可变引用
            let single_stage = single_stage_dpi(runtime, cfg);    // 判定等级开关
            let mut sx = if runtime.dpi_stages.len() >= 2 {       // 硬件多档
                runtime.dpi_stages.clone()                        // 直接采用
            } else if single_stage {                              // 单档模式
                vec![runtime.dpi_stages[0]; 5]                    // 用当前 DPI 填满 5 档
            } else {                                              // 硬件单档但等级启用
                p.dpi_stages.stages.iter().map(|s| s.dpi.x).collect::<Vec<_>>() // 保留缓存中的 X 表
            };                                                    // X 表确定
            while sx.len() < 5 {                                  // 补齐到 5 档
                sx.push(*sx.last().unwrap_or(&800));              // 复制末值
            }                                                     // 补齐结束
            let sy = if runtime.dpi_y_stages.len() == sx.len() {  // Y 表长度匹配
                runtime.dpi_y_stages.clone()                      // 采用硬件 Y 表
            } else if single_stage {                              // 单档模式
                vec![runtime.dpi_y_stages.first().copied().unwrap_or(sx[0]); 5] // 填满 Y
            } else {                                              // 无独立 Y
                sx.clone()                                        // Y 镜像 X
            };                                                    // Y 表确定
            let stages = sx                                       // 构造 5 档列表
                .iter()                                           // 遍历 X
                .zip(sy.iter())                                   // 配对 Y
                .enumerate()                                      // 附下标
                .map(|(id, (x, y))| DpiStage {                    // 每档映射
                    id,                                           // 下标
                    dpi: DpiPair { x: *x, y: *y },                // X/Y
                    independent: x != y,                          // 是否独立
                    visible: !single_stage || id == 0,            // 等级关闭时仅首档可见
                })                                                // 映射结束
                .collect::<Vec<_>>();                             // 收集
            let active = runtime.active_dpi_stage.min(stages.len().saturating_sub(1)); // 夹紧生效档
            p.dpi = stages[active].dpi.clone();                   // 更新当前 DPI
            p.dpi_stages = DpiStages {                            // 更新多档结构
                stages,                                           // 档位列表
                active,                                           // 生效档
                enable: !single_stage,                            // 等级开关
                count: if single_stage { 1 } else { 5 },          // 硬件档位数
            };                                                    // DPI 更新结束
            let base_hz = baseline_polling_hz(runtime, cfg);      // 取空闲基准速率，避免游戏态瞬时值污染档案
            if base_hz > 0 {                                      // 有效基准速率
                p.polling_rate = base_hz;                         // 更新有线轮询率（空闲基准）
                p.polling_rate_wireless = base_hz;                // 更新无线轮询率（空闲基准）
            }                                                     // 基准速率判断结束
            p.brightness = runtime.brightness;                    // 同步亮度
        }                                                         // 档案更新结束
        let changed = serde_json::to_string(self).unwrap_or_default() != before; // 比较前后快照
        if changed {                                              // 发生变化
            self.updated_at = now_ms();                           // 更新时间戳
        }                                                         // 时间戳判断结束
        changed                                                   // 返回是否变化
    }                                                             // sync_runtime 结束

    /// Mirror global UI settings and saved profiles into this device's cache  // 将全局 UI 设置与档案镜像到本设备缓存
    /// and recompute the `appEngine.hash` change fingerprint.                // 并重算 appEngine.hash 指纹
    pub fn apply_config(&mut self, cfg: &Config, runtime: &DeviceRuntime) -> bool { // 返回是否发生变化
        let before = serde_json::to_string(self).unwrap_or_default(); // 修改前快照
        let hash = config_hash(cfg);                              // 计算全局配置指纹
        // Keep existing device profiles, adding/updating any named profiles // 保留已有设备档案，按需补充全局配置中定义的档案
        // defined in the global config file.
        for (key, legacy) in &cfg.profiles {                      // 遍历全局档案表
            let name = if key == "default" { "Default" } else { &legacy.name }; // 归一化默认档案名
            if let Some(existing) = self.profiles.iter().find(|p| p.name == name) { // 同名档案已存在
                let _ = existing;                                 // 保留现有档案不覆盖（硬件为准）
            } else {                                              // 不存在则新增
                let guid = uuid_from(&format!("profile:{}:{name}", self.device_container_id)); // 派生档案 GUID
                self.profiles.push(profile_from_legacy(guid, legacy, cfg)); // 由旧格式档案转换并加入
            }                                                     // 存在性判断结束
        }                                                         // 档案循环结束
        if let Some(p) = self.active_mut() {                      // 取得激活档案
            let sp = &cfg.smart_polling;                          // 借用智能轮询配置
            p.in_game_polling_rate = InGamePollingRate {          // 同步智能轮询镜像
                state: u8::from(sp.enabled),                      // 开关
                wired: sp.idle_hz,                                // 有线空闲率
                wireless: sp.idle_hz,                             // 无线空闲率
                games: sp.games.clone(),                          // 规则表
            };                                                    // 智能轮询结束
            p.mappings = cfg.buttons.clone();                     // 同步按键配置
            p.indicator_led_status = cfg.buttons.led_indicator.clone(); // 同步指示灯模式
            p.app_engine = AppEngineData {                        // 更新 appEngine
                mappings: cfg.buttons.standard.clone(),           // 标准层映射
                hash: hash.clone(),                               // 新指纹
            };                                                    // appEngine 结束
            let base_hz = baseline_polling_hz(runtime, cfg);      // 取空闲基准速率，避免游戏态瞬时值污染档案
            if base_hz > 0 {                                      // 有效基准速率
                p.polling_rate = base_hz;                         // 同步有线轮询率（空闲基准）
                p.polling_rate_wireless = base_hz;                // 同步无线轮询率（空闲基准）
            }                                                     // 基准速率判断结束
        }                                                         // 激活档案更新结束
        let active_name = cfg                                     // 计算应激活的档案名
            .active_profile                                       // 全局激活档案映射
            .get(&self.serial)                                    // 优先按本设备序列号查找
            .or_else(|| cfg.active_profile.get("default"))        // 回退全局默认
            .cloned()                                             // 克隆 String
            .unwrap_or_else(|| "Default".to_string());            // 均无则用 Default
        if let Some(found) = self.profiles.iter().find(|p| p.name == active_name) { // 找到对应档案
            let guid = found.guid.clone();                        // 取出 GUID
            self.active_profile = guid.clone();                   // 设为激活档案
            if let Some(m) = self.device_metadatas.get_mut(&self.serial) { // 同步元数据
                m.active_profile_guid = guid;                     // 更新元数据中的激活 GUID
            }                                                     // 元数据判断结束
        }                                                         // 档案查找结束
        let changed = serde_json::to_string(self).unwrap_or_default() != before; // 比较前后快照
        if changed {                                              // 有变化
            self.updated_at = now_ms();                           // 更新时间戳
        }                                                         // 判断结束
        changed                                                   // 返回是否变化
    }                                                             // apply_config 结束

    /// Rebuild a `Config` from this device's active profile (used on import). // 从本设备激活档案反推全局 Config（导入时用）
    pub fn to_config(&self, base: &Config) -> Config {            // 入参为现有全局配置作为底版
        let mut out = base.clone();                               // 克隆底版
        if let Some(p) = self.active() {                          // 取得激活档案
            out.smart_polling.enabled = p.in_game_polling_rate.state != 0; // 还原智能轮询开关
            out.smart_polling.idle_hz = p.in_game_polling_rate.wired; // 还原空闲轮询率
            if !p.in_game_polling_rate.games.is_empty() {         // 规则非空时覆盖
                out.smart_polling.games = p.in_game_polling_rate.games.clone(); // 还原规则表
            }                                                     // 规则判断结束
            out.buttons = p.mappings.clone();                     // 还原按键配置
            if let Some(prof) = out.profiles.get_mut("default") { // 更新默认档案
                prof.polling_hz = p.polling_rate;                 // 还原轮询率
                prof.dpi_stages = p.dpi_stages.stages.iter().map(|s| s.dpi.x).collect(); // 还原 X 档位表
                prof.active_dpi_stage = p.dpi_stages.active;      // 还原生效档
            }                                                     // 默认档案判断结束
        }                                                         // 激活档案判断结束
        out                                                       // 返回还原后的配置
    }                                                             // to_config 结束
}                                                                 // impl DeviceConfigStore 结束

/// Resolve the idle/baseline polling rate persisted into the device cache.        // 计算写入设备缓存的空闲基准轮询率
/// While smart polling is active, a live hardware rate that matches a game rule    // 智能轮询启用时，若硬件瞬时速率命中某条游戏规则且不同于空闲速率，
/// (and differs from `idle_hz`) is a transient gaming rate, NOT the user's         // 说明当前处于游戏态，绝不能把它当成用户设定的空闲基准写回档案，
/// baseline; overwriting the profile with it would corrupt game-exit restore.      // 否则重启后会把游戏速率误判为空闲目标，导致游戏退出退不回原速率
fn baseline_polling_hz(runtime: &DeviceRuntime, cfg: &Config) -> u32 {             // 入参为硬件运行时快照与全局配置
    let sp = &cfg.smart_polling;                                                   // 借用智能轮询配置
    let hw = runtime.polling_hz;                                                   // 取出硬件当前速率
    if sp.enabled && hw > 0 && hw != sp.idle_hz && sp.idle_hz > 0 {                // 启用且硬件速率偏离空闲目标
        if sp.games.iter().any(|g| g.polling_hz == hw) {                           // 该速率是某条游戏规则的目标速率
            return sp.idle_hz;                                                     // 仍返回权威空闲速率，忽略瞬时游戏速率
        }                                                                          // 规则判断结束
    }                                                                              // 游戏态判断结束
    if hw > 0 { hw } else { sp.idle_hz }                                           // 非游戏态以硬件为准，硬件未知时用空闲速率
}                                                                                  // baseline_polling_hz 结束

fn config_hash(cfg: &Config) -> String {                          // 计算按键+智能轮询配置的变更指纹
    let payload = serde_json::to_string(&(&cfg.buttons, &cfg.smart_polling)).unwrap_or_default(); // 序列化参与指纹的字段
    format!("{:08x}", fnv1a32(payload.as_bytes()))               // 输出 8 位十六进制 FNV-1a 32
}                                                                 // config_hash 结束

fn effect_name(effect: crate::config::LightingEffect) -> String { // 灯效枚举转雷云风格名称
    match effect {                                                // 按枚举分支
        crate::config::LightingEffect::Off => "off",              // 关闭
        crate::config::LightingEffect::Static => "static",        // 静态
        crate::config::LightingEffect::Breathing => "breathing",  // 呼吸
        crate::config::LightingEffect::Spectrum => "spectrum",    // 光谱
        crate::config::LightingEffect::Wave => "wave",            // 波浪
    }                                                             // match 结束
    .to_string()                                                  // 转为 String
}                                                                 // effect_name 结束

fn profile_from_legacy(guid: String, legacy: &Profile, cfg: &Config) -> DeviceProfile { // 旧档案转雷云风格档案
    let stages = legacy                                           // 由旧版 X 档位表生成新档位列表
        .dpi_stages                                               // 旧档位表
        .iter()                                                   // 遍历
        .enumerate()                                              // 附下标
        .map(|(id, x)| DpiStage {                                 // 生成新档位
            id,                                                   // 下标
            dpi: DpiPair { x: *x, y: *x },                        // Y 镜像 X
            independent: false,                                   // 旧档案无独立 Y
            visible: true,                                        // 全部可见
        })                                                        // 映射结束
        .collect::<Vec<_>>();                                     // 收集
    let active = legacy.active_dpi_stage.min(stages.len().saturating_sub(1)); // 夹紧生效档
    let dpi = stages.get(active).map(|s| s.dpi.clone()).unwrap_or(DpiPair { x: 800, y: 800 }); // 取生效 DPI，空表回退 800
    DeviceProfile {                                               // 构造新档案
        guid,                                                     // 档案 GUID
        name: legacy.name.clone(),                                // 档案名
        dpi,                                                      // 当前 DPI
        dpi_stages: DpiStages {                                   // 多档 DPI
            stages,                                               // 档位列表
            active,                                               // 生效档
            enable: true,                                         // 默认启用等级
            count: 5,                                             // 默认 5 档
        },                                                        // DPI 结束
        polling_rate: legacy.polling_hz,                          // 有线轮询率
        polling_rate_wireless: legacy.polling_hz,                 // 无线轮询率
        in_game_polling_rate: InGamePollingRate {                 // 智能轮询镜像
            state: u8::from(cfg.smart_polling.enabled),           // 开关
            wired: cfg.smart_polling.idle_hz,                     // 有线空闲率
            wireless: cfg.smart_polling.idle_hz,                  // 无线空闲率
            games: cfg.smart_polling.games.clone(),               // 规则表
        },                                                        // 智能轮询结束
        low_power_mode: 30,                                       // 低功耗阈值
        indicator_led_status: cfg.buttons.led_indicator.clone(),  // 指示灯模式
        effect: effect_name(legacy.effect),                       // 灯效名称
        color: format!("{:02x}{:02x}{:02x}", legacy.color.r, legacy.color.g, legacy.color.b), // RGB 十六进制
        brightness: legacy.brightness,                            // 亮度
        mappings: cfg.buttons.clone(),                            // 按键配置
        app_engine: AppEngineData {                               // appEngine
            mappings: cfg.buttons.standard.clone(),               // 标准层映射
            hash: config_hash(cfg),                               // 指纹
        },                                                        // appEngine 结束
    }                                                             // 返回档案
}                                                                 // profile_from_legacy 结束

/// Local Storage-like index across all devices seen by this installation. // 类似 Local Storage 的全局设备索引
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 落盘为 index.json
pub struct StoreIndex {                                           // 全局索引结构
    #[serde(default)]                                             // 缺省空表
    pub device_metadatas: HashMap<String, DeviceMetadata>,        // 按序列号索引的设备元数据
    #[serde(default)]                                             // 缺省 None
    pub current_user_id: Option<String>,                          // 当前用户 ID（对齐雷云字段）
    #[serde(default)]                                             // 缺省 0
    pub revision: u64,                                            // 全局修订号，每次保存递增
    #[serde(default)]                                             // 缺省 0
    pub updated_at: u64,                                          // 最后更新时间戳
    #[serde(default)]                                             // 缺省 false
    pub legacy_migrated: bool,                                    // 是否已从旧 config.json 迁移
}

impl Default for StoreIndex {                                     // 索引默认值
    fn default() -> Self {                                        // 构造空索引
        Self {                                                    // 逐字段填充
            device_metadatas: HashMap::new(),                     // 空元数据表
            current_user_id: None,                                // 无用户 ID
            revision: 0,                                          // 修订号 0
            updated_at: 0,                                        // 时间戳 0
            legacy_migrated: false,                               // 未迁移
        }                                                         // 结构体结束
    }                                                             // default 结束
}                                                                 // impl Default 结束

/// Broadcast snapshot written on every commit so other GUI windows can detect // 每次提交后写入的广播快照，供其他 GUI 窗口检测变更
/// changes, equivalent to Synapse's `saveRuntimeDataToWindowStorage`. // 对应雷云的 saveRuntimeDataToWindowStorage
#[derive(Clone, Debug, Default, Serialize, Deserialize)]           // 落盘为 runtime.json
pub struct RuntimeBroadcast {                                     // 运行时广播结构
    #[serde(default)]                                             // 缺省 0
    pub revision: u64,                                            // 索引修订号
    #[serde(default)]                                             // 缺省 0
    pub updated_at: u64,                                          // 更新时间戳
    #[serde(default)]                                             // 缺省空串
    pub device_key: String,                                       // 当前设备缓存键
    #[serde(default)]                                             // 缺省空串
    pub active_profile: String,                                   // 当前激活档案 GUID
    #[serde(default)]                                             // 缺省 0
    pub polling_hz: u32,                                          // 当前轮询率
    #[serde(default)]                                             // 缺省 false
    pub smart_enabled: bool,                                      // 智能轮询开关
    #[serde(default)]                                             // 缺省 0
    pub smart_games: usize,                                       // 游戏规则数量
    #[serde(default)]                                             // 缺省空串
    pub buttons_hash: String,                                     // 按键配置指纹
}

/// Summary exposed to the UI settings page.                      // 设置页展示的存储摘要
#[derive(Clone, Debug, Default, Serialize, Deserialize)]           // 序列化到 API 响应
pub struct StoreStatus {                                          // 存储状态摘要
    pub device_key: String,                                       // 当前设备键
    pub path: String,                                             // 当前缓存文件路径
    pub schema_version: u32,                                      // schema 版本
    pub active_profile: String,                                   // 当前激活档案名
    pub profile_count: usize,                                     // 档案数量
    pub revision: u64,                                            // 索引修订号
    pub updated_at: u64,                                          // 更新时间戳
    pub devices: usize,                                           // 已知设备缓存数
    pub runtime_revision: u64,                                    // 运行时广播修订号
}

/// Portable bundle for cross-machine config transfer (cloud sync stand-in). // 可移植配置包（云同步替代方案）
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 导出/导入 JSON 结构
pub struct StoreBundle {                                          // 汇总全局配置与所有设备缓存
    pub format: String,                                           // 格式标识 "winrazer-device-store"
    pub version: u32,                                             // 格式版本
    pub exported_at: u64,                                         // 导出时间戳
    pub global: Config,                                           // 全局配置
    pub devices: Vec<DeviceConfigStore>,                          // 所有设备缓存
    pub index: StoreIndex,                                        // 全局索引
}

pub fn store_dir() -> PathBuf {                                   // 计算设备缓存目录
    let base = std::env::var_os("LOCALAPPDATA")                   // 优先 %LOCALAPPDATA%
        .map(PathBuf::from)                                       // 转 PathBuf
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from)) // 回退 %APPDATA%
        .unwrap_or_else(|| PathBuf::from("."));                   // 再回退当前目录
    base.join("WinRazer").join("device-store")                    // 拼接 WinRazer\device-store
}                                                                 // store_dir 结束

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> { // 从路径读取并反序列化 JSON
    let text = std::fs::read_to_string(path).ok()?;               // 读文本，失败返回 None
    serde_json::from_str(&text).ok()                              // 解析 JSON，失败返回 None
}                                                                 // read_json 结束

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> { // 原子写 JSON（先写 tmp 再 rename）
    if let Some(parent) = path.parent() {                         // 取父目录
        std::fs::create_dir_all(parent)?;                         // 确保目录存在
    }                                                             // 目录创建结束
    let text = serde_json::to_string_pretty(value)                // 生成格式化 JSON
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?; // 错误转 IO 错误
    let tmp = path.with_extension("tmp");                         // 同目录临时文件（同卷才能原子 rename）
    std::fs::write(&tmp, text)?;                                  // 写入临时文件
    if path.exists() {                                            // 目标已存在
        std::fs::remove_file(path)?;                              // Windows 下需先删除目标才能 rename 覆盖
    }                                                             // 存在性判断结束
    std::fs::rename(&tmp, path)                                   // 原子重命名到位
}                                                                 // write_json_atomic 结束

/// Manages the per-device JSON files and the broadcast/index files. // 管理按设备 JSON 文件与索引/广播文件
pub struct DeviceStoreManager {                                   // 存储管理器
    pub base_dir: PathBuf,                                        // 缓存根目录
    pub current_key: String,                                      // 当前设备的缓存键
    pub index: StoreIndex,                                        // 内存中的全局索引
}

impl DeviceStoreManager {                                         // 管理器实现
    pub fn open(pid: u16, serial: Option<&str>) -> Self {         // 打开（或初始化）指定设备的存储
        let base_dir = store_dir();                               // 取得缓存根目录
        let current_key = device_key(pid, serial);                // 计算当前设备键
        let index = read_json(&base_dir.join("index.json")).unwrap_or_default(); // 读取全局索引，失败用默认
        Self {                                                    // 填充结构体
            base_dir,                                             // 根目录
            current_key,                                          // 当前设备键
            index,                                                // 索引
        }                                                         // 返回管理器
    }                                                             // open 结束

    pub fn path(&self) -> PathBuf {                               // 当前设备缓存文件路径
        self.base_dir.join(format!("{}.json", self.current_key))  // <key>.json
    }                                                             // path 结束

    pub fn runtime_path(&self) -> PathBuf {                       // 运行时广播文件路径
        self.base_dir.join("runtime.json")                        // runtime.json
    }                                                             // runtime_path 结束

    pub fn load_current(&self) -> Option<DeviceConfigStore> {    // 读取当前设备缓存
        read_json(&self.path())                                   // 调用通用读 JSON
    }                                                             // load_current 结束

    pub fn load_runtime(&self) -> RuntimeBroadcast {              // 读取运行时广播
        read_json(&self.runtime_path()).unwrap_or_default()       // 失败返回默认广播
    }                                                             // load_runtime 结束

    pub fn save_current(&mut self, store: &DeviceConfigStore) -> std::io::Result<()> { // 保存当前设备缓存并更新索引
        write_json_atomic(&self.path(), store)?;                  // 原子写设备缓存
        self.index.device_metadatas = store.device_metadatas.clone(); // 同步元数据到全局索引
        self.index.revision = self.index.revision.saturating_add(1); // 修订号加一
        self.index.updated_at = now_ms();                         // 更新时间戳
        self.index.legacy_migrated = true;                        // 标记已完成迁移
        write_json_atomic(&self.base_dir.join("index.json"), &self.index) // 原子写索引
    }                                                             // save_current 结束

    /// Device-attach / refresh path: read hardware state first, then merge it // 设备插入/刷新路径：先读硬件再合并进缓存
    /// into the per-device cache (creating/migrating the cache on first run). // 首次运行时创建或迁移缓存
    pub fn sync_from_hardware(                                    // 返回最新的设备缓存
        &mut self,                                                // 可变借用管理器
        runtime: &DeviceRuntime,                                  // 硬件实时状态
        cfg: &Config,                                             // 全局配置
    ) -> DeviceConfigStore {                                      // 返回缓存
        let container_id = container_id(runtime.product_id, runtime.serial.as_deref()); // 计算容器 GUID
        let name = runtime.product_name.clone();                  // 设备名副本
        if let Some(mut store) = self.load_current() {            // 已有缓存
            let mut changed = store.sync_runtime(runtime, cfg);   // 合并硬件状态
            changed |= store.apply_config(cfg, runtime);          // 合并全局配置（短路或改为位或，确保都执行）
            if changed {                                          // 有变化才落盘
                if let Err(e) = self.save_current(&store) {       // 尝试保存
                    log::warn!("device store save failed: {e}");  // 失败仅告警
                }                                                 // 保存结果判断结束
            }                                                     // 变化判断结束
            store                                                 // 返回缓存
        } else {                                                  // 首次运行无缓存
            let store = DeviceConfigStore::build(runtime, &name, cfg, &container_id); // 从硬件构建缓存
            if let Err(e) = self.save_current(&store) {           // 落盘初始化
                log::warn!("device store init failed: {e}");      // 失败仅告警
            }                                                     // 保存结果判断结束
            store                                                 // 返回缓存
        }                                                         // 分支结束
    }                                                             // sync_from_hardware 结束

    /// Publish a runtime snapshot after any configuration commit. // 配置提交后发布运行时广播快照
    pub fn broadcast(&mut self, runtime: &DeviceRuntime, cfg: &Config) -> RuntimeBroadcast { // 返回广播对象
        let store = self                                          // 取得当前设备缓存
            .load_current()                                       // 先尝试读取
            .unwrap_or_else(|| self.sync_from_hardware(runtime, cfg)); // 缺失则从硬件构建
        let b = RuntimeBroadcast {                                // 构造广播
            revision: self.index.revision,                        // 当前修订号
            updated_at: now_ms(),                                 // 时间戳
            device_key: self.current_key.clone(),                 // 当前设备键
            active_profile: store.active_profile.clone(),         // 激活档案 GUID
            polling_hz: runtime.polling_hz,                       // 当前轮询率
            smart_enabled: cfg.smart_polling.enabled,             // 智能轮询开关
            smart_games: cfg.smart_polling.games.len(),           // 规则数量
            buttons_hash: store                                   // 按键指纹
                .active()                                         // 激活档案
                .map(|p| p.app_engine.hash.clone())               // 取 hash
                .unwrap_or_default(),                             // 缺失为空串
        };                                                        // 广播构造结束
        if let Err(e) = write_json_atomic(&self.runtime_path(), &b) { // 原子写 runtime.json
            log::warn!("runtime broadcast failed: {e}");          // 失败仅告警
        }                                                         // 写入结果判断结束
        b                                                         // 返回广播
    }                                                             // broadcast 结束

    pub fn status(&self, store: &DeviceConfigStore) -> StoreStatus { // 汇总设置页展示的状态
        let runtime = self.load_runtime();                        // 读运行时广播
        StoreStatus {                                             // 构造摘要
            device_key: self.current_key.clone(),                 // 当前设备键
            path: self.path().to_string_lossy().to_string(),      // 缓存文件路径
            schema_version: store.schema_version,                 // schema 版本
            active_profile: store.active().map(|p| p.name.clone()).unwrap_or_default(), // 激活档案名
            profile_count: store.profiles.len(),                  // 档案数
            revision: self.index.revision,                        // 修订号
            updated_at: store.updated_at,                         // 缓存更新时间
            devices: self                                         // 统计设备缓存文件数
                .base_dir                                         // 根目录
                .read_dir()                                       // 遍历目录
                .map(|rd| {                                       // 成功时计数
                    rd.filter_map(|e| e.ok())                     // 忽略读取失败的条目
                        .filter(|e| {                             // 仅统计设备缓存
                            e.file_name()                         // 文件名
                                .to_string_lossy()                // 转字符串
                                .starts_with("synapse_")          // 前缀匹配
                        })                                        // 过滤结束
                        .count()                                  // 计数
                })                                                // map 结束
                .unwrap_or(1),                                    // 读取目录失败时至少算当前设备
            runtime_revision: runtime.revision,                   // 广播修订号
        }                                                         // 结构体结束
    }                                                             // status 结束

    pub fn export_bundle(&self, cfg: &Config) -> StoreBundle {    // 导出所有设备缓存为可移植包
        let mut devices = Vec::new();                             // 收集设备缓存
        if let Ok(rd) = std::fs::read_dir(&self.base_dir) {       // 遍历缓存目录
            for entry in rd.flatten() {                           // 逐条目
                let name = entry.file_name().to_string_lossy().to_string(); // 文件名
                if name.starts_with("synapse_") && name.ends_with(".json") { // 匹配设备缓存命名
                    if let Some(store) = read_json::<DeviceConfigStore>(&entry.path()) { // 解析缓存
                        devices.push(store);                      // 加入导出列表
                    }                                             // 解析判断结束
                }                                                 // 命名判断结束
            }                                                     // 循环结束
        }                                                         // 目录读取结束
        if devices.is_empty() {                                   // 目录下没有缓存文件
            if let Some(store) = self.load_current() {            // 尝试加载当前设备
                devices.push(store);                              // 至少导出当前设备
            }                                                     // 当前设备判断结束
        }                                                         // 空列表回退结束
        devices.sort_by(|a, b| a.device_key().cmp(&b.device_key())); // 按设备键稳定排序
        StoreBundle {                                             // 构造导出包
            format: "winrazer-device-store".to_string(),          // 格式标识
            version: STORE_VERSION,                               // 版本号
            exported_at: now_ms(),                                // 导出时间戳
            global: cfg.clone(),                                  // 全局配置副本
            devices,                                              // 设备缓存列表
            index: self.index.clone(),                            // 索引副本
        }                                                         // 返回包
    }                                                             // export_bundle 结束

    pub fn import_bundle(                                         // 导入可移植配置包
        &mut self,                                                // 可变借用管理器
        bundle: &StoreBundle,                                     // 待导入包
    ) -> std::io::Result<(Config, usize)> {                       // 返回还原后的全局配置与设备数
        if bundle.format != "winrazer-device-store" {             // 校验格式标识
            return Err(std::io::Error::new(                       // 不匹配则返回 InvalidData
                std::io::ErrorKind::InvalidData,                  // 错误种类
                "不支持的配置格式",                                // 中文错误提示
            ));                                                   // 返回错误
        }                                                         // 格式校验结束
        for store in &bundle.devices {                            // 逐设备写入缓存
            write_json_atomic(&self.base_dir.join(format!("{}.json", store.device_key())), store)?; // 原子写
        }                                                         // 循环结束
        write_json_atomic(&self.base_dir.join("index.json"), &bundle.index)?; // 写入包内索引
        self.index = bundle.index.clone();                        // 更新内存索引
        self.index.revision = self.index.revision.saturating_add(1); // 修订号加一，标记本次导入
        write_json_atomic(&self.base_dir.join("index.json"), &self.index)?; // 写回递增后的索引
        let cfg = bundle                                          // 还原全局配置
            .devices                                              // 包内设备列表
            .iter()                                               // 遍历
            .find(|d| d.device_key() == self.current_key)         // 优先当前设备
            .or_else(|| bundle.devices.first())                   // 回退首个设备
            .map(|d| d.to_config(&bundle.global))                 // 由设备档案反推配置
            .unwrap_or_else(|| bundle.global.clone());            // 无设备则直接用包内全局配置
        Ok((cfg, bundle.devices.len()))                           // 返回配置与导入设备数
    }                                                             // import_bundle 结束
}                                                                 // impl DeviceStoreManager 结束

impl DeviceConfigStore {                                          // 设备缓存的键计算
    pub fn device_key(&self) -> String {                          // 供导出/导入命名使用
        device_key(self.product_id, Some(&self.serial))           // 由 PID 与序列号计算
    }                                                             // device_key 结束
}                                                                 // impl 结束

#[cfg(test)]                                                      // 仅在测试编译时启用
mod tests {                                                       // 设备存储单元测试
    use super::*;                                                 // 导入上层定义

    #[test]                                                       // 测试：容器 GUID 稳定且符合 UUID 形状
    fn container_id_is_stable_and_uuid_shaped() {                 // 相同输入必得相同 GUID，不同序列号必不同
        let a = container_id(0x00C1, Some("PM2426H32902646"));    // 第一次计算
        let b = container_id(0x00C1, Some("PM2426H32902646"));    // 第二次计算
        assert_eq!(a, b);                                         // 断言确定性
        assert_eq!(a.len(), 36);                                  // 断言标准 UUID 长度
        assert_ne!(a, container_id(0x00C1, Some("OTHERSERIAL"))); // 断言不同序列号不同 GUID
        assert!(device_key(0x00C1, Some("PM2426H32902646")).starts_with("synapse_193_")); // 0x00C1=193
    }                                                             // 用例结束

    #[test]                                                       // 测试：从硬件构建缓存并同步运行时
    fn build_and_sync_runtime() {                                 // 验证构建字段与变更检测
        let mut cfg = Config::default();                          // 默认配置
        cfg.smart_polling.enabled = false;                        // 关闭智能轮询，验证非游戏态以硬件为准
        let rt = DeviceRuntime {                                  // 构造模拟硬件快照
            product_name: "Test Mouse".into(),                    // 名称
            product_id: 0x00C1,                                   // PID
            firmware: "1.0".into(),                               // 固件
            serial: Some("PM123".into()),                         // 序列号
            polling_hz: 4000,                                     // 4000 Hz
            dpi_stages: vec![400, 800, 1600, 3200, 6400],         // 五档 DPI
            dpi_y_stages: vec![],                                 // 无独立 Y
            active_dpi_stage: 2,                                  // 生效第 3 档
            brightness: 60,                                       // 亮度 60%
            battery_percent: 90,                                  // 电量 90%
        };                                                        // 快照结束
        let cid = container_id(rt.product_id, rt.serial.as_deref()); // 计算容器 GUID
        let mut store = DeviceConfigStore::build(&rt, "Test Mouse", &cfg, &cid); // 构建缓存
        assert_eq!(store.version, STORE_VERSION);                 // 断言版本
        assert_eq!(store.schema_version, SCHEMA_VERSION);         // 断言 schema 版本
        assert_eq!(store.vendor_id, VENDOR_ID_DEC);               // 断言 VID
        assert_eq!(store.active().unwrap().polling_rate, 4000);   // 断言轮询率
        assert_eq!(store.active().unwrap().dpi_stages.active, 2); // 断言生效档
        assert_eq!(store.active().unwrap().dpi_stages.stages.len(), 5); // 断言五档
        assert!(!store.sync_runtime(&rt, &cfg));                  // 状态未变应返回 false
        let mut rt2 = rt.clone();                                 // 克隆快照
        rt2.polling_hz = 1000;                                    // 修改轮询率
        assert!(store.sync_runtime(&rt2, &cfg));                  // 断言检测到变化
        assert_eq!(store.active().unwrap().polling_rate, 1000);   // 断言已同步新值
    }                                                             // 用例结束

    #[test]                                                       // 测试：雷云归一化全同档位时保持单档语义
    fn normalized_identical_stages_stay_single_unless_levels_enabled() { // 无显式偏好时全同视为关闭
        let cfg = Config::default();                              // 默认配置（无显式等级偏好）
        let rt = DeviceRuntime {                                  // 构造五档全同的硬件快照
            product_name: "Test Mouse".into(),                    // 名称
            product_id: 0x00C1,                                   // PID
            firmware: "1.0".into(),                               // 固件
            serial: Some("PM123".into()),                         // 序列号
            polling_hz: 4000,                                     // 轮询率
            dpi_stages: vec![1532; 5],                            // 五档全为 1532
            dpi_y_stages: vec![1532; 5],                          // Y 表同样全为 1532
            active_dpi_stage: 0,                                  // 生效首档
            brightness: 0,                                        // 亮度 0
            battery_percent: 90,                                  // 电量 90%
        };                                                        // 快照结束
        let cid = container_id(rt.product_id, rt.serial.as_deref()); // 计算容器 GUID
        let store = DeviceConfigStore::build(&rt, "Test Mouse", &cfg, &cid); // 构建缓存
        let p = store.active().unwrap();                          // 取激活档案
        assert!(!p.dpi_stages.enable);                            // 断言等级关闭
        assert_eq!(p.dpi_stages.count, 1);                        // 断言 count=1
        assert_eq!(p.dpi_stages.stages.iter().filter(|s| s.visible).count(), 1); // 仅一档可见

        let mut cfg_on = Config::default();                       // 新配置
        cfg_on.set_dpi_levels_enabled(rt.serial.as_deref(), true); // 显式开启等级
        let on = DeviceConfigStore::build(&rt, "Test Mouse", &cfg_on, &cid); // 重新构建
        assert!(on.active().unwrap().dpi_stages.enable);          // 断言等级开启
        assert_eq!(on.active().unwrap().dpi_stages.count, 5);     // 断言 count=5
    }                                                             // 用例结束

    #[test]                                                       // 测试：游戏态瞬时速率不污染档案基准
    fn gaming_rate_does_not_pollute_baseline() {                   // 回归测试：防止退出游戏退不回空闲速率
        let mut cfg = Config::default();                          // 默认配置
        cfg.smart_polling.enabled = true;                         // 启用智能轮询
        cfg.smart_polling.idle_hz = 1000;                         // 空闲 1000 Hz
        cfg.smart_polling.games.push(GameRule {                   // 添加 4000 Hz 游戏规则
            process: "Overwatch".into(),                          // 进程名
            label: None,                                          // 无标签
            polling_hz: 4000,                                     // 游戏速率 4000 Hz
        });                                                       // 规则结束
        let rt = DeviceRuntime {                                  // 游戏态硬件快照
            product_name: "Test Mouse".into(),                    // 名称
            product_id: 0x00C1,                                   // PID
            firmware: "1.0".into(),                               // 固件
            serial: Some("PM123".into()),                         // 序列号
            polling_hz: 4000,                                     // 游戏态瞬时 4000 Hz
            dpi_stages: vec![1532; 5],                            // 五档 DPI
            dpi_y_stages: vec![],                                 // 无独立 Y
            active_dpi_stage: 0,                                  // 生效首档
            brightness: 0,                                        // 亮度
            battery_percent: 90,                                  // 电量
        };                                                        // 快照结束
        let cid = container_id(rt.product_id, rt.serial.as_deref()); // 计算容器 GUID
        let mut store = DeviceConfigStore::build(&rt, "Test Mouse", &cfg, &cid); // 构建缓存
        assert_eq!(store.active().unwrap().polling_rate, 1000);   // 断言基准仍是空闲 1000，未被 4000 污染
        store.sync_runtime(&rt, &cfg);                            // 同步游戏态运行时
        assert_eq!(store.active().unwrap().polling_rate, 1000);   // 断言同步后仍为 1000
        store.apply_config(&cfg, &rt);                            // 应用全局配置
        assert_eq!(store.active().unwrap().polling_rate, 1000);   // 断言应用后仍为 1000
        let rt_idle = DeviceRuntime { polling_hz: 1000, ..rt.clone() }; // 游戏退出后硬件回到 1000
        store.sync_runtime(&rt_idle, &cfg);                       // 同步空闲态运行时
        assert_eq!(store.active().unwrap().polling_rate, 1000);   // 断言档案基准稳定为 1000
    }                                                             // 用例结束
}                                                                 // 测试模块结束
