// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Shared DTOs for the WinRazer local HTTP API.                    // WinRazer 本地 HTTP API 的共享数据传输对象
// This crate depends only on serde so it compiles both on the native server // 仅依赖 serde，因此可同时编译到原生服务端
// target and on wasm32 for the Leptos UI.                         // 与 WASM 前端目标

use serde::{Deserialize, Serialize};                              // 引入序列化派生宏

/// Live snapshot of the connected device and smart-polling engine. // 已连接设备与智能轮询引擎的实时快照
#[derive(Clone, Debug, Default, Serialize, Deserialize)]           // 派生克隆、调试、默认值与 JSON 序列化
#[serde(default)]                                                 // 前端缺字段时自动取默认值，增强向前兼容
pub struct DeviceStatus {  // GET /api/status：DeviceStatus
    pub connected: bool,                                          // 是否成功打开真机 HID 设备
    pub simulated: bool,                                          // 当前是否为模拟设备
    pub product_name: String,                                     // 设备显示名
    pub product_id: u16,                                          // USB 产品 ID
    pub firmware: String,                                         // 固件版本字符串
    pub serial: Option<String>,                                   // HID 序列号，用于隔离配置与图片缓存
    pub battery_percent: u32,                                     // 电量百分比 0..100
    /// True when the mouse reports charging (HID 0x07/0x84).     // 充电状态来自 HID 0x07/0x84
    #[serde(default)]                                             // 旧响应缺字段时默认 false
    pub charging: bool,                                           // 是否正在充电
    pub polling_hz: u32,                                          // 当前轮询率 Hz
    pub dpi_stages: Vec<u32>,                                     // X 轴 DPI 档位表
    /// Y-axis DPI stages. Empty when the device reports no separate Y values. // Y 轴档位表，空表示无独立 Y
    pub dpi_y_stages: Vec<u32>,                                   // Y 轴各档 DPI
    pub active_dpi_stage: usize,                                  // 当前生效档位下标（0-based）
    pub brightness: u32,                                          // 亮度百分比
    /// False for devices with no physical LEDs (e.g. DeathAdder V3 Pro). // 无物理 LED 的型号为 false
    /// The UI hides all lighting controls when this is false.    // 前端据此隐藏灯效控件
    pub has_lighting: bool,                                       // 灯效能力标记
    pub uses_rate2: bool,                                         // 是否使用新版 rate2 轮询命令
    /// Human-readable smart polling state, e.g. "Idle (125 Hz)" or // 可读的智能轮询状态文本
    /// "Gaming: cs2.exe -> 1000 Hz".                                               // "游戏 cs2.exe -> 1000 Hz".
    pub smart_state: String,                                      // 展示用状态字符串
    pub smart_enabled: bool,                                      // 智能轮询总开关
    /// Server-authoritative "sensitivity levels" switch (false = single stage). // 服务端权威的灵敏度等级开关
    #[serde(default = "yes")]                                     // 缺省开启
    pub dpi_levels_enabled: bool,                                 // false 表示只写入 1 档
    /// Last known multi-stage X/Y table, used to restore per-stage X/Y // 最近已知的多档 X/Y 表
    /// independence when the levels switch is turned back ON.     // 等级重新打开时用于恢复各档独立设置
    #[serde(default)]                                             // 缺省 None
    pub saved_dpi_stages: Option<SavedDpiStagesDto>,              // 保存的 DPI 快照
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 保存的多档 DPI 快照 DTO
pub struct SavedDpiStagesDto {                                    // 与 Config::DpiStagesSnapshot 对应
    pub stages_x: Vec<u32>,                                       // 各档 X DPI
    pub stages_y: Vec<u32>,                                       // 各档 Y DPI
    pub active: usize,                                            // 生效档下标
    #[serde(default)]                                             // 缺省空表
    pub xy_y_saved: Vec<u32>,                                     // 各档记忆的独立 Y 值
}                                                                                   // 结构体定义结束

fn yes() -> bool { true }                                         // serde 默认值 true

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 设置灵敏度等级开关的请求
pub struct SetDpiLevelsRequest {  // POST /api/dpi/levels：设置灵敏度等级开关请求
    pub enabled: bool,                                            // true 启用多档，false 单档
}                                                                                   // 结构体定义结束

/// Response envelope so the UI can distinguish success from an error without // 统一响应包装，使前端不依赖 HTTP 状态码即可区分成败
/// relying on the HTTP status code alone.                                          // relying 在 HTTP 状态码 编号 alone.
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 泛型响应封装
pub struct ApiResult<T> {                                         // 成功时 data 有值，失败时 error 有值
    pub ok: bool,                                                 // 是否成功
    #[serde(skip_serializing_if = "Option::is_none")]             // None 时不输出该字段，减小体积
    pub data: Option<T>,                                          // 成功 payload
    #[serde(skip_serializing_if = "Option::is_none")]             // None 时不输出
    pub error: Option<String>,                                    // 错误信息
}                                                                                   // 结构体定义结束

impl<T> ApiResult<T> {                                            // 便捷构造方法
    pub fn ok(data: T) -> Self {                                  // 构造成功响应
        Self { ok: true, data: Some(data), error: None }          // 填充成功字段
    }                                                             // ok 结束
    pub fn err(msg: impl Into<String>) -> Self {                  // 构造失败响应
        Self { ok: false, data: None, error: Some(msg.into()) }   // 填充错误字段
    }                                                             // err 结束
}                                                                 // impl ApiResult 结束

/// A unit response for actions that return no data.               // 无返回数据的操作响应占位
#[derive(Clone, Debug, Default, Serialize, Deserialize)]           // 空结构体
pub struct Empty {}                                               // 序列化为 {}

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 设置轮询率请求
pub struct SetPollingRequest {  // POST /api/polling：设置轮询率请求
    pub hz: u32,                                                  // 目标轮询率 Hz
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 写入 DPI 档位请求
pub struct SetDpiRequest {  // POST /api/dpi：设置 DPI 请求
    pub stages: Vec<u32>,                                         // X 轴各档 DPI
    /// Optional independent Y-axis stages. Empty means mirror X. // 可选 Y 轴独立档位，空表示镜像 X
    #[serde(default)]                                             // 缺省空表
    pub stages_y: Vec<u32>,                                       // Y 轴档位表
    /// Remembered independent Y values per stage (0 = none), so turning a    // 记忆的每档独立 Y 值（0 表示无）
    /// stage's X/Y switch OFF then ON restores the previous Y instead of X.  // 关闭再打开 X/Y 开关时恢复原 Y
    #[serde(default)]                                             // 缺省空表
    pub xy_y_saved: Vec<u32>,                                     // 独立 Y 记忆表
    pub active: usize,                                            // 生效档下标
    /// When set, persist the "sensitivity levels" switch atomically with this // 可选：与本次 DPI 写入原子地持久化等级开关
    /// DPI write so the preference and hardware state cannot race.            // 避免偏好与硬件状态竞态
    #[serde(default)]                                             // 缺省 None（不改动开关）
    pub levels_enabled: Option<bool>,                             // 可选的等级开关值
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 设置灯效请求
pub struct SetLightingRequest {  // POST /api/lighting：设置灯效请求
    pub effect: String,                                           // 效果名（off/static/breathing/spectrum/wave）
    /// Hex color, e.g. "ff0000" or "#ff0000".                    // 十六进制颜色，可带 #
    pub color: String,                                            // 颜色字符串
    pub brightness: u32,                                          // 亮度百分比
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 设置亮度请求
pub struct SetBrightnessRequest {  // POST /api/brightness：设置亮度请求
    pub percent: u32,                                             // 目标亮度百分比 0..100
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 单条游戏规则 DTO
pub struct GameRuleDto {                                          // 与 config::GameRule 对应
    pub process: String,                                          // 进程名或通配符模式
    pub label: Option<String>,                                    // 可选显示名
    pub polling_hz: u32,                                          // 命中后的目标轮询率
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 智能轮询完整配置 DTO
pub struct SmartPollingDto {  // GET /api/smart-poll：智能轮询配置
    pub enabled: bool,                                            // 总开关
    pub idle_hz: u32,                                             // 空闲轮询率
    pub scan_interval_ms: u64,                                    // 扫描周期毫秒
    pub enter_debounce: u8,                                       // 进入防抖次数
    pub leave_debounce: u8,                                       // 离开防抖次数
    pub foreground_only: bool,                                    // 是否仅前台命中
    pub games: Vec<GameRuleDto>,                                  // 游戏规则列表
}                                                                                   // 结构体定义结束

/// Only the tuning fields shown in the "Smart Polling Config" dialog. // 仅包含配置弹窗中的调优字段
/// Saving this dialog must never touch the game rules or the master switch. // 保存弹窗不得影响游戏规则与总开关
#[derive(Clone, Debug, Serialize, Deserialize)]                   // POST /api/smart-poll/config  // 代码说明注释
pub struct SmartPollTuningDto {                                   // 调优参数 DTO
    pub scan_interval_ms: u64,                                    // 扫描周期毫秒
    pub enter_debounce: u8,                                       // 进入防抖次数
    pub leave_debounce: u8,                                       // 离开防抖次数
    pub foreground_only: bool,                                    // 仅前台命中开关
}                                                                                   // 结构体定义结束

/// Game rules are committed immediately when added or removed.    // 游戏规则在添加/删除时即时提交
#[derive(Clone, Debug, Serialize, Deserialize)]                   // PUT /api/smart-poll/games  // 代码说明注释
pub struct GameRulesDto {                                         // 完整规则列表
    pub games: Vec<GameRuleDto>,                                  // 覆盖式规则表
}                                                                                   // 结构体定义结束

/// Master switch for smart polling, independent of the config dialog. // 智能轮询总开关，独立于配置弹窗
#[derive(Clone, Debug, Serialize, Deserialize)]                   // PUT /api/smart-poll/enabled  // PUT /api/smart-poll/启用
pub struct SmartPollEnabledDto {                                  // 开关 DTO
    pub enabled: bool,                                            // true 启用
}                                                                                   // 结构体定义结束

fn default_low_battery_alert() -> u8 { 20 }                       // 低电量提醒默认 20%

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 全局设置 DTO
pub struct SettingsDto {  // GET/PUT /api/settings：综合设置
    pub theme: String,                                            // 主题名称
    pub start_with_windows: bool,                                 // 是否开机启动
    pub start_in_background: bool,                                // 是否后台仅托盘运行
    pub play_sounds_on_connect: bool,                             // 连接提示音
    #[serde(default = "default_low_battery_alert")]               // 旧前端缺字段时默认 20%
    pub low_battery_alert_percent: u8,                            // 低电量提醒阈值百分比（0=关闭）
    pub smart_polling: SmartPollingDto,                           // 智能轮询配置段
}                                                                                   // 结构体定义结束

/// Scoped startup preference: launch with Windows in background tray-only mode. // 开机启动专用开关 DTO
#[derive(Clone, Debug, Serialize, Deserialize)]                   // PUT /api/settings/startup  // PUT /api/settings/开机启动
pub struct StartupSettingsDto {                                   // 仅控制开机启动注册表项
    pub enabled: bool,                                            // true 注册 HKCU Run，false 删除
}                                                                                   // 结构体定义结束

/// A profile summary shown in the UI profile picker.              // 前端档案选择器展示的档案摘要
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 档案 DTO
pub struct ProfileDto {                                           // 单个配置档案
    pub name: String,                                             // 档案名
    pub polling_hz: u32,                                          // 轮询率
    pub dpi_stages: Vec<u32>,                                     // DPI 档位表
    pub active_dpi_stage: usize,                                  // 生效档下标
    pub effect: String,                                           // 灯效名
    pub color: String,                                            // 十六进制颜色
    pub brightness: u32,                                          // 亮度百分比
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 套用指定档案请求
pub struct ApplyProfileRequest {  // POST /api/profiles/apply：应用配置档案请求
    pub name: String,                                             // 目标档案名
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 设置休眠时间请求
pub struct IdleRequest {  // POST /api/idle：空闲状态通知请求
    pub seconds: u16,                                             // 休眠秒数
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 设置低电量阈值请求
pub struct LowBatteryRequest {  // POST /api/low-battery：低电量通知请求
    pub percent: u8,                                              // 阈值百分比
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 设置设备模式请求
pub struct DeviceModeRequest {  // POST /api/device-mode：设备模式切换请求
    pub mode: u8,                                                 // 目标模式（3=驱动模式）
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 设备模式响应
pub struct DeviceModeDto {  // GET /api/device-mode：设备模式状态
    pub value: u16,                                               // 当前模式值
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Default, Serialize, Deserialize)]           // 通用单数值响应
pub struct NumericValue {                                         // 用于亮度/休眠等查询
    pub value: u32,                                               // 数值
}                                                                                   // 结构体定义结束

/// One entry in the local executable browser used by the game-rule editor. // 游戏规则编辑器使用的本地可执行文件浏览条目
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 目录/文件条目
pub struct GameFileEntry {                                        // 可用于前端文件选择列表
    pub name: String,                                             // 显示名称
    pub path: String,                                             // 完整路径
    pub is_dir: bool,                                             // true 表示目录
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 浏览目录响应
pub struct GameBrowseDto {  // GET /api/games/browse：游戏文件浏览结果
    pub path: String,                                             // 当前目录
    pub parent: Option<String>,                                   // 上级目录（根为 None）
    pub entries: Vec<GameFileEntry>,                              // 当前目录条目
    pub roots: Vec<GameFileEntry>,                                // 盘符/库根目录列表
}                                                                                   // 结构体定义结束

#[derive(Clone, Debug, Serialize, Deserialize)]                   // 检查可执行文件请求
pub struct InspectGameRequest {  // POST /api/games/inspect：检查游戏可执行文件请求
    pub path: String,                                             // 本地 exe 路径
}                                                                                   // 结构体定义结束

/// Executable chosen through the browser's native file dialog and uploaded to // 通过原生文件对话框选择的 exe，上传至本地服务
/// the local server for name/icon extraction.                     // 由后端提取显示名与图标
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 上传请求
pub struct InspectUploadRequest {  // POST /api/games/inspect-upload：上传游戏文件识别请求
    pub name: String,                                             // 文件名
    pub data: String,                                             // Base64 编码的文件内容
}                                                                                   // 结构体定义结束

/// Name / process id / PNG data-URL icon extracted from a chosen executable. // 从 exe 提取的名称、进程名与 PNG 图标
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 解析结果 DTO
pub struct GameInfoDto {                                          // 返回给游戏规则编辑器
    pub name: String,                                             // 游戏显示名（来自版本资源）
    pub process: String,                                          // 进程主名（不含 .exe）
    pub icon: String,                                             // PNG data URL 图标
}                                                                                   // 结构体定义结束

/// One physical mouse button and the action it is bound to.       // 单个物理按键及其绑定动作
/// `id` is a stable key (left, right, scroll_click, scroll_up, scroll_down, // id 为稳定键名
/// button4, button5, dpi). `action` is a code understood by the UI catalog, // action 为 UI 动作目录中的编码
/// e.g. "default", "disabled", "dpi_cycle_up", "key:ctrl+c", "media:vol_up". // 示例：默认/禁用/DPI循环/快捷键/媒体键
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 按键绑定 DTO
pub struct ButtonBindingDto {                                     // 单键映射
    pub id: String,                                               // 物理按键 ID
    pub action: String,                                           // 动作编码
}                                                                                   // 结构体定义结束

/// Custom button layout: a standard profile plus a Hypershift layer and the // 自定义按键布局：标准层 + Hypershift 层 + 指示灯模式
/// receiver LED indicator mode (connection / battery / charging).                  // receiver LED 灯 indicator 模式 (connection / 电量 / 充电).
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 按键配置 DTO
pub struct ButtonConfigDto {                                      // 完整按键层配置
    pub standard: Vec<ButtonBindingDto>,                          // 标准层绑定列表
    pub hypershift: Vec<ButtonBindingDto>,                        // Hypershift 层绑定列表
    pub led_indicator: String,                                    // 接收器 LED 指示模式
}                                                                                   // 结构体定义结束

/// Summary of the Synapse-style per-device configuration cache.   // 雷云风格按设备缓存的状态摘要
#[derive(Clone, Debug, Default, Serialize, Deserialize)]           // GET /api/store/status  // 获取 /api/store/状态码
pub struct StoreStatusDto {                                       // 与 device_store::StoreStatus 对应
    pub device_key: String,                                       // 当前设备缓存键
    pub path: String,                                             // 缓存文件绝对路径
    pub schema_version: u32,                                      // schema 版本
    pub active_profile: String,                                   // 激活档案名
    pub profile_count: usize,                                     // 档案数
    pub revision: u64,                                            // 索引修订号
    pub updated_at: u64,                                          // 更新时间戳
    pub devices: usize,                                           // 已知设备缓存数
    pub runtime_revision: u64,                                    // 运行时广播修订号
}                                                                                   // 结构体定义结束

/// Metadata about the official product image downloaded for the identified mouse. // 已识别鼠标的官方产品图片元数据
#[derive(Clone, Debug, Serialize, Deserialize)]                   // GET /api/mouse-image  // 获取 /api/mouse-image
pub struct MouseImageMetaDto {                                    // 图片缓存信息
    pub model: String,                                            // 型号名称
    pub url: String,                                              // 本地服务提供的图片 URL
    pub cached: bool,                                             // 是否来自本地缓存
    pub query: String,                                            // 用于匹配官方资源的查询串
    #[serde(default)]                                             // 缺省空串
    pub source: String,                                           // 图片来源标识
}                                                                                   // 结构体定义结束

/// One button hotspot/callout row from the Synapse 4 device plugin. // 来自雷云 4 设备插件的单个按键热点/标注行
/// Coordinates are in the plugin's 310x340 canvas space.          // 坐标位于插件 310x340 画布坐标系
#[derive(Clone, Debug, Serialize, Deserialize)]                   // 按键热点项
pub struct ButtonLayoutItemDto {                                  // 用于绘制自定义按键页连线
    pub id: String,                                               // 按键 ID
    pub key: String,                                              // 插件内的键名
    pub label: String,                                            // 显示标签
    pub side: String,                                             // 所在侧（left/right）
    pub row: usize,                                               // 行号
    pub x: f64,                                                   // 画布 X 坐标
    pub y: f64,                                                   // 画布 Y 坐标
    pub enabled: bool,                                            // 是否可用
}                                                                                   // 结构体定义结束

/// Complete Synapse 4 button-diagram layout resolved for the connected mouse. // 为当前鼠标解析出的完整雷云 4 按键图布局
#[derive(Clone, Debug, Serialize, Deserialize)]                   // GET /api/button-layout  // 获取 /api/button-layout
pub struct ButtonLayoutDto {                                      // 画线几何参数 + 热点列表
    pub cvs_w: f64,                                               // 画布宽
    pub cvs_h: f64,                                               // 画布高
    pub dot_radius: f64,                                          // 热点圆点半径
    pub circle_radius: f64,                                       // 端点圆圈半径
    pub x_left: f64,                                              // 左侧连线基准 X
    pub x_right: f64,                                             // 右侧连线基准 X
    pub y_start: f64,                                             // 连线起始 Y
    pub line_length: f64,                                         // 连线长度
    pub dot_gap: f64,                                             // 圆点间距
    pub dot_color: String,                                        // 普通圆点颜色
    pub active_color: String,                                     // 激活态颜色
    pub hyper_color: String,                                      // Hypershift 态颜色
    pub buttons: Vec<ButtonLayoutItemDto>,                        // 热点项列表
    pub source: String,                                           // 数据来源（官方插件/内置回退）
    pub product_id: u32,                                          // 对应的产品 ID
    /// Official Synapse 4 `prd-3x` top-down product render used by the Custom // 自定义按键页使用的雷云 4 官方俯视产品图
    /// Keys view (300x340 display size, aligned with the hotspot canvas).          // 按键 view (300x340 display 大小 对齐 带 热点 画布).
    #[serde(default)]                                             // 缺省空串
    pub button_image_url: String,                                 // 本地服务提供的图片 URL
}                                                                                   // 结构体定义结束
