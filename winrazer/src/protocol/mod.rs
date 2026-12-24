// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明

pub mod report;                                                   // 90 字节 HID 报文结构、CRC 计算与状态枚举
pub mod commands;                                                 // 各类命令报文构造器（DPI/轮询/电量/灯效/亮度）
pub mod devices;                                                  // 已知雷蛇鼠标 PID 注册表与设备能力查询

pub use report::{RazerReport, RazerStatus};                       // 向上层直接暴露报文与响应状态类型
