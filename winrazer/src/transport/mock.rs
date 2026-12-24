// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Simulated transport so the whole app (including smart polling) can be      // 模拟传输层：让整个应用（含智能轮询）在插上真机前
// exercised and tested without a physical Razer mouse attached.             // 也能完整运行与自动化测试

use super::{RazerTransport, TransportError, RECEIVER_WAIT};       // 引入传输抽象、错误类型与接收等待常量
use crate::protocol::{commands::Commands, devices, RazerReport, RazerStatus}; // 引入命令构造、设备档案、报文与状态
use std::sync::{Arc, Mutex};                                      // 引入共享可变状态所需的原子引用计数与互斥锁

#[derive(Clone, Debug)]                                           // 派生克隆与调试输出，便于测试断言
pub struct MockState {                                            // 模拟鼠标的内存状态
    pub battery_raw: u8,                                          // 原始电量值（0..200，200 表示满电）
    pub charging: bool,                                           // 是否处于充电状态
    pub polling_hz: u32,                                          // 当前轮询率（Hz）
    pub dpi_stages: Vec<u32>,                                     // X 轴 DPI 档位表
    pub dpi_y_stages: Vec<u32>,                                   // Y 轴 DPI 档位表（空表示与 X 相同）
    pub active_stage: usize,                                      // 当前生效档位下标（0-based）
    pub brightness: u8,                                           // 原始亮度值（0..255）
    /// Set false to emulate hardware with no LEDs (brightness probe -> NotSupported). // 设为 false 可模拟无灯效鼠标
    pub has_lighting: bool,                                       // 是否支持 RGB 灯效
    pub led_color: crate::protocol::commands::Rgb,                // 当前 LED 颜色
    pub firmware: (u8, u8),                                       // 固件版本（主版本，次版本）
    pub writes: Vec<(u8, u8)>, // log of (class, id) writes for assertions // 记录所有写命令 (命令类, 命令 ID)，供测试断言
}

impl Default for MockState {                                      // 提供合理的默认模拟设备状态
    fn default() -> Self {                                        // Default trait 实现
        Self {                                                    // 逐字段填充
            battery_raw: 200,                                     // 满电 200（对应 100%）
            charging: true,                                       // 默认处于充电状态
            polling_hz: 125,                                      // 默认 125 Hz
            dpi_stages: vec![400, 800, 1600, 3200],               // 默认四档 DPI
            dpi_y_stages: vec![],                                 // Y 轴默认未独立设置
            active_stage: 1,                                      // 默认生效第 2 档（1600 DPI）
            brightness: 180,                                      // 默认亮度 180/255 ≈ 71%
            has_lighting: true,                                   // 默认带灯效
            led_color: crate::protocol::commands::Rgb::new(0x00, 0xff, 0x00), // 默认绿色
            firmware: (1, 3),                                     // 默认固件 v1.3
            writes: Vec::new(),                                   // 写命令日志初始为空
        }                                                         // 结构体结束
    }                                                             // default 结束
}                                                                 // impl Default 结束

/// A transport backed by shared in-memory device state.           // 由共享内存状态驱动的模拟传输
pub struct MockTransport {                                        // 实现与真机相同的 RazerTransport 接口
    pid: u16,                                                     // 模拟设备的产品 ID
    state: Arc<Mutex<MockState>>,                                 // 可被外部测试读取/篡改的共享状态
}

impl MockTransport {                                              // 构造方法与状态访问器
    pub fn new(pid: u16) -> Self {                                // 使用默认状态创建模拟设备
        Self {                                                    // 填充字段
            pid,                                                  // 保存 PID
            state: Arc::new(Mutex::new(MockState::default())),    // 创建独立的共享状态
        }                                                         // 返回新实例
    }                                                             // new 结束

    pub fn with_state(pid: u16, state: Arc<Mutex<MockState>>) -> Self { // 使用外部提供的共享状态创建
        Self { pid, state }                                       // 直接保存 PID 与状态句柄
    }                                                             // with_state 结束

    pub fn state(&self) -> Arc<Mutex<MockState>> {                // 返回共享状态副本，供测试预置条件
        self.state.clone()                                        // 克隆 Arc（共享同一块数据）
    }                                                             // state 结束

    /// Convenience: read the current polling rate directly from mock state. // 便捷方法：直接读取模拟轮询率
    pub fn polling_hz(&self) -> u32 {                             // 绕过报文解析直接看内部状态
        self.state.lock().unwrap().polling_hz                     // 加锁读取 polling_hz
    }                                                             // polling_hz 结束
}                                                                 // impl MockTransport 结束

impl RazerTransport for MockTransport {                           // 实现传输 trait
    fn product_id(&self) -> u16 {                                 // 返回模拟 PID
        self.pid                                                  // 直接返回构造时传入的 PID
    }                                                             // product_id 结束

    fn product_name(&self) -> String {                            // 返回带 [SIMULATED] 后缀的设备名
        format!("{} [SIMULATED]", devices::profile_for_pid(self.pid).name) // 查设备注册表并追加模拟标记
    }                                                             // product_name 结束

    fn send(&mut self, report: RazerReport) -> Result<RazerReport, TransportError> { // 模拟一次 HID 请求/响应
        std::thread::sleep(RECEIVER_WAIT);                        // 模拟真实无线接收器 31 ms 延迟，使时序接近真机
        let mut state = self.state.lock().unwrap();               // 获取共享状态的可变锁
        let mut resp = RazerReport::new(report.command_class, report.command_id | 0x80, report.data_size); // 响应命令 ID 通常置最高位 0x80
        resp.status = RazerStatus::Successful as u8;              // 默认返回成功状态
        resp.transaction_id = report.transaction_id;              // 回显事务 ID，保持请求/响应配对

        let uses_rate2 = devices::profile_for_pid(self.pid).uses_polling_rate2; // 查询该模拟型号是否支持 rate2

        match (report.command_class, report.command_id) {         // 按 (命令类, 命令 ID) 分发到具体模拟逻辑
            // Get polling rate                                   // 读取轮询率（经典命令）
            (0x00, 0x85) => {                                     // 经典轮询率查询
                resp.arguments[0] = match state.polling_hz {      // 将 Hz 映射为硬件编码
                    1000 => 0x01,                                 // 1000 Hz → 0x01
                    500 => 0x02,                                  // 500 Hz → 0x02
                    250 => 0x04,                                  // 250 Hz → 0x04
                    125 => 0x08,                                  // 125 Hz → 0x08
                    _ => 0x08,                                    // 其他值回退 125 Hz 编码
                };                                                // 映射结束
            }                                                     // 0x00/0x85 结束
            (0x00, 0xC0) => {                                     // 新版 rate2 轮询率查询
                resp.arguments[1] = Commands::set_polling_rate2(state.polling_hz, 0) // 复用写命令的编码逻辑生成响应字节
                    .arguments[1];                                // 只取参数第 2 字节
            }                                                     // 0x00/0xC0 结束
            // Set polling rate (standard)                        // 设置轮询率（经典命令）
            (0x00, 0x05) => {                                     // 经典轮询率写入
                state.polling_hz = Commands::parse_polling_rate(&report); // 解析报文中的 Hz 并更新状态
                state.writes.push((0x00, 0x05));                  // 记录写操作供断言
            }                                                     // 0x00/0x05 结束
            // Set polling rate 2                                 // 设置轮询率（rate2 命令）
            (0x00, 0x40) => {                                     // 新版 rate2 写入
                state.polling_hz = Commands::parse_polling_rate2(&report); // 按 rate2 编码解析 Hz
                state.writes.push((0x00, 0x40));                  // 记录写操作
            }                                                     // 0x00/0x40 结束
            (0x00, 0x81) => {                                     // 查询固件版本
                resp.arguments[0] = state.firmware.0;             // 主版本
                resp.arguments[1] = state.firmware.1;             // 次版本
            }                                                     // 0x00/0x81 结束
            (0x00, 0x82) => {                                     // 查询序列号
                let serial = b"CRAZERSIM0001";                    // 固定模拟序列号，保证缓存目录稳定
                resp.arguments[..serial.len()].copy_from_slice(serial); // 拷入参数区开头
            }                                                     // 0x00/0x82 结束
            (0x00, 0x84) => {                                     // 其他系统查询，返回 0
                resp.arguments[0] = 0x00;                         // 参数首字节置 0
            }                                                     // 0x00/0x84 结束
            (0x00, 0x04) => {                                     // 系统写命令（如设备模式切换）
                state.writes.push((0x00, 0x04));                  // 仅记录写操作
            }                                                     // 0x00/0x04 结束
            (0x07, 0x80) => {                                     // 查询电量
                resp.arguments[1] = state.battery_raw;            // 返回原始电量 0..200
            }                                                     // 0x07/0x80 结束
            (0x07, 0x84) => {                                     // 查询充电状态
                resp.arguments[1] = u8::from(state.charging);     // bool 转 0/1
            }                                                     // 0x07/0x84 结束
            (0x07, 0x83) => {                                     // 查询电池相关参数
                resp.arguments[0] = 0x00;                         // 低字节 0
                resp.arguments[1] = 0x3C;                         // 返回 60（如充电阈值相关）
            }                                                     // 0x07/0x83 结束
            (0x07, 0x81) => {                                     // 查询电池类型
                resp.arguments[0] = 0x26;                         // 固定返回 0x26
            }                                                     // 0x07/0x81 结束
            (0x04, 0x86) => {                                     // 读取 DPI 档位表（X/Y）
                let count = state.dpi_stages.len().min(5);        // 最多 5 档
                resp.arguments[1] = state.active_stage as u8 + 1; // 硬件活动档为 1-based
                resp.arguments[2] = count as u8;                  // 档位数量
                for (i, &dpi) in state.dpi_stages.iter().take(count).enumerate() { // 逐档填充响应
                    // get_dpi_stages response: [id, x_hi, x_lo, y_hi, y_lo, 0, 0] per record // 每档 7 字节记录
                    let base = 3 + i * 7;                         // 计算该档在参数区的起始偏移
                    let dpi_y = state.dpi_y_stages.get(i).copied().unwrap_or(dpi); // 无独立 Y 时回退到 X
                    resp.arguments[base] = (i + 1) as u8;         // 档位 ID，1-based
                    resp.arguments[base + 1] = (dpi >> 8) as u8;  // X DPI 高字节
                    resp.arguments[base + 2] = dpi as u8;         // X DPI 低字节
                    resp.arguments[base + 3] = (dpi_y >> 8) as u8; // Y DPI 高字节
                    resp.arguments[base + 4] = dpi_y as u8;       // Y DPI 低字节
                }                                                 // 档位循环结束
            }                                                     // 0x04/0x86 结束
            (0x04, 0x06) => {                                     // 写入 DPI 档位表（X/Y）
                state.active_stage = report.arguments[1] as usize; // 硬件使用 1-based，此处按 0-based 存入
                let count = report.arguments[2] as usize;         // 档位数量
                state.dpi_stages.clear();                         // 清空旧 X 表
                state.dpi_y_stages.clear();                       // 清空旧 Y 表
                for i in 0..count {                               // 逐档解析新值
                    let base = 3 + i * 7;                         // 该档起始偏移
                    let dpi = ((report.arguments[base + 1] as u32) << 8) // 组合 X 高字节
                        | report.arguments[base + 2] as u32;      // 组合 X 低字节
                    let dpi_y = ((report.arguments[base + 3] as u32) << 8) // 组合 Y 高字节
                        | report.arguments[base + 4] as u32;      // 组合 Y 低字节
                    state.dpi_stages.push(dpi);                   // 保存 X 档位
                    state.dpi_y_stages.push(if dpi_y > 0 { dpi_y } else { dpi }); // Y 为 0 时视作与 X 相同
                }                                                 // 循环结束
                state.writes.push((0x04, 0x06));                  // 记录写操作
            }                                                     // 0x04/0x06 结束
            (0x0F, 0x02) => {                                     // 设置灯效
                let effect = report.arguments[2];                 // 效果码
                if effect == 0x01 && report.data_size >= 9 {      // 0x01 为静态色且参数足够
                    state.led_color = crate::protocol::commands::Rgb::new( // 读取 RGB 三通道
                        report.arguments[6],                      // R 通道
                        report.arguments[7],                      // G 通道
                        report.arguments[8],                      // B 通道
                    );                                            // 构造颜色
                }                                                 // 静态色判断结束
                state.writes.push((0x0F, 0x02));                  // 记录写操作
            }                                                     // 0x0F/0x02 结束
            (0x0F, 0x04) => {                                     // 设置亮度
                state.brightness = report.arguments[2];           // 更新原始亮度值
                state.writes.push((0x0F, 0x04));                  // 记录写操作
            }                                                     // 0x0F/0x04 结束
            (0x0F, 0x84) => {                                     // 读取亮度（灯效能力探测）
                if state.has_lighting {                           // 有灯效时返回亮度
                    resp.arguments[2] = state.brightness;         // 写入原始亮度
                } else {                                          // 无灯效设备
                    resp.status = RazerStatus::NotSupported as u8; // 返回不支持状态
                }                                                 // 能力判断结束
            }                                                     // 0x0F/0x84 结束
            _ => {                                                // 其他未模拟命令
                // Unknown command: emulate a successful no-op like a permissive mouse. // 按宽松设备行为返回成功空操作
            }                                                     // 默认分支结束
        }                                                         // 命令分发结束

        // Standard get reports echo the request id; set reports echo the base id. // 经典查询回显原命令 ID，写入回显基础 ID
        if report.command_id & 0x80 != 0 {                        // 查询类命令最高位为 1
            resp.command_id = report.command_id;                  // 原样回显
        } else {                                                  // 写入类命令
            resp.command_id = report.command_id;                  // 同样回显请求命令 ID
        }                                                         // 回显结束
        let _ = uses_rate2; // keep field for future parity checks // 保留变量供后续真机一致性校验使用
        Ok(resp)                                                  // 返回模拟响应
    }                                                             // send 结束
}                                                                 // impl RazerTransport 结束

#[cfg(test)]                                                      // 仅在测试编译时启用
mod tests {                                                       // 模拟传输单元测试
    use super::*;                                                 // 导入上层定义
    use crate::protocol::commands::Commands;                      // 引入命令构造器

    #[test]                                                       // 测试：轮询率写入与读取闭环
    fn mock_polling_roundtrip() {                                 // 验证 1000 Hz 写后能读回
        let mut t = MockTransport::new(0x00DB);                   // 创建模拟设备
        let r = Commands::set_polling_rate(1000);                 // 构造 1000 Hz 写命令
        let _ = t.send(r).unwrap();                               // 发送写命令
        assert_eq!(t.polling_hz(), 1000);                         // 断言内部状态已更新
        let resp = t.send(Commands::get_polling_rate()).unwrap(); // 发送读命令
        assert_eq!(Commands::parse_polling_rate(&resp), 1000);    // 断言解析结果为 1000 Hz
    }                                                             // 用例结束

    #[test]                                                       // 测试：电量百分比换算
    fn mock_battery_scaling() {                                   // 验证原始值 200 按 0..256 刻度换算为 78%
        let mut t = MockTransport::new(0x00DB);                   // 创建模拟设备
        let resp = t.send(Commands::get_battery_level()).unwrap(); // 读取电量响应
        assert_eq!(Commands::battery_percent(resp.arguments[1]), 78); // 断言换算结果为 78%
    }                                                             // 用例结束
}                                                                 // 测试模块结束
