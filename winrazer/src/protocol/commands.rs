// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Command builders - direct ports of MacRazer's RazerCommands.swift, which are // 命令构造器：直接移植自 MacRazer 的 RazerCommands.swift
// ports of OpenRazer's razerchromacommon.c. The per-model transaction id is    // 其本身移植自 OpenRazer 的 razerchromacommon.c
// stamped by the transport, so builders here are model-agnostic.               // 事务 ID 由传输层按型号盖章，故此处构造器与型号无关

use super::report::RazerReport;                                   // 引入 90 字节报文结构
use crate::config::LightingEffect;                                // 引入灯效枚举

/// Razer constants (from OpenRazer razercommon.h).                // 来自 OpenRazer razercommon.h 的硬件常量
pub mod consts {                                                  // 常量集合模块
    pub const VENDOR_ID: u16 = 0x1532;                            // 雷蛇 USB 厂商 ID
    pub const VARSTORE: u8 = 0x01;                                // 写入设备非易失存储（重启后保留）
    pub const NOSTORE: u8 = 0x00;                                 // 仅临时生效，不写入存储

    pub const BACKLIGHT_LED: u8 = 0x05;                           // 背光 LED 通道
    pub const LOGO_LED: u8 = 0x04;                                // Logo LED 通道
    pub const SCROLL_LED: u8 = 0x01;                              // 滚轮 LED 通道
    pub const RIGHT_SIDE_LED: u8 = 0x10;                          // 右侧灯带通道
    pub const LEFT_SIDE_LED: u8 = 0x11;                           // 左侧灯带通道
    pub const UNDERGLOW_LED: u8 = 0x0A;                           // 底部泛光通道
    pub const ZERO_LED: u8 = 0x00;                                // 主灯/全部 LED 通道

    pub const MAX_DPI_STAGES: usize = 5;                          // 硬件最多支持 5 档 DPI

    // Cobra HyperSpeed product IDs (OpenRazer PR #2583)           // Cobra HyperSpeed 系列 PID（OpenRazer PR #2583）
    pub const PID_HYPERSPEED_WIRED: u16 = 0x00DA;                 // 有线 HyperSpeed
    pub const PID_HYPERSPEED_WIRELESS: u16 = 0x00DB;              // 无线 dongle HyperSpeed
    pub const PID_COBRA: u16 = 0x00A3;                            // 标准 Cobra
    pub const PID_COBRA_PRO_WIRED: u16 = 0x00AF;                  // Cobra Pro 有线
    pub const PID_COBRA_PRO_WIRELESS: u16 = 0x00B0;               // Cobra Pro 无线
}                                                                 // consts 模块结束

/// RGB triple.                                                    // RGB 三通道颜色值
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)] // 轻量可复制且支持 JSON 序列化
pub struct Rgb {                                                  // 每通道 0..255
    pub r: u8,                                                    // 红色通道
    pub g: u8,                                                    // 绿色通道
    pub b: u8,                                                    // 蓝色通道
}

impl Rgb {                                                        // 颜色辅助方法
    pub fn new(r: u8, g: u8, b: u8) -> Self {                     // 按三通道构造颜色
        Self { r, g, b }                                          // 逐字段填充
    }                                                             // new 结束

    /// Parse "#rrggbb" or "rrggbb".                               // 解析十六进制颜色字符串
    pub fn from_hex(s: &str) -> Option<Self> {                    // 格式非法返回 None
        let s = s.trim_start_matches('#');                        // 去掉可选的前导 #
        if s.len() != 6 {                                         // 必须为 6 个十六进制字符
            return None;                                          // 长度不符返回 None
        }                                                         // 长度校验结束
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;           // 解析前两位为 R
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;           // 解析中两位为 G
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;           // 解析后两位为 B
        Some(Self::new(r, g, b))                                  // 返回构造好的颜色
    }                                                             // from_hex 结束

    pub fn to_hex(&self) -> String {                              // 格式化为小写 rrggbb
        format!("{:02x}{:02x}{:02x}", self.r, self.g, self.b)     // 每通道补零到两位十六进制
    }                                                             // to_hex 结束
}                                                                 // impl Rgb 结束

/// Wave speed byte helpers (geometric slider: 0xC8 slowest .. 0x08 fastest). // 波浪速度字节换算（几何滑块：0xC8 最慢 .. 0x08 最快）
pub mod wave_speed {                                              // 速度辅助模块
    pub const STANDARD: u8 = 0x28;                                // 标准速度
    pub const SLOWEST: u8 = 0xC8;                                 // 最慢速度（字节值最大）
    pub const FASTEST: u8 = 0x08;                                 // 最快速度（字节值最小）

    pub fn byte_from_fraction(fraction: f64) -> u8 {              // 0.0..1.0 滑块比例 → 硬件字节
        let f = fraction.clamp(0.0, 1.0);                         // 夹紧到 [0,1]
        let b = (SLOWEST as f64) * ((FASTEST as f64) / (SLOWEST as f64)).powf(f); // 指数插值，使视觉速度线性
        b.round() as u8                                           // 四舍五入为字节
    }                                                             // byte_from_fraction 结束

    pub fn fraction_from_byte(byte: u8) -> f64 {                  // 硬件字节 → 0.0..1.0 滑块比例
        let b = byte.clamp(FASTEST, SLOWEST) as f64;              // 夹紧到合法范围
        ((SLOWEST as f64) / b).ln() / ((SLOWEST as f64) / (FASTEST as f64)).ln() // 对数反解，返回归一化比例
    }                                                             // fraction_from_byte 结束
}                                                                 // wave_speed 结束

/// The polling-rate2 codes OpenRazer uses (one bit per rate).     // OpenRazer 的 rate2 轮询率编码表（每位代表一档）
pub const POLLING_RATE2_CODES: [(u32, u8); 7] = [                 // (Hz, 编码) 一一对应
    (8000, 0x01),                                                 // 8000 Hz → 0x01
    (4000, 0x02),                                                 // 4000 Hz → 0x02
    (2000, 0x04),                                                 // 2000 Hz → 0x04
    (1000, 0x08),                                                 // 1000 Hz → 0x08
    (500, 0x10),                                                  // 500 Hz → 0x10
    (250, 0x20),                                                  // 250 Hz → 0x20
    (125, 0x40),                                                  // 125 Hz → 0x40
];                                                                // 表结束

pub struct Commands;                                              // 零大小类型，仅作为命令构造函数的命名空间

impl Commands {                                                   // 所有 HID 命令构造器与响应解析器
    // --- Identity / power ---                                   // 身份与电源/电量类命令

    /// razer_chroma_misc_get_battery_level() -> (0x07, 0x80, 0x02). // 对应 OpenRazer 电量查询
    /// Response args[1] is a 0-255 value. Times out on some dongles; use retries. // 响应参数[1] 为 0..255，部分 dongle 会超时，需重试
    pub fn get_battery_level() -> RazerReport {                   // 构造电量查询报文
        RazerReport::new(0x07, 0x80, 0x02)                        // 命令类 0x07、命令 0x80、参数长 2
    }                                                             // get_battery_level 结束

    /// razer_chroma_misc_get_charging_status() -> (0x07, 0x84, 0x02). // 对应 OpenRazer 充电状态查询
    /// Response args[1] is 0 when discharging and 1 when charging. // 响应参数[1]：0 放电，1 充电
    pub fn get_charging_status() -> RazerReport {                 // 构造充电查询报文
        RazerReport::new(0x07, 0x84, 0x02)                        // 命令类 0x07、命令 0x84、参数长 2
    }                                                             // get_charging_status 结束

    pub fn parse_charging_status(resp: &RazerReport) -> bool {    // 解析充电状态
        resp.arguments[1] == 1                                    // 参数第 2 字节等于 1 表示正在充电
    }                                                             // parse_charging_status 结束

    /// razer_chroma_standard_get_serial() -> (0x00, 0x82, 0x16). // 对应 OpenRazer 序列号查询（22 字节）
    pub fn get_serial() -> RazerReport {                          // 构造序列号查询报文
        RazerReport::new(0x00, 0x82, 0x16)                        // 命令类 0x00、命令 0x82、参数长 0x16=22
    }                                                             // get_serial 结束

    /// Decode a serial response into a sanitized string.          // 将序列号响应解码为安全字符串
    pub fn parse_serial(resp: &RazerReport) -> Option<String> {   // 过滤非法字符，避免用于文件名时出问题
        let bytes: Vec<u8> = resp.arguments[..22]                 // 取前 22 字节序列号区
            .iter()                                               // 迭代字节
            .copied()                                             // 解引用为 u8
            .take_while(|&b| b != 0)                              // 遇到字符串结尾 0 即停止
            .collect();                                           // 收集为 Vec
        let raw = String::from_utf8_lossy(&bytes);                // 按 UTF-8 有损解码
        let s: String = raw.chars().filter(|c| c.is_ascii_alphanumeric()).collect(); // 仅保留 ASCII 字母数字
        if s.len() >= 4 && s.chars().collect::<std::collections::HashSet<_>>().len() > 1 { // 至少 4 位且非全同字符才可信
            Some(s)                                               // 返回清洗后的序列号
        } else {                                                  // 疑似无效/占位序列号
            None                                                  // 视为未获取
        }                                                         // 有效性判断结束
    }                                                             // parse_serial 结束

    /// razer_chroma_standard_get_firmware_version() -> (0x00, 0x81, 0x02). // 对应 OpenRazer 固件版本查询
    pub fn get_firmware_version() -> RazerReport {                // 构造固件查询报文
        RazerReport::new(0x00, 0x81, 0x02)                        // 命令类 0x00、命令 0x81、参数长 2
    }                                                             // get_firmware_version 结束

    pub fn parse_firmware_version(resp: &RazerReport) -> String { // 解析主/次版本号
        format!("v{}.{}", resp.arguments[0], resp.arguments[1])   // 拼接为 vX.Y 字符串
    }                                                             // parse_firmware_version 结束

    /// Convert a raw 0-255 battery byte to 0-100 percent.         // 原始电量字节换算为百分比
    pub fn battery_percent(raw: u8) -> u32 {                      // 雷蛇电量原始值以 255 为满电
        ((raw as f64 * 100.0 / 255.0).round()) as u32             // 四舍五入到整数百分比
    }                                                             // battery_percent 结束

    // --- Device mode (DPI button driver mode) ---                // 设备模式（DPI 键驱动模式）

    pub fn get_device_mode() -> RazerReport {                     // 查询设备当前工作模式
        RazerReport::new(0x00, 0x84, 0x02)                        // 命令类 0x00、命令 0x84、参数长 2
    }                                                             // get_device_mode 结束

    pub fn set_device_mode(mode: u8) -> RazerReport {             // 设置设备工作模式（3=驱动模式）
        let mut r = RazerReport::new(0x00, 0x04, 0x02);           // 命令类 0x00、命令 0x04、参数长 2
        r.arguments[0] = mode;                                    // 参数[0] 为目标模式
        r.arguments[1] = 0x00;                                    // 参数[1] 保留置 0
        r                                                         // 返回构造好的报文
    }                                                             // set_device_mode 结束

    pub fn parse_device_mode(resp: &RazerReport) -> Option<u16> { // 解析设备模式响应
        if resp.status == 2                                       // 状态必须为成功（0x02）
            && resp.command_class == 0x00                         // 命令类为系统类
            && (resp.command_id == 0x84 || resp.command_id == 0x04) // 命令 ID 为读/写模式
        {                                                         // 校验通过
            Some(resp.arguments[0] as u16 | ((resp.arguments[1] as u16) << 8)) // 小端合并两字节
        } else {                                                  // 校验失败
            None                                                  // 返回 None
        }                                                         // 判断结束
    }                                                             // parse_device_mode 结束

    // --- Polling rate ---                                        // 轮询率命令

    /// razer_chroma_misc_set_polling_rate -> (0x00, 0x05, 0x01). // 经典轮询率写入命令
    /// 1000->0x01, 500->0x02, 250->0x04, 125->0x08.              // Hz 到硬件编码的映射
    pub fn set_polling_rate(hz: u32) -> RazerReport {             // 构造经典写入报文
        let mut r = RazerReport::new(0x00, 0x05, 0x01);           // 命令类 0x00、命令 0x05、参数长 1
        r.arguments[0] = match hz {                               // 按 Hz 映射编码
            1000 => 0x01,                                         // 1000 Hz → 0x01
            500 => 0x02,                                          // 500 Hz → 0x02
            250 => 0x04,                                          // 250 Hz → 0x04
            125 => 0x08,                                          // 125 Hz → 0x08
            _ => 0x02, // driver default is 500 Hz                // 不支持的值回退 500 Hz
        };                                                        // 映射结束
        r                                                         // 返回报文
    }                                                             // set_polling_rate 结束

    /// razer_chroma_misc_get_polling_rate -> (0x00, 0x85, 0x01). // 经典轮询率查询命令
    pub fn get_polling_rate() -> RazerReport {                    // 构造经典查询报文
        RazerReport::new(0x00, 0x85, 0x01)                        // 命令类 0x00、命令 0x85、参数长 1
    }                                                             // get_polling_rate 结束

    pub fn parse_polling_rate(resp: &RazerReport) -> u32 {        // 解析经典轮询率响应
        match resp.arguments[0] {                                 // 按编码反查 Hz
            0x01 => 1000,                                         // 0x01 → 1000 Hz
            0x02 => 500,                                          // 0x02 → 500 Hz
            0x04 => 250,                                          // 0x04 → 250 Hz
            0x08 => 125,                                          // 0x08 → 125 Hz
            _ => 0,                                               // 未知编码返回 0
        }                                                         // match 结束
    }                                                             // parse_polling_rate 结束

    /// get_polling_rate2 -> (0x00, 0xC0, 0x01). Used by 4K/8K mice. // 新版 rate2 轮询率查询（4K/8K 鼠标）
    pub fn get_polling_rate2() -> RazerReport {                   // 构造 rate2 查询报文
        RazerReport::new(0x00, 0xC0, 0x01)                        // 命令类 0x00、命令 0xC0、参数长 1
    }                                                             // get_polling_rate2 结束

    /// set_polling_rate2 -> (0x00, 0x40, 0x02), args [argument, code]. // rate2 写入：参数[0]=阶段参，参数[1]=速率码
    pub fn set_polling_rate2(hz: u32, argument: u8) -> RazerReport { // 构造 rate2 写入报文
        let mut r = RazerReport::new(0x00, 0x40, 0x02);           // 命令类 0x00、命令 0x40、参数长 2
        r.arguments[0] = argument;                                // 参数[0]：OpenRazer 依次发 0x00 与 0x01
        r.arguments[1] = POLLING_RATE2_CODES                      // 在编码表中查找目标 Hz
            .iter()                                               // 迭代 (Hz, code)
            .find(|(rate, _)| *rate == hz)                        // 匹配目标 Hz
            .map(|(_, code)| *code)                               // 取出编码
            .unwrap_or(0x08);                                     // 未找到回退 0x08（1000 Hz）
        r                                                         // 返回报文
    }                                                             // set_polling_rate2 结束

    pub fn parse_polling_rate2(resp: &RazerReport) -> u32 {       // 解析 rate2 响应
        POLLING_RATE2_CODES                                       // 编码表
            .iter()                                               // 逐项查找
            .find(|(_, code)| *code == resp.arguments[1])         // 匹配参数[1] 的编码
            .map(|(rate, _)| *rate)                               // 取出 Hz
            .unwrap_or(0)                                         // 未知编码返回 0
    }                                                             // parse_polling_rate2 结束

    /// OpenRazer sends polling_rate2 writes twice (argument 0x00 then 0x01). // rate2 需连发两包
    pub fn set_polling_rate_reports(hz: u32, uses_rate2: bool) -> Vec<RazerReport> { // 生成完整写入报文序列
        if uses_rate2 {                                           // 新版 rate2 设备
            vec![                                                 // 两包写入
                Self::set_polling_rate2(hz, 0x00),                // 第一包：argument=0x00
                Self::set_polling_rate2(hz, 0x01),                // 第二包：argument=0x01
            ]                                                     // vec 结束
        } else {                                                  // 经典设备
            vec![Self::set_polling_rate(hz)]                      // 只需一包
        }                                                         // 分支结束
    }                                                             // set_polling_rate_reports 结束

    /// The read report plus a decoder, selected by device capability. // 按设备能力选择读取报文
    pub fn polling_rate_read(uses_rate2: bool) -> RazerReport {   // 返回对应模式的查询命令
        if uses_rate2 {                                           // 支持 rate2
            Self::get_polling_rate2()                             // 使用 0x00/0xC0
        } else {                                                  // 经典设备
            Self::get_polling_rate()                              // 使用 0x00/0x85
        }                                                         // 分支结束
    }                                                             // polling_rate_read 结束

    pub fn parse_polling_rate_auto(resp: &RazerReport, uses_rate2: bool) -> u32 { // 按模式选择解析器
        if uses_rate2 {                                           // rate2 模式
            Self::parse_polling_rate2(resp)                       // 按位码解析
        } else {                                                  // 经典模式
            Self::parse_polling_rate(resp)                        // 按经典编码解析
        }                                                         // 分支结束
    }                                                             // parse_polling_rate_auto 结束

    // --- DPI ---                                                 // DPI 档位命令

    /// razer_chroma_misc_get_dpi_stages(VARSTORE) -> (0x04, 0x86, 0x26). // 读取持久化的 DPI 档位表
    /// Response: args[1]=active stage id, args[2]=count, then each stage is a // 响应：参数[1]=活动档 ID，参数[2]=档位数
    /// 7-byte record from args[3]: [stage id, x_hi, x_lo, y_hi, y_lo, 0, 0]. // 从参数[3] 起每档 7 字节记录
    pub fn get_dpi_stages() -> RazerReport {                      // 构造 DPI 查询报文
        let mut r = RazerReport::new(0x04, 0x86, 0x26);           // 命令类 0x04、命令 0x86、参数长 0x26=38
        r.arguments[0] = consts::VARSTORE;                        // 参数[0] 指定读取非易失存储
        r                                                         // 返回报文
    }                                                             // get_dpi_stages 结束

    /// Write DPI stages with the same value on both axes (legacy behaviour). // 写入 DPI 档位（X/Y 同值）
    pub fn set_dpi_stages(stages: &[u32], active_stage: usize) -> RazerReport { // 兼容旧调用
        Self::set_dpi_stages_xy(stages, stages, active_stage)     // 把 X 表同时作为 Y 表
    }                                                             // set_dpi_stages 结束

    /// Write DPI stages with independent X and Y values. Each 7-byte stage   // 写入 X/Y 独立 DPI 档位
    /// record is `[id, x_hi, x_lo, y_hi, y_lo, 0, 0]`. If `y_stages` is empty // 每档 7 字节；Y 表为空或不足时镜像 X
    /// or shorter than `stages`, missing Y values mirror X.
    pub fn set_dpi_stages_xy(stages: &[u32], y_stages: &[u32], active_stage: usize) -> RazerReport { // 核心 DPI 写入构造器
        let mut r = RazerReport::new(0x04, 0x06, 0x26);           // 命令类 0x04、命令 0x06、参数长 0x26=38
        let count = stages.len().min(consts::MAX_DPI_STAGES);     // 档位数夹紧到硬件上限 5
        let clamp = |v: u32| v.clamp(100, 45000) as u16;          // 单档 DPI 范围限制 100..45000
        r.arguments[0] = consts::VARSTORE;                        // 写入非易失存储
        // Hardware uses a 1-based active stage id (1..=count); writing 0 is  // 硬件活动档 ID 从 1 开始；写 0 会被拒绝
        // rejected with CommandFailed. Callers pass 0-based indices, matching // 调用方传 0-based 下标，此处 +1 转换
        // parse_active_dpi_stage() which subtracts 1 on readback.
        r.arguments[1] = (active_stage.min(count.saturating_sub(1)) + 1) as u8; // 夹紧后转 1-based
        r.arguments[2] = count as u8;                             // 参数[2] 为档位数量（count=1 即关闭等级）
        let mut offset = 3;                                       // 档位记录起始偏移
        for i in 0..count {                                       // 逐档填充 7 字节记录
            let x = clamp(stages[i]);                             // 当前档 X DPI 并夹紧
            let y = y_stages.get(i).copied().map(clamp).unwrap_or(x); // 当前档 Y DPI，缺省镜像 X
            r.arguments[offset] = i as u8;                        // 记录[0]：档位 ID（写入侧为 0-based）
            r.arguments[offset + 1] = (x >> 8) as u8;             // 记录[1]：X 高字节
            r.arguments[offset + 2] = x as u8;                    // 记录[2]：X 低字节
            r.arguments[offset + 3] = (y >> 8) as u8;             // 记录[3]：Y 高字节
            r.arguments[offset + 4] = y as u8;                    // 记录[4]：Y 低字节
            offset += 7;                                          // 前进到下一档起始偏移
        }                                                         // 档位循环结束
        r                                                         // 返回报文
    }                                                             // set_dpi_stages_xy 结束

    /// Parse only the X axis (legacy view of the DPI stage table). // 仅解析 X 轴（兼容旧调用）
    pub fn parse_dpi_stages(resp: &RazerReport) -> Vec<u32> {     // 丢弃 Y 轴结果
        Self::parse_dpi_stages_xy(resp).0                         // 取元组第一项 xs
    }                                                             // parse_dpi_stages 结束

    /// Parse both axes from a DPI stage reply. Returns `(x_stages, y_stages)`. // 解析 X/Y 两轴档位
    /// Firmware that doesn't support independent axes reports 0 for Y; in that // 不支持独立 Y 轴的固件会返回 0，此时让 Y 镜像 X
    /// case Y mirrors X so callers always get a usable pair.
    pub fn parse_dpi_stages_xy(resp: &RazerReport) -> (Vec<u32>, Vec<u32>) { // 返回 (xs, ys)
        let count = resp.arguments[2] as usize;                   // 参数[2] 为档位数量
        if count == 0 || count > consts::MAX_DPI_STAGES {         // 数量非法或为 0
            return (Vec::new(), Vec::new());                      // 返回空表
        }                                                         // 合法性判断结束
        let mut xs = Vec::new();                                  // X 档位收集器
        let mut ys = Vec::new();                                  // Y 档位收集器
        for i in 0..count {                                       // 逐档解析
            let base = 3 + i * 7; // stage record: [id, x_hi, x_lo, y_hi, y_lo, 0, 0] // 该档记录偏移
            if base + 4 >= resp.arguments.len() {                 // 防止参数区越界
                break;                                            // 提前结束解析
            }                                                     // 越界判断结束
            let x = ((resp.arguments[base + 1] as u32) << 8) | (resp.arguments[base + 2] as u32); // 合并 X 高低字节
            let y_raw = ((resp.arguments[base + 3] as u32) << 8) | (resp.arguments[base + 4] as u32); // 合并 Y 高低字节
            if x > 0 {                                            // X 为 0 视为空档位
                xs.push(x);                                       // 保存 X
                ys.push(if y_raw > 0 { y_raw } else { x });       // Y 为 0 时镜像 X
            }                                                     // 有效档位判断结束
        }                                                         // 档位循环结束
        (xs, ys)                                                  // 返回两轴档位表
    }                                                             // parse_dpi_stages_xy 结束

    /// Active stage as a 0-based index. Devices report a 1-based stage id. // 将硬件 1-based 活动档转为 0-based 下标
    pub fn parse_active_dpi_stage(resp: &RazerReport) -> u8 {     // 入参为 0x04/0x86 响应
        resp.arguments[1].saturating_sub(1)                       // 减 1，饱和防止 0 下溢
    }                                                             // parse_active_dpi_stage 结束

    // --- Idle / low battery ---                                 // 休眠与低电量阈值

    pub fn get_idle_time() -> RazerReport {                       // 查询自动休眠时间
        RazerReport::new(0x07, 0x83, 0x02)                        // 命令类 0x07、命令 0x83、参数长 2
    }                                                             // get_idle_time 结束

    pub fn set_idle_time(seconds: u16) -> RazerReport {           // 设置自动休眠秒数
        let mut r = RazerReport::new(0x07, 0x03, 0x02);           // 命令类 0x07、命令 0x03、参数长 2
        let s = seconds.clamp(1, 900);                            // 范围限制 1..900 秒
        r.arguments[0] = (s >> 8) as u8;                          // 大端高字节
        r.arguments[1] = s as u8;                                 // 大端低字节
        r                                                         // 返回报文
    }                                                             // set_idle_time 结束

    pub fn parse_idle_time(resp: &RazerReport) -> u16 {           // 解析休眠时间响应
        ((resp.arguments[0] as u16) << 8) | (resp.arguments[1] as u16) // 大端合并两字节
    }                                                             // parse_idle_time 结束

    pub fn get_low_battery_threshold() -> RazerReport {           // 查询低电量告警阈值
        RazerReport::new(0x07, 0x81, 0x01)                        // 命令类 0x07、命令 0x81、参数长 1
    }                                                             // get_low_battery_threshold 结束

    pub fn set_low_battery_threshold(percent: u8) -> RazerReport { // 设置低电量告警阈值
        let mut r = RazerReport::new(0x07, 0x01, 0x01);           // 命令类 0x07、命令 0x01、参数长 1
        let byte = ((percent as u16 * 255 / 100) as u8).clamp(0x0C, 0x3F); // 百分比转 0..255 并夹紧到硬件合法范围
        r.arguments[0] = byte;                                    // 写入阈值字节
        r                                                         // 返回报文
    }                                                             // set_low_battery_threshold 结束

    pub fn parse_low_battery_threshold(resp: &RazerReport) -> u32 { // 解析低电量阈值为百分比
        Self::battery_percent(resp.arguments[0])                  // 复用 0..255 → 0..100 换算
    }                                                             // parse_low_battery_threshold 结束

    // --- Lighting ---                                            // 灯效命令

    fn effect_base(arg_size: u8, led: u8, effect: u8) -> RazerReport { // 构造灯效报文公共前缀
        let mut r = RazerReport::new(0x0F, 0x02, arg_size);       // 命令类 0x0F、命令 0x02、参数长度由效果决定
        r.arguments[0] = consts::VARSTORE;                        // 写入持久存储
        r.arguments[1] = led;                                     // 目标 LED 通道
        r.arguments[2] = effect;                                  // 效果码（0关闭/1静态/2呼吸/3光谱/4波浪）
        r                                                         // 返回基础报文
    }                                                             // effect_base 结束

    pub fn set_static(led: u8, rgb: Rgb) -> RazerReport {         // 静态单色灯效
        let mut r = Self::effect_base(0x09, led, 0x01);           // 效果码 0x01，参数长 9
        r.arguments[5] = 0x01;                                    // 颜色数量 1
        r.arguments[6] = rgb.r;                                   // R 通道
        r.arguments[7] = rgb.g;                                   // G 通道
        r.arguments[8] = rgb.b;                                   // B 通道
        r                                                         // 返回报文
    }                                                             // set_static 结束

    pub fn set_breathing_single(led: u8, rgb: Rgb) -> RazerReport { // 单色呼吸灯效
        let mut r = Self::effect_base(0x09, led, 0x02);           // 效果码 0x02，参数长 9
        r.arguments[3] = 0x01;                                    // 呼吸颜色数 1
        r.arguments[5] = 0x01;                                    // 颜色数量 1
        r.arguments[6] = rgb.r;                                   // R 通道
        r.arguments[7] = rgb.g;                                   // G 通道
        r.arguments[8] = rgb.b;                                   // B 通道
        r                                                         // 返回报文
    }                                                             // set_breathing_single 结束

    pub fn set_breathing_dual(led: u8, first: Rgb, second: Rgb) -> RazerReport { // 双色呼吸灯效
        let mut r = Self::effect_base(0x0C, led, 0x02);           // 效果码 0x02，参数长 12
        r.arguments[3] = 0x02;                                    // 呼吸颜色数 2
        r.arguments[5] = 0x02;                                    // 颜色数量 2
        r.arguments[6] = first.r;                                 // 第一色 R
        r.arguments[7] = first.g;                                 // 第一色 G
        r.arguments[8] = first.b;                                 // 第一色 B
        r.arguments[9] = second.r;                                // 第二色 R
        r.arguments[10] = second.g;                               // 第二色 G
        r.arguments[11] = second.b;                               // 第二色 B
        r                                                         // 返回报文
    }                                                             // set_breathing_dual 结束

    pub fn set_breathing_random(led: u8) -> RazerReport {         // 随机色呼吸灯效
        Self::effect_base(0x06, led, 0x02)                        // 效果码 0x02，无颜色参数
    }                                                             // set_breathing_random 结束

    pub fn set_spectrum(led: u8) -> RazerReport {                 // 光谱循环灯效
        Self::effect_base(0x06, led, 0x03)                        // 效果码 0x03
    }                                                             // set_spectrum 结束

    pub fn set_wave(led: u8, direction: u8, speed: u8) -> RazerReport { // 波浪灯效
        let mut r = Self::effect_base(0x06, led, 0x04);           // 效果码 0x04
        r.arguments[3] = direction.min(0x02);                     // 方向 0..2（顺时针/逆时针等）
        r.arguments[4] = speed;                                   // 速度字节（见 wave_speed）
        r                                                         // 返回报文
    }                                                             // set_wave 结束

    pub fn set_none(led: u8) -> RazerReport {                     // 关闭灯效
        Self::effect_base(0x06, led, 0x00)                        // 效果码 0x00
    }                                                             // set_none 结束

    /// Build the report for a LightingEffect on one LED group.    // 按枚举分发到具体灯效构造器
    pub fn effect(effect: LightingEffect, color: Rgb, led: u8, wave_speed: u8) -> RazerReport { // 统一灯效入口
        match effect {                                            // 按效果枚举分支
            LightingEffect::Off => Self::set_none(led),           // 关闭
            LightingEffect::Static => Self::set_static(led, color), // 静态
            LightingEffect::Breathing => Self::set_breathing_single(led, color), // 单色呼吸
            LightingEffect::Spectrum => Self::set_spectrum(led),  // 光谱
            LightingEffect::Wave => Self::set_wave(led, 0x01, wave_speed), // 波浪（方向 0x01）
        }                                                         // match 结束
    }                                                             // effect 结束

    pub fn set_brightness(value: u8, led: u8) -> RazerReport {    // 设置 LED 亮度原始值
        let mut r = RazerReport::new(0x0F, 0x04, 0x03);           // 命令类 0x0F、命令 0x04、参数长 3
        r.arguments[0] = consts::VARSTORE;                        // 写入持久存储
        r.arguments[1] = led;                                     // 目标 LED 通道
        r.arguments[2] = value;                                   // 原始亮度 0..255
        r                                                         // 返回报文
    }                                                             // set_brightness 结束

    pub fn get_brightness(led: u8) -> RazerReport {               // 读取 LED 亮度（兼作灯效能力探测）
        let mut r = RazerReport::new(0x0F, 0x84, 0x03);           // 命令类 0x0F、命令 0x84、参数长 3
        r.arguments[0] = consts::VARSTORE;                        // 从持久存储读取
        r.arguments[1] = led;                                     // 目标 LED 通道
        r                                                         // 返回报文
    }                                                             // get_brightness 结束

    pub fn brightness_percent(raw: u8) -> u32 {                   // 原始亮度换算百分比
        ((raw as f64 * 100.0 / 255.0).round()) as u32             // 四舍五入
    }                                                             // brightness_percent 结束

    pub fn brightness_raw(percent: u32) -> u8 {                   // 百分比换算原始亮度
        (percent.clamp(0, 100) as f64 * 255.0 / 100.0).round() as u8 // 夹紧 0..100 后按比例换算
    }                                                             // brightness_raw 结束
}                                                                 // impl Commands 结束

#[cfg(test)]                                                      // 仅在测试编译时启用
mod tests {                                                       // 协议构造器单元测试（对照 OpenRazer 字节布局）
    use super::*;                                                 // 导入上层定义

    #[test]                                                       // 测试：经典轮询率编码与 OpenRazer 一致
    fn polling_rate_values_match_openrazer() {                    // 逐档核对参数[0]
        assert_eq!(Commands::set_polling_rate(1000).arguments[0], 0x01); // 1000 Hz → 0x01
        assert_eq!(Commands::set_polling_rate(500).arguments[0], 0x02);  // 500 Hz → 0x02
        assert_eq!(Commands::set_polling_rate(250).arguments[0], 0x04);  // 250 Hz → 0x04
        assert_eq!(Commands::set_polling_rate(125).arguments[0], 0x08);  // 125 Hz → 0x08
    }                                                             // 用例结束

    #[test]                                                       // 测试：经典查询命令三元组
    fn polling_rate_get_is_0x85() {                               // 核对类/ID/长度
        let r = Commands::get_polling_rate();                     // 构造查询
        assert_eq!((r.command_class, r.command_id, r.data_size), (0x00, 0x85, 0x01)); // 断言 0x00/0x85/1
    }                                                             // 用例结束

    #[test]                                                       // 测试：rate2 编码与解析
    fn polling_rate2_codes() {                                    // 验证 8000 Hz 编解码
        let r = Commands::set_polling_rate2(8000, 0x00);          // 构造 8000 Hz 写入
        assert_eq!((r.command_class, r.command_id, r.data_size), (0x00, 0x40, 0x02)); // 断言 0x00/0x40/2
        assert_eq!(r.arguments[1], 0x01);                         // 断言编码 0x01
        let mut resp = RazerReport::new(0, 0xC0, 1);              // 构造模拟响应
        resp.arguments[1] = 0x01;                                 // 填入 8000 Hz 编码
        assert_eq!(Commands::parse_polling_rate2(&resp), 8000);   // 断言解析为 8000
    }                                                             // 用例结束

    #[test]                                                       // 测试：电量百分比换算
    fn battery_percent_scaling() {                                // 验证边界与中点
        assert_eq!(Commands::battery_percent(255), 100);          // 满电 255 → 100%
        assert_eq!(Commands::battery_percent(0), 0);              // 空电 0 → 0%
        assert_eq!(Commands::battery_percent(128), 50);           // 128 → 50%（四舍五入）
    }                                                             // 用例结束

    #[test]                                                       // 测试：充电状态报文与解析
    fn charging_status_report() {                                 // 验证 0x07/0x84/0x02
        let r = Commands::get_charging_status();                  // 构造查询
        assert_eq!((r.command_class, r.command_id, r.data_size), (0x07, 0x84, 0x02)); // 断言三元组
        let mut resp = RazerReport::new(0x07, 0x84, 0x02);        // 构造响应
        resp.arguments[1] = 1;                                    // 充电中
        assert!(Commands::parse_charging_status(&resp));          // 断言 true
        resp.arguments[1] = 0;                                    // 放电中
        assert!(!Commands::parse_charging_status(&resp));         // 断言 false
    }                                                             // 用例结束

    #[test]                                                       // 测试：DPI 档位写入字节布局
    fn dpi_stages_layout() {                                      // 验证 VARSTORE/活动档/数量/首档数据
        let r = Commands::set_dpi_stages(&[400, 800, 1600], 1);   // 三档，激活下标 1
        assert_eq!(r.arguments[0], 0x01); // VARSTORE             // 参数[0]=VARSTORE
        assert_eq!(r.arguments[1], 2); // active stage 1 (0-based) -> 1-based id 2 // 活动档 1-based
        assert_eq!(r.arguments[2], 3);                            // 档位数 3
        assert_eq!(r.arguments[3], 0);    // stage 0 id (0-based on write) // 首档 ID 0
        assert_eq!(r.arguments[4], 0x01); // 400 hi (0x0190)      // 400 高字节
        assert_eq!(r.arguments[5], 0x90); // 400 lo               // 400 低字节
    }                                                             // 用例结束

    #[test]                                                       // 测试：单档模式活动档 ID 为 1
    fn single_stage_dpi_report_uses_active_id_1() {               // 雷云通过 count=1 关闭灵敏度等级
        // Synapse disables DPI stages by writing count=1; active id is 1-based. // 注释说明
        let r = Commands::set_dpi_stages(&[1600], 0);             // 单档 1600 DPI
        assert_eq!(r.arguments[1], 1);                            // 活动档 ID 必须为 1（写 0 会失败）
        assert_eq!(r.arguments[2], 1);                            // 档位数 1
        assert_eq!(&r.arguments[3..8], &[0, 0x06, 0x40, 0x06, 0x40]); // 首档记录：id=0, X=Y=1600(0x0640)
    }                                                             // 用例结束

    #[test]                                                       // 测试：DPI 查询命令三元组
    fn get_dpi_stages_is_0x86_with_varstore() {                   // 核对 0x04/0x86/0x26 与 VARSTORE
        let r = Commands::get_dpi_stages();                       // 构造查询
        assert_eq!((r.command_class, r.command_id, r.data_size), (0x04, 0x86, 0x26)); // 断言三元组
        assert_eq!(r.arguments[0], consts::VARSTORE);             // 断言 VARSTORE
    }                                                             // 用例结束

    #[test]                                                       // 测试：解析 DPI 档位时跳过档位 ID 字节
    fn parse_dpi_stages_skips_stage_id_bytes() {                  // 构造仿真的真机响应
        // Mirror a real device reply: [varstore, active id, count, then // 响应布局说明
        // (id, x_hi, x_lo, y_hi, y_lo, 0, 0) records].
        let mut resp = RazerReport::new(0x04, 0x86, 0x26);        // 创建响应报文
        resp.arguments[1] = 3; // active stage id (1-based)       // 活动档 ID 3
        resp.arguments[2] = 3; // count                           // 三档
        for (i, dpi) in [400u32, 800, 1600].iter().enumerate() {  // 填充每档
            let base = 3 + i * 7;                                 // 记录起始偏移
            resp.arguments[base] = (i + 1) as u8;                 // 档位 ID（1-based）
            resp.arguments[base + 1] = (dpi >> 8) as u8;          // X 高字节
            resp.arguments[base + 2] = *dpi as u8;                // X 低字节
        }                                                         // 循环结束
        assert_eq!(Commands::parse_dpi_stages(&resp), vec![400, 800, 1600]); // 断言解析结果
        assert_eq!(Commands::parse_active_dpi_stage(&resp), 2); // 1-based id -> 0-based idx // 断言下标转换
    }                                                             // 用例结束

    #[test]                                                       // 测试：X/Y 独立档位的写入与解析
    fn dpi_stages_xy_layout_and_parse() {                         // 验证两轴字节布局
        let r = Commands::set_dpi_stages_xy(&[400, 800], &[500, 1600], 0); // X=[400,800], Y=[500,1600]
        // stage 0 record at arguments[3..10]: [id, x_hi, x_lo, y_hi, y_lo, 0, 0] // 首档偏移
        assert_eq!(&r.arguments[3..8], &[0, 0x01, 0x90, 0x01, 0xF4]); // 400=0x0190, 500=0x01F4
        // stage 1 record at arguments[10..15]                     // 第二档偏移
        assert_eq!(&r.arguments[10..15], &[1, 0x03, 0x20, 0x06, 0x40]); // 800=0x0320, 1600=0x0640

        let mut resp = RazerReport::new(0x04, 0x86, 0x26);        // 构造响应
        resp.arguments[1] = 1;                                    // 活动档 1
        resp.arguments[2] = 2;                                    // 两档
        for (i, (x, y)) in [(400u32, 500u32), (800, 1600)].iter().enumerate() { // 填充两档 X/Y
            let base = 3 + i * 7;                                 // 起始偏移
            resp.arguments[base + 1] = (x >> 8) as u8;            // X 高
            resp.arguments[base + 2] = *x as u8;                  // X 低
            resp.arguments[base + 3] = (y >> 8) as u8;            // Y 高
            resp.arguments[base + 4] = *y as u8;                  // Y 低
        }                                                         // 循环结束
        assert_eq!(                                               // 断言往返一致
            Commands::parse_dpi_stages_xy(&resp),                 // 解析
            (vec![400, 800], vec![500, 1600])                     // 期望两轴
        );                                                        // 断言结束
    }                                                             // 用例结束

    #[test]                                                       // 测试：静态灯效字节布局
    fn static_effect_layout() {                                   // 核对 0x0F/0x02/0x09 与 RGB 偏移
        let r = Commands::set_static(0x00, Rgb::new(0xff, 0x00, 0x00)); // 主灯纯红
        assert_eq!((r.command_class, r.command_id, r.data_size), (0x0F, 0x02, 0x09)); // 断言三元组
        assert_eq!(&r.arguments[0..3], &[0x01, 0x00, 0x01]);      // VARSTORE/LED0/静态效果
        assert_eq!(&r.arguments[6..9], &[0xff, 0x00, 0x00]);      // RGB 三通道
    }                                                             // 用例结束

    #[test]                                                       // 测试：RGB 十六进制往返
    fn rgb_hex_roundtrip() {                                      // 验证 from_hex 与 to_hex 互逆
        let c = Rgb::from_hex("#1a2b3c").unwrap();                // 解析带 # 的颜色
        assert_eq!(c.to_hex(), "1a2b3c");                         // 断言输出不带 #
    }                                                             // 用例结束
}                                                                 // 测试模块结束
