// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Device registry. PID -> model mapping verified against OpenRazer's // 设备注册表：PID 与型号映射以 OpenRazer 官方设备清单为准
// supported device matrix (https://openrazer.github.io/) and the USB    // （https://openrazer.github.io/），并与 USB 设备描述符中的
// iProduct string reported by the hardware itself.                      // iProduct 产品字符串交叉核对
// Each entry: (product_id, name, transaction_id, uses_polling_rate2, max_dpi). // 每条记录含 PID、名称、事务 ID、是否支持 rate2、最大 DPI

use std::collections::HashMap;                                    // 引入哈希表用于按 PID 索引设备档案
use std::sync::OnceLock;                                          // 引入一次性初始化锁，实现懒加载单例

#[derive(Clone, Debug, PartialEq, Eq)]                            // 派生克隆、调试与相等比较
pub struct DeviceProfile {                                        // 单个雷蛇鼠标型号的能力档案
    pub pid: u16,                                                 // USB 产品 ID（与 VID 0x1532 组合唯一确定型号）
    pub name: &'static str,                                       // 静态字符串形式的设备显示名
    pub transaction_id: u8,                                       // 报文事务 ID，多数新型号为 0x1f，老设备为 0x00
    pub uses_polling_rate2: bool,                                 // 是否使用新版 0x00/0xC0 轮询率命令（HyperPolling 设备）
    pub max_dpi: u32,                                             // 该型号支持的最大 DPI 值
}

impl DeviceProfile {                                              // 设备档案的构造方法
    pub fn new(                                                   // 关联函数：按字段构造档案
        pid: u16,                                                 // 产品 ID
        name: &'static str,                                       // 显示名称
        transaction_id: u8,                                       // 事务 ID
        uses_polling_rate2: bool,                                 // 是否支持 rate2 命令
        max_dpi: u32,                                             // 最大 DPI
    ) -> Self {                                                   // 返回构造好的 DeviceProfile
        Self {                                                    // 逐字段填充结构体
            pid,                                                  // 保存产品 ID
            name,                                                 // 保存显示名称
            transaction_id,                                       // 保存事务 ID
            uses_polling_rate2,                                   // 保存 rate2 支持标记
            max_dpi,                                              // 保存最大 DPI
        }                                                         // 结构体字面量结束
    }                                                             // new 结束
}                                                                 // impl 结束

/// Known Razer mouse PIDs, de-duplicated and cross-checked against // 已知雷蛇鼠标 PID 表，已去重并与 OpenRazer 官方清单交叉核对
/// OpenRazer's supported-device matrix. Runtime identification      // 运行时识别优先采用 HID 设备自报的 iProduct 字符串，本表
/// prefers the hardware-reported iProduct string; this table supplies // 仅在硬件名不可用时兜底，同时提供事务 ID / 轮询协议 / DPI 上限
/// a fallback name plus transaction id, polling protocol and DPI cap. // 等能力参数
pub fn registry() -> &'static HashMap<u16, DeviceProfile> {        // 返回全局只读设备表
    static REGISTRY: OnceLock<HashMap<u16, DeviceProfile>> = OnceLock::new(); // 进程内只初始化一次的静态表
    REGISTRY.get_or_init(|| {                                     // 首次调用时执行闭包构建表
        let entries: Vec<DeviceProfile> = vec![                   // 按 OpenRazer 清单列出所有已知鼠标型号
            // Cobra family                                       // Cobra 系列
            DeviceProfile::new(0x00A3, "Razer Cobra", 0x1f, false, 18000), // 标准版 Cobra，最高 18000 DPI
            DeviceProfile::new(0x00AF, "Razer Cobra Pro (Wired)", 0x1f, false, 30000), // Cobra Pro 有线版
            DeviceProfile::new(0x00B0, "Razer Cobra Pro (Wireless)", 0x1f, false, 30000), // Cobra Pro 无线版
            DeviceProfile::new(0x00DA, "Razer Cobra HyperSpeed (Wired)", 0x1f, false, 26000), // Cobra HyperSpeed 有线版（Focus X 26K）
            DeviceProfile::new(0x00DB, "Razer Cobra HyperSpeed (Wireless)", 0x1f, false, 26000), // Cobra HyperSpeed 无线接收器版
            // Viper family                                       // Viper 系列
            DeviceProfile::new(0x0078, "Razer Viper", 0x1f, false, 16000), // 初代 Viper
            DeviceProfile::new(0x008A, "Razer Viper Mini", 0x1f, false, 8500), // Viper Mini，最高 8500 DPI
            DeviceProfile::new(0x007A, "Razer Viper Ultimate (Wired)", 0x1f, false, 20000), // Viper Ultimate 有线版
            DeviceProfile::new(0x007B, "Razer Viper Ultimate (Wireless)", 0x1f, false, 20000), // Viper Ultimate 无线版
            DeviceProfile::new(0x0091, "Razer Viper 8KHz", 0x1f, true, 20000), // 首款有线 8K 鼠标，使用 rate2 命令
            DeviceProfile::new(0x009E, "Razer Viper Mini Signature Edition (Wired)", 0x1f, false, 30000), // Viper Mini 签名版有线
            DeviceProfile::new(0x009F, "Razer Viper Mini Signature Edition (Wireless)", 0x1f, false, 30000), // Viper Mini 签名版无线
            DeviceProfile::new(0x00A5, "Razer Viper V2 Pro (Wired)", 0x1f, false, 30000), // Viper V2 Pro 有线版
            DeviceProfile::new(0x00A6, "Razer Viper V2 Pro (Wireless)", 0x1f, false, 30000), // Viper V2 Pro 无线版
            DeviceProfile::new(0x00B8, "Razer Viper V3 HyperSpeed", 0x1f, false, 30000), // Viper V3 HyperSpeed
            DeviceProfile::new(0x00C0, "Razer Viper V3 Pro (Wired)", 0x1f, false, 35000), // Viper V3 Pro 有线版，经典轮询命令
            DeviceProfile::new(0x00C1, "Razer Viper V3 Pro (Wireless)", 0x1f, true, 35000), // Viper V3 Pro 无线 / HyperPolling 接收器，支持 8K
            DeviceProfile::new(0x00DE, "Razer Viper V3 Pro SE (Wired)", 0x1f, false, 35000), // Viper V3 Pro SE 有线版
            DeviceProfile::new(0x00DF, "Razer Viper V3 Pro SE (Wireless)", 0x1f, false, 35000), // Viper V3 Pro SE 无线版
            DeviceProfile::new(0x00E5, "Razer Viper V4 Pro (Wired)", 0x1f, true, 40000), // Viper V4 Pro 有线版
            DeviceProfile::new(0x00E6, "Razer Viper V4 Pro (Wireless)", 0x1f, true, 40000), // Viper V4 Pro 无线版
            // DeathAdder family                                  // DeathAdder 系列
            DeviceProfile::new(0x0016, "Razer DeathAdder 3.5G", 0x00, false, 3500), // 早期 3.5G，事务 ID 0x00
            DeviceProfile::new(0x0029, "Razer DeathAdder 3.5G Black", 0x00, false, 3500), // 3.5G 黑色版
            DeviceProfile::new(0x0037, "Razer DeathAdder 2013", 0x00, false, 6400), // 2013 版
            DeviceProfile::new(0x0038, "Razer DeathAdder 1800", 0x00, false, 1800), // 1800 DPI 版
            DeviceProfile::new(0x0043, "Razer DeathAdder Chroma", 0x00, false, 10000), // Chroma 版
            DeviceProfile::new(0x004F, "Razer DeathAdder 2000", 0x00, false, 2000), // 2000 DPI 版
            DeviceProfile::new(0x0054, "Razer DeathAdder 3500", 0x00, false, 3500), // 3500 DPI 版
            DeviceProfile::new(0x005C, "Razer DeathAdder Elite", 0x00, false, 16000), // Elite 版
            DeviceProfile::new(0x006E, "Razer DeathAdder Essential", 0x00, false, 6400), // Essential 版
            DeviceProfile::new(0x0071, "Razer DeathAdder Essential (White Edition)", 0x00, false, 6400), // Essential 白色版
            DeviceProfile::new(0x0084, "Razer DeathAdder V2", 0x1f, false, 20000), // V2 升级事务 ID
            DeviceProfile::new(0x008C, "Razer DeathAdder V2 Mini", 0x1f, false, 8500), // V2 Mini
            DeviceProfile::new(0x007C, "Razer DeathAdder V2 Pro (Wired)", 0x1f, false, 20000), // V2 Pro 有线版
            DeviceProfile::new(0x007D, "Razer DeathAdder V2 Pro (Wireless)", 0x1f, false, 20000), // V2 Pro 无线版
            DeviceProfile::new(0x0098, "Razer DeathAdder Essential (2021)", 0x1f, false, 6400), // Essential 2021
            DeviceProfile::new(0x009C, "Razer DeathAdder V2 X HyperSpeed", 0x1f, false, 14000), // V2 X HyperSpeed
            DeviceProfile::new(0x00A1, "Razer DeathAdder V2 Lite", 0x1f, false, 16000), // V2 Lite
            DeviceProfile::new(0x00B2, "Razer DeathAdder V3", 0x1f, true, 30000), // V3 有线版，支持 8K
            DeviceProfile::new(0x00B6, "Razer DeathAdder V3 Pro (Wired)", 0x1f, false, 30000), // V3 Pro 有线版
            DeviceProfile::new(0x00B7, "Razer DeathAdder V3 Pro (Wireless)", 0x1f, false, 30000), // V3 Pro 无线版
            DeviceProfile::new(0x00BE, "Razer DeathAdder V4 Pro (Wired)", 0x1f, true, 45000), // V4 Pro 有线版，8K + 45000 DPI
            DeviceProfile::new(0x00BF, "Razer DeathAdder V4 Pro (Wireless)", 0x1f, true, 45000), // V4 Pro 无线版
            DeviceProfile::new(0x00C2, "Razer DeathAdder V3 Pro (Wired)", 0x1f, false, 30000), // V3 Pro 有线版（新批次 PID）
            DeviceProfile::new(0x00C3, "Razer DeathAdder V3 Pro (Wireless)", 0x1f, false, 30000), // V3 Pro 无线版（新批次 PID）
            DeviceProfile::new(0x00C4, "Razer DeathAdder V3 HyperSpeed (Wired)", 0x1f, false, 30000), // V3 HyperSpeed 有线版
            DeviceProfile::new(0x00C5, "Razer DeathAdder V3 HyperSpeed (Wireless)", 0x1f, false, 30000), // V3 HyperSpeed 无线版
            // Basilisk family                                    // Basilisk 系列
            DeviceProfile::new(0x0064, "Razer Basilisk", 0x00, false, 12000), // 初代，事务 ID 0x00
            DeviceProfile::new(0x0065, "Razer Basilisk Essential", 0x00, false, 6400), // Basilisk Essential
            DeviceProfile::new(0x0083, "Razer Basilisk X HyperSpeed", 0x1f, false, 16000), // X HyperSpeed
            DeviceProfile::new(0x0085, "Razer Basilisk V2", 0x1f, false, 20000), // V2
            DeviceProfile::new(0x0086, "Razer Basilisk Ultimate (Wired)", 0x1f, false, 20000), // Ultimate 有线版
            DeviceProfile::new(0x0088, "Razer Basilisk Ultimate (Receiver)", 0x1f, false, 20000), // Ultimate 接收器版
            DeviceProfile::new(0x0099, "Razer Basilisk V3", 0x1f, false, 26000), // V3
            DeviceProfile::new(0x00AA, "Razer Basilisk V3 Pro (Wired)", 0x1f, false, 30000), // V3 Pro 有线版
            DeviceProfile::new(0x00AB, "Razer Basilisk V3 Pro (Wireless)", 0x1f, false, 30000), // V3 Pro 无线版
            DeviceProfile::new(0x00B9, "Razer Basilisk V3 X HyperSpeed", 0x1f, false, 18000), // V3 X HyperSpeed
            DeviceProfile::new(0x00CB, "Razer Basilisk V3 35K", 0x1f, false, 35000), // V3 35K
            DeviceProfile::new(0x00CC, "Razer Basilisk V3 Pro 35K (Wired)", 0x1f, true, 35000), // V3 Pro 35K 有线版，8K
            DeviceProfile::new(0x00CD, "Razer Basilisk V3 Pro 35K (Wireless)", 0x1f, true, 35000), // V3 Pro 35K 无线版，8K
            DeviceProfile::new(0x00D3, "Razer Basilisk Mobile (Wired)", 0x1f, false, 18000), // Basilisk Mobile 有线版
            DeviceProfile::new(0x00D4, "Razer Basilisk Mobile (Wireless)", 0x1f, false, 18000), // Basilisk Mobile 无线版
            DeviceProfile::new(0x00D6, "Razer Basilisk V3 Pro 35K Phantom Green (Wired)", 0x1f, true, 35000), // Phantom Green 有线版
            DeviceProfile::new(0x00D7, "Razer Basilisk V3 Pro 35K Phantom Green (Wireless)", 0x1f, true, 35000), // Phantom Green 无线版
            // Naga family                                        // Naga 系列（MMO 多键鼠标）
            DeviceProfile::new(0x0015, "Razer Naga", 0x00, false, 5600), // 老款 Naga
            DeviceProfile::new(0x001F, "Razer Naga Epic", 0x00, false, 5600), // Naga Epic
            DeviceProfile::new(0x002E, "Razer Naga 2012", 0x00, false, 6400), // Naga 2012
            DeviceProfile::new(0x0036, "Razer Naga Hex (Red)", 0x00, false, 5600), // Naga Hex 红色版
            DeviceProfile::new(0x0040, "Razer Naga 2014", 0x00, false, 8200), // Naga 2014
            DeviceProfile::new(0x0041, "Razer Naga Hex", 0x00, false, 5600), // Naga Hex
            DeviceProfile::new(0x0050, "Razer Naga Hex V2", 0x1f, false, 16000), // Naga Hex V2
            DeviceProfile::new(0x0053, "Razer Naga Chroma", 0x1f, false, 16000), // Naga Chroma
            DeviceProfile::new(0x0067, "Razer Naga Trinity", 0x1f, false, 16000), // Naga Trinity 可换侧板
            DeviceProfile::new(0x008D, "Razer Naga Left-Handed Edition 2020", 0x1f, false, 20000), // 左手版
            DeviceProfile::new(0x008F, "Razer Naga Pro (Wired)", 0x1f, false, 20000), // Naga Pro 有线版
            DeviceProfile::new(0x0090, "Razer Naga Pro (Wireless)", 0x1f, false, 20000), // Naga Pro 无线版
            DeviceProfile::new(0x0096, "Razer Naga X", 0x1f, false, 18000), // Naga X
            DeviceProfile::new(0x00A7, "Razer Naga V2 Pro (Wired)", 0x1f, false, 30000), // Naga V2 Pro 有线版
            DeviceProfile::new(0x00A8, "Razer Naga V2 Pro (Wireless)", 0x1f, false, 30000), // Naga V2 Pro 无线版
            DeviceProfile::new(0x00B4, "Razer Naga V2 HyperSpeed", 0x1f, false, 30000), // Naga V2 HyperSpeed
            // Pro Click / Atheris / Orochi and other mice        // Pro Click / Atheris / Orochi 及其他鼠标
            DeviceProfile::new(0x0062, "Razer Atheris", 0x1f, false, 7200), // Atheris 接收器版
            DeviceProfile::new(0x0077, "Razer Pro Click (Receiver)", 0x1f, false, 16000), // Pro Click 接收器版
            DeviceProfile::new(0x0080, "Razer Pro Click (Wired)", 0x1f, false, 16000), // Pro Click 有线版
            DeviceProfile::new(0x0094, "Razer Orochi V2", 0x1f, false, 18000), // Orochi V2 2.4G / 有线
            DeviceProfile::new(0x0095, "Razer Orochi V2 (Bluetooth)", 0x1f, false, 18000), // Orochi V2 蓝牙版
            DeviceProfile::new(0x009A, "Razer Pro Click Mini", 0x1f, false, 12000), // Pro Click Mini
            DeviceProfile::new(0x00C7, "Razer Pro Click V2 Vertical Edition (Wired)", 0x1f, false, 30000), // 垂直版有线
            DeviceProfile::new(0x00C8, "Razer Pro Click V2 Vertical Edition (Wireless)", 0x1f, false, 30000), // 垂直版无线
            DeviceProfile::new(0x00D0, "Razer Pro Click V2 (Wired)", 0x1f, false, 30000), // Pro Click V2 有线版
            DeviceProfile::new(0x00D1, "Razer Pro Click V2 (Wireless)", 0x1f, false, 30000), // Pro Click V2 无线版
            DeviceProfile::new(0x00E0, "Razer Orochi V2 2026 (Receiver)", 0x1f, false, 18000), // Orochi V2 2026 接收器版
            // Classic / legacy mice                              // 经典与早期型号
            DeviceProfile::new(0x0013, "Razer Orochi 2011", 0x00, false, 4000), // Orochi 2011
            DeviceProfile::new(0x0020, "Razer Abyssus 1800", 0x00, false, 1800), // Abyssus 1800
            DeviceProfile::new(0x0024, "Razer Mamba 2012 (Wired)", 0x00, false, 6400), // Mamba 2012 有线
            DeviceProfile::new(0x0025, "Razer Mamba 2012 (Wireless)", 0x00, false, 6400), // Mamba 2012 无线
            DeviceProfile::new(0x002F, "Razer Imperator 2012", 0x00, false, 6400), // Imperator 2012
            DeviceProfile::new(0x0032, "Razer Ouroboros", 0x00, false, 8200), // Ouroboros
            DeviceProfile::new(0x0034, "Razer Taipan", 0x00, false, 8200), // Taipan
            DeviceProfile::new(0x0039, "Razer Orochi 2013", 0x00, false, 4000), // Orochi 2013
            DeviceProfile::new(0x0042, "Razer Abyssus 2014", 0x00, false, 3500), // Abyssus 2014
            DeviceProfile::new(0x0044, "Razer Mamba (Wired)", 0x00, false, 6400), // Mamba 有线
            DeviceProfile::new(0x0045, "Razer Mamba (Wireless)", 0x00, false, 6400), // Mamba 无线
            DeviceProfile::new(0x0046, "Razer Mamba Tournament Edition", 0x00, false, 16000), // Mamba TE
            DeviceProfile::new(0x0048, "Razer Orochi", 0x00, false, 4000), // Orochi
            DeviceProfile::new(0x004C, "Razer Diamondback Chroma", 0x00, false, 16000), // Diamondback Chroma
            DeviceProfile::new(0x0059, "Razer Lancehead (Wired)", 0x1f, false, 16000), // Lancehead 有线
            DeviceProfile::new(0x005A, "Razer Lancehead (Wireless)", 0x1f, false, 16000), // Lancehead 无线
            DeviceProfile::new(0x005B, "Razer Abyssus V2", 0x1f, false, 5000), // Abyssus V2
            DeviceProfile::new(0x005E, "Razer Abyssus 2000", 0x00, false, 2000), // Abyssus 2000
            DeviceProfile::new(0x0060, "Razer Lancehead Tournament Edition", 0x1f, false, 16000), // Lancehead TE
            DeviceProfile::new(0x006A, "Razer Abyssus Elite (D.Va Edition)", 0x1f, false, 8400), // D.Va 限定版
            DeviceProfile::new(0x006B, "Razer Abyssus Essential", 0x1f, false, 7200), // Abyssus Essential
            DeviceProfile::new(0x006C, "Razer Mamba Elite", 0x1f, false, 16000), // Mamba Elite
            DeviceProfile::new(0x006F, "Razer Lancehead Wireless (Receiver)", 0x1f, false, 16000), // Lancehead 接收器
            DeviceProfile::new(0x0070, "Razer Lancehead Wireless (Wired)", 0x1f, false, 16000), // Lancehead 有线
            DeviceProfile::new(0x0072, "Razer Mamba Wireless (Receiver)", 0x1f, false, 16000), // Mamba Wireless 接收器
            DeviceProfile::new(0x0073, "Razer Mamba Wireless (Wired)", 0x1f, false, 16000), // Mamba Wireless 有线
            // Docks / dongles                                    // 底座与接收器（无 DPI 概念）
            DeviceProfile::new(0x007E, "Razer Mouse Dock", 0x1f, false, 0), // 一代充电底座
            DeviceProfile::new(0x00A4, "Razer Mouse Dock Pro", 0x1f, true, 0), // Mouse Dock Pro，支持 8K
            DeviceProfile::new(0x00B3, "Razer HyperPolling Wireless Dongle", 0x1f, true, 0), // HyperPolling 独立接收器，支持 8K
        ];                                                        // 设备列表结束
        entries.into_iter().map(|p| (p.pid, p)).collect()         // 以 PID 为键收集为 HashMap
    })                                                            // 懒加载初始化结束
}                                                                 // registry 结束

/// Look up a device by PID. Unknown PIDs get a safe generic profile. // 按 PID 查询档案；未知 PID 返回安全通用档案
pub fn profile_for_pid(pid: u16) -> DeviceProfile {                // 入参为 USB 产品 ID
    registry()                                                    // 获取全局设备表
        .get(&pid)                                                // 按 PID 查找
        .cloned()                                                 // 克隆一份档案（避免持有静态引用生命周期）
        .unwrap_or_else(|| DeviceProfile::new(pid, "Unknown Razer device", 0x1f, false, 26000)) // 未知设备用默认 0x1f / 26000 DPI
}                                                                 // profile_for_pid 结束

/// The transaction id used when the transport stamps a report.    // 传输层为报文盖章时使用的事务 ID
pub fn transaction_id(pid: u16) -> u8 {                            // 按 PID 查询事务 ID
    profile_for_pid(pid).transaction_id                           // 返回档案中的事务 ID
}                                                                 // transaction_id 结束

pub fn is_8k_capable(pid: u16) -> bool {                           // 判断该 PID 是否支持 8000 Hz 轮询
    profile_for_pid(pid).uses_polling_rate2                       // 直接返回 rate2 能力标记
}                                                                 // is_8k_capable 结束
