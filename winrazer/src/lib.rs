// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明：GPL-2.0 或更高版本
// WinRazer - Windows 11 Razer mouse control with game-aware smart polling.  // 项目定位：Windows 11 雷蛇鼠标控制 + 游戏感知智能轮询
// Protocol ported from MacRazer (https://github.com/ljyxr/MacRazer) and OpenRazer. // 协议来源：移植自 MacRazer 与 OpenRazer

pub mod protocol;                                                 // 协议层：90 字节 HID 报文、命令构造、设备注册表
pub mod transport;                                                // 传输层：Windows HID 真机通道与模拟通道
pub mod controller;                                               // 控制器层：封装 DPI/轮询/电量/灯效等业务操作
pub mod config;                                                   // 配置层：JSON 持久化、按键绑定、游戏规则、启动项
pub mod device_store;                                             // 设备存储层：按 HID 序列号隔离每个鼠标的配置
pub mod smart_poll;                                               // 智能轮询引擎：前台进程检测与轮询率自动切换
pub mod startup;                                                  // 开机自启：HKCU Run 注册表与隐藏 VBS 启动器
pub mod input;                                                    // 输入层：侧键映射与手势识别的数据结构

pub use protocol::{RazerReport, RazerStatus, commands, devices};  // 重导出协议层类型，方便上层直接 use winrazer::*
pub use transport::{RazerTransport, TransportError};              // 重导出传输抽象与错误类型
pub use controller::MouseController;                              // 重导出鼠标控制器
pub use config::{ButtonConfig, ButtonBinding, Config, GameRule, LightingEffect, Profile, Theme}; // 重导出配置相关类型
pub use device_store::{DeviceConfigStore, DeviceRuntime, DeviceStoreManager, StoreBundle, StoreStatus}; // 重导出设备存储类型
pub use smart_poll::{SmartPollingEngine, SmartPollState};         // 重导出智能轮询引擎与状态

/// Razer USB vendor ID.                                           // 雷蛇 USB 厂商 ID（所有雷蛇设备的 VID 恒为 0x1532）
pub const VENDOR_ID: u16 = 0x1532;                                // 用于 HID 设备枚举时过滤非雷蛇设备
