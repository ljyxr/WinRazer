// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明

pub mod mock;                                                     // 模拟传输：无真机时用于测试与 GUI 演示
pub mod hidwin;                                                   // Windows HID 传输：通过 HidD_* API 与真机通信

use crate::protocol::RazerReport;                                 // 引入 90 字节报文类型
use std::time::Duration;                                          // 引入时间跨度类型

/// Receiver wait mirroring OpenRazer's RAZER_NEW_MOUSE_RECEIVER_WAIT_US = 31000us. // 无线接收器等待时间，对齐 OpenRazer 的 31000 微秒常量
pub const RECEIVER_WAIT: Duration = Duration::from_micros(31_000); // 发送后等待 31 ms 再读取响应，给 dongle 足够时间
pub const DEFAULT_ATTEMPTS: usize = 3;                            // 默认重试次数：首次 + 2 次退避重试

#[derive(Debug, Clone, PartialEq, Eq)]                            // 派生调试、克隆与相等比较
pub enum TransportError {                                         // 传输层统一错误类型
    NotFound,                                                     // 未找到匹配的 HID 设备
    NotSupported,                                                 // 设备不支持该命令（确定性错误，无需重试）
    Timeout,                                                      // 等待设备响应超时
    Io(String),                                                   // 底层 I/O 错误，附带详细信息
    BadResponse,                                                  // 响应报文格式或长度异常
    CommandFailed,                                                // 设备返回失败状态码
}

impl std::fmt::Display for TransportError {                       // 实现用户可读的错误描述
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { // 格式化输出到 f
        match self {                                              // 按错误变体分支
            Self::NotFound => write!(f, "device not found"),       // 设备未找到
            Self::NotSupported => write!(f, "command not supported on this device"), // 命令不支持
            Self::Timeout => write!(f, "device timed out"),        // 设备超时
            Self::Io(s) => write!(f, "I/O error: {s}"),            // 透传底层 I/O 详情
            Self::BadResponse => write!(f, "bad response from device"), // 响应损坏
            Self::CommandFailed => write!(f, "command failed"),    // 命令执行失败
        }                                                         // match 结束
    }                                                             // fmt 结束
}                                                                 // impl Display 结束

impl std::error::Error for TransportError {}                      // 接入标准错误 trait，便于用 Box<dyn Error> 传递

/// What MouseController needs from a connected mouse, on either link // 控制器对底层链路的最小抽象
/// (USB HID over cable/dongle, or emulated/mock). Both speak RazerReport. // 真机 HID 与模拟链路都收发言 RazerReport
pub trait RazerTransport: Send {                                  // 要求实现者可跨线程移动
    fn product_id(&self) -> u16;                                  // 返回 USB 产品 ID，用于查设备档案
    fn product_name(&self) -> String;                             // 返回设备显示名称
    fn is_bluetooth(&self) -> bool {                              // 默认非蓝牙连接（USB 或 2.4G dongle）
        false                                                     // 蓝牙设备可在实现中覆盖为 true
    }                                                             // is_bluetooth 结束
    fn send(&mut self, report: RazerReport) -> Result<RazerReport, TransportError>; // 发送一条报文并同步等待响应
}                                                                 // trait 结束

/// The retry ladder both transports share. Falls through to the last error. // 两种传输共用的重试阶梯，全部失败则回落到最后一次错误
/// NotSupported / NotFound are deterministic - retrying can't change them. // NotSupported/NotFound 是确定性错误，重试不会改变结果
pub fn send_with_retry<T: RazerTransport>(                        // 泛型函数，适用于任何 RazerTransport 实现
    transport: &mut T,                                            // 可变引用，传输层内部可能维护序列号/状态
    report: RazerReport,                                          // 待发送报文（每次重试会克隆一份）
    attempts: usize,                                              // 最大尝试次数
) -> Result<RazerReport, TransportError> {                        // 返回最终响应或最后一次错误
    let mut last_error = TransportError::Timeout;                 // 记录最近一次非确定性错误，默认超时
    for attempt in 0..attempts {                                  // 从 0 开始重试
        match transport.send(report.clone()) {                    // 克隆报文并发送，避免移动后无法重试
            Ok(reply) => return Ok(reply),                        // 成功立即返回设备响应
            Err(TransportError::NotSupported) => return Err(TransportError::NotSupported), // 确定性失败，立即终止
            Err(TransportError::NotFound) => return Err(TransportError::NotFound), // 设备不存在，立即终止
            Err(e) => {                                           // 其余瞬时错误执行退避重试
                last_error = e;                                   // 保存本次错误
                if attempt < attempts - 1 {                       // 不是最后一次尝试才等待
                    std::thread::sleep(Duration::from_millis(50 * (attempt as u64 + 1))); // 线性退避：50ms、100ms…
                }                                                 // 退避判断结束
            }                                                     // 瞬时错误处理结束
        }                                                         // match 结束
    }                                                             // 重试循环结束
    Err(last_error)                                               // 全部失败，返回最后一次错误
}                                                                 // send_with_retry 结束
