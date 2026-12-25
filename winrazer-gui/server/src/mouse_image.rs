// SPDX-License-Identifier: GPL-2.0-or-later                                        // 开源许可证标识 GPL-2.0-or-later
// Resolve and download the official device image for the identified mouse.         // 解析 并 下载 官方 设备 图片 为 已识别 鼠标
//                                                                                  // 代码说明注释
// Razer Synapse 4 does not use the storefront product render for its Custom /      // Razer 雷云 4 执行 不 使用 商城 产品 渲染图 为 其 Custom /
// Dashboard view. Instead it resolves a Synapse productId + editionId from the     // 仪表盘 view. 改为 它 解析 雷云 productId + editionId 从
// detected hardware, reads the product plugin manifest from                        // 检测到的 硬件 读取 产品 插件 清单 从
//   https://apps.razer.com/synapse/products/{productId}/ui/manifest.json           // 代码说明注释
// and loads the transparent top-down dashboard image provided by that plugin:      // 并 加载 透明 俯视 仪表盘 图片 provided 通过 该 插件
//   .../ui/{productId}_{editionId}/PluginImages/{productId}_{editionId}_{layoutId}_dashboard3x.png  // 代码说明注释
// (with a 1x/3x .png srcSet, or .avif on newer builds). Those images share a       // (带 1x/3x .PNG srcSet 或 .avif 在 较新 构造). 那些 图片 共享
// fixed 750x420 canvas and a transparent background, so cropping to the alpha      // 固定 750x420 画布 并 透明 背景 因此 裁剪 到 Alpha 通道
// subject keeps the button hotspots aligned across models.                         // 主体 保持 按钮 热点 对齐 跨 型号
//                                                                                  // 代码说明注释
// The USB HID product name is not reliable for special editions: this machine's    // USB HID 产品 名称 是 不 可靠 为 特别 限定版 此 状态机的
// 0x00C1 mouse reports "Razer DeathAdder V3 Pro" while Synapse identifies its      // 0x00C1 鼠标 上报 "Razer DeathAdder V3 Pro" 同时 雷云 识别 其
// actual serial number as productId 192 / editionId 129 (Viper V3 Pro Gengar       // actual 序列号 编号 作为 productId 192 / editionId 129 (Viper V3 Pro Gengar
// Edition). Therefore the highest-priority lookup uses the HID serial number to    // 限定版). 因此 highest-priority 查找 使用 HID 序列号 编号 到
// read the productId/editionId/layoutId that Synapse has already synced locally,   // 读取 productId/editionId/layoutId 该 雷云 具有 已 同步的 locally
// then downloads that exact edition's dashboard image. Model-name matching         // 再 下载 该 精确 限定版的 仪表盘 图片 Model-name 匹配
// (using the productId -> model table from Synapse's capability manifest) and      // (使用 productId -> 型号 表 从 雷云的 能力 清单) 并
// the Phoenix storefront catalog remain as fallbacks.                              // Phoenix 商城 目录 保留 作为 回退方案
// Results are cached under %LOCALAPPDATA%\WinRazer\mouse-images; offline runs      // Results 是 已缓存 在…下 %LOCALAPPDATA%\WinRazer\mouse-images 离线 执行
// reuse the cached file and the UI falls back to its bundled mouse.png.            // 复用 已缓存 文件 并 UI falls 回 到 其 内置 mouse.png.

use serde::{Deserialize, Serialize};                                                // 引入 serde::{Deserialize, Serialize}
use std::io::Cursor;                                                                // 引入 std::io::Cursor
use std::os::windows::process::CommandExt;                                          // 引入 Windows 进程创建标志扩展（CREATE_NO_WINDOW）
use std::path::{Path, PathBuf};                                                     // 引入 std::path::{Path, PathBuf}
use std::process::Command;                                                          // 引入 std::process::Command

const CREATE_NO_WINDOW: u32 = 0x0800_0000;                                          // Win32 CREATE_NO_WINDOW：子进程不创建控制台窗口

const API_BASE: &str = "https://api-p1.phoenix.razer.com/rest/v2/razerUs/products";  // 常量 API_BASE = "https://api-p1.phoenix.razer.com/rest/v2/ra
const SYNAPSE_BASE: &str = "https://apps.razer.com/synapse/products";               // 常量 SYNAPSE_BASE = "https://apps.razer.com/synapse/products"

/// Synapse 4 productId -> device name table (MOUSE category), taken from the       // 雷云 4 productId -> 设备 名称 表 (鼠标 分类), taken 从
/// client's device capability manifest. Synapse's productId is a Razer internal    // 客户端的 设备 能力 清单 雷云的 productId 是 Razer 内部
/// device-type ID and is NOT the same as the USB HID PID (e.g. a 0x00C1            // 设备类型 ID 并 是 不 相同 作为 USB HID PID (e.g. 0x00C1
/// DeathAdder V3 Pro maps to productId 182 / 194).                                 // DeathAdder V3 Pro maps 到 productId 182 / 194).
const SYNAPSE_MICE: &[(u32, &str)] = &[                                             // 常量表 SYNAPSE_MICE：按条目列出映射关系
    (70, "Razer Mamba Tournament Edition"),                                         // 雷云 productId 70 对应型号 Razer Mamba Tournament Edition
    (80, "Razer Naga Hex V2"),                                                      // 雷云 productId 80 对应型号 Razer Naga Hex V2
    (83, "Razer Naga Chroma"),                                                      // 雷云 productId 83 对应型号 Razer Naga Chroma
    (89, "Razer Lancehead"),                                                        // 雷云 productId 89 对应型号 Razer Lancehead
    (92, "Razer DeathAdder Elite"),                                                 // 雷云 productId 92 对应型号 Razer DeathAdder Elite
    (96, "Razer Lancehead Tournament Edition"),                                     // 雷云 productId 96 对应型号 Razer Lancehead Tournament Edition
    (98, "Razer Atheris BLE"),                                                      // 雷云 productId 98 对应型号 Razer Atheris BLE
    (99, "Razer Jugan"),                                                            // 雷云 productId 99 对应型号 Razer Jugan
    (100, "Razer Basilisk"),                                                        // 雷云 productId 100 对应型号 Razer Basilisk
    (101, "Razer Piper Low Cost"),                                                  // 雷云 productId 101 对应型号 Razer Piper Low Cost
    (103, "Razer Naga Trinity"),                                                    // 雷云 productId 103 对应型号 Razer Naga Trinity
    (106, "Razer DVA Abyssus Elite"),                                               // 雷云 productId 106 对应型号 Razer DVA Abyssus Elite
    (107, "Razer Abyssus Elite"),                                                   // 雷云 productId 107 对应型号 Razer Abyssus Elite
    (108, "Razer Chloe Refresh"),                                                   // 雷云 productId 108 对应型号 Razer Chloe Refresh
    (110, "Razer DA6400"),                                                          // 雷云 productId 110 对应型号 Razer DA6400
    (112, "Razer Lancehead V2 Dock"),                                               // 雷云 productId 112 对应型号 Razer Lancehead V2 Dock
    (113, "Razer DA6400 White"),                                                    // 雷云 productId 113 对应型号 Razer DA6400 White
    (115, "Razer Mamba Wireless"),                                                  // 雷云 productId 115 对应型号 Razer Mamba Wireless
    (116, "Razer Abyssus Lite"),                                                    // 雷云 productId 116 对应型号 Razer Abyssus Lite
    (117, "Razer Turret Mouse Xbox One Edition"),                                   // 雷云 productId 117 对应型号 Razer Turret Mouse Xbox One Edition
    (120, "Razer Lancehead Esports"),                                               // 雷云 productId 120 对应型号 Razer Lancehead Esports
    (122, "Razer AvaT1 Mouse"),                                                     // 雷云 productId 122 对应型号 Razer AvaT1 Mouse
    (124, "Razer Lily Wireless Wired"),                                             // 雷云 productId 124 对应型号 Razer Lily Wireless Wired
    (128, "Razer Pro Click"),                                                       // 雷云 productId 128 对应型号 Razer Pro Click
    (131, "Razer Alice 2.4G"),                                                      // 雷云 productId 131 对应型号 Razer Alice 2.4G
    (132, "Razer Lily Refresh"),                                                    // 雷云 productId 132 对应型号 Razer Lily Refresh
    (133, "Razer Piper Refresh T2"),                                                // 雷云 productId 133 对应型号 Razer Piper Refresh T2
    (134, "Razer Basilisk Ultimate"),                                               // 雷云 productId 134 对应型号 Razer Basilisk Ultimate
    (138, "Razer Daisy T3"),                                                        // 雷云 productId 138 对应型号 Razer Daisy T3
    (140, "Razer Lily Mini"),                                                       // 雷云 productId 140 对应型号 Razer Lily Mini
    (141, "Razer Naga LH"),                                                         // 雷云 productId 141 对应型号 Razer Naga LH
    (143, "Razer AriaT1 Wired"),                                                    // 雷云 productId 143 对应型号 Razer AriaT1 Wired
    (145, "Razer Avalon8K"),                                                        // 雷云 productId 145 对应型号 Razer Avalon8K
    (147, "Razer Naga Classic Edition"),                                            // 雷云 productId 147 对应型号 Razer Naga Classic Edition
    (148, "Razer Orochi V2"),                                                       // 雷云 productId 148 对应型号 Razer Orochi V2
    (150, "Razer Aria T3"),                                                         // 雷云 productId 150 对应型号 Razer Aria T3
    (152, "Razer Mara"),                                                            // 雷云 productId 152 对应型号 Razer Mara
    (153, "Razer Basilisk V3"),                                                     // 雷云 productId 153 对应型号 Razer Basilisk V3
    (154, "Razer Pro Click Mini"),                                                  // 雷云 productId 154 对应型号 Razer Pro Click Mini
    (156, "Razer Deathadder V2 X Hyperspeed"),                                      // 雷云 productId 156 对应型号 Razer Deathadder V2 X Hyperspeed
    (158, "Razer Viper Mini Signature edition"),                                    // 雷云 productId 158 对应型号 Razer Viper Mini Signature edition
    (161, "Razer Lily Lite"),                                                       // 雷云 productId 161 对应型号 Razer Lily Lite
    (163, "Razer Cobra"),                                                           // 雷云 productId 163 对应型号 Razer Cobra
    (165, "Razer Ava T1 Refresh"),                                                  // 雷云 productId 165 对应型号 Razer Ava T1 Refresh
    (167, "Razer Naga V2 Pro"),                                                     // 雷云 productId 167 对应型号 Razer Naga V2 Pro
    (170, "RAZER BASILISK V3 PRO"),                                                 // 雷云 productId 170 对应型号 RAZER BASILISK V3 PRO
    (175, "Razer Cobra Pro"),                                                       // 雷云 productId 175 对应型号 Razer Cobra Pro
    (178, "Razer Deathadder V3"),                                                   // 雷云 productId 178 对应型号 Razer Deathadder V3
    (180, "Razer Naga V2 Hyperspeed"),                                              // 雷云 productId 180 对应型号 Razer Naga V2 Hyperspeed
    (182, "Razer Deathadder V3 Pro"),                                               // 雷云 productId 182 对应型号 Razer Deathadder V3 Pro
    (184, "Razer Viper V3 Hyperspeed"),                                             // 雷云 productId 184 对应型号 Razer Viper V3 Hyperspeed
    (185, "Razer Basilisk V3 X Hyperspeed"),                                        // 雷云 productId 185 对应型号 Razer Basilisk V3 X Hyperspeed
    (190, "litat1 refresh"),                                                        // 雷云 productId 190 对应型号 litat1 refresh
    (192, "Razer Viper V3 Pro"),                                                    // 雷云 productId 192 对应型号 Razer Viper V3 Pro
    (194, "Razer Deathadder V3 Pro"),                                               // 雷云 productId 194 对应型号 Razer Deathadder V3 Pro
    (196, "Razer Basilisk V3 X Hyperspeed Razer Deathadder V3 Hyperspeed"),         // 雷云 productId 196 对应型号 Razer Basilisk V3 X Hyperspeed Razer Deathadder V3 Hyperspeed
    (199, "Razer Pro Click V2 Vertical Edition"),                                   // 雷云 productId 199 对应型号 Razer Pro Click V2 Vertical Edition
    (203, "Razer Basilisk V3 35K"),                                                 // 雷云 productId 203 对应型号 Razer Basilisk V3 35K
    (204, "Razer Basilisk V3 Pro 35K"),                                             // 雷云 productId 204 对应型号 Razer Basilisk V3 Pro 35K
    (208, "Razer Pro Click V2"),                                                    // 雷云 productId 208 对应型号 Razer Pro Click V2
    (211, "Razer Basilisk Mobile"),                                                 // 雷云 productId 211 对应型号 Razer Basilisk Mobile
    (214, "Razer Basilisk V3 Pro 35K"),                                             // 雷云 productId 214 对应型号 Razer Basilisk V3 Pro 35K
    (218, "Razer Cobra HyperSpeed"),                                                // 雷云 productId 218 对应型号 Razer Cobra HyperSpeed
    (221, "Razer Boomslang 20th Anniversary Edition"),                              // 雷云 productId 221 对应型号 Razer Boomslang 20th Anniversary Edition
    (222, "Razer Viper V3 Pro SE"),                                                 // 雷云 productId 222 对应型号 Razer Viper V3 Pro SE
    (224, "Razer Orochi V2"),                                                       // 雷云 productId 224 对应型号 Razer Orochi V2
    (229, "Razer Viper V4 Pro"),                                                    // 雷云 productId 229 对应型号 Razer Viper V4 Pro
];                                                                                  // 数组/列表结束

#[derive(Deserialize)]                                                              // 自动派生 Deserialize
struct SynapseManifest {                                                            // 结构体 SynapseManifest：SynapseManifest
    #[serde(rename = "deviceName")]                                                 // JSON 字段重命名为 deviceName
    device_name: Option<String>,                                                    // 函数参数 device_name：设备名称
    #[serde(default)]                                                               // 字段缺省时取默认值
    product_translations: serde_json::Map<String, serde_json::Value>,               // 语句：product_translations: serde_json::Map<String, serde_js
    #[serde(default, rename = "editionId")]                                         // 字段缺省取默认值，JSON 名为 editionId
    edition_ids: Vec<u32>,                                                          // 函数参数 edition_ids：版本ids
}                                                                                   // 当前代码块结束

/// Exact device identity Synapse resolved for a connected serial number.           // 精确 设备 身份 雷云 已解析 为 已连接 序列号 编号
/// `edition_id` distinguishes colorways and limited editions (e.g. 129 =           // `edition_id` distinguishes 配色 并 限定 限定版 (e.g. 129 =
/// Pokémon Gengar Edition), which HID's product string never exposes.              // Pokémon Gengar 限定版), 该 HID的 产品 字符串 从不 暴露
#[derive(Clone, Debug)]                                                             // 自动派生 Clone、Debug
pub struct DeviceIdentity {                                                         // 公开结构体 DeviceIdentity：DeviceIdentity
    pub product_id: u32,                                                            // 公开字段 product_id：产品标识
    pub edition_id: u32,                                                            // 公开字段 edition_id：版本标识
    pub layout_id: u32,                                                             // 公开字段 layout_id：布局标识
    pub edition_name: Option<String>,                                               // 公开字段 edition_name：版本名称
    pub device_name: Option<String>,                                                // 公开字段 device_name：设备名称
}                                                                                   // 当前代码块结束

#[derive(Clone, Debug)]                                                             // 自动派生 Clone、Debug
pub struct MouseImageResult {                                                       // 公开结构体 MouseImageResult：MouseImageResult
    pub bytes: Vec<u8>,                                                             // 公开字段 bytes：字节序列
    pub mime: String,                                                               // 公开字段 mime：MIME 类型
    pub model: String,                                                              // 公开字段 model：型号
    pub url: String,                                                                // 公开字段 url：网址
    pub cached: bool,                                                               // 公开字段 cached：cached
    pub query: String,                                                              // 公开字段 query：查询词
    pub source: &'static str,                                                       // 公开字段 source：来源
}                                                                                   // 当前代码块结束

#[derive(Deserialize)]                                                              // 自动派生 Deserialize
struct SearchResponse {                                                             // 结构体 SearchResponse：SearchResponse
    products: Vec<SearchProduct>,                                                   // 函数参数 products：products
}                                                                                   // 当前代码块结束

#[derive(Deserialize)]                                                              // 自动派生 Deserialize
struct SearchProduct {                                                              // 结构体 SearchProduct：SearchProduct
    code: String,                                                                   // 函数参数 code：代码/编号
    name: String,                                                                   // 函数参数 name：名称
    url: String,                                                                    // 函数参数 url：网址
}                                                                                   // 当前代码块结束

#[derive(Deserialize)]                                                              // 自动派生 Deserialize
struct ProductDetail {                                                              // 结构体 ProductDetail：ProductDetail
    name: Option<String>,                                                           // 函数参数 name：名称
    #[serde(default)]                                                               // 字段缺省时取默认值
    images: Vec<ProductImage>,                                                      // 函数参数 images：images
    #[serde(default)]                                                               // 字段缺省时取默认值
    variant_options: Vec<VariantOption>,                                            // 函数参数 variant_options：variant选项
}                                                                                   // 当前代码块结束

#[derive(Deserialize)]                                                              // 自动派生 Deserialize
#[serde(rename_all = "camelCase")]                                                  // 按 camelCase 命名规则映射 JSON 字段
struct VariantOption {                                                              // 结构体 VariantOption：VariantOption
    #[serde(default)]                                                               // 字段缺省时取默认值
    images: Vec<ProductImage>,                                                      // 函数参数 images：images
}                                                                                   // 当前代码块结束

#[derive(Deserialize)]                                                              // 自动派生 Deserialize
#[serde(rename_all = "camelCase")]                                                  // 按 camelCase 命名规则映射 JSON 字段
struct ProductImage {                                                               // 结构体 ProductImage：ProductImage
    image_type: Option<String>,                                                     // 函数参数 image_type：图片type
    format: Option<String>,                                                         // 函数参数 format：format
    url: String,                                                                    // 函数参数 url：网址
}                                                                                   // 当前代码块结束

/// Normalize the HID product name into a catalog search term.                      // 归一化 HID 产品 名称 到 目录 搜索 词
pub(crate) fn canonical_query(_pid: u16, product_name: &str) -> String {            // 公开函数 canonical_query：canonical查询词
    // PID 现已在 devices::registry() 中唯一映射，运行时优先使用硬件自报的 iProduct
    // 产品字符串，因此不再需要按 PID 手工覆盖型号名
    let mut s = product_name.replace("[SIMULATED]", "");                            // 去掉模拟模式标记
    // Drop any parenthetical suffix (wired / wireless / dongle / edition).          // 丢弃括号中的连接形态或版本后缀
    if let Some(pos) = s.find(|c| c == '(' || c == '（' || c == '·') {              // 定位第一个左括号或限定版分隔符
        s.truncate(pos);                                                            // s 截断到 pos 长度
    }                                                                               // 当前代码块结束
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ");             // 声明 s（String）：用 " " 拼接
    if s.is_empty() {                                                               // 若 s.is_empty() 成立
        "Razer Mouse".to_string()                                                   // 字符串字面量条目
    } else {                                                                        // 否则执行备选分支
        s                                                                           // 语句：s
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

/// Known base product codes used as a fallback when catalog search returns         // 已知 基础 产品 编号 用于 作为 回退方案 当…时 目录 搜索 返回
/// nothing useful (e.g. the storefront temporarily hides a model).                 // 无 有效 (e.g. 商城 临时 隐藏 型号).
fn curated_product_code(pid: u16, query: &str) -> Option<&'static str> {            // 私有函数 curated_product_code：curated产品代码/编号
    let q = query.to_ascii_lowercase();                                             // 声明 q（q）：转为小写
    match pid {                                                                     // 按 pid 分支匹配
        0x00C1 if q.contains("deathadder") => Some("DeathAdder-V3-Pro-Base"),       // 匹配 0x00C1 且 q.contains("deathadder") 时回退到产品编号 DeathAdder-V3-Pro-Base
        0x00DA | 0x00DB if q.contains("cobra") => Some("Cobra-HyperSpeed-Base"),    // 匹配 0x00DA 且 q.contains("cobra") 时回退到产品编号 Cobra-HyperSpeed-Base
        0x00A3 if q.contains("cobra") => Some("Cobra-Base"),                        // 匹配 0x00A3 且 q.contains("cobra") 时回退到产品编号 Cobra-Base
        0x00AF if q.contains("cobra") => Some("Cobra-Pro-Base"),                    // 匹配 0x00AF 且 q.contains("cobra") 时回退到产品编号 Cobra-Pro-Base
        0x00AF if q.contains("basilisk") => Some("Basilisk-V3-Pro-Base"),           // 匹配 0x00AF 且 q.contains("basilisk") 时回退到产品编号 Basilisk-V3-Pro-Base
        0x00A0 => Some("Basilisk-V3-Base"),                                         // 匹配 PID 0x00A0 时回退到产品编号 Basilisk-V3-Base
        0x00B6 => Some("Viper-V3-Pro-Base"),                                        // 匹配 PID 0x00B6 时回退到产品编号 Viper-V3-Pro-Base
        0x00F5 => Some("Viper-V4-Pro-Base"),                                        // 匹配 PID 0x00F5 时回退到产品编号 Viper-V4-Pro-Base
        0x00FA => Some("DeathAdder-V4-Pro-Base"),                                   // 匹配 PID 0x00FA 时回退到产品编号 DeathAdder-V4-Pro-Base
        0x00A9 => Some("Naga-V2-Pro-Base"),                                         // 匹配 PID 0x00A9 时回退到产品编号 Naga-V2-Pro-Base
        0x00B0 => Some("Cobra-Pro-Base"),                                           // 匹配 PID 0x00B0 时回退到产品编号 Cobra-Pro-Base
        _ => None,                                                                  // 分支 _ 返回 None,
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

fn cache_dir() -> PathBuf {                                                         // 私有函数 cache_dir：缓存目录
    std::env::var_os("LOCALAPPDATA")                                                // 读取系统环境变量
        .map(|p| PathBuf::from(p).join("WinRazer").join("mouse-images"))            // map：逐项映射转换
        .unwrap_or_else(|| std::env::temp_dir().join("winrazer-mouse-images"))      // unwrap_or_else：失败时按闭包计算兜底值
}                                                                                   // 当前代码块结束

fn cache_key(pid: u16, query: &str) -> String {                                     // 私有函数 cache_key：缓存键
    let mut hash: u64 = 0xcbf29ce484222325;                                         // 声明可变 hash（u64）：0xcbf29ce484222325
    for b in query.to_ascii_lowercase().bytes() {                                   // 遍历 query.to_ascii_lowercase().bytes()，逐项记为 b
        hash ^= b as u64;                                                           // 语句：hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);                                    // 将 调用 wrapping_mul（wrappingmul） 赋给 hash
    }                                                                               // 当前代码块结束
    format!("v2_{:04x}_{:016x}", pid, hash)                                         // 格式化生成字符串
}                                                                                   // 当前代码块结束

fn ext_for_mime(mime: &str) -> &'static str {                                       // 私有函数 ext_for_mime：扩展名forMIME 类型
    match mime {                                                                    // 按 mime 分支匹配
        "image/png" => "png",                                                       // 字符串字面量条目
        "image/webp" => "webp",                                                     // 字符串字面量条目
        "image/jpeg" => "jpg",                                                      // 字符串字面量条目
        _ => "bin",                                                                 // 分支 _ 返回 "bin",
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

fn detect_mime(bytes: &[u8]) -> &'static str {                                      // 私有函数 detect_mime：detectMIME 类型
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {                                    // 若 bytes.starts_with(b"\x89PNG\r\n\x1a\n") 成立
        "image/png"                                                                 // 字符串字面量条目
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {     // 否则若 bytes.starts_with(b"RIFF") && bytes.get(8..12) == So 成立
        "image/webp"                                                                // 字符串字面量条目
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {                              // 否则若 bytes.starts_with(&[0xff, 0xd8, 0xff]) 成立
        "image/jpeg"                                                                // 字符串字面量条目
    } else {                                                                        // 否则执行备选分支
        "application/octet-stream"                                                  // 字符串字面量条目
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

/// Run curl.exe with a short timeout. Windows 11 ships curl.exe with Schannel      // 运行 curl.exe 带 简短 超时 Windows 11 自带 curl.exe 带 Schannel
/// TLS and system-proxy support, so no extra TLS dependency is needed.             // TLS 加密 并 system-proxy 支持 因此 无 额外 TLS 加密 依赖 是 需要
pub(crate) fn curl_bytes(url: &str) -> Result<Vec<u8>, String> {                    // 公开函数 curl_bytes：curl字节序列
    let tmp = std::env::temp_dir().join(format!(                                    // 声明 tmp（临时文件）：调用 std::env::temp_dir（std::env::temp目录）
        "winrazer-dl-{}-{}.bin",                                                    // 字符串字面量条目
        std::process::id(),                                                         // 调用 std::process::id（std::process::id）
        std::time::SystemTime::now()                                                // 调用 std::time::SystemTime::now（std::time::SystemTime::now）
            .duration_since(std::time::UNIX_EPOCH)                                  // 链式调用 duration_since
            .map(|d| d.as_nanos())                                                  // map：逐项映射转换
            .unwrap_or(0)                                                           // unwrap_or：失败时退回 0
    ));                                                                             // 参数/表达式列表结束
    let out = Command::new("curl.exe")                                              // 声明 out（输出）：调用 Command::new（Command::new）
        .args([                                                                     // 调用 .args（参数列表）
            "-fsSL",                                                                // 字符串字面量条目
            "--connect-timeout",                                                    // 字符串字面量条目
            "8",                                                                    // 字符串字面量条目
            "--max-time",                                                           // 字符串字面量条目
            "25",                                                                   // 字符串字面量条目
            "-o",                                                                   // 字符串字面量条目
        ])                                                                          // 数组/列表结束
        .arg(&tmp)                                                                  // 链式调用 arg
        .arg(url)                                                                   // 链式调用 arg
        .creation_flags(CREATE_NO_WINDOW)                                           // 禁止弹出黑色命令行窗口（GUI 后台下载时静默运行）
        .output()                                                                   // output：执行命令并捕获输出
        .map_err(|e| format!("无法启动网络下载: {e}"))?;                                    // map_err：映射错误并补充上下文
    let bytes = std::fs::read(&tmp).unwrap_or_default();                            // 声明 bytes（字节序列）：失败时取类型默认值
    let _ = std::fs::remove_file(&tmp);                                             // 声明 _（_）：删除文件
    if !out.status.success() {                                                      // 若 !out.status.success() 成立
        return Err(format!("下载失败 (HTTP/curl {})", out.status));                     // 提前返回错误：format!("下载失败 (HTTP/curl {})", out.status)
    }                                                                               // 当前代码块结束
    if bytes.len() < 256 {                                                          // 若 bytes.len() < 256 成立
        return Err("下载内容过小".to_string());                                           // 提前返回错误："下载内容过小".to_string()
    }                                                                               // 当前代码块结束
    Ok(bytes)                                                                       // 返回成功结果
}                                                                                   // 当前代码块结束

fn percent_decode(s: &str) -> String {                                              // 私有函数 percent_decode：percentdecode
    let b = s.as_bytes();                                                           // 声明 b（b）：借用为字节切片
    let mut out = Vec::with_capacity(b.len());                                      // 声明可变变量 out（输出）：调用 Vec::with_capacity（Vec::withcapacity）
    let mut i = 0;                                                                  // 声明可变变量 i（i）：0
    while i < b.len() {                                                             // 当 i < b.len() 时循环
        if b[i] == b'%' && i + 2 < b.len() {                                        // 若 b[i] == b'%' && i + 2 < b.len() 成立
            if let Ok(hex) = std::str::from_utf8(&b[i + 1..i + 3]) {                // 若 std::str::from_utf8(&b[i + 1..i + 3]) 成功，取出 hex
                if let Ok(v) = u8::from_str_radix(hex, 16) {                        // 若 u8::from_str_radix(hex, 16) 成功，取出 v
                    out.push(v);                                                    // out 追加 v 到末尾
                    i += 3;                                                         // i 累加 3
                    continue;                                                       // 跳过本次循环剩余语句
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
        out.push(b[i]);                                                             // out 追加 b[i] 到末尾
        i += 1;                                                                     // i 累加 1
    }                                                                               // 当前代码块结束
    String::from_utf8_lossy(&out).into_owned()                                      // 调用 String::from_utf8_lossy（String::fromutf8lossy）
}                                                                                   // 当前代码块结束

/// Phoenix wraps the original CDN URL as                                           // Phoenix wraps 原始 CDN 网址 作为
/// https://assets3.razerzone.com/<sig>/500x500/https%3A%2F%2F...png .              // 代码说明注释
/// Unwrap it to get the original transparent PNG.                                  // Unwrap 它 到 获取 原始 透明 PNG
fn unwrap_image_url(url: &str) -> String {                                          // 私有函数 unwrap_image_url：unwrap图片网址
    if let Some((_, tail)) = url.rsplit_once('/') {                                 // 模式匹配 Some((_, tail))
        if tail.contains("%3A%2F%2F") || tail.starts_with("https") {                // 若 tail.contains("%3A%2F%2F") || tail.starts_with("https" 成立
            let decoded = percent_decode(tail);                                     // 声明 decoded（decoded）：调用 percent_decode（percentdecode）
            if decoded.starts_with("http://") || decoded.starts_with("https://") {  // 若 decoded.starts_with("http://") || decoded.starts_with( 成立
                return decoded;                                                     // 提前返回：decoded
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    url.to_string()                                                                 // url 转为 String
}                                                                                   // 当前代码块结束

fn strip_tags(s: &str) -> String {                                                  // 私有函数 strip_tags：striptags
    let mut out = String::with_capacity(s.len());                                   // 声明可变变量 out（输出）：调用 String::with_capacity（String::withcapacity）
    let mut skip = false;                                                           // 声明可变变量 skip（skip）：false
    for c in s.chars() {                                                            // 遍历 s.chars()，逐项记为 c
        match c {                                                                   // 按 c 分支匹配
            '<' => skip = true,                                                     // 语句：'<' => skip = true,
            '>' => skip = false,                                                    // 语句：'>' => skip = false,
            _ if !skip => out.push(c),                                              // 调用 _ if !skip => out.push（push）
            _ => {}                                                                 // 分支 _ 返回 {}
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    out                                                                             // 语句：out
}                                                                                   // 当前代码块结束

fn tokens(s: &str) -> Vec<String> {                                                 // 私有函数 tokens：tokens
    s.to_ascii_lowercase()                                                          // s 转为小写
        .chars()                                                                    // chars：逐字符迭代
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })                   // map：逐项映射转换
        .collect::<String>()                                                        // 调用 .collect::<String>（collect::<String>）
        .split_whitespace()                                                         // split_whitespace：按空白切分
        .map(str::to_string)                                                        // map：逐项映射转换
        .collect()                                                                  // collect：收集为集合
}                                                                                   // 当前代码块结束

fn score_product(query: &str, name: &str, url: &str, code: &str) -> i32 {           // 私有函数 score_product：评分产品
    if !url.starts_with("/gaming-mice/") {                                          // 若 !url.starts_with("/gaming-mice/") 成立
        return -1000;                                                               // 提前返回：-1000
    }                                                                               // 当前代码块结束
    let name_l = name.to_ascii_lowercase();                                         // 声明 name_l（名称l）：转为小写
    if code.starts_with("RZHB-")                                                    // 若 code.starts_with("RZHB-") 成立
        || name_l.contains("bundle")                                                // 调用 || name_l.contains（contains）
        || name_l.contains("dock")                                                  // 调用 || name_l.contains（contains）
        || name_l.contains("accessory")                                             // 调用 || name_l.contains（contains）
    {                                                                               // 语句：{
        return -1000;                                                               // 提前返回：-1000
    }                                                                               // 当前代码块结束
    let q = tokens(query);                                                          // 声明 q（q）：调用 tokens（tokens）
    let n = tokens(name);                                                           // 声明 n（n）：调用 tokens（tokens）
    let mut score = 0;                                                              // 声明可变变量 score（评分）：0
    for t in &q {                                                                   // 遍历 &q，逐项记为 t
        if t == "razer" {                                                           // 若 t == "razer" 成立
            continue;                                                               // 跳过本次循环剩余语句
        }                                                                           // 当前代码块结束
        if n.iter().any(|x| x == t) {                                               // 若 n.iter().any(|x| x == t) 成立
            score += 10;                                                            // score 累加 10
        } else if n.iter().any(|x| x.starts_with(t)) {                              // 否则若 n.iter().any(|x| x.starts_with(t)) 成立
            score += 4;                                                             // score 累加 4
        } else {                                                                    // 否则执行备选分支
            score -= 3;                                                             // score 递减 3
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    // Penalize significant tokens in the product name that are absent from the     // 扣分 重要 词元 在 产品 名称 该 是 缺失 从
    // identified model, so "Basilisk V3" does not match "Basilisk V3 Pro 35K"      // 已识别 型号 因此 "Basilisk V3" 执行 不 匹配 "Basilisk V3 Pro 35K"
    // and "Cobra HyperSpeed" does not match a special edition.                     // 并 "Cobra HyperSpeed" 执行 不 匹配 特别 限定版
    let neutral = ["razer", "black", "white", "classic", "base", "smooth", "touch",  // 声明 neutral（neutral）：["razer", "black", "white", "classic", "base", "smoot...
                   "edition", "hz", "8000", "1000", "4000", "us", "r3u1", "r3wl", "mouse"];  // 字符串字面量条目
    for t in &n {                                                                   // 遍历 &n，逐项记为 t
        if neutral.contains(&t.as_str()) || q.contains(t) {                         // 若 neutral.contains(&t.as_str()) || q.contains(t) 成立
            continue;                                                               // 跳过本次循环剩余语句
        }                                                                           // 当前代码块结束
        if t.contains("edition") || matches!(t.as_str(), "se" | "xbox" | "faker" | "phantom") {  // 若 t.contains("edition") || matches!(t.as_str(), "se" | " 成立
            return -1000;                                                           // 提前返回：-1000
        }                                                                           // 当前代码块结束
        score -= 4;                                                                 // score 递减 4
    }                                                                               // 当前代码块结束
    // Prefer standard black / classic base variants (mouse-only renders are        // 优先 标准 黑色 / classic 基础 变体 (纯鼠标 渲染图 是
    // more common there).                                                          // 更多 常见 其中).
    if name_l.contains("black") || name_l.contains("classic") {                     // 若 name_l.contains("black") || name_l.contains("classic") 成立
        score += 2;                                                                 // score 累加 2
    }                                                                               // 当前代码块结束
    score                                                                           // 语句：score
}                                                                                   // 当前代码块结束

fn pick_image(detail: &ProductDetail) -> Option<String> {                           // 私有函数 pick_image：pick图片
    let mut best: Option<(i32, String)> = None;                                     // 声明可变 best（Option<(i32, String)>）：None
    let all_images = detail.images.iter().chain(                                    // 声明 all_images（allimages）：调用 iter（iter）
        detail                                                                      // 语句：detail
            .variant_options                                                        // 语句：.variant_options
            .iter()                                                                 // iter：创建借用迭代器
            .flat_map(|v| v.images.iter()),                                         // flat_map：展平嵌套迭代器
    );                                                                              // 参数/表达式列表结束
    for img in all_images {                                                         // 遍历 all_images，逐项记为 img
        let fmt = img.format.as_deref().unwrap_or("");                              // 声明 fmt（fmt）：失败时退回 ""
        let rank = match (img.image_type.as_deref().unwrap_or(""), fmt) {           // 声明 rank（rank）：调用 match（match）
            ("PRIMARY", "product") => 4,                                            // 调用 （）
            ("PRIMARY", "zoomMobile") => 3,                                         // 调用 （）
            ("PRIMARY", "thumbnail") => 2,                                          // 调用 （）
            ("PRIMARY", _) => 1,                                                    // 调用 （）
            _ => 0,                                                                 // 分支 _ 返回 0,
        };                                                                          // 当前代码块结束
        if rank == 0 {                                                              // 若 rank == 0 成立
            continue;                                                               // 跳过本次循环剩余语句
        }                                                                           // 当前代码块结束
        let candidate = unwrap_image_url(&img.url);                                 // 声明 candidate（candidate）：调用 unwrap_image_url（unwrap图片网址）
        let bonus = if candidate.contains("phoenix.razer.com") { 1 } else { 0 };    // 声明 bonus（bonus）：调用 contains（contains）
        let total = rank * 10 + bonus;                                              // 声明 total（total）：rank * 10 + bonus
        if best.as_ref().map(|(s, _)| total > *s).unwrap_or(true) {                 // 若 best.as_ref().map(|(s, _)| total > *s).unwrap_or(true) 成立
            best = Some((total, candidate));                                        // 将 调用 Some（Some） 赋给 best
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    best.map(|(_, u)| u)                                                            // best 逐项映射转换
}                                                                                   // 当前代码块结束

/// Crop a transparent PNG down to its dominant non-transparent subject.            // 裁剪 透明 PNG 向下 到 其 主要 非透明 主体
/// Product renders sometimes include a cable and dongle beside the mouse;          // 产品 渲染图 sometimes include cable 并 dongle beside 鼠标
/// selecting the contiguous column/row band with the largest alpha mass keeps      // selecting 连续 列/行 带 带 最大 Alpha 通道 总量 保持
/// the mouse itself and drops the accessories.                                     // 鼠标 自身 并 丢弃 配件
fn crop_png_alpha(bytes: &[u8]) -> Option<Vec<u8>> {                                // 私有函数 crop_png_alpha：裁剪pngalpha
    use png::{ColorType, Decoder, Encoder};                                         // 引入 png::{ColorType, Decoder, Encoder}

    let decoder = Decoder::new(Cursor::new(bytes));                                 // 声明 decoder（decoder）：调用 Decoder::new（Decoder::new）
    let mut reader = decoder.read_info().ok()?;                                     // 声明可变变量 reader（reader）：调用 read_info（读取信息）
    let mut raw = vec![0u8; reader.output_buffer_size()];                           // 声明可变变量 raw（原始）：调用 output_buffer_size（输出buffer尺寸）
    let info = reader.next_frame(&mut raw).ok()?;                                   // 声明 info（信息）：调用 next_frame（nextframe）
    let (w, h) = (info.width as usize, info.height as usize);                       // 调用 let（let）
    if w < 64 || h < 64 || info.bit_depth != png::BitDepth::Eight {                 // 若 w < 64 || h < 64 || info.bit_depth != png::BitDepth::E 成立
        return None;                                                                // 提前返回 None 表示无结果
    }                                                                               // 当前代码块结束
    let bpp = match info.color_type {                                               // 声明 bpp（bpp）：match info.color_type {
        ColorType::Rgba => 4,                                                       // 语句：ColorType::Rgba => 4,
        ColorType::Rgb => 3,                                                        // 语句：ColorType::Rgb => 3,
        ColorType::GrayscaleAlpha => 2,                                             // 语句：ColorType::GrayscaleAlpha => 2,
        ColorType::Grayscale => 1,                                                  // 语句：ColorType::Grayscale => 1,
        _ => return None,                                                           // 分支 _ 返回 return None,
    };                                                                              // 当前代码块结束
    let stride = w * bpp;                                                           // 声明 stride（stride）：w * bpp
    if raw.len() < stride * h {                                                     // 若 raw.len() < stride * h 成立
        return None;                                                                // 提前返回 None 表示无结果
    }                                                                               // 当前代码块结束

    // Normalize to RGBA8 (handles PNG row filters via the png crate).              // 归一化 到 RGBA8 (处理 PNG 行 过滤 via PNG 库).
    let mut rgba = vec![0u8; w * h * 4];                                            // 声明可变变量 rgba（rgba）：vec![0u8; w * h * 4]
    for y in 0..h {                                                                 // 遍历 0..h，逐项记为 y
        for x in 0..w {                                                             // 遍历 0..w，逐项记为 x
            let src = y * stride + x * bpp;                                         // 声明 src（来源）：y * stride + x * bpp
            let dst = (y * w + x) * 4;                                              // 声明 dst（目标）：调用 （）
            match bpp {                                                             // 按 bpp 分支匹配
                4 => rgba[dst..dst + 4].copy_from_slice(&raw[src..src + 4]),        // 分支 4 返回 调用 copy_from_slice（copyfromslice）
                3 => {                                                              // 分支 3 返回 {
                    rgba[dst..dst + 3].copy_from_slice(&raw[src..src + 3]);         // 调用 rgba[dst..dst + 3].copy_from_slice（copyfromslice）
                    rgba[dst + 3] = 255;                                            // 语句：rgba[dst + 3] = 255;
                }                                                                   // 当前代码块结束
                2 => {                                                              // 分支 2 返回 {
                    rgba[dst] = raw[src];                                           // 语句：rgba[dst] = raw[src];
                    rgba[dst + 1] = raw[src];                                       // 语句：rgba[dst + 1] = raw[src];
                    rgba[dst + 2] = raw[src];                                       // 语句：rgba[dst + 2] = raw[src];
                    rgba[dst + 3] = raw[src + 1];                                   // 语句：rgba[dst + 3] = raw[src + 1];
                }                                                                   // 当前代码块结束
                _ => {                                                              // 分支 _ 返回 {
                    let v = raw[src];                                               // 声明 v（v）：raw[src]
                    rgba[dst] = v;                                                  // 语句：rgba[dst] = v;
                    rgba[dst + 1] = v;                                              // 语句：rgba[dst + 1] = v;
                    rgba[dst + 2] = v;                                              // 语句：rgba[dst + 2] = v;
                    rgba[dst + 3] = 255;                                            // 语句：rgba[dst + 3] = 255;
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束

    let dominant_band = |counts: &[usize], min_count: usize| -> Option<(usize, usize)> {  // 声明 dominant_band（dominantband）：调用 |counts: &[usize], min_count: usize| -> Option<（|counts: &[usize], mincount: usize| -> Option<）
        let mut best: Option<(usize, usize, usize)> = None;                         // 声明可变 best（Option<(usize, usize, usize)>）：None
        let mut start: Option<usize> = None;                                        // 声明可变 start（Option<usize>）：None
        for (i, &c) in counts.iter().chain(std::iter::once(&0)).enumerate() {       // 遍历 counts.iter().chain(std::iter::once(&0)).enu，逐项记为 (i, &c)
            if c > min_count {                                                      // 若 c > min_count 成立
                if start.is_none() {                                                // 若 start.is_none() 成立
                    start = Some(i);                                                // 将 调用 Some（Some） 赋给 start
                }                                                                   // 当前代码块结束
            } else if let Some(s) = start.take() {                                  // 否则若 let Some(s) = start.take() 成立
                let mass: usize = counts[s..i.min(counts.len())].iter().sum();      // 声明 mass（usize）：调用 min（最小值）
                if best.as_ref().map(|(_, _, m)| mass > *m).unwrap_or(true) {       // 若 best.as_ref().map(|(_, _, m)| mass > *m).unwrap_or(tru 成立
                    best = Some((s, i, mass));                                      // 将 调用 Some（Some） 赋给 best
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
        best.map(|(s, e, _)| (s, e))                                                // best 逐项映射转换
    };                                                                              // 当前代码块结束

    let mut col_counts = vec![0usize; w];                                           // 声明可变变量 col_counts（colcounts）：vec![0usize; w]
    for y in 0..h {                                                                 // 遍历 0..h，逐项记为 y
        for x in 0..w {                                                             // 遍历 0..w，逐项记为 x
            if rgba[(y * w + x) * 4 + 3] >= 24 {                                    // 若 rgba[(y * w + x) * 4 + 3] >= 24 成立
                col_counts[x] += 1;                                                 // 语句：col_counts[x] += 1;
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    let (x0, x1) = dominant_band(&col_counts, (h as f32 * 0.02).max(2.0) as usize)?;  // 调用 let（let）
    let mut row_counts = vec![0usize; h];                                           // 声明可变变量 row_counts（行counts）：vec![0usize; h]
    for y in 0..h {                                                                 // 遍历 0..h，逐项记为 y
        for x in x0..x1 {                                                           // 遍历 x0..x1，逐项记为 x
            if rgba[(y * w + x) * 4 + 3] >= 24 {                                    // 若 rgba[(y * w + x) * 4 + 3] >= 24 成立
                row_counts[y] += 1;                                                 // 语句：row_counts[y] += 1;
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    let (y0, y1) = dominant_band(&row_counts, ((x1 - x0) as f32 * 0.02).max(2.0) as usize)?;  // 调用 let（let）
    let pad_x = ((x1 - x0) as f32 * 0.02) as usize;                                 // 声明 pad_x（padX 轴）：调用 （）
    let pad_y = ((y1 - y0) as f32 * 0.02) as usize;                                 // 声明 pad_y（padY 轴）：调用 （）
    let cx0 = x0.saturating_sub(pad_x);                                             // 声明 cx0（cx0）：饱和减法（不小于 0）
    let cy0 = y0.saturating_sub(pad_y);                                             // 声明 cy0（cy0）：饱和减法（不小于 0）
    let cx1 = (x1 + pad_x).min(w);                                                  // 声明 cx1（cx1）：取较小值
    let cy1 = (y1 + pad_y).min(h);                                                  // 声明 cy1（cy1）：取较小值
    let cw = cx1 - cx0;                                                             // 声明 cw（cw）：cx1 - cx0
    let ch = cy1 - cy0;                                                             // 声明 ch（ch）：cy1 - cy0
    if cw < 32 || ch < 32 || cw >= w && ch >= h {                                   // 若 cw < 32 || ch < 32 || cw >= w && ch >= h 成立
        return None;                                                                // 提前返回 None 表示无结果
    }                                                                               // 当前代码块结束

    let mut cropped = Vec::with_capacity(cw * ch * 4);                              // 声明可变变量 cropped（cropped）：调用 Vec::with_capacity（Vec::withcapacity）
    for y in cy0..cy1 {                                                             // 遍历 cy0..cy1，逐项记为 y
        let start = (y * w + cx0) * 4;                                              // 声明 start（start）：调用 （）
        cropped.extend_from_slice(&rgba[start..start + cw * 4]);                    // cropped 追加切片内容
    }                                                                               // 当前代码块结束
    let mut out = Vec::new();                                                       // 声明可变变量 out（输出）：调用 Vec::new（Vec::new）
    {                                                                               // 语句：{
        let mut enc = Encoder::new(&mut out, cw as u32, ch as u32);                 // 声明可变变量 enc（enc）：调用 Encoder::new（Encoder::new）
        enc.set_color(ColorType::Rgba);                                             // 调用 enc.set_color 处理结果
        let mut writer = enc.write_header().ok()?;                                  // 声明可变变量 writer（writer）：调用 write_header（写入header）
        writer.write_image_data(&cropped).ok()?;                                    // 调用 writer.write_image_data 处理结果
        writer.finish().ok()?;                                                      // 调用 writer.finish 处理结果
    }                                                                               // 当前代码块结束
    Some(out)                                                                       // 构造 Some 值
}                                                                                   // 当前代码块结束

#[derive(Deserialize, Serialize)]                                                   // 自动派生 Deserialize、Serialize
struct Meta {                                                                       // 结构体 Meta：元数据
    model: String,                                                                  // 函数参数 model：型号
    url: String,                                                                    // 函数参数 url：网址
    mime: String,                                                                   // 函数参数 mime：MIME 类型
    query: String,                                                                  // 函数参数 query：查询词
    #[serde(default)]                                                               // 字段缺省时取默认值
    source: String,                                                                 // 函数参数 source：来源
}                                                                                   // 当前代码块结束

fn load_cached(dir: &Path, key: &str) -> Option<MouseImageResult> {                 // 私有函数 load_cached：加载cached
    let meta_path = dir.join(format!("{key}.meta"));                                // 声明 meta_path（元数据路径）：调用 join（join）
    let meta_text = std::fs::read_to_string(&meta_path).ok()?;                      // 声明 meta_text（元数据文本）：读取文本文件
    let meta: Meta = serde_json::from_str(&meta_text).ok()?;                        // 声明 meta（Meta）：反序列化 JSON
    let img_path = dir.join(format!("{}.{}", key, ext_for_mime(&meta.mime)));       // 声明 img_path（图片路径）：调用 join（join）
    let bytes = std::fs::read(&img_path).ok()?;                                     // 声明 bytes（字节序列）：读取文件字节
    if bytes.len() < 256 {                                                          // 若 bytes.len() < 256 成立
        return None;                                                                // 提前返回 None 表示无结果
    }                                                                               // 当前代码块结束
    let source: &'static str = match meta.source.as_str() {                         // 声明 source（&'static str）：调用 as_str（as字符串）
        "雷云设备同步" => "雷云设备同步",                                                       // 字符串字面量条目
        "官网产品图" => "官网产品图",                                                         // 字符串字面量条目
        _ => "雷云官方图",                                                               // 分支 _ 返回 "雷云官方图",
    };                                                                              // 当前代码块结束
    Some(MouseImageResult {                                                         // 构造 Some 值
        bytes,                                                                      // 语句：bytes,
        mime: meta.mime,                                                            // 语句：mime: meta.mime,
        model: meta.model,                                                          // 语句：model: meta.model,
        url: meta.url,                                                              // 语句：url: meta.url,
        cached: true,                                                               // 语句：cached: true,
        query: meta.query,                                                          // 语句：query: meta.query,
        source,                                                                     // 语句：source,
    })                                                                              // 当前代码块结束
}                                                                                   // 当前代码块结束

fn save_cached(dir: &Path, key: &str, res: &MouseImageResult) {                     // 私有函数 save_cached：保存cached
    let _ = std::fs::create_dir_all(dir);                                           // 声明 _（_）：递归创建目录
    let ext = ext_for_mime(&res.mime);                                              // 声明 ext（扩展名）：调用 ext_for_mime（扩展名forMIME 类型）
    let img_path = dir.join(format!("{key}.{ext}"));                                // 声明 img_path（图片路径）：调用 join（join）
    let meta_path = dir.join(format!("{key}.meta"));                                // 声明 meta_path（元数据路径）：调用 join（join）
    if std::fs::write(&img_path, &res.bytes).is_ok() {                              // 若 std::fs::write(&img_path, &res.bytes).is_ok() 成立
        let meta = Meta {                                                           // 声明 meta（元数据）：Meta {
            model: res.model.clone(),                                               // 调用 model: res.model.clone（clone）
            url: res.url.clone(),                                                   // 调用 url: res.url.clone（clone）
            mime: res.mime.clone(),                                                 // 调用 mime: res.mime.clone（clone）
            query: res.query.clone(),                                               // 调用 query: res.query.clone（clone）
            source: res.source.to_string(),                                         // 调用 source: res.source.to_string（to字符串）
        };                                                                          // 当前代码块结束
        if let Ok(json) = serde_json::to_string(&meta) {                            // 若 serde_json::to_string(&meta) 成功，取出 json
            let _ = std::fs::write(&meta_path, json);                               // 声明 _（_）：写入文件
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

fn json_string_field(text: &str, field: &str) -> Option<String> {                   // 私有函数 json_string_field：JSON 数据字符串field
    let key = format!("\"{field}\":");                                              // 声明 key（键）：格式化生成字符串
    let start = text.find(&key)? + key.len();                                       // 声明 start（start）：取长度
    let rest = text[start..].trim_start();                                          // 声明 rest（rest）：去除开头空白
    if !rest.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut chars = rest[1..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),                                                // 调用 '"' => return Some（'"' => return Some）
            '\\' => {                                                               // 语句：'\\' => {
                if let Some(n) = chars.next() {                                     // 若 chars.next() 为 Some，取出 n
                    out.push(n);                                                    // out 追加 n 到末尾
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
            _ => out.push(c),                                                       // 分支 _ 返回 调用 push（push）
        }                                                                           // 当前代码块结束
        if out.len() > 256 {                                                        // 若 out.len() > 256 成立
            return None;                                                            // 提前返回 None 表示无结果
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    None                                                                            // 空值，表示不存在
}                                                                                   // 当前代码块结束

fn json_number_field(text: &str, field: &str) -> Option<u32> {                      // 私有函数 json_number_field：JSON 数据numberfield
    let key = format!("\"{field}\":");                                              // 声明 key（键）：格式化生成字符串
    let start = text.find(&key)? + key.len();                                       // 声明 start（start）：取长度
    let digits: String = text[start..]                                              // 声明 digits（String）：text[start..]
        .trim_start()                                                               // trim_start：去除开头空白
        .chars()                                                                    // chars：逐字符迭代
        .take_while(|c| c.is_ascii_digit())                                         // 链式调用 take_while
        .collect();                                                                 // collect：收集为集合
    if digits.is_empty() {                                                          // 若 digits.is_empty() 成立
        None                                                                        // 空值，表示不存在
    } else {                                                                        // 否则执行备选分支
        digits.parse().ok()                                                         // 调用 digits.parse 处理结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

/// Extract a localized name from `"editionName":{"zh-cn":"...","en":"..."}`.       // 提取 本地化 名称 从 `"editionName":{"zh-cn":"...","en":"..."}`.
fn json_localized_field(text: &str, field: &str) -> Option<String> {                // 私有函数 json_localized_field：JSON 数据localizedfield
    let key = format!("\"{field}\":{{");                                            // 声明 key（键）：格式化生成字符串
    let start = text.find(&key)? + key.len();                                       // 声明 start（start）：取长度
    let end = text[start..].find('}')? + start;                                     // 声明 end（end）：调用 find（查找）
    let obj = &text[start..end];                                                    // 声明 obj（obj）：&text[start..end]
    for lang in ["zh-cn", "en", "zh-tw", "ja"] {                                    // 遍历 ["zh-cn", "en", "zh-tw", "ja"]，逐项记为 lang
        if let Some(v) = json_string_field(obj, lang) {                             // 若 json_string_field(obj, lang) 为 Some，取出 v
            if !v.is_empty() {                                                      // 若 !v.is_empty() 成立
                return Some(v);                                                     // 提前返回 Some：v
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    None                                                                            // 空值，表示不存在
}                                                                                   // 当前代码块结束

/// Read the productId/editionId/layoutId Synapse 4 synced for this mouse's HID     // 读取 productId/editionId/layoutId 雷云 4 同步的 为 此 鼠标的 HID
/// serial number. Synapse writes these fields into its local logs whenever the     // 序列号 编号 雷云 写入 这些 字段 到 其 本地 日志 每当
/// device is connected (`background-manager.log`, `profiles.log`, etc.), so no     // 设备 是 已连接 (`background-manager.log`, `profiles.log`, etc.), 因此 无
/// Synapse API or account login is required.                                       // 雷云 API 或 账号 登录 是 需要
pub(crate) fn synapse_identity_from_logs(serial: &str) -> Option<DeviceIdentity> {  // 公开函数 synapse_identity_from_logs：synapseidentityfrom日志
    if serial.len() < 6 {                                                           // 若 serial.len() < 6 成立
        return None;                                                                // 提前返回 None 表示无结果
    }                                                                               // 当前代码块结束
    let local = std::env::var_os("LOCALAPPDATA")?;                                  // 声明 local（本地）：调用 std::env::var_os（std::env::varos）
    let logs = PathBuf::from(local)                                                 // 声明 logs（日志）：调用 PathBuf::from（PathBuf::from）
        .join("Razer")                                                              // join：用 "Razer" 拼接
        .join("RazerAppEngine")                                                     // join：用 "RazerAppEngine" 拼接
        .join("User Data")                                                          // join：用 "User Data" 拼接
        .join("Logs");                                                              // join：用 "Logs" 拼接
    let mut files: Vec<_> = std::fs::read_dir(&logs)                                // 声明可变 files（Vec<_>）：文件系统操作
        .ok()?                                                                      // ok：把 Result 转为 Option（丢弃错误）
        .flatten()                                                                  // 链式调用 flatten
        .filter_map(|e| {                                                           // 调用 .filter_map（过滤映射）
            let p = e.path();                                                       // 声明 p（p）：调用 path（路径）
            if p.extension()                                                        // 若 p.extension() 成立
                .and_then(|s| s.to_str())                                           // 链式调用 and_then
                .map(|s| !s.eq_ignore_ascii_case("log"))                            // map：逐项映射转换
                .unwrap_or(true)                                                    // unwrap_or：失败时退回 true
            {                                                                       // 语句：{
                return None;                                                        // 提前返回 None 表示无结果
            }                                                                       // 当前代码块结束
            let meta = e.metadata().ok()?;                                          // 声明 meta（元数据）：调用 metadata（metadata）
            if meta.len() > 64 * 1024 * 1024 {                                      // 若 meta.len() > 64 * 1024 * 1024 成立
                return None;                                                        // 提前返回 None 表示无结果
            }                                                                       // 当前代码块结束
            Some((meta.modified().ok()?, p))                                        // 构造 Some 值
        })                                                                          // 当前代码块结束
        .collect();                                                                 // collect：收集为集合
    files.sort_by(|a, b| b.0.cmp(&a.0));                                            // files 按自定义比较器排序

    for (_, path) in files.iter().take(40) {                                        // 遍历 files.iter().take(40)，逐项记为 (_, path)
        let Ok(bytes) = std::fs::read(path) else {                                  // 解构 std::fs::read(path) else { 的成功值到 bytes
            continue;                                                               // 跳过本次循环剩余语句
        };                                                                          // 当前代码块结束
        // Synapse frequently serializes JSON inside JSON strings (\"key\":val).    // 雷云 经常 序列化 JSON 内部 JSON 字符串 (\"键\":val).
        let text = String::from_utf8_lossy(&bytes).replace("\\\"", "\"");           // 声明 text（文本）：替换 "\\\"" 为 "\""
        let mut from = 0;                                                           // 声明可变变量 from（from）：0
        while let Some(rel) = text[from..].find(serial) {                           // 循环匹配 Some(rel)
            let pos = from + rel;                                                   // 声明 pos（位置）：from + rel
            let start = pos.saturating_sub(120);                                    // 声明 start（start）：饱和减法（不小于 0）
            let end = (pos + 1600).min(text.len());                                 // 声明 end（end）：调用 （）
            let win = &text[start..end];                                            // 声明 win（窗口）：&text[start..end]
            if let (Some(product_id), Some(edition_id)) = (                         // 模式匹配 (Some(product_id), Some(edition_id))
                json_number_field(win, "productId"),                                // 调用 json_number_field（JSON 数据numberfield）
                json_number_field(win, "editionId"),                                // 调用 json_number_field（JSON 数据numberfield）
            ) {                                                                     // 参数/表达式列表结束
                let layout_id = json_number_field(win, "layoutId").unwrap_or(0);    // 声明 layout_id（布局标识）：失败时退回 0
                if (1..=10_000).contains(&product_id)                               // 若 (1..=10_000).contains(&product_id) 成立
                    && edition_id <= 10_000                                         // 语句：&& edition_id <= 10_000
                    && layout_id <= 100                                             // 语句：&& layout_id <= 100
                {                                                                   // 语句：{
                    return Some(DeviceIdentity {                                    // 提前返回：调用 Some（Some）
                        product_id,                                                 // 语句：product_id,
                        edition_id,                                                 // 语句：edition_id,
                        layout_id,                                                  // 语句：layout_id,
                        edition_name: json_localized_field(win, "editionName")      // 调用 edition_name: json_localized_field（版本name: jsonlocalizedfield）
                            .or_else(|| json_string_field(win, "editionName")),     // 链式调用 or_else
                        device_name: json_localized_field(win, "name"),             // 调用 device_name: json_localized_field（设备name: jsonlocalizedfield）
                    });                                                             // 当前代码块结束
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
            from = pos + serial.len();                                              // 将 取长度 赋给 from
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    None                                                                            // 空值，表示不存在
}                                                                                   // 当前代码块结束

/// Find the Synapse 4 productId whose name best matches the identified mouse.      // Find 雷云 4 productId whose 名称 最佳 匹配 已识别 鼠标
pub(crate) fn synapse_route(query: &str) -> Option<(u32, String)> {                 // 公开函数 synapse_route：synapse路由
    SYNAPSE_MICE                                                                    // 语句：SYNAPSE_MICE
        .iter()                                                                     // iter：创建借用迭代器
        .map(|(id, name)| (*id, *name, score_product(query, name, "/gaming-mice/", "")))  // map：逐项映射转换
        .filter(|(_, _, score)| *score > 0)                                         // filter：按条件过滤
        .max_by_key(|(_, _, score)| *score)                                         // max_by_key：按键取最大项
        .map(|(id, name, _)| (id, name.to_string()))                                // map：逐项映射转换
}                                                                                   // 当前代码块结束

/// Resolve the localized special-edition name Synapse synced for this mouse.       // 解析雷云为本机鼠标同步的本地化限定版名称
/// USB iProduct only carries the base model (e.g. "Razer Viper V3 Pro"); the       // USB iProduct 通常只含基础型号（如 "Razer Viper V3 Pro"），
/// Gengar / Faker / Phantom edition lives in Synapse's productId + editionId.      // 耿鬼 / Faker / 幻影等联名版信息保存在雷云的 productId + editionId 中
/// Match the base model name to a Synapse 4 numeric productId (e.g. 192 for       // 将基础型号名匹配到雷云 4 的数字 productId（如 Viper V3 Pro 对应 192）
/// Viper V3 Pro). Shared by edition-name and edition-image recovery.               // 供限定版名称与限定版图片恢复共用
fn synapse_product_id_for(pid: u16, product_name: &str) -> Option<u32> {            // 按型号名查找雷云 productId
    let query = canonical_query(pid, product_name).to_ascii_lowercase();            // 归一化为目录搜索词
    SYNAPSE_MICE                                                                    // 在雷云 productId 型号表中查找
        .iter()                                                                     // 逐项遍历
        .map(|(id, name)| (*id, score_product(&query, name, "/gaming-mice/", "")))  // 计算型号匹配分
        .filter(|(_, score)| *score > 0)                                            // 只保留有效匹配
        .max_by_key(|(_, score)| *score)                                            // 取最高分
        .map(|(id, _)| id)                                                          // 返回 productId
}                                                                                   // synapse_product_id_for 结束

/// Find the most recently synced cache entry for a Synapse productId.              // 查找某个雷云 productId 最近一次同步的缓存条目
/// Returns (modification time, file stem, metadata); the stem encodes              // 返回（修改时间、文件名主干、元数据）；文件名主干包含
/// `v3_synapse_{product_id}_{edition_id}_{layout_id}`.                             // productId / editionId / layoutId
fn latest_synced_meta(product_id: u32) -> Option<(std::time::SystemTime, String, Meta)> { // 取最新同步元数据
    let prefix = format!("v3_synapse_{product_id}_");                               // 缓存文件名前缀
    let dir = cache_dir();                                                          // 图片缓存目录
    let mut best: Option<(std::time::SystemTime, String, Meta)> = None;             // 记录最近修改的同步条目
    for entry in std::fs::read_dir(&dir).ok()?.flatten() {                          // 遍历缓存目录
        let path = entry.path();                                                    // 当前条目路径
        if path.extension().and_then(|s| s.to_str()) != Some("meta") {              // 只处理 .meta 文件
            continue;                                                               // 跳过其他文件
        }                                                                           // 扩展名判断结束
        let Some(file) = path.file_name().and_then(|s| s.to_str()) else {           // 取出文件名
            continue;                                                               // 非 UTF-8 跳过
        };                                                                          // 文件名判断结束
        if !file.starts_with(&prefix) {                                             // 只匹配当前 productId 的雷云同步条目
            continue;                                                               // 跳过其他型号
        }                                                                           // 前缀判断结束
        let Ok(text) = std::fs::read_to_string(&path) else {                        // 读取元数据
            continue;                                                               // 读取失败跳过
        };                                                                          // 读取结束
        let Ok(meta) = serde_json::from_str::<Meta>(&text) else {                   // 反序列化元数据
            continue;                                                               // 格式错误跳过
        };                                                                          // 反序列化结束
        if meta.source != "雷云设备同步" || meta.model.is_empty() {                 // 只接受雷云同步且型号名非空的条目
            continue;                                                               // 跳过非同步条目
        }                                                                           // 来源判断结束
        let mtime = entry.metadata().and_then(|m| m.modified())                     // 取文件修改时间
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);                          // 失败时用最早时间
        if best.as_ref().map(|(t, _, _)| mtime > *t).unwrap_or(true) {              // 比当前候选更新则替换
            best = Some((mtime, file.trim_end_matches(".meta").to_string(), meta)); // 更新最佳候选
        }                                                                           // 比较结束
    }                                                                               // 遍历结束
    best                                                                            // 返回最新同步条目
}                                                                                   // latest_synced_meta 结束

/// Recover the exact Synapse productId/editionId/layoutId from previously synced  // 当雷云日志被清理时，从本机已缓存的雷云同步条目恢复精确的
/// cache entries, so a special edition (e.g. Gengar) keeps its official image.     // productId/editionId/layoutId，使联名版继续使用专属官方图
pub(crate) fn synced_identity_from_cache(pid: u16, product_name: &str) -> Option<DeviceIdentity> { // 从缓存恢复雷云身份
    let product_id = synapse_product_id_for(pid, product_name)?;                    // 先匹配雷云 productId
    let (_, stem, meta) = latest_synced_meta(product_id)?;                          // 读取最近同步的缓存条目
    let rest = stem.strip_prefix(&format!("v3_synapse_{product_id}_"))?;            // 去掉前缀，剩余 "{edition}_{layout}"
    let mut parts = rest.split('_');                                                // 按 '_' 拆分版本与布局 ID
    let edition_id = parts.next()?.parse().ok()?;                                   // 解析 editionId
    let layout_id = parts.next()?.parse().ok()?;                                    // 解析 layoutId
    Some(DeviceIdentity {                                                           // 构造雷云身份
        product_id,                                                                 // 雷云产品 ID
        edition_id,                                                                 // 雷云版本 ID
        layout_id,                                                                  // 雷云布局 ID
        edition_name: Some(meta.model.clone()),                                     // 本地化限定版名称
        device_name: None,                                                          // 缓存中不含设备原名
    })                                                                              // 返回身份
}                                                                                   // synced_identity_from_cache 结束

/// Resolve the localized special-edition name Synapse synced for this mouse.       // 解析雷云为本机鼠标同步的本地化限定版名称
/// USB iProduct only carries the base model (e.g. "Razer Viper V3 Pro"); the       // USB iProduct 通常只含基础型号（如 "Razer Viper V3 Pro"），
/// Gengar / Faker / Phantom edition lives in Synapse's productId + editionId.      // 耿鬼 / Faker / 幻影等联名版信息保存在雷云的 productId + editionId 中
pub(crate) fn synced_edition_name(                                                  // 查询雷云同步的限定版名称
    pid: u16,                                                                       // USB 产品 ID
    product_name: &str,                                                             // 基础型号名（硬件 iProduct 或 PID 表）
    serial: Option<&str>,                                                           // HID 序列号，用于精确匹配雷云日志
) -> Option<String> {                                                               // 找到限定版名时返回 Some
    // 1. 优先按序列号从雷云本地日志读取 editionName（最精确，支持多设备）              // 按序列号从雷云日志读取官方 editionName
    if let Some(name) = serial.and_then(synapse_identity_from_logs)                  // 查找该序列号对应的雷云身份
        .and_then(|id| id.edition_name)                                              // 取出本地化版本名称
        .filter(|s| !s.is_empty())                                                   // 丢弃空名称
    {                                                                               // 命中日志
        return Some(name);                                                          // 返回雷云日志中的版本名
    }                                                                               // 日志分支结束
    // 2. 回退：从该型号已缓存的雷云同步元数据恢复限定版名称                            // 日志缺失时从图片缓存恢复
    let product_id = synapse_product_id_for(pid, product_name)?;                    // 匹配雷云 productId
    latest_synced_meta(product_id).map(|(_, _, meta)| meta.model)                   // 返回最近同步的本地化名称
}                                                                                   // synced_edition_name 结束

/// Download the exact Synapse dashboard image for a serial-synced identity.        // 下载 精确 雷云 仪表盘 图片 为 serial-synced 身份
fn try_synapse_exact(id: &DeviceIdentity) -> Option<MouseImageResult> {             // 私有函数 try_synapse_exact：trysynapseexact
    let folder = format!("{}_{}", id.product_id, id.edition_id);                    // 声明 folder（目录）：格式化生成字符串
    let file = format!("{}_{}", folder, id.layout_id);                              // 声明 file（文件）：格式化生成字符串
    let mut candidates = Vec::new();                                                // 声明可变变量 candidates（candidates）：调用 Vec::new（Vec::new）
    for kind in ["ui", "mw"] {                                                      // 遍历 ["ui", "mw"]，逐项记为 kind
        for name in [                                                               // 遍历 [，逐项记为 name
            format!("{file}_dashboard3x.png"),                                      // 格式化生成字符串
            format!("{file}dashboard3x.png"),                                       // 格式化生成字符串
            format!("{file}_dashboard1x.png"),                                      // 格式化生成字符串
        ] {                                                                         // 数组/列表结束
            candidates.push(format!(                                                // 调用 candidates.push（push）
                "{SYNAPSE_BASE}/{}/{kind}/{folder}/PluginImages/{name}",            // 字符串字面量条目
                id.product_id                                                       // 语句：id.product_id
            ));                                                                     // 参数/表达式列表结束
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    let model = id                                                                  // 声明 model（型号）：标识
        .edition_name                                                               // 语句：.edition_name
        .clone()                                                                    // clone：创建副本
        .or_else(|| id.device_name.clone())                                         // 链式调用 or_else
        .unwrap_or_else(|| format!("Synapse {}", id.product_id));                   // unwrap_or_else：失败时按闭包计算兜底值
    for url in candidates {                                                         // 遍历 candidates，逐项记为 url
        let Ok(mut bytes) = curl_bytes(&url) else {                                 // 解构 curl_bytes(&url) else { 的成功值到 mut bytes
            continue;                                                               // 跳过本次循环剩余语句
        };                                                                          // 当前代码块结束
        let mime = detect_mime(&bytes);                                             // 声明 mime（MIME 类型）：调用 detect_mime（detectMIME 类型）
        if mime != "image/png" {                                                    // 若 mime != "image/png" 成立
            continue;                                                               // 跳过本次循环剩余语句
        }                                                                           // 当前代码块结束
        if let Some(cropped) = crop_png_alpha(&bytes) {                             // 若 crop_png_alpha(&bytes) 为 Some，取出 cropped
            bytes = cropped;                                                        // 将 cropped 赋给 bytes
        }                                                                           // 当前代码块结束
        return Some(MouseImageResult {                                              // 提前返回：调用 Some（Some）
            bytes,                                                                  // 语句：bytes,
            mime: mime.to_string(),                                                 // 调用 mime: mime.to_string（to字符串）
            model: model.clone(),                                                   // 调用 model: model.clone（clone）
            url,                                                                    // 语句：url,
            cached: false,                                                          // 语句：cached: false,
            query: "雷云设备同步".to_string(),                                            // 调用 query: "雷云设备同步".to_string（to字符串）
            source: "雷云设备同步",                                                       // 语句：source: "雷云设备同步",
        });                                                                         // 当前代码块结束
    }                                                                               // 当前代码块结束
    None                                                                            // 空值，表示不存在
}                                                                                   // 当前代码块结束

/// Reproduce Synapse 4's dashboard image lookup:                                   // Reproduce 雷云 4的 仪表盘 图片 查找
/// manifest -> editionId -> PluginImages/{id}_{edition}_{layout}_dashboard3x.png.  // 清单 -> editionId -> PluginImages/{ID}_{限定版}_{layout}_dashboard3x.png.
fn try_synapse_image(query: &str) -> Option<MouseImageResult> {                     // 私有函数 try_synapse_image：trysynapse图片
    let (product_id, catalog_name) = synapse_route(query)?;                         // 调用 let（let）

    let mut manifest: Option<SynapseManifest> = None;                               // 声明可变 manifest（Option<SynapseManifest>）：None
    for kind in ["ui", "mw"] {                                                      // 遍历 ["ui", "mw"]，逐项记为 kind
        let url = format!("{SYNAPSE_BASE}/{product_id}/{kind}/manifest.json");      // 声明 url（网址）：格式化生成字符串
        if let Ok(bytes) = curl_bytes(&url) {                                       // 若 curl_bytes(&url) 成功，取出 bytes
            if let Ok(m) = serde_json::from_slice::<SynapseManifest>(&bytes) {      // 若 serde_json::from_slice::<SynapseManifest>(&b 成功，取出 m
                if !m.product_translations.is_empty() || !m.edition_ids.is_empty() {  // 若 !m.product_translations.is_empty() || !m.edition_ids.i 成立
                    manifest = Some(m);                                             // 将 调用 Some（Some） 赋给 manifest
                    break;                                                          // 跳出当前循环
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    let manifest = manifest?;                                                       // 声明 manifest（manifest）：manifest?

    let mut editions: Vec<u32> = manifest                                           // 声明可变 editions（Vec<u32>）：manifest
        .product_translations                                                       // 语句：.product_translations
        .keys()                                                                     // 链式调用 keys
        .filter_map(|k| k.rsplit_once('_').and_then(|(_, e)| e.parse::<u32>().ok()))  // filter_map：过滤并映射
        .collect();                                                                 // collect：收集为集合
    if editions.is_empty() {                                                        // 若 editions.is_empty() 成立
        editions = manifest.edition_ids.clone();                                    // 将 创建副本 赋给 editions
    }                                                                               // 当前代码块结束
    if editions.is_empty() {                                                        // 若 editions.is_empty() 成立
        editions.push(0);                                                           // editions 追加 0 到末尾
    }                                                                               // 当前代码块结束
    editions.sort_unstable();                                                       // editions 不稳定排序（更快）
    editions.dedup();                                                               // editions 去除相邻重复项
    // Edition 0 is the standard black model, 128 the white model.                  // 限定版 0 是 标准 黑色 型号 128 白色 型号
    let prefer_white = query.to_ascii_lowercase().contains("white");                // 声明 prefer_white（preferwhite）：判断是否包含 "white"
    let primary = if prefer_white { 128 } else { 0 };                               // 声明 primary（primary）：if prefer_white { 128 } else { 0 }
    editions.sort_by_key(|e| (*e != primary, *e));                                  // editions 按键值排序

    let model = manifest                                                            // 声明 model（型号）：manifest
        .device_name                                                                // 语句：.device_name
        .unwrap_or(catalog_name)                                                    // unwrap_or：失败时退回 catalog_name
        .replace(" Hyperpolling Technology", "");                                   // replace：替换 " Hyperpolling Technology" 为 ""
    for edition in editions.into_iter().take(6) {                                   // 遍历 editions.into_iter().take(6)，逐项记为 edition
        let folder = format!("{product_id}_{edition}");                             // 声明 folder（目录）：格式化生成字符串
        let url = format!(                                                          // 声明 url（网址）：格式化生成字符串
            "{SYNAPSE_BASE}/{product_id}/ui/{folder}/PluginImages/{folder}_0_dashboard3x.png"  // 字符串字面量条目
        );                                                                          // 参数/表达式列表结束
        let Ok(mut bytes) = curl_bytes(&url) else {                                 // 解构 curl_bytes(&url) else { 的成功值到 mut bytes
            continue;                                                               // 跳过本次循环剩余语句
        };                                                                          // 当前代码块结束
        let mime = detect_mime(&bytes);                                             // 声明 mime（MIME 类型）：调用 detect_mime（detectMIME 类型）
        if mime != "image/png" {                                                    // 若 mime != "image/png" 成立
            continue;                                                               // 跳过本次循环剩余语句
        }                                                                           // 当前代码块结束
        if let Some(cropped) = crop_png_alpha(&bytes) {                             // 若 crop_png_alpha(&bytes) 为 Some，取出 cropped
            bytes = cropped;                                                        // 将 cropped 赋给 bytes
        }                                                                           // 当前代码块结束
        return Some(MouseImageResult {                                              // 提前返回：调用 Some（Some）
            bytes,                                                                  // 语句：bytes,
            mime: mime.to_string(),                                                 // 调用 mime: mime.to_string（to字符串）
            model,                                                                  // 语句：model,
            url,                                                                    // 语句：url,
            cached: false,                                                          // 语句：cached: false,
            query: query.to_string(),                                               // 调用 query: query.to_string（to字符串）
            source: "雷云官方图",                                                        // 语句：source: "雷云官方图",
        });                                                                         // 当前代码块结束
    }                                                                               // 当前代码块结束
    None                                                                            // 空值，表示不存在
}                                                                                   // 当前代码块结束

/// Resolve the official image for the identified device, downloading it if         // 解析 官方 图片 为 已识别 设备 正在下载 它 if
/// needed. Runs blocking network + filesystem work on the caller's thread;         // 需要 执行 阻塞 网络 + 文件系统 工作 在 调用方的 线程
/// callers should invoke this through `spawn_blocking`.                            // 调用方 应 调用 此 通过 `spawn_blocking`.
pub fn resolve(                                                                     // 公开函数 resolve：resolve
    pid: u16,                                                                       // 函数参数 pid：USB 产品 ID
    product_name: &str,                                                             // 函数参数 product_name：产品名称
    serial: Option<&str>,                                                           // 函数参数 serial：序列号
    refresh: bool,                                                                  // 函数参数 refresh：刷新
) -> Result<MouseImageResult, String> {                                             // 参数/表达式列表结束
    let query = canonical_query(pid, product_name);                                 // 声明 query（查询词）：调用 canonical_query（canonical查询词）
    let dir = cache_dir();                                                          // 声明 dir（目录）：调用 cache_dir（缓存目录）
    // 优先按序列号读雷云日志；日志被清理时从本机已同步的缓存恢复联名版身份            // 获取精确的雷云 productId/editionId/layoutId
    let identity = serial.and_then(synapse_identity_from_logs)                      // 先按序列号查雷云日志
        .or_else(|| synced_identity_from_cache(pid, product_name));                 // 回退到已缓存的雷云同步条目
    let key = match &identity {                                                     // 声明 key（键）：match &identity {
        Some(id) => format!(                                                        // 构造 Some 值
            "v3_synapse_{}_{}_{}",                                                  // 字符串字面量条目
            id.product_id, id.edition_id, id.layout_id                              // 语句：id.product_id, id.edition_id, id.layout_id
        ),                                                                          // 参数/表达式列表结束
        None => cache_key(pid, &query),                                             // 分支 None 返回 调用 cache_key（缓存键）
    };                                                                              // 当前代码块结束
    if !refresh {                                                                   // 若 !refresh 成立
        if let Some(cached) = load_cached(&dir, &key) {                             // 若 load_cached(&dir, &key) 为 Some，取出 cached
            return Ok(cached);                                                      // 提前返回成功值：cached
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束

    // 1. Synapse already synced the exact productId/editionId for this serial:     // 1. 雷云 已 同步的 精确 productId/editionId 为 此 序列号
    //    download that edition's dashboard render directly (no name guessing).     // 下载 该 限定版的 仪表盘 渲染图 直接 (无 名称 猜测).
    if let Some(id) = &identity {                                                   // 若 &identity 为 Some，取出 id
        if let Some(res) = try_synapse_exact(id) {                                  // 若 try_synapse_exact(id) 为 Some，取出 res
            save_cached(&dir, &key, &res);                                          // 调用 save_cached（保存cached）
            return Ok(res);                                                         // 提前返回成功值：res
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束

    // 2. Prefer the exact transparent top-down dashboard render used by            // 2. 优先 精确 透明 俯视 仪表盘 渲染图 用于 通过
    //    Synapse 4 itself (same canvas and hotspot proportions across models).     // 雷云 4 自身 (相同 画布 并 热点 比例 跨 型号).
    if let Some(res) = try_synapse_image(&query) {                                  // 若 try_synapse_image(&query) 为 Some，取出 res
        save_cached(&dir, &key, &res);                                              // 调用 save_cached（保存cached）
        return Ok(res);                                                             // 提前返回成功值：res
    }                                                                               // 当前代码块结束

    // 2. Fall back to the Phoenix storefront catalog for newer/unlisted models.    // 2. Fall 回 到 Phoenix 商城 目录 为 较新/未收录 型号
    let search_url = format!(                                                       // 声明 search_url（搜索网址）：格式化生成字符串
        "{}/search?fields=DEFAULT&query={}",                                        // 字符串字面量条目
        API_BASE,                                                                   // 语句：API_BASE,
        url_encode(&query)                                                          // 调用 url_encode（网址encode）
    );                                                                              // 参数/表达式列表结束
    let search_json = curl_bytes(&search_url)?;                                     // 声明 search_json（搜索JSON 数据）：调用 curl_bytes（curl字节序列）
    let search: SearchResponse = serde_json::from_slice(&search_json)               // 声明 search（SearchResponse）：反序列化 JSON
        .map_err(|e| format!("解析产品目录失败: {e}"))?;                                    // map_err：映射错误并补充上下文
    let mut ranked: Vec<(i32, String)> = search                                     // 声明可变 ranked（Vec<(i32, String)>）：搜索
        .products                                                                   // 语句：.products
        .iter()                                                                     // iter：创建借用迭代器
        .map(|p| {                                                                  // 调用 .map（映射）
            let clean = strip_tags(&p.name);                                        // 声明 clean（clean）：调用 strip_tags（striptags）
            let s = score_product(&query, &clean, &p.url, &p.code);                 // 声明 s（s）：调用 score_product（评分产品）
            (s, p.code.clone())                                                     // 调用 （）
        })                                                                          // 当前代码块结束
        .filter(|(s, _)| *s > 0)                                                    // filter：按条件过滤
        .collect();                                                                 // collect：收集为集合
    ranked.sort_by(|a, b| b.0.cmp(&a.0));                                           // ranked 按自定义比较器排序
    let mut sku = ranked.first().map(|(_, c)| c.clone());                           // 声明可变变量 sku（产品编号）：调用 first（first）

    // 3. Try a curated base product code if the search yielded nothing.            // 3. 尝试 curated 基础 产品 编号 if 搜索 得到 无
    if sku.is_none() {                                                              // 若 sku.is_none() 成立
        if let Some(code) = curated_product_code(pid, &query) {                     // 若 curated_product_code(pid, &query) 为 Some，取出 code
            let detail = curl_bytes(&format!("{}/{code}?fields=FULL", API_BASE))?;  // 声明 detail（detail）：调用 curl_bytes（curl字节序列）
            let d: ProductDetail = serde_json::from_slice(&detail).unwrap_or(ProductDetail {  // 声明 d（ProductDetail）：反序列化 JSON
                name: None,                                                         // 语句：name: None,
                images: Vec::new(),                                                 // 函数参数 images：images
                variant_options: Vec::new(),                                        // 函数参数 variant_options：variant选项
            });                                                                     // 当前代码块结束
            if pick_image(&d).is_some() {                                           // 若 pick_image(&d).is_some() 成立
                sku = Some(code.to_string());                                       // 将 调用 Some（Some） 赋给 sku
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    let sku = sku.ok_or_else(|| format!("未找到与 {query} 匹配的官方产品图"))?;                 // 声明 sku（产品编号）：调用 ok_or_else（成功orelse）

    // 4. Fetch the SKU details and choose the primary product render.              // 4. Fetch SKU 详情 并 选择 主 产品 渲染图
    let detail_bytes = curl_bytes(&format!("{}/{}?fields=FULL", API_BASE, sku))?;   // 声明 detail_bytes（detail字节序列）：调用 curl_bytes（curl字节序列）
    let detail: ProductDetail = serde_json::from_slice(&detail_bytes)               // 声明 detail（ProductDetail）：反序列化 JSON
        .map_err(|e| format!("解析产品图片信息失败: {e}"))?;                                  // map_err：映射错误并补充上下文
    let image_url = pick_image(&detail)                                             // 声明 image_url（图片网址）：调用 pick_image（pick图片）
        .ok_or_else(|| "官方产品没有可用图片".to_string())?;                                  // ok_or_else：None 时按闭包构造错误

    // 5. Download the image and crop to the mouse body when possible.              // 5. 下载 图片 并 裁剪 到 鼠标 主体 当…时 possible.
    let mut bytes = curl_bytes(&image_url)?;                                        // 声明可变变量 bytes（字节序列）：调用 curl_bytes（curl字节序列）
    let mime = detect_mime(&bytes);                                                 // 声明 mime（MIME 类型）：调用 detect_mime（detectMIME 类型）
    if mime == "image/png" {                                                        // 若 mime == "image/png" 成立
        if let Some(cropped) = crop_png_alpha(&bytes) {                             // 若 crop_png_alpha(&bytes) 为 Some，取出 cropped
            bytes = cropped;                                                        // 将 cropped 赋给 bytes
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    let model = detail                                                              // 声明 model（型号）：detail
        .name                                                                       // 语句：.name
        .or_else(|| search.products.iter().find(|p| p.code == sku).map(|p| strip_tags(&p.name)))  // 链式调用 or_else
        .unwrap_or_else(|| query.clone());                                          // unwrap_or_else：失败时按闭包计算兜底值

    let res = MouseImageResult {                                                    // 声明 res（结果）：MouseImageResult {
        bytes,                                                                      // 语句：bytes,
        mime: mime.to_string(),                                                     // 调用 mime: mime.to_string（to字符串）
        model,                                                                      // 语句：model,
        url: image_url,                                                             // 语句：url: image_url,
        cached: false,                                                              // 语句：cached: false,
        query,                                                                      // 语句：query,
        source: "官网产品图",                                                            // 语句：source: "官网产品图",
    };                                                                              // 当前代码块结束
    save_cached(&dir, &key, &res);                                                  // 调用 save_cached（保存cached）
    Ok(res)                                                                         // 返回成功结果
}                                                                                   // 当前代码块结束

fn url_encode(s: &str) -> String {                                                  // 私有函数 url_encode：网址encode
    let mut out = String::with_capacity(s.len() * 2);                               // 声明可变变量 out（输出）：调用 String::with_capacity（String::withcapacity）
    for b in s.bytes() {                                                            // 遍历 s.bytes()，逐项记为 b
        match b {                                                                   // 按 b 分支匹配
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {  // 语句：b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'
                out.push(b as char)                                                 // out 追加 b as char 到末尾
            }                                                                       // 当前代码块结束
            b' ' => out.push_str("%20"),                                            // 调用 b' ' => out.push_str（push字符串）
            _ => out.push_str(&format!("%{b:02X}")),                                // 分支 _ 返回 调用 push_str（push字符串）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    out                                                                             // 语句：out
}                                                                                   // 当前代码块结束
