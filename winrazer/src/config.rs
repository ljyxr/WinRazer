// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Persistent settings, per-device profiles, game rules and themes. // 持久化设置：按设备隔离的档案、游戏规则与主题

use crate::protocol::commands::Rgb;                               // 引入 RGB 颜色结构
use serde::{Deserialize, Serialize};                              // 引入 JSON 序列化/反序列化派生宏
use std::collections::HashMap;                                    // 引入哈希表，按设备键存放配置
use std::path::PathBuf;                                           // 引入跨平台路径类型
use std::sync::OnceLock;                                          // 引入一次性初始化锁，允许运行时覆盖配置文件名

static CONFIG_FILE: OnceLock<String> = OnceLock::new();           // 全局配置文件名覆盖（模拟实例可设为 config-sim.json）

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)] // 灯效枚举：轻量可复制且支持 JSON
#[serde(rename_all = "lowercase")]                                // JSON 中使用全小写标签（off/static/...）
pub enum LightingEffect {                                         // 支持的灯效类型
    Off,                                                          // 关闭灯效
    #[default]                                                    // 默认灯效为静态单色
    Static,                                                       // 静态单色
    Breathing,                                                    // 呼吸渐变
    Spectrum,                                                     // 全光谱循环
    Wave,                                                         // 波浪流动
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)] // 主题枚举
#[serde(rename_all = "lowercase")]                                // JSON 中使用全小写标签
pub enum Theme {                                                  // 界面主题选项
    #[default]                                                    // 默认跟随系统
    System,                                                       // 跟随 Windows 主题
    Dark,                                                         // 深色
    Light,                                                        // 浅色
    RazerGreen,                                                   // 雷蛇绿主题
}

/// A game that triggers high polling. Match by process executable name // 触发高轮询率的游戏规则
/// (case-insensitive) or window title substring.                   // 按进程名（忽略大小写）或窗口标题匹配
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 派生克隆、调试与 JSON 序列化
pub struct GameRule {                                             // 单条游戏规则
    /// Glob-like process name, e.g. "cs2.exe" or "*valorant*".   // 支持 * 通配符的进程名模式
    pub process: String,                                          // 进程名或通配符模式
    /// Optional human label shown in the UI.                     // 界面展示用可读名称
    #[serde(default)]                                             // 旧配置缺该字段时默认为 None
    pub label: Option<String>,                                    // 游戏显示名
    /// Polling rate (Hz) to use while this game is running.       // 命中后切换到的目标轮询率
    pub polling_hz: u32,                                          // 目标 Hz
}

/// A saved device profile: DPI, polling, lighting, button map.    // 已保存的设备配置档案
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 派生克隆、调试与 JSON 序列化
pub struct Profile {                                              // 一个完整的性能+灯效档案
    pub name: String,                                             // 档案名称
    pub polling_hz: u32,                                          // 轮询率 Hz
    #[serde(default = "default_dpi_stages")]                      // 旧配置缺省时使用默认四档 DPI
    pub dpi_stages: Vec<u32>,                                     // DPI 档位表
    #[serde(default)]                                             // 缺省生效档为 0
    pub active_dpi_stage: usize,                                  // 当前生效档位下标（0-based）
    #[serde(default = "default_color")]                           // 缺省颜色为雷蛇绿
    pub color: Rgb,                                               // 灯效颜色
    #[serde(default)]                                             // 缺省为静态灯效
    pub effect: LightingEffect,                                   // 灯效类型
    #[serde(default = "default_brightness")]                      // 缺省亮度 80%
    pub brightness: u32,                                          // 亮度百分比
}

fn default_dpi_stages() -> Vec<u32> {                             // 默认 DPI 四档
    vec![400, 800, 1600, 3200]                                    // 雷云常见默认档位
}                                                                 // default_dpi_stages 结束
fn default_color() -> Rgb {                                       // 默认灯效颜色
    Rgb::new(0x00, 0xff, 0x00)                                    // 纯绿 0x00FF00
}                                                                 // default_color 结束
fn default_brightness() -> u32 {                                  // 默认亮度
    80                                                            // 80%
}                                                                 // default_brightness 结束

impl Default for Profile {                                        // 默认档案实现
    fn default() -> Self {                                        // 构造默认档案
        Self {                                                    // 逐字段填充
            name: "Default".into(),                               // 名称 Default
            polling_hz: 1000,                                     // 默认 1000 Hz
            dpi_stages: default_dpi_stages(),                     // 默认四档 DPI
            active_dpi_stage: 0,                                  // 默认第一档
            color: default_color(),                               // 默认绿色
            effect: LightingEffect::Static,                       // 默认静态灯效
            brightness: default_brightness(),                     // 默认 80% 亮度
        }                                                         // 结构体结束
    }                                                             // default 结束
}                                                                 // impl Default 结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 智能轮询配置段
pub struct SmartPollingConfig {                                   // 控制游戏感知轮询的全部参数
    /// Master enable for game-aware switching.                   // 智能轮询总开关
    #[serde(default = "yes")]                                     // 缺省为启用
    pub enabled: bool,                                            // true 时按游戏规则动态切换
    /// Polling rate when no configured game is running.          // 无游戏命中时的空闲轮询率
    #[serde(default = "default_hz")]                              // 缺省 125 Hz
    pub idle_hz: u32,                                             // 同时也是游戏退出后的恢复目标
    /// How often to scan running processes, in milliseconds.     // 进程扫描周期（毫秒）
    /// Low by design: default 1000 ms - a handful of syscalls per second. // 默认 1 秒，每秒仅数次系统调用，开销极低
    #[serde(default = "default_scan_ms")]                         // 缺省 1000 ms
    pub scan_interval_ms: u64,                                    // 扫描间隔
    /// Consecutive scans a game must be seen before switching (debounce). // 命中游戏前需连续扫描到的次数（防抖）
    #[serde(default = "one")]                                     // 缺省 1 次
    pub enter_debounce: u8,                                       // 进入游戏防抖计数
    /// Consecutive scans a game must be absent before restoring idle rate. // 恢复空闲前需连续未命中的次数（防抖）
    #[serde(default = "two")]                                     // 缺省 2 次
    pub leave_debounce: u8,                                       // 离开游戏防抖计数
    /// Games in priority order - first match wins.               // 按优先级排列的规则，首个命中生效
    #[serde(default)]                                             // 缺省空列表
    pub games: Vec<GameRule>,                                     // 游戏规则列表
    /// Optional: only switch when the game is the foreground window. // 可选：仅当游戏处于前台窗口时切换
    #[serde(default)]                                             // 缺省 false（只要进程运行即命中）
    pub foreground_only: bool,                                    // 前台限定开关
}

fn yes() -> bool { true }                                         // serde 默认值：启用
fn default_hz() -> u32 { 125 }                                    // serde 默认值：125 Hz
fn default_scan_ms() -> u64 { 1000 }                              // serde 默认值：1000 ms
fn one() -> u8 { 1 }                                              // serde 默认值：1
fn two() -> u8 { 2 }                                              // serde 默认值：2

impl Default for SmartPollingConfig {                             // 智能轮询默认配置
    fn default() -> Self {                                        // 构造默认规则集
        Self {                                                    // 逐字段填充
            enabled: true,                                        // 默认启用
            idle_hz: 125,                                         // 默认空闲 125 Hz（省电）
            scan_interval_ms: 1000,                               // 每秒扫描一次
            enter_debounce: 1,                                    // 命中立即切换
            leave_debounce: 2,                                    // 连续两次未命中才恢复，避免抖动
            games: vec![                                          // 预置三条常见游戏规则
                GameRule {                                        // Counter-Strike 2
                    process: "cs2.exe".into(),                    // 进程名
                    label: Some("Counter-Strike 2".into()),       // 显示名
                    polling_hz: 1000,                             // 命中后 1000 Hz
                },                                                // 规则 1 结束
                GameRule {                                        // VALORANT
                    process: "valorant.exe".into(),               // 进程名
                    label: Some("VALORANT".into()),               // 显示名
                    polling_hz: 1000,                             // 命中后 1000 Hz
                },                                                // 规则 2 结束
                GameRule {                                        // Apex Legends
                    process: "apex".into(),                       // 子串匹配（Apex 进程名多变）
                    label: Some("Apex Legends".into()),           // 显示名
                    polling_hz: 1000,                             // 命中后 1000 Hz
                },                                                // 规则 3 结束
            ],                                                    // 规则表结束
            foreground_only: false,                               // 默认后台运行游戏也命中
        }                                                         // 结构体结束
    }                                                             // default 结束
}                                                                 // impl Default 结束

/// A single physical button binding. `id` is stable (see BUTTON_IDS), `action` // 单个物理按键绑定
/// is a code from the UI catalog (default / disabled / dpi_cycle_* / key:... / // id 稳定（见 BUTTON_IDS），action 为 UI 动作目录中的字符串编码
/// media:... / click:...). Kept as plain strings so the config stays forward- // 使用纯字符串保存，保持向前兼容且不依赖硬件协议
/// compatible and does not need hardware protocol support to round-trip.
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 派生克隆、调试与 JSON 序列化
pub struct ButtonBinding {                                        // 按键绑定记录
    pub id: String,                                               // 物理按键标识（如 "button4"）
    pub action: String,                                           // 动作编码（如 "default"/"key:0x11,0x43"）
}

/// Custom-key layout with a standard and a Hypershift layer, plus the receiver // 自定义按键配置：标准层 + Hypershift 层 + 接收器指示灯模式
/// LED indicator mode: "connection" | "battery" | "charging".
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 派生克隆、调试与 JSON 序列化
pub struct ButtonConfig {                                         // 按键层配置
    #[serde(default = "default_standard_buttons")]                // 缺省时全部按键恢复默认动作
    pub standard: Vec<ButtonBinding>,                             // 标准层绑定列表
    #[serde(default = "default_hypershift_buttons")]              // 缺省时 Hypershift 层也全为默认
    pub hypershift: Vec<ButtonBinding>,                           // Hypershift 层绑定列表
    #[serde(default = "default_led_indicator")]                   // 缺省指示灯显示电量
    pub led_indicator: String,                                    // 接收器 LED 模式字符串
}

/// Physical buttons shown in the Synapse-style mouse diagram, in display order. // 雷云风格鼠标示意图中的按键 ID，按展示顺序排列
pub const BUTTON_IDS: [&str; 8] = [                                // 共 8 个可映射按键
    "left", "right", "scroll_click", "scroll_up", "scroll_down", // 左键/右键/中键/滚轮上/滚轮下
    "button4", "button5", "dpi",                                  // 侧键 4/侧键 5/DPI 键
];                                                                // 数组结束

fn binding(id: &str, action: &str) -> ButtonBinding {             // 构造一条按键绑定的辅助函数
    ButtonBinding { id: id.to_string(), action: action.to_string() } // 把 &str 转为拥有所有权的 String
}                                                                 // binding 结束

fn default_standard_buttons() -> Vec<ButtonBinding> {             // 生成默认标准层绑定
    BUTTON_IDS.iter().map(|id| binding(id, "default")).collect()  // 每个按键都映射为默认动作
}                                                                 // default_standard_buttons 结束

fn default_hypershift_buttons() -> Vec<ButtonBinding> {           // 生成默认 Hypershift 层绑定
    // Hypershift layer defaults to the native action for every button; users // Hypershift 层默认与原生动作一致
    // override individual buttons to get a second function per key.          // 用户可覆盖个别按键获得第二功能
    BUTTON_IDS.iter().map(|id| binding(id, "default")).collect()  // 每个按键都映射为默认动作
}                                                                 // default_hypershift_buttons 结束

fn default_led_indicator() -> String {                            // 默认接收器指示灯模式
    "battery".to_string()                                         // 显示电量
}                                                                 // default_led_indicator 结束

impl Default for ButtonConfig {                                   // 按键配置默认值
    fn default() -> Self {                                        // 构造默认配置
        Self {                                                    // 逐字段填充
            standard: default_standard_buttons(),                 // 标准层默认
            hypershift: default_hypershift_buttons(),             // Hypershift 层默认
            led_indicator: default_led_indicator(),               // 指示灯默认电量模式
        }                                                         // 结构体结束
    }                                                             // default 结束
}                                                                 // impl Default 结束

/// Persisted 5-stage DPI table (X/Y per stage + active index), so turning the // 持久化的多档 DPI 表（每档 X/Y + 生效下标）
/// "sensitivity levels" switch OFF and back ON can restore per-stage X/Y     // 使"灵敏度等级"开关关闭再打开后仍能恢复各档独立 X/Y
/// independence even after a reload or Synapse normalization.               // 即使重启或被雷云归一化也能还原
#[derive(Clone, Debug, Default, Serialize, Deserialize)]           // 派生克隆、调试、默认值与 JSON 序列化
pub struct DpiStagesSnapshot {                                    // DPI 档位快照
    #[serde(default)]                                             // 缺省空表
    pub stages_x: Vec<u32>,                                       // 各档 X 轴 DPI
    #[serde(default)]                                             // 缺省空表
    pub stages_y: Vec<u32>,                                       // 各档 Y 轴 DPI
    #[serde(default)]                                             // 缺省下标 0
    pub active: usize,                                            // 当前生效档位下标
    /// Remembered independent Y value per stage (0 = no remembered split). // 每档记住的独立 Y 值（0 表示未记忆拆分）
    /// Turning a stage's X/Y switch OFF mirrors Y to X in hardware; turning it // 关闭某档 X/Y 开关时硬件会把 Y 镜像为 X；重新打开时
    /// back ON restores this value instead of losing the user's Y setting.    // 用此值恢复，避免用户 Y 设置丢失
    #[serde(default)]                                             // 缺省空表
    pub xy_y_saved: Vec<u32>,                                     // 记忆的独立 Y 值表
}

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 全局配置根结构
pub struct Config {                                               // 序列化到 %APPDATA%\WinRazer\config.json
    #[serde(default = "one_u32")]                                 // 缺省配置版本 1
    pub version: u32,                                             // 配置格式版本号
    #[serde(default)]                                             // 缺省跟随系统
    pub theme: Theme,                                             // 界面主题
    #[serde(default)]                                             // 缺省不开机自启
    pub start_with_windows: bool,                                 // 是否随 Windows 启动
    /// Launch in the background with only a taskbar tray icon (no browser window). // 启动后仅托盘后台运行，不打开窗口
    #[serde(default)]                                             // 缺省 false
    pub start_in_background: bool,                                // 后台启动开关
    #[serde(default = "yes")]                                     // 缺省启用
    pub play_sounds_on_connect: bool,                             // 设备连接时播放提示音
    /// Battery percentage below which a taskbar tray alert is shown (0 = off). // 低电量任务栏提醒阈值百分比（0 表示关闭提醒）
    #[serde(default = "default_low_battery_alert")]               // 旧配置缺省 20%
    pub low_battery_alert_percent: u8,                            // 低电量提醒百分比
    #[serde(default)]                                             // 缺省使用 SmartPollingConfig::default()
    pub smart_polling: SmartPollingConfig,                        // 智能轮询配置段
    /// Custom button layout (standard + Hypershift + LED indicator). // 自定义按键布局
    #[serde(default)]                                             // 缺省使用 ButtonConfig::default()
    pub buttons: ButtonConfig,                                    // 按键配置段
    /// Saved profiles, keyed by a stable device id (serial or PID hex). // 按设备唯一标识保存的配置档案
    #[serde(default)]                                             // 缺省空表
    pub profiles: HashMap<String, Profile>,                       // 档案表
    /// Name of the active profile per device.                    // 每台设备当前激活的档案名
    #[serde(default)]                                             // 缺省空表
    pub active_profile: HashMap<String, String>,                  // 设备键 → 档案名
    /// Override the device's rate2 capability detection (None = auto). // 强制覆盖 rate2 能力探测
    #[serde(default)]                                             // 缺省 None 表示自动
    pub force_polling_rate2: Option<bool>,                        // Some(true) 强制新版命令，Some(false) 强制经典命令
    /// Persistent "sensitivity levels" switch per device serial (or "default"). // 按设备持久化的"灵敏度等级"开关
    /// Kept server-side so Synapse normalization or a cleared browser storage // 由服务端持有，避免雷云归一化或清空浏览器存储导致 UI 悄悄回到五档
    /// cannot silently flip the UI back to 5 identical stages.
    #[serde(default)]                                             // 缺省空表
    pub dpi_levels: HashMap<String, bool>,                        // 设备键 → 等级开关
    /// Last known multi-stage DPI table per device serial (or "default"). // 每台设备最后已知的多档 DPI 表
    #[serde(default)]                                             // 缺省空表
    pub dpi_stages_saved: HashMap<String, DpiStagesSnapshot>,     // 设备键 → DPI 快照
}

fn one_u32() -> u32 { 1 }                                         // serde 默认值：配置版本 1
fn default_low_battery_alert() -> u8 { 20 }                       // serde 默认值：低于 20% 提醒

impl Default for Config {                                         // 全局配置默认值
    fn default() -> Self {                                        // 构造默认配置
        let mut profiles = HashMap::new();                        // 创建档案表
        profiles.insert("default".into(), Profile::default());    // 插入默认档案
        let mut active_profile = HashMap::new();                  // 创建激活档案表
        active_profile.insert("default".into(), "Default".into()); // 默认设备激活名为 Default 的档案
        Self {                                                    // 逐字段填充
            version: 1,                                           // 版本 1
            theme: Theme::System,                                 // 跟随系统主题
            start_with_windows: true,                             // 默认开启开机自启
            start_in_background: false,                           // 默认前台启动显示窗口
            play_sounds_on_connect: true,                         // 默认播放连接提示音
            low_battery_alert_percent: default_low_battery_alert(), // 默认 20% 低电量提醒
            smart_polling: SmartPollingConfig::default(),         // 默认智能轮询配置
            buttons: ButtonConfig::default(),                     // 默认按键配置
            profiles,                                             // 档案表
            active_profile,                                       // 激活档案表
            force_polling_rate2: None,                            // 自动探测 rate2
            dpi_levels: HashMap::new(),                           // 等级开关按设备记录，初始为空
            dpi_stages_saved: HashMap::new(),                     // DPI 快照初始为空
        }                                                         // 结构体结束
    }                                                             // default 结束
}                                                                 // impl Default 结束

impl Config {                                                     // 配置读写与按设备键查询
    fn device_key(serial: Option<&str>) -> String {               // 将可选序列号归一为稳定的设备键
        serial                                                    // 传入的 HID 序列号
            .filter(|s| !s.is_empty())                            // 过滤空字符串
            .unwrap_or("default")                                 // 无序列号时用 "default"
            .to_string()                                          // 转为 String
    }                                                             // device_key 结束

    pub fn dpi_levels_enabled(&self, serial: Option<&str>) -> Option<bool> { // 读取该设备的等级开关状态
        self.dpi_levels.get(&Self::device_key(serial)).copied()   // 按设备键查找并复制 bool
    }                                                             // dpi_levels_enabled 结束

    pub fn set_dpi_levels_enabled(&mut self, serial: Option<&str>, on: bool) { // 写入该设备的等级开关
        self.dpi_levels.insert(Self::device_key(serial), on);     // 插入或覆盖
    }                                                             // set_dpi_levels_enabled 结束

    pub fn saved_dpi_stages(&self, serial: Option<&str>) -> Option<&DpiStagesSnapshot> { // 读取有效的多档 DPI 快照
        let snap = self.dpi_stages_saved.get(&Self::device_key(serial))?; // 按设备键查找，缺失返回 None
        if snap.stages_x.len() >= 2 {                             // 至少 2 档才算有效的多档快照
            Some(snap)                                            // 返回引用
        } else {                                                  // 单档快照不用于等级恢复
            None                                                  // 返回 None
        }                                                         // 档位数判断结束
    }                                                             // saved_dpi_stages 结束

    /// Record a multi-stage DPI table. In single-stage mode, only update the // 记录多档 DPI 表；单档模式只更新当前生效档
    /// currently effective stage's X/Y so the other stages survive the OFF period. // 使关闭等级期间其余档位得以保留
    pub fn note_dpi_write(                                        // 由服务端在写入硬件后调用
        &mut self,                                                // 可变借用配置
        serial: Option<&str>,                                     // HID 序列号
        xs: &[u32],                                               // 本次写入的 X 档位表
        ys: &[u32],                                               // 本次写入的 Y 档位表
        active: usize,                                            // 本次生效档位下标
        xy_y_saved: Option<&[u32]>,                               // 可选的独立 Y 记忆表
    ) {                                                           // 函数体开始
        let key = Self::device_key(serial);                       // 计算设备键
        if xs.len() >= 2 {                                        // 多档模式：整体替换快照
            let mut sy = ys.to_vec();                             // 克隆 Y 表
            while sy.len() < xs.len() {                           // 不足档位时用 X 末值补齐
                sy.push(*xs.last().unwrap_or(&400));              // 取 X 最后一个值，空表回退 400
            }                                                     // 补齐循环结束
            let mut xy = xy_y_saved.unwrap_or(&[]).to_vec();      // 克隆独立 Y 记忆表
            if xy.is_empty() {                                    // 调用方未提供时沿用旧快照的记忆表
                if let Some(prev) = self.dpi_stages_saved.get(&key) { // 查找旧快照
                    xy = prev.xy_y_saved.clone();                 // 继承记忆值
                }                                                 // 旧快照判断结束
            }                                                     // 记忆表判断结束
            while xy.len() < xs.len() {                           // 用 0 补齐记忆表长度
                xy.push(0);                                       // 0 表示未记忆独立 Y
            }                                                     // 补齐循环结束
            self.dpi_stages_saved.insert(                         // 写入或覆盖快照
                key,                                              // 设备键
                DpiStagesSnapshot {                               // 构造新快照
                    stages_x: xs.to_vec(),                        // X 档位表副本
                    stages_y: sy,                                 // 规范化后的 Y 表
                    active: active.min(xs.len() - 1),             // 夹紧生效档下标，防止越界
                    xy_y_saved: xy,                               // 独立 Y 记忆表
                },                                                // 快照构造结束
            );                                                    // 插入结束
        } else if let Some(x) = xs.first().copied() {             // 单档模式：只更新当前生效档
            let y = ys.first().copied().unwrap_or(x);             // 无 Y 值时回退到 X
            if let Some(snap) = self.dpi_stages_saved.get_mut(&key) { // 查找旧多档快照
                let idx = snap.active.min(snap.stages_x.len().saturating_sub(1)); // 夹紧旧快照中的生效下标
                if idx < snap.stages_x.len() {                    // 下标合法
                    snap.stages_x[idx] = x;                       // 只覆盖当前生效档的 X
                    if idx < snap.stages_y.len() {                // Y 表长度足够
                        snap.stages_y[idx] = y;                   // 只覆盖当前生效档的 Y
                    }                                             // Y 表判断结束
                    if let Some(xy) = xy_y_saved {                // 提供了独立 Y 记忆表
                        while snap.xy_y_saved.len() <= idx {      // 补齐到 idx
                            snap.xy_y_saved.push(0);              // 填充 0
                        }                                         // 补齐结束
                        if let Some(&saved_y) = xy.get(idx) {     // 取对应档位的记忆 Y
                            snap.xy_y_saved[idx] = saved_y;       // 更新记忆值
                        }                                         // 取值判断结束
                    }                                             // 记忆表判断结束
                }                                                 // 下标校验结束
            }                                                     // 旧快照判断结束
        }                                                         // 单档分支结束
    }                                                             // note_dpi_write 结束

    /// Override the config filename before load/save, e.g. so a simulated // 在 load/save 前覆盖配置文件名
    /// instance does not overwrite the real device's persisted preferences. // 例如避免模拟实例覆盖真机配置
    pub fn set_config_file_name(name: &str) {                     // 仅首次调用生效（OnceLock）
        let _ = CONFIG_FILE.set(name.to_string());                // 忽略重复设置错误
    }                                                             // set_config_file_name 结束

    pub fn path() -> PathBuf {                                    // 返回配置文件完整路径（注意是文件而非目录）
        let base = std::env::var_os("APPDATA")                    // 读取 %APPDATA% 环境变量
            .map(PathBuf::from)                                   // 转为 PathBuf
            .unwrap_or_else(|| PathBuf::from("."));               // 缺失时回退当前目录
        let file = CONFIG_FILE.get().map(String::as_str).unwrap_or("config.json"); // 取被覆盖的文件名或默认 config.json
        base.join("WinRazer").join(file)                          // 拼接 %APPDATA%\WinRazer\<file>
    }                                                             // path 结束

    pub fn load_or_default() -> Self {                            // 读取配置，失败或解析错误时回退默认
        let path = Self::path();                                  // 取得文件路径
        match std::fs::read_to_string(&path) {                    // 尝试读取文本
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| { // 解析 JSON
                log::warn!("Config parse failed ({}), using defaults", e); // 记录解析失败详情
                Self::default()                                   // 回退默认配置，避免崩溃
            }),                                                   // 解析结束
            Err(_) => Self::default(),                            // 文件不存在或读失败时使用默认
        }                                                         // match 结束
    }                                                             // load_or_default 结束

    pub fn save(&self) -> std::io::Result<()> {                   // 将配置以格式化 JSON 写回磁盘
        let path = Self::path();                                  // 取得目标路径
        if let Some(parent) = path.parent() {                     // 取父目录（%APPDATA%\WinRazer）
            std::fs::create_dir_all(parent)?;                     // 递归确保目录存在
        }                                                         // 目录确保结束
        let text = serde_json::to_string_pretty(self)             // 生成缩进美观的 JSON 文本
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?; // 序列化错误转为 IO 错误
        std::fs::write(path, text)                                // 写入文件（覆盖式）
    }                                                             // save 结束

    pub fn profile_for(&self, device_key: &str) -> Profile {      // 查询指定设备当前激活的档案
        let name = self.active_profile.get(device_key).map(String::as_str).unwrap_or("Default"); // 取档案名
        self.profiles                                             // 在档案表中查找
            .values()                                             // 遍历所有档案值
            .find(|p| p.name == name)                             // 按名称匹配
            .cloned()                                             // 克隆返回
            .unwrap_or_else(|| self.profiles.get("default").cloned().unwrap_or_default()) // 找不到时回退默认档案
    }                                                             // profile_for 结束
}                                                                 // impl Config 结束

#[cfg(test)]                                                      // 仅在测试编译时启用
mod tests {                                                       // 配置层单元测试
    use super::*;                                                 // 导入上层定义

    #[test]                                                       // 测试：默认配置 JSON 往返
    fn default_config_roundtrip() {                               // 验证序列化后关键字段不丢失
        let c = Config::default();                                // 构造默认配置
        let json = serde_json::to_string(&c).unwrap();            // 序列化
        let back: Config = serde_json::from_str(&json).unwrap();  // 反序列化
        assert_eq!(back.smart_polling.idle_hz, 125);              // 空闲率保持 125 Hz
        assert_eq!(back.smart_polling.games.len(), 3);            // 预置 3 条规则
        assert!(back.smart_polling.enabled);                      // 默认启用
    }                                                             // 用例结束

    #[test]                                                       // 测试：游戏规则从 JSON 解析
    fn game_rule_parse() {                                        // 验证缺省 label 字段可省略
        let r: GameRule = serde_json::from_str(                   // 解析含 process 与 polling_hz 的 JSON
            r#"{"process":"eldenring.exe","polling_hz":1000}"#,   // JSON 字面量（label 缺省）
        ).unwrap();                                               // 解包
        assert_eq!(r.process, "eldenring.exe");                   // 断言进程名
        assert_eq!(r.polling_hz, 1000);                           // 断言目标轮询率
    }                                                             // 用例结束
}                                                                 // 测试模块结束
