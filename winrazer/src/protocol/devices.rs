// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Device registry. Ported from MacRazer's RazerDevices.swift / OpenRazer. // 设备注册表，移植自 MacRazer 与 OpenRazer
// Each entry: (product_id, name, transaction_id, uses_polling_rate2, max_dpi). // 每条记录含 PID、名称、事务 ID、是否支持 rate2、最大 DPI

use std::collections::HashMap;                                    // 引入哈希表用于按 PID 索引设备档案
use std::sync::OnceLock;                                          // 引入一次性初始化锁，实现懒加载单例

#[derive(Clone, Debug, PartialEq, Eq)]                            // 派生克隆、调试与相等比较
pub struct DeviceProfile {                                        // 单个雷蛇鼠标型号的能力档案
    pub pid: u16,                                                 // USB 产品 ID（与 VID 0x1532 组合唯一确定型号）
    pub name: &'static str,                                       // 静态字符串形式的设备显示名
    pub transaction_id: u8,                                       // 报文事务 ID，多数新型号为 0x1f
    pub uses_polling_rate2: bool,                                 // 是否使用新版 0x00/0xC0 轮询率命令（8K 设备）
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

/// Known Razer mouse PIDs. Transaction ids default to 0x1f (Cobra Pro /  // 已知雷蛇鼠标 PID 列表；默认事务 ID 0x1f（Cobra Pro 系列）
/// HyperSpeed family); OpenRazer uses 0x00 for many older devices. Unknown // HyperSpeed 系列）；老设备常用 0x00。未知设备仍可安全使用默认档案
/// devices still work with the 0x1f default - MacRazer's rule is that an  // MacRazer 的原则：未经验证的鼠标不等于坏设备，先尝试再判断
/// unverified mouse is not a broken one.
pub fn registry() -> &'static HashMap<u16, DeviceProfile> {        // 返回全局只读设备表
    static REGISTRY: OnceLock<HashMap<u16, DeviceProfile>> = OnceLock::new(); // 进程内只初始化一次的静态表
    REGISTRY.get_or_init(|| {                                     // 首次调用时执行闭包构建表
        let entries: Vec<DeviceProfile> = vec![                   // 按产品系列列出所有已知型号
            // Cobra family (the primary developed devices)       // Cobra 系列：主要开发目标设备
            DeviceProfile::new(0x00DA, "Razer Cobra HyperSpeed (wired)", 0x1f, false, 30000), // 有线版，经典轮询命令，最高 30000 DPI
            DeviceProfile::new(0x00DB, "Razer Cobra HyperSpeed (dongle)", 0x1f, false, 30000), // 接收器版，参数同有线版
            DeviceProfile::new(0x00A3, "Razer Cobra", 0x1f, false, 12000), // 标准版 Cobra，最高 12000 DPI
            DeviceProfile::new(0x00AF, "Razer Cobra Pro (wired)", 0x1f, false, 30000), // Cobra Pro 有线模式
            DeviceProfile::new(0x00B0, "Razer Cobra Pro (wireless)", 0x1f, false, 30000), // Cobra Pro 无线模式
            // Viper family - several support 8000 Hz             // Viper 系列：多款支持 8000 Hz 轮询
            DeviceProfile::new(0x0078, "Razer Viper", 0x1f, false, 16000), // 初代 Viper
            DeviceProfile::new(0x0084, "Razer Viper Mini", 0x1f, false, 8500), // Viper Mini，最高 8500 DPI
            DeviceProfile::new(0x0067, "Razer Viper Ultimate", 0x1f, false, 20000), // 无线旗舰 Viper Ultimate
            DeviceProfile::new(0x007A, "Razer Viper 8KHz", 0x1f, true, 20000), // 首款 8K 鼠标，使用 rate2 命令
            DeviceProfile::new(0x00B6, "Razer Viper V3 Pro", 0x1f, true, 35000), // V3 Pro，8K + 35000 DPI
            DeviceProfile::new(0x00F5, "Razer Viper V4 Pro", 0x1f, true, 40000), // V4 Pro，8K + 40000 DPI
            // DeathAdder family                                  // DeathAdder 系列
            DeviceProfile::new(0x0004, "Razer DeathAdder", 0x00, false, 6400), // 老款使用事务 ID 0x00
            DeviceProfile::new(0x0080, "Razer DeathAdder V2", 0x1f, false, 20000), // V2 升级事务 ID
            DeviceProfile::new(0x0096, "Razer DeathAdder V3", 0x1f, false, 30000), // V3 有线版
            DeviceProfile::new(0x00C1, "Razer DeathAdder V3 Pro", 0x1f, false, 30000), // V3 Pro 无线版
            DeviceProfile::new(0x00FA, "Razer DeathAdder V4 Pro", 0x1f, true, 40000), // V4 Pro 支持 8K
            // Basilisk family                                    // Basilisk 系列
            DeviceProfile::new(0x0064, "Razer Basilisk", 0x00, false, 12000), // 初代，事务 ID 0x00
            DeviceProfile::new(0x0071, "Razer Basilisk V2", 0x1f, false, 20000), // V2
            DeviceProfile::new(0x00A0, "Razer Basilisk V3", 0x1f, false, 26000), // V3
            DeviceProfile::new(0x00AF, "Razer Basilisk V3 Pro", 0x1f, true, 30000), // V3 Pro 支持 8K（与 Cobra Pro 有线共用 PID）
            DeviceProfile::new(0x00CD, "Razer Basilisk V3 X HyperSpeed", 0x1f, false, 18000), // V3 X HyperSpeed
            DeviceProfile::new(0x00F6, "Razer Basilisk V4 Pro", 0x1f, true, 40000), // V4 Pro 支持 8K
            // Naga family                                        // Naga 系列（MMO 多键鼠标）
            DeviceProfile::new(0x0015, "Razer Naga", 0x00, false, 5600), // 老款 Naga
            DeviceProfile::new(0x0050, "Razer Naga Trinity", 0x1f, false, 16000), // Trinity 可换侧板
            DeviceProfile::new(0x007E, "Razer Naga Pro", 0x1f, false, 20000), // Naga Pro
            DeviceProfile::new(0x00A9, "Razer Naga V2 Pro", 0x1f, false, 30000), // Naga V2 Pro
            // Other mice / accessories                           // 其他鼠标与配件
            DeviceProfile::new(0x002E, "Razer Atheris", 0x00, false, 7200), // 便携无线鼠标
            DeviceProfile::new(0x0083, "Razer Pro Click", 0x1f, false, 16000), // Pro Click 办公鼠标
            DeviceProfile::new(0x00C6, "Razer Pro Click V2", 0x1f, false, 30000), // Pro Click V2
            DeviceProfile::new(0x00E1, "Razer Mouse Dock Pro", 0x1f, true, 0), // 充电底座，无 DPI 概念（max_dpi=0）
            DeviceProfile::new(0x00F4, "Razer Mouse Dock V2 Pro", 0x1f, true, 0), // 二代底座，同样支持 8K 轮询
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
