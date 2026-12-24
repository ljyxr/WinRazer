// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// MouseController: dispatches commands to whichever transport is connected,  // 鼠标控制器：向下层传输分发命令
// publishes device state, and owns the current polling rate. Mirrors the     // 对外发布设备状态并维护当前轮询率
// parts of MouseController.swift relevant to the ported feature set.         // 功能范围对应 MacRazer 的 MouseController.swift

use crate::config::{LightingEffect, Profile};                     // 引入灯效枚举与配置档案
use crate::protocol::commands::{self, Commands, Rgb};             // 引入命令构造器与颜色类型
use crate::protocol::devices;                                     // 引入设备能力注册表
use crate::transport::{send_with_retry, RazerTransport, TransportError, DEFAULT_ATTEMPTS}; // 引入重试封装、传输 trait 与错误类型
use crate::protocol::RazerReport;                                 // 引入 90 字节报文类型

#[derive(Clone, Debug, Default)]                                  // 派生克隆、调试与全零默认值
pub struct DeviceState {                                          // 控制器缓存的设备快照
    pub product_id: u16,                                          // USB 产品 ID
    pub product_name: String,                                     // 设备显示名称
    pub battery_percent: u32,                                     // 电量百分比（0..100）
    /// True while the mouse is charging (HID 0x07/0x84 arg[1] == 1). // 充电状态来自 0x07/0x84 响应参数第 2 字节
    pub charging: bool,                                           // 是否正在充电
    pub polling_hz: u32,                                          // 当前轮询率（Hz）
    pub dpi_stages: Vec<u32>,                                     // X 轴 DPI 档位表
    /// Y-axis DPI stages, for mice with independent X/Y sensitivity. Empty // Y 轴独立 DPI 档位表，空表示与 X 轴相同
    /// means "same as X"; a toggle enables separate Y values.              // 用户开启 X/Y 独立控制后填入不同值
    pub dpi_y_stages: Vec<u32>,                                   // Y 轴档位表
    pub active_dpi_stage: usize,                                  // 当前生效档位下标（0-based）
    pub firmware: String,                                         // 固件版本字符串
    pub serial: Option<String>,                                   // HID 序列号（用于隔离配置文件与官方图片缓存）
    pub brightness: u32,                                          // 亮度百分比（0..100）
    /// Whether the hardware actually supports lighting effects. Probed at  // 硬件是否支持灯效，在 refresh 时通过亮度查询探测
    /// refresh time by asking for brightness; devices without LEDs (e.g.    // 无 LED 的型号（如 DeathAdder V3 Pro）会返回 NotSupported
    /// DeathAdder V3 Pro) answer NotSupported. Defaults to true so the      // 默认 true，让模拟器与未知设备保留灯效控件
    /// simulator and unknown devices keep their lighting controls.
    pub has_lighting: bool,                                       // 灯效能力标记
}

/// High-level controller over a transport. Generic so it works with both the // 泛型高层控制器，同时适配真机 HID 与模拟器
/// real Windows HID device and the simulator.
pub struct MouseController<T: RazerTransport> {                   // T 为具体传输实现
    transport: T,                                                 // 底层传输通道
    pub state: DeviceState,                                       // 对外可读的设备状态快照
    uses_rate2: bool,                                             // 当前会话使用经典轮询命令还是 rate2 命令
}

impl<T: RazerTransport> MouseController<T> {                      // 控制器核心实现
    pub fn new(transport: T, force_rate2: Option<bool>) -> Self { // 构造控制器；force_rate2 可覆盖设备档案推断
        let uses_rate2 = force_rate2.unwrap_or_else(|| {          // 若未强制指定，则查设备档案
            devices::profile_for_pid(transport.product_id()).uses_polling_rate2 // 按 PID 查是否支持 rate2
        });                                                       // 推断结束
        Self {                                                    // 填充结构体
            transport,                                            // 保存传输层
            state: DeviceState::default(),                        // 状态初始为默认值
            uses_rate2,                                           // 保存命令模式
        }                                                         // 返回新控制器
    }                                                             // new 结束

    fn send(&mut self, report: RazerReport) -> Result<RazerReport, TransportError> { // 带重试的报文发送
        send_with_retry(&mut self.transport, report, DEFAULT_ATTEMPTS) // 默认最多 3 次，线性退避
    }                                                             // send 结束

    /// Read every capability once at startup.                     // 启动时一次性读取设备各项能力
    pub fn refresh(&mut self) -> Result<(), TransportError> {      // 刷新全部状态；核心项失败才返回 Err
        self.state.product_id = self.transport.product_id();      // 记录 PID
        self.state.product_name = self.transport.product_name();  // 记录产品名

        if let Ok(r) = self.send(Commands::get_firmware_version()) { // 固件版本读取为可选项
            self.state.firmware = Commands::parse_firmware_version(&r); // 解析成功则更新
        }                                                         // 固件读取结束
        if let Ok(r) = self.send(Commands::get_serial()) {        // 序列号读取为可选项
            self.state.serial = Commands::parse_serial(&r);       // 解析成功则更新
        }                                                         // 序列号读取结束
        self.refresh_battery()?;                                  // 核心项：电量与充电状态
        self.refresh_polling()?;                                  // 核心项：轮询率
        // DPI / brightness are optional: some devices reject these reads. // DPI 与亮度为可选能力，部分型号拒绝读取
        // A failure here must not invalidate the core (battery/poll) refresh. // 失败不应使电量/轮询率的核心刷新失效
        if let Err(e) = self.refresh_dpi() {                      // 尝试读取 DPI
            log::warn!("DPI stages not available on this device: {e}"); // 仅记录警告
        }                                                         // DPI 结果处理结束
        // Lighting is an optional capability: probe it once. Devices with no // 灯效为可选能力：探测一次即可
        // LEDs answer NotSupported / Failure here; we then hide lighting     // 无 LED 设备返回 NotSupported/Failure，前端隐藏灯效控件
        // controls in the UI rather than showing dead buttons.
        self.refresh_lighting();                                  // 探测灯效能力并更新 has_lighting
        Ok(())                                                    // 核心刷新成功
    }                                                             // refresh 结束

    /// Probe whether the device supports RGB lighting. Never fails: any      // 探测 RGB 灯效支持，永不返回 Err
    /// error or NotSupported status means "no lighting" and sets the flag    // 任意错误或 NotSupported 均视为无灯效
    /// false. We check both the transport-level Result and the report status, // 同时检查传输层 Result 与报文状态码
    /// because the simulator returns status codes inside Ok() while real HID  // 因为模拟器在 Ok() 内返回状态码，而真机映射为 TransportError
    /// maps them into TransportError.
    pub fn refresh_lighting(&mut self) -> bool {                  // 返回探测结果并写入 state.has_lighting
        let ok = match self.send(Commands::get_brightness(commands::consts::ZERO_LED)) { // 读取 0 号 LED 亮度
            Ok(r) => {                                            // 传输层成功
                let supported = r.status == crate::protocol::RazerStatus::Successful as u8 // 状态为成功
                    || r.status == crate::protocol::RazerStatus::New as u8; // 或新请求状态（部分固件如此响应）
                if supported {                                    // 支持灯效时顺带保存亮度
                    self.state.brightness = Commands::brightness_percent(r.arguments[2]); // 换算为百分比
                }                                                 // 亮度保存结束
                supported                                         // 返回是否支持
            }                                                     // Ok 分支结束
            Err(_) => false,                                      // 传输层错误视为不支持
        };                                                        // match 结束
        self.state.has_lighting = ok;                             // 更新状态标记
        ok                                                        // 返回探测结果
    }                                                             // refresh_lighting 结束

    pub fn refresh_battery(&mut self) -> Result<u32, TransportError> { // 刷新电量与充电状态
        let r = self.send(Commands::get_battery_level())?;        // 读取电量，失败则传播错误
        self.state.battery_percent = Commands::battery_percent(r.arguments[1]); // 原始值换算百分比
        // Charging status is optional (wired / AA models may return // 充电状态为可选项（有线/电池型号可能返回 NotSupported）
        // NotSupported); a failed probe must not fail the battery read. // 探测失败不能让整个电量读取失败
        if let Ok(c) = self.send(Commands::get_charging_status()) { // 尝试读取充电状态
            if c.status == crate::protocol::RazerStatus::Successful as u8 // 状态成功
                || c.status == crate::protocol::RazerStatus::New as u8 // 或 New 状态
            {
                self.state.charging = Commands::parse_charging_status(&c); // 解析 0/1 为 bool
            }                                                     // 状态判断结束
        }                                                         // 充电探测结束
        Ok(self.state.battery_percent)                            // 返回百分比
    }                                                             // refresh_battery 结束

    pub fn refresh_polling(&mut self) -> Result<u32, TransportError> { // 刷新当前轮询率并自动探测 rate2
        let report = Commands::polling_rate_read(self.uses_rate2); // 按当前模式构造读取命令
        let result = self.send(report);                           // 发送读取命令
        let r = match result {                                    // 检查结果，必要时自动回退
            Ok(r) => r,                                           // 读取成功
            Err(TransportError::NotSupported) if !self.uses_rate2 => { // 经典命令不被支持时自动切换 rate2
                // Newer mice (e.g. DeathAdder V3 Pro) answer the classic // 新型号（如 DeathAdder V3 Pro）拒绝经典轮询命令
                // polling command with NotSupported and require rate2.    // 必须使用 rate2 命令
                // Auto-detect and remember the choice for this session.   // 自动探测并在本次会话记住选择
                log::info!(                                       // 打印切换日志
                    "classic polling rate unsupported (pid {:#06x}); switching to polling_rate2", // 日志格式
                    self.transport.product_id()                   // 当前 PID
                );                                                // 日志结束
                self.uses_rate2 = true;                           // 切换为 rate2 模式
                self.send(Commands::polling_rate_read(true))?     // 用 rate2 命令重新读取
            }                                                     // 回退分支结束
            Err(e) => return Err(e),                              // 其他错误直接向上传播
        };                                                        // match 结束
        self.state.polling_hz = Commands::parse_polling_rate_auto(&r, self.uses_rate2); // 自动解析 Hz
        Ok(self.state.polling_hz)                                 // 返回当前轮询率
    }                                                             // refresh_polling 结束

    pub fn refresh_dpi(&mut self) -> Result<Vec<u32>, TransportError> { // 读取 DPI 档位表与活动档
        let r = self.send(Commands::get_dpi_stages())?;           // 发送 0x04/0x86 查询
        let (xs, ys) = Commands::parse_dpi_stages_xy(&r);         // 分别解析 X/Y 档位
        self.state.dpi_stages = xs;                               // 更新 X 档位表
        self.state.dpi_y_stages = ys;                             // 更新 Y 档位表
        self.state.active_dpi_stage = Commands::parse_active_dpi_stage(&r) as usize; // 1-based 转 0-based
        Ok(self.state.dpi_stages.clone())                         // 返回 X 档位表副本
    }                                                             // refresh_dpi 结束

    pub fn get_polling_hz(&self) -> u32 {                         // 返回缓存的轮询率
        self.state.polling_hz                                     // 直接读取状态字段
    }                                                             // get_polling_hz 结束

    /// Set polling rate, write-through and read back to confirm. For rate2 // 设置轮询率：写入后回读确认
    /// devices OpenRazer sends the write twice (argument 0x00 then 0x01). // rate2 设备需按 OpenRazer 做法连发两包（参数 0x00 与 0x01）
    pub fn set_polling_hz(&mut self, hz: u32) -> Result<u32, TransportError> { // 入参为目标 Hz，返回硬件确认值
        if hz == 0 {                                              // 拦截非法 0 Hz
            return Err(TransportError::BadResponse);              // 返回错误响应
        }                                                         // 参数校验结束
        let mut reports = Commands::set_polling_rate_reports(hz, self.uses_rate2); // 生成写入报文序列
        let write_result = (|| -> Result<(), TransportError> {    // 立即执行闭包，集中处理写入错误
            for report in &reports {                              // 逐包发送
                self.send(report.clone())?;                       // 任一包失败立即返回错误
            }                                                     // 循环结束
            Ok(())                                                // 全部写入成功
        })();                                                     // 闭包执行结束
        if let Err(TransportError::NotSupported) = write_result { // 经典写入被拒绝时自动回退 rate2
            if !self.uses_rate2 {                                 // 当前仍是经典模式
                // Classic write rejected: retry with polling_rate2, the same // 经典写入被拒：改用 rate2 重试
                // auto-detection the read path uses. Makes writes robust even // 与读取路径的自动探测一致，即使初始刷新未完成也能写入成功
                // if the initial refresh did not complete.
                log::info!("classic polling write unsupported; retrying with rate2"); // 记录回退日志
                self.uses_rate2 = true;                           // 切换为 rate2
                reports = Commands::set_polling_rate_reports(hz, true); // 重新生成 rate2 写入报文
                for report in &reports {                          // 重新逐包发送
                    self.send(report.clone())?;                   // 失败则传播错误
                }                                                 // 循环结束
            } else {                                              // 已是 rate2 仍不支持
                return Err(TransportError::NotSupported);         // 向上返回不支持
            }                                                     // 模式判断结束
        } else {                                                  // 写入成功或其他错误
            write_result?;                                        // 非 NotSupported 的错误直接传播
        }                                                         // 写入结果处理结束
        // Confirm by reading back; report what the mouse actually holds. // 回读确认，返回硬件实际保存的 Hz
        self.refresh_polling()?;                                  // 刷新并更新缓存
        Ok(self.state.polling_hz)                                 // 返回确认值
    }                                                             // set_polling_hz 结束

    pub fn set_dpi_stages(&mut self, stages: &[u32], active: usize) -> Result<(), TransportError> { // 仅写 X 档位（沿用已缓存 Y 表）
        let ys = self.state.dpi_y_stages.clone();                 // 取当前缓存的 Y 档位表
        self.set_dpi_stages_xy(stages, &ys, active)               // 转调 X/Y 统一写入方法
    }                                                             // set_dpi_stages 结束

    pub fn set_dpi_stages_xy(                                     // 同时写入 X/Y 档位表与活动档
        &mut self,                                                // 可变借用控制器
        stages: &[u32],                                           // X 轴各档 DPI
        y_stages: &[u32],                                         // Y 轴各档 DPI（空表示与 X 相同）
        active: usize,                                            // 生效档位下标（0-based）
    ) -> Result<(), TransportError> {                             // 成功返回 ()
        self.send(Commands::set_dpi_stages_xy(stages, y_stages, active))?; // 构造并发送 0x04/0x06 写入报文
        self.state.dpi_stages = stages.to_vec();                  // 更新本地 X 缓存
        // Normalize Y to X when the caller supplies no independent Y values. // 未提供 Y 值时将其规范化为 X
        self.state.dpi_y_stages = if y_stages.is_empty() {        // 空 Y 表表示两轴一致
            stages.to_vec()                                       // 直接复制 X 表
        } else {                                                  // 提供了独立 Y 表
            let mut ys = y_stages.to_vec();                       // 克隆调用方提供的 Y 表
            while ys.len() < stages.len() {                       // 不足档位数的部分用 X 补齐
                let mirror = stages[ys.len()];                    // 取对应下标的 X 值
                ys.push(mirror);                                  // 追加到 Y 表
            }                                                     // 补齐循环结束
            ys.truncate(stages.len());                            // 超出部分截断，保证 X/Y 等长
            ys                                                    // 返回规范化后的 Y 表
        };                                                        // 规范化结束
        self.state.active_dpi_stage = active;                     // 更新本地生效档位
        Ok(())                                                    // 写入成功
    }                                                             // set_dpi_stages_xy 结束

    pub fn cycle_dpi_stage(&mut self) -> Result<(), TransportError> { // 循环切换到下一档 DPI
        if self.state.dpi_stages.len() < 2 {                      // 少于 2 档时无需切换
            return Ok(());                                        // 直接返回成功
        }                                                         // 档位数判断结束
        let next = (self.state.active_dpi_stage + 1) % self.state.dpi_stages.len(); // 取模实现回环
        let xs = self.state.dpi_stages.clone();                   // 克隆 X 表
        let ys = self.state.dpi_y_stages.clone();                 // 克隆 Y 表
        self.set_dpi_stages_xy(&xs, &ys, next)                    // 用新活动档重写硬件
    }                                                             // cycle_dpi_stage 结束

    pub fn set_lighting(&mut self, effect: LightingEffect, color: Rgb, brightness: u32) -> Result<(), TransportError> { // 设置灯效、颜色与亮度
        if !self.state.has_lighting {                             // 无灯效硬件直接拒绝
            return Err(TransportError::NotSupported);             // 返回不支持，避免静默失败
        }                                                         // 能力判断结束
        let led = commands::consts::ZERO_LED;                     // 目标 LED 索引 0（主灯）
        let report = Commands::effect(effect, color, led, commands::wave_speed::STANDARD); // 构造灯效报文
        self.send(report)?;                                       // 发送灯效命令
        let raw = Commands::brightness_raw(brightness);           // 百分比转硬件原始值
        self.send(Commands::set_brightness(raw, led))?;           // 发送亮度命令
        self.state.brightness = brightness;                       // 更新本地亮度缓存
        Ok(())                                                    // 设置成功
    }                                                             // set_lighting 结束

    pub fn set_brightness(&mut self, percent: u32) -> Result<(), TransportError> { // 单独设置亮度
        if !self.state.has_lighting {                             // 无灯效硬件直接拒绝
            return Err(TransportError::NotSupported);             // 返回不支持
        }                                                         // 能力判断结束
        let raw = Commands::brightness_raw(percent);              // 百分比转原始值
        self.send(Commands::set_brightness(raw, commands::consts::ZERO_LED))?; // 发送 0x0F/0x04 写入
        self.state.brightness = percent;                          // 更新本地缓存
        Ok(())                                                    // 设置成功
    }                                                             // set_brightness 结束

    pub fn apply_profile(&mut self, profile: &Profile) -> Result<(), TransportError> { // 一次性套用配置档案
        self.set_polling_hz(profile.polling_hz)?;                 // 设置轮询率
        self.set_dpi_stages(&profile.dpi_stages, profile.active_dpi_stage)?; // 设置 DPI 档位与生效档
        self.set_lighting(profile.effect, profile.color, profile.brightness)?; // 设置灯效与亮度
        Ok(())                                                    // 全部应用成功
    }                                                             // apply_profile 结束

    pub fn set_idle_time(&mut self, seconds: u16) -> Result<(), TransportError> { // 设置自动休眠秒数
        self.send(Commands::set_idle_time(seconds))?;             // 发送休眠命令
        Ok(())                                                    // 设置成功
    }                                                             // set_idle_time 结束

    pub fn set_low_battery_threshold(&mut self, percent: u8) -> Result<(), TransportError> { // 设置低电量告警阈值
        self.send(Commands::set_low_battery_threshold(percent))?; // 发送阈值命令
        Ok(())                                                    // 设置成功
    }                                                             // set_low_battery_threshold 结束

    /// Device mode 3 = driver mode (used by the DPI button remap feature). // 设备模式 3 表示驱动模式（DPI 键重映射需要）
    pub fn set_device_mode(&mut self, mode: u8) -> Result<(), TransportError> { // 写入设备模式
        let r = self.send(Commands::set_device_mode(mode))?;      // 发送模式写入命令
        match Commands::parse_device_mode(&r) {                   // 解析响应确认模式
            Some(_) => Ok(()),                                    // 能解析出模式即认为成功
            None => Err(TransportError::CommandFailed),           // 无法解析视为命令失败
        }                                                         // match 结束
    }                                                             // set_device_mode 结束

    pub fn get_device_mode(&mut self) -> Result<u16, TransportError> { // 读取当前设备模式
        let r = self.send(Commands::get_device_mode())?;          // 发送模式查询命令
        Commands::parse_device_mode(&r).ok_or(TransportError::BadResponse) // 解析失败则报响应异常
    }                                                             // get_device_mode 结束

    pub fn transport_mut(&mut self) -> &mut T {                   // 暴露底层传输的可变引用（供特殊诊断）
        &mut self.transport                                       // 返回传输层引用
    }                                                             // transport_mut 结束
}                                                                 // impl MouseController 结束

#[cfg(test)]                                                      // 仅在测试编译时启用
mod tests {                                                       // 控制器单元测试
    use super::*;                                                 // 导入上层定义
    use crate::transport::mock::MockTransport;                    // 引入模拟传输

    #[test]                                                       // 测试：轮询率写入与回读
    fn controller_polling_roundtrip() {                           // 验证控制器层写后读一致
        let mut c = MouseController::new(MockTransport::new(0x00DB), None); // 创建模拟控制器
        c.refresh().unwrap();                                     // 刷新初始状态
        assert_eq!(c.get_polling_hz(), 125);                      // 断言初始 125 Hz
        assert_eq!(c.set_polling_hz(1000).unwrap(), 1000);        // 设置为 1000 Hz 并断言确认值
        assert_eq!(c.get_polling_hz(), 1000);                     // 断言缓存已更新
    }                                                             // 用例结束

    #[test]                                                       // 测试：套用完整配置档案
    fn controller_profile_application() {                         // 验证轮询率与 DPI 同步生效
        let mut c = MouseController::new(MockTransport::new(0x00DB), None); // 创建模拟控制器
        c.refresh().unwrap();                                     // 刷新状态
        let mut p = Profile::default();                           // 构造默认档案
        p.polling_hz = 500;                                       // 修改轮询率为 500 Hz
        p.dpi_stages = vec![800, 1600];                           // 修改 DPI 为两档
        c.apply_profile(&p).unwrap();                             // 套用档案
        assert_eq!(c.get_polling_hz(), 500);                      // 断言轮询率
        assert_eq!(c.state.dpi_stages, vec![800, 1600]);          // 断言 DPI 档位
    }                                                             // 用例结束

    #[test]                                                       // 测试：电量读取
    fn controller_battery() {                                     // 验证模拟设备电量换算
        let mut c = MouseController::new(MockTransport::new(0x00DB), None); // 创建模拟控制器
        c.refresh().unwrap();                                     // 刷新状态
        assert_eq!(c.state.battery_percent, 78);                  // 断言 200/256 → 78%
    }                                                             // 用例结束

    #[test]                                                       // 测试：有灯效硬件探测
    fn lighting_probe_detects_led_hardware() {                    // 默认模拟设备带 LED
        // Default mock has LEDs -> probe succeeds, lighting enabled. // 默认模拟设备有灯效，探测应成功
        let mut c = MouseController::new(MockTransport::new(0x00DB), None); // 创建模拟控制器
        c.refresh().unwrap();                                     // 刷新状态
        assert!(c.state.has_lighting, "LED-equipped device should report lighting support"); // 断言支持灯效
    }                                                             // 用例结束

    #[test]                                                       // 测试：无灯效硬件探测
    fn lighting_probe_detects_ledless_hardware() {                // 预置 has_lighting=false 的模拟设备
        // Simulate a device with no LEDs: brightness probe returns NotSupported. // 亮度探测将返回 NotSupported
        let transport = MockTransport::new(0x00C1);               // 创建模拟传输
        transport.state().lock().unwrap().has_lighting = false;   // 关闭灯效能力
        let mut c = MouseController::new(transport, None);        // 构造控制器
        c.refresh().unwrap();                                     // 刷新状态
        assert!(!c.state.has_lighting, "LED-less device should not report lighting support"); // 断言无灯效
        // Writes must be rejected instead of silently doing nothing. // 写操作必须显式拒绝而非静默忽略
        assert!(matches!(                                         // 断言 set_brightness 返回 NotSupported
            c.set_brightness(50),                                 // 调用亮度写入
            Err(TransportError::NotSupported)                     // 期望错误变体
        ));                                                       // 断言结束
    }                                                             // 用例结束
}                                                                 // 测试模块结束
