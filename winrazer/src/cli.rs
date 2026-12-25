// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Command-line diagnostics, analogous to MacRazer's CLI subcommands. // 命令行诊断工具，对应 MacRazer 的各 CLI 子命令
// All commands work against either the real HID device or --simulate. // 所有命令均可通过 --simulate 在无真机时运行

use winrazer::config::{Config, LightingEffect};                   // 引入配置与灯效枚举
use winrazer::controller::MouseController;                        // 引入鼠标控制器
use winrazer::protocol::commands::{self, Rgb};                    // 引入命令常量与 RGB 颜色结构
use winrazer::transport::mock::MockTransport;                     // 引入模拟传输
use winrazer::transport::{hidwin, TransportError};                // 引入真机 HID 传输与错误类型
use winrazer::VENDOR_ID;                                          // 引入雷蛇 VID 0x1532
use std::process::Command as ProcessCommand;                      // 引入外部进程启动器（用于打开记事本）

type BoxError = Box<dyn std::error::Error>;                       // 统一错误别名，简化子命令返回类型

/// Build a controller over the real device, or the simulator if requested. // 按 simulate 参数构造真机或模拟控制器
/// Returns an enum so we can hold either concrete type.           // 用枚举持有两种具体泛型类型，避免动态分发
enum AnyController {                                              // 真机与模拟控制器的联合类型
    Real(MouseController<hidwin::WindowsHidDevice>),              // 真机 HID 控制器
    Mock(MouseController<MockTransport>),                         // 模拟控制器
}

impl AnyController {                                              // 为两种控制器提供统一方法
    fn refresh(&mut self) -> Result<(), TransportError> {         // 刷新设备全部状态
        match self {                                              // 按变体分发
            Self::Real(c) => c.refresh(),                         // 真机刷新
            Self::Mock(c) => c.refresh(),                         // 模拟刷新
        }                                                         // match 结束
    }                                                             // refresh 结束
    fn info(&self) -> String {                                    // 格式化输出设备摘要
        match self {                                              // 按变体分发
            Self::Real(c) => format!(                             // 真机信息含固件版本
                "{}  PID {:#06x}  firmware {}  battery {}%  polling {} Hz  DPI {:?}", // 名称/PID/固件/电量/轮询/DPI
                c.state.product_name, c.state.product_id, c.state.firmware, // 对应参数
                c.state.battery_percent, c.state.polling_hz, c.state.dpi_stages // 对应参数
            ),                                                    // 格式化结束
            Self::Mock(c) => format!(                             // 模拟设备无固件字段
                "{}  PID {:#06x}  battery {}%  polling {} Hz  DPI {:?}", // 名称/PID/电量/轮询/DPI
                c.state.product_name, c.state.product_id,         // 对应参数
                c.state.battery_percent, c.state.polling_hz, c.state.dpi_stages // 对应参数
            ),                                                    // 格式化结束
        }                                                         // match 结束
    }                                                             // info 结束
    fn set_polling(&mut self, hz: u32) -> Result<u32, TransportError> { // 设置轮询率并返回硬件确认值
        match self {                                              // 按变体分发
            Self::Real(c) => c.set_polling_hz(hz),                // 真机设置
            Self::Mock(c) => c.set_polling_hz(hz),                // 模拟设置
        }                                                         // match 结束
    }                                                             // set_polling 结束
    fn set_dpi(&mut self, stages: Vec<u32>) -> Result<(), TransportError> { // 重写 DPI 档位表
        // Preserve the currently active DPI stage when rewriting the table, // 重写档位表时保留当前生效档位
        // so users don't silently lose their selected stage. Clamp in case  // 避免用户悄悄丢失所选档位；若新表更短则夹紧下标
        // the new table has fewer entries than the old active index.
        let keep_active = match self {                            // 读取当前生效档位
            Self::Real(c) => c.state.active_dpi_stage,            // 真机当前档
            Self::Mock(c) => c.state.active_dpi_stage,            // 模拟当前档
        }                                                         // match 结束
        .min(stages.len().saturating_sub(1));                     // 夹紧到新表最大下标，空表时为 0
        match self {                                              // 按变体分发写入
            Self::Real(c) => c.set_dpi_stages(&stages, keep_active), // 真机写入
            Self::Mock(c) => c.set_dpi_stages(&stages, keep_active), // 模拟写入
        }                                                         // match 结束
    }                                                             // set_dpi 结束
    fn set_lighting(&mut self, effect: LightingEffect, color: Rgb) -> Result<(), TransportError> { // 设置灯效与颜色
        match self {                                              // 按变体分发
            Self::Real(c) => c.set_lighting(effect, color, c.state.brightness), // 真机沿用当前亮度
            Self::Mock(c) => c.set_lighting(effect, color, c.state.brightness), // 模拟沿用当前亮度
        }                                                         // match 结束
    }                                                             // set_lighting 结束
    fn set_brightness(&mut self, pct: u32) -> Result<(), TransportError> { // 设置亮度百分比
        match self {                                              // 按变体分发
            Self::Real(c) => c.set_brightness(pct),               // 真机设置
            Self::Mock(c) => c.set_brightness(pct),               // 模拟设置
        }                                                         // match 结束
    }                                                             // set_brightness 结束
    fn polling(&self) -> u32 {                                    // 读取缓存轮询率
        match self {                                              // 按变体分发
            Self::Real(c) => c.get_polling_hz(),                  // 真机缓存值
            Self::Mock(c) => c.get_polling_hz(),                  // 模拟缓存值
        }                                                         // match 结束
    }                                                             // polling 结束
    fn battery(&self) -> u32 {                                    // 读取缓存电量百分比
        match self {                                              // 按变体分发
            Self::Real(c) => c.state.battery_percent,             // 真机电量
            Self::Mock(c) => c.state.battery_percent,             // 模拟电量
        }                                                         // match 结束
    }                                                             // battery 结束
}                                                                 // impl AnyController 结束

fn open(simulate: bool) -> Result<AnyController, BoxError> {      // 按参数打开真机或模拟控制器
    let cfg = Config::load_or_default();                          // 读取配置中的 force_polling_rate2 开关
    if simulate {                                                 // 模拟分支
        Ok(AnyController::Mock(MouseController::new(              // 构造模拟控制器
            MockTransport::new(commands::consts::PID_HYPERSPEED_WIRELESS), // 使用默认 wireless PID
            cfg.force_polling_rate2,                              // 是否强制 rate2
        )))                                                       // 包装为 Mock 变体
    } else {                                                      // 真机分支
        let device = hidwin::open_best(VENDOR_ID)?;               // 按 VID 找最佳 HID 设备，失败则传播错误
        Ok(AnyController::Real(MouseController::new(device, cfg.force_polling_rate2))) // 包装为 Real 变体
    }                                                             // 分支结束
}                                                                 // open 结束

pub fn hidprobe() -> Result<(), BoxError> {                       // 诊断：探测 HID 集合能力
    println!("HID collection capabilities (VID {:#06x}):", VENDOR_ID); // 打印探测目标 VID
    hidwin::probe(VENDOR_ID).map_err(|e| Box::new(e) as BoxError) // 调用底层 probe 并装箱错误
}                                                                 // hidprobe 结束

pub fn discover() -> Result<(), BoxError> {                       // 枚举所有雷蛇 HID 设备
    println!("Scanning for Razer HID devices (VID {:#06x})...", VENDOR_ID); // 打印扫描提示
    match hidwin::discover(VENDOR_ID) {                           // 调用底层枚举
        Ok(devices) if devices.is_empty() => {                    // 找到 0 个设备
            println!("No Razer devices found. Try --simulate to test without hardware."); // 建议使用模拟模式
            Ok(())                                                // 正常返回
        }                                                         // 空列表分支结束
        Ok(devices) => {                                          // 找到至少一个设备
            for d in devices {                                    // 逐个打印
                let pid = d.pid;                                  // 取出 PID
                let name = if d.product.is_empty() {              // 硬件未上报产品名时回退到 PID 表
                    winrazer::protocol::devices::profile_for_pid(pid).name.to_string() // 查表得型号名
                } else {                                          // 否则显示硬件自报的真实型号
                    d.product.clone()                             // 复制产品字符串
                };                                                // 名称确定
                println!(                                         // 输出 VID/PID/型号名/设备路径
                    "  VID {:#06x} PID {:#06x}  {}  [{}]",        // 格式串
                    d.vid,                                        // VID
                    pid,                                          // PID
                    name,                                         // 硬件型号名（或 PID 表兜底）
                    d.path.to_string_lossy()                      // HID 路径（可能含非 UTF-8，做有损转换）
                );                                                // 打印结束
            }                                                     // 循环结束
            Ok(())                                                // 正常返回
        }                                                         // 非空分支结束
        Err(e) => Err(Box::new(e)),                               // 枚举失败，装箱错误返回
    }                                                             // match 结束
}                                                                 // discover 结束

pub fn info(simulate: bool) -> Result<(), BoxError> {             // 打印设备完整摘要
    let mut c = open(simulate)?;                                  // 打开控制器
    c.refresh()?;                                                 // 从硬件读取全部状态
    println!("{}", c.info());                                     // 输出格式化信息
    Ok(())                                                        // 正常返回
}                                                                 // info 结束

pub fn poll(simulate: bool, hz: Option<u32>) -> Result<(), BoxError> { // 读取或设置轮询率
    let mut c = open(simulate)?;                                  // 打开控制器
    c.refresh()?;                                                 // 刷新当前状态
    match hz {                                                    // 是否传入目标 Hz
        Some(hz) => {                                             // 设置模式
            let actual = c.set_polling(hz)?;                      // 下发并回读硬件确认值
            println!("Polling rate set to {} Hz (readback: {} Hz)", hz, actual); // 打印目标与实测
        }                                                         // 设置分支结束
        None => println!("Polling rate: {} Hz", c.polling()),     // 查询模式：仅打印当前值
    }                                                             // match 结束
    Ok(())                                                        // 正常返回
}                                                                 // poll 结束

pub fn dpi(simulate: bool, stages: Vec<u32>) -> Result<(), BoxError> { // 读取或设置 DPI 档位
    let mut c = open(simulate)?;                                  // 打开控制器
    c.refresh()?;                                                 // 刷新当前状态
    if stages.is_empty() {                                        // 无参数表示查询
        println!("DPI stages: {:?}", {                            // 打印当前档位表
            match &mut c {                                        // 按变体取出 dpi_stages
                AnyController::Real(x) => x.state.dpi_stages.clone(), // 真机档位副本
                AnyController::Mock(x) => x.state.dpi_stages.clone(), // 模拟档位副本
            }                                                     // match 结束
        });                                                       // 打印结束
    } else {                                                      // 有参数表示写入
        c.set_dpi(stages.clone())?;                               // 写入新档位表并保留生效档
        println!("DPI stages set to {:?}", stages);               // 打印写入结果
    }                                                             // 分支结束
    Ok(())                                                        // 正常返回
}                                                                 // dpi 结束

pub fn battery(simulate: bool) -> Result<(), BoxError> {          // 读取电量百分比
    let mut c = open(simulate)?;                                  // 打开控制器
    c.refresh()?;                                                 // 刷新电量
    println!("Battery: {}%", c.battery());                        // 打印百分比
    Ok(())                                                        // 正常返回
}                                                                 // battery 结束

pub fn rgb(simulate: bool, effect: &str, color: Option<&str>) -> Result<(), BoxError> { // 设置灯效
    let effect = match effect.to_lowercase().as_str() {           // 忽略大小写解析效果名
        "off" => LightingEffect::Off,                             // 关闭灯效
        "static" => LightingEffect::Static,                       // 静态单色
        "breathing" => LightingEffect::Breathing,                 // 呼吸
        "spectrum" => LightingEffect::Spectrum,                   // 光谱循环
        "wave" => LightingEffect::Wave,                           // 波浪
        other => return Err(format!("unknown effect '{other}'; use off|static|breathing|spectrum|wave").into()), // 非法效果名报错
    };                                                            // 效果解析结束
    let color = match color {                                     // 解析可选颜色
        Some(s) => Rgb::from_hex(s).ok_or_else(|| format!("invalid colour '{s}', use rrggbb"))?, // 十六进制转 RGB，失败报错
        None => Rgb::new(0x00, 0xff, 0x00),                       // 未指定颜色时默认绿色
    };                                                            // 颜色解析结束
    let mut c = open(simulate)?;                                  // 打开控制器
    c.refresh()?;                                                 // 刷新状态（含灯效能力探测）
    c.set_lighting(effect, color)?;                               // 下发灯效与颜色
    println!("Lighting set to {effect:?} #{:02x}{:02x}{:02x}", color.r, color.g, color.b); // 打印确认信息
    Ok(())                                                        // 正常返回
}                                                                 // rgb 结束

pub fn brightness(simulate: bool, percent: Option<u32>) -> Result<(), BoxError> { // 读取或设置亮度
    let mut c = open(simulate)?;                                  // 打开控制器
    c.refresh()?;                                                 // 刷新状态
    match percent {                                               // 是否传入目标亮度
        Some(p) => {                                              // 设置模式
            c.set_brightness(p)?;                                 // 下发亮度
            println!("Brightness set to {}%", p);                 // 打印确认
        }                                                         // 设置分支结束
        None => {                                                 // 查询模式
            let b = match &c {                                    // 按变体读取亮度
                AnyController::Real(x) => x.state.brightness,     // 真机亮度
                AnyController::Mock(x) => x.state.brightness,     // 模拟亮度
            };                                                    // match 结束
            println!("Brightness: {}%", b);                       // 打印百分比
        }                                                         // 查询分支结束
    }                                                             // match 结束
    Ok(())                                                        // 正常返回
}                                                                 // brightness 结束

pub fn smartpoll(simulate: bool, action: Option<&str>) -> Result<(), BoxError> { // 查询或切换智能轮询
    let cfg = Config::load_or_default();                          // 加载当前配置
    let sp = &cfg.smart_polling;                                  // 借用智能轮询配置段
    match action.unwrap_or("status").to_lowercase().as_str() {    // 默认 action 为 status，忽略大小写
        "status" => {                                             // 状态查询
            println!("Smart polling: {}", if sp.enabled { "enabled" } else { "disabled" }); // 输出开关状态
            println!("  Idle rate: {} Hz", sp.idle_hz);           // 输出空闲轮询率
            println!("  Scan interval: {} ms", sp.scan_interval_ms); // 输出扫描周期
            println!("  Foreground only: {}", sp.foreground_only); // 输出是否仅前台命中
            println!("  Games:");                                 // 游戏规则表头
            for g in &sp.games {                                  // 逐条打印规则
                println!("    - {} -> {} Hz", g.label.as_deref().unwrap_or(&g.process), g.polling_hz); // 优先显示标签，否则显示进程名
            }                                                     // 循环结束
        }                                                         // status 分支结束
        "on" | "off" => {                                         // 开关切换
            let mut cfg = cfg;                                    // 取得配置所有权以便修改
            cfg.smart_polling.enabled = action == Some("on") || action == Some("ON"); // 仅精确 on/ON 为启用
            cfg.save()?;                                          // 持久化回 JSON
            println!("Smart polling {}", if cfg.smart_polling.enabled { "enabled" } else { "disabled" }); // 打印新状态
        }                                                         // on/off 分支结束
        other => return Err(format!("unknown action '{other}'; use status|on|off").into()), // 非法动作报错
    }                                                             // match 结束
    let _ = simulate;                                             // 该子命令不依赖传输层，消费参数避免警告
    Ok(())                                                        // 正常返回
}                                                                 // smartpoll 结束

pub fn open_config() -> Result<(), BoxError> {                    // 用记事本打开配置文件
    let path = Config::path();                                    // 取得 config.json 完整路径
    if !path.exists() {                                           // 文件尚不存在时
        Config::default().save()?;                                // 先生成一份默认配置
    }                                                             // 存在性判断结束
    println!("Config: {}", path.display());                       // 打印配置路径
    ProcessCommand::new("notepad").arg(&path).spawn()?;           // 启动记事本并传入路径
    Ok(())                                                        // 正常返回
}                                                                 // open_config 结束

pub fn selftest() -> Result<(), BoxError> {                       // 对模拟鼠标运行端到端自检
    println!("Running self-test against simulated mouse...\n");   // 打印开始提示
    let mut c = MouseController::new(                             // 构造模拟控制器
        MockTransport::new(commands::consts::PID_HYPERSPEED_WIRELESS), // 使用默认无线 PID
        None,                                                     // 不强制 rate2，按档案自动判断
    );                                                            // 构造结束
    c.refresh()?;                                                 // 刷新全部设备能力
    println!("[ok] Device identified: {}", c.state.product_name); // 输出识别到的设备名
    println!("[ok] Battery: {}%", c.state.battery_percent);       // 输出电量
    println!("[ok] Firmware: {}", c.state.firmware);              // 输出固件版本
    println!("[ok] Initial polling: {} Hz", c.get_polling_hz());  // 输出初始轮询率

    for hz in [125, 500, 1000] {                                  // 逐档验证轮询率写后回读
        let actual = c.set_polling_hz(hz)?;                       // 设置并回读
        assert_eq!(actual, hz, "polling rate readback mismatch"); // 断言回读一致，否则自检失败
        println!("[ok] Polling set/readback: {} Hz", hz);         // 输出通过项
    }                                                             // 轮询循环结束
    c.set_dpi_stages(&[400, 800, 1600, 3200], 0)?;                // 写入四档 DPI 并激活首档
    println!("[ok] DPI stages: {:?}", c.state.dpi_stages);        // 输出 DPI 档位
    c.set_lighting(LightingEffect::Static, Rgb::new(0xff, 0x00, 0x00), 80)?; // 设置静态红色 80% 亮度
    println!("[ok] Lighting static red @ 80%");                   // 输出通过项
    c.set_brightness(50)?;                                        // 单独设置亮度 50%
    println!("[ok] Brightness 50%");                              // 输出通过项
    c.set_low_battery_threshold(15)?;                             // 设置低电量阈值 15%
    println!("[ok] Low-battery threshold 15%");                   // 输出通过项
    c.set_idle_time(300)?;                                        // 设置休眠时间 300 秒
    println!("[ok] Idle time 300s");                              // 输出通过项
    println!("\nSelf-test passed.");                              // 打印全部通过
    Ok(())                                                        // 正常返回
}                                                                 // selftest 结束
