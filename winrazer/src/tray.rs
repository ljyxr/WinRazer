// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Windows 11 system tray app + background smart polling daemon.  // Windows 11 托盘应用 + 后台智能轮询守护进程
//
// The tray shows current polling rate, battery, and game-switch status, with // 托盘显示当前轮询率、电量与游戏切换状态
// menus for polling rate, DPI, lighting and settings. A dedicated background // 菜单提供轮询率、DPI、灯效与设置入口
// thread runs the SmartPollingEngine at the configured low frequency. // 独立后台线程按配置的低频率驱动 SmartPollingEngine

use winrazer::config::Config;                                     // 引入配置读写
use winrazer::controller::MouseController;                        // 引入鼠标控制器
use winrazer::protocol::commands;                                 // 引入命令常量（如模拟设备 PID）
use winrazer::smart_poll::{EngineAction, SmartPollingEngine};     // 引入智能轮询引擎与动作枚举
use winrazer::transport::mock::MockTransport;                     // 引入模拟传输
use winrazer::transport::{hidwin, TransportError};                // 引入真机 HID 传输与错误类型
use winrazer::VENDOR_ID;                                          // 引入雷蛇 VID 0x1532
use std::sync::atomic::{AtomicBool, Ordering};                    // 引入停止标记与内存序
use std::sync::Arc;                                               // 引入引用计数指针共享停止标记
use std::time::Duration;                                          // 引入休眠时长类型
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu}; // 引入托盘菜单组件
use tray_icon::{Icon, TrayIconBuilder};                           // 引入托盘图标与构建器

type BoxError = Box<dyn std::error::Error>;                       // 统一错误别名，简化 main 返回类型

/// A trait object wrapper so the daemon can drive either transport. // 抽象控制器句柄，使守护线程可驱动真机或模拟链路
trait ControllerHandle: Send {                                    // 要求可跨线程移动（后台线程独占持有）
    fn set_rate(&mut self, hz: u32) -> Result<u32, TransportError>; // 设置轮询率，返回硬件确认值
    fn refresh_rate(&mut self) -> Result<u32, TransportError>;    // 从设备重新读取当前轮询率
    fn rate(&self) -> u32;                                        // 读取本地缓存的轮询率
    fn name(&self) -> String;                                     // 读取设备名称
}

impl ControllerHandle for MouseController<hidwin::WindowsHidDevice> { // 真机 HID 控制器的适配实现
    fn set_rate(&mut self, hz: u32) -> Result<u32, TransportError> { self.set_polling_hz(hz) } // 转发到控制器设置轮询率
    fn refresh_rate(&mut self) -> Result<u32, TransportError> { self.refresh_polling() }       // 转发到控制器刷新轮询率
    fn rate(&self) -> u32 { self.get_polling_hz() }                                            // 返回缓存轮询率
    fn name(&self) -> String { self.state.product_name.clone() }                               // 返回产品名副本
}                                                                 // impl 结束

impl ControllerHandle for MouseController<MockTransport> {        // 模拟控制器的适配实现
    fn set_rate(&mut self, hz: u32) -> Result<u32, TransportError> { self.set_polling_hz(hz) } // 同样的接口转发
    fn refresh_rate(&mut self) -> Result<u32, TransportError> { self.refresh_polling() }       // 刷新模拟状态
    fn rate(&self) -> u32 { self.get_polling_hz() }                                            // 返回缓存轮询率
    fn name(&self) -> String { self.state.product_name.clone() }                               // 返回模拟设备名
}                                                                 // impl 结束

fn make_icon(rate_hz: u32, gaming: bool) -> Icon {                 // 用代码绘制 32x32 RGBA 托盘图标，无需外部图片资源
    // A tiny 32x32 RGBA icon drawn in code - no asset files needed. // 纯内存绘制，随 EXE 一起分发
    let size = 32usize;                                           // 图标边长 32 像素
    let mut rgba = vec![0u8; size * size * 4];                    // 分配 32*32*4 字节 RGBA 缓冲区
    let (r, g, b) = if gaming { (0, 255, 100) } else { (200, 220, 210) }; // 游戏命中时整体变绿，其余为浅灰白
    // Draw a rounded "mouse" shape approximated by an ellipse.    // 用椭圆近似鼠标外轮廓
    for y in 0..size {                                            // 逐行扫描
        for x in 0..size {                                        // 逐列扫描
            let dx = (x as f32 - 16.0) / 11.0;                    // 水平归一化坐标，半轴 11
            let dy = (y as f32 - 17.0) / 14.0;                    // 垂直归一化坐标，半轴 14
            if dx * dx + dy * dy <= 1.0 {                         // 落在椭圆内部才绘制
                let idx = (y * size + x) * 4;                     // 计算 RGBA 起始下标
                // Green LED bar whose height encodes the polling tier. // 绿色 LED 条高度表示轮询档位
                let tier = match rate_hz { 0..=249 => 1, 250..=999 => 2, 1000..=1999 => 3, _ => 4 }; // 按轮询率分 4 档
                let bar_height = (tier * 3) as usize;             // 每档 3 像素高度
                if y >= 22 - bar_height && x >= 12 && x <= 20 {   // 在鼠标中下部绘制 LED 条
                    rgba[idx] = 0; rgba[idx + 1] = 255; rgba[idx + 2] = 80; rgba[idx + 3] = 255; // 亮绿色不透明
                } else {                                          // 其余区域用主体色
                    rgba[idx] = r; rgba[idx + 1] = g; rgba[idx + 2] = b; rgba[idx + 3] = 255; // 主体色不透明
                }                                                 // LED 判断结束
            }                                                     // 椭圆判断结束
        }                                                         // 列循环结束
    }                                                             // 行循环结束
    Icon::from_rgba(rgba, size as u32, size as u32)               // 由 RGBA 缓冲区构造托盘图标
        .unwrap_or_else(|_| Icon::from_rgba(vec![0, 200, 0, 255], 1, 1).expect("fallback icon")) // 失败时回退到 1x1 绿色图标
}                                                                 // make_icon 结束

pub fn run(simulate: bool) -> Result<(), BoxError> {              // 托盘模式主入口
    let config = Config::load_or_default();                       // 加载或初始化 JSON 配置
    let mut engine = SmartPollingEngine::new(config.smart_polling.clone()); // 用配置中的智能轮询规则构建引擎
    let stop = Arc::new(AtomicBool::new(false));                  // 创建线程间共享的停止标记

    // Build the controller (real HID or simulator).               // 根据参数选择真机或模拟传输
    let device_name: String;                                      // 保存设备名供托盘提示使用
    #[allow(unused_mut)]                                          // 抑制某些平台下 mut 未使用的警告
    let mut daemon: Box<dyn ControllerHandle> = if simulate {     // 构造 trait 对象以便统一驱动
        let mut c = MouseController::new(                         // 模拟控制器
            MockTransport::new(commands::consts::PID_HYPERSPEED_WIRELESS), // 使用默认 HyperSpeed 无线 PID
            config.force_polling_rate2,                           // 是否强制走 rate2 命令
        );                                                        // 构造结束
        let _ = c.refresh();                                      // 刷新一次模拟设备状态
        device_name = c.state.product_name.clone();               // 记录设备名
        Box::new(c)                                               // 装箱为 trait 对象
    } else {                                                      // 真机分支
        match hidwin::open_best(VENDOR_ID) {                      // 按 VID 打开最合适的雷蛇 HID 设备
            Ok(device) => {                                       // 找到设备
                let mut c = MouseController::new(device, config.force_polling_rate2); // 构造真机控制器
                let _ = c.refresh();                              // 读取初始状态
                device_name = c.state.product_name.clone();       // 记录设备名
                Box::new(c)                                       // 装箱返回
            }                                                     // 成功分支结束
            Err(e) => {                                           // 未找到设备时自动降级到模拟模式
                log::warn!("No Razer mouse found ({e}); running in simulation mode"); // 打印降级提示
                let mut c = MouseController::new(                 // 构造模拟控制器
                    MockTransport::new(commands::consts::PID_HYPERSPEED_WIRELESS), // 模拟 PID
                    config.force_polling_rate2,                   // 沿用 rate2 配置
                );                                                // 构造结束
                let _ = c.refresh();                              // 刷新模拟状态
                device_name = c.state.product_name.clone();       // 记录设备名
                Box::new(c)                                       // 装箱返回
            }                                                     // 降级分支结束
        }                                                         // match 结束
    };                                                            // 控制器构造结束

    // Set initial idle rate from config if smart polling is enabled. // 若智能轮询启用，则先应用空闲轮询率
    if engine.state().current_rate().is_some() {                  // 引擎有当前生效速率时
        let idle = config.smart_polling.idle_hz;                  // 读取配置的空闲轮询率
        if let Err(e) = daemon.set_rate(idle) {                   // 下发给设备
            log::warn!("Could not set initial polling rate: {e}"); // 失败仅警告，不阻断启动
        }                                                         // 设置结果判断结束
    }                                                             // 初始速率判断结束

    // Background daemon thread: drives the smart polling engine.  // 后台守护线程：周期性驱动智能轮询引擎
    let stop_thread = stop.clone();                               // 克隆停止标记供线程使用
    let interval = config.smart_polling.scan_interval_ms.max(200); // 扫描间隔至少 200 ms，防止过度占用 CPU
    let status_rate = engine.state_flag.clone();                  // 克隆引擎状态原子标志（供状态项读取）
    let title_rate = engine.state_flag.clone();                   // 再克隆一份供托盘提示刷新
    std::thread::Builder::new()                                   // 创建命名后台线程
        .name("smart-poll".into())                                // 线程名便于调试与性能分析
        .spawn(move || {                                          // 线程闭包捕获 daemon/engine/stop_thread
            log::info!("Smart polling daemon started (interval {} ms)", interval); // 记录扫描周期
            while !stop_thread.load(Ordering::Relaxed) {          // 未收到停止信号时持续运行
                std::thread::sleep(Duration::from_millis(interval)); // 休眠至下一个扫描周期
                let mouse_rate = daemon.rate();                   // 读取当前缓存的轮询率
                match engine.tick(mouse_rate) {                   // 引擎根据进程状态决策是否切换
                    EngineAction::SetRate(hz) => match daemon.set_rate(hz) { // 需要切换时下发到设备
                        Ok(actual) => log::info!("Polling rate -> {} Hz (confirmed {})", hz, actual), // 记录硬件确认值
                        Err(e) => log::warn!("Failed to set polling rate {hz}: {e}"), // 切换失败仅记录
                    },                                            // SetRate 分支结束
                    EngineAction::None => {}                      // 无需切换，保持当前速率
                }                                                 // tick 结果处理结束
            }                                                     // 主循环结束
            let _ = daemon.refresh_rate();                        // 退出前从设备回读一次真实速率
            let _ = status_rate;                                  // 显式消费克隆的原子标志，避免未使用警告
        })?;                                                      // 线程创建失败则向上传播错误

    // Build the tray menu.                                        // 构建托盘右键菜单
    let menu = Menu::new();                                       // 创建菜单对象
    let status_item = MenuItem::new("Status: starting", false, None); // 只读状态文本项，初始为启动中
    let poll_menu = Submenu::new("Polling rate", true);           // 轮询率子菜单
    let rates = [125u32, 250, 500, 1000, 2000, 4000, 8000];       // 支持的轮询率档位
    let mut rate_items = Vec::new();                              // 保存菜单项与 Hz 的映射（备用）
    for hz in rates {                                             // 为每个档位生成菜单项
        let item = MenuItem::new(format!("{hz} Hz"), true, None); // 创建可点击菜单项
        poll_menu.append(&item)?;                                 // 添加到子菜单
        rate_items.push((hz, item));                              // 记录映射关系
    }                                                             // 循环结束
    let smart_item = MenuItem::new("Smart polling: ON", true, None); // 智能轮询开关项
    let dpi_item = MenuItem::new("Cycle DPI stage", true, None);  // 切换下一档 DPI 菜单项
    let config_item = MenuItem::new("Open config…", true, None);  // 打开配置文件菜单项
    let quit_item = MenuItem::new("Quit", true, None);            // 退出程序菜单项
    menu.append(&status_item)?;                                   // 加入状态项
    menu.append(&PredefinedMenuItem::separator())?;               // 加入分隔线
    menu.append(&poll_menu)?;                                     // 加入轮询率子菜单
    menu.append(&smart_item)?;                                    // 加入智能轮询开关
    menu.append(&dpi_item)?;                                      // 加入 DPI 切换项
    menu.append(&PredefinedMenuItem::separator())?;               // 加入分隔线
    menu.append(&config_item)?;                                   // 加入打开配置
    menu.append(&quit_item)?;                                     // 加入退出项

    let icon = make_icon(config.smart_polling.idle_hz, false);    // 按空闲轮询率生成初始图标
    let tray = TrayIconBuilder::new()                             // 创建托盘图标构建器
        .with_menu(Box::new(menu))                                // 绑定右键菜单
        .with_tooltip("WinRazer - starting…")                     // 设置初始悬浮提示
        .with_icon(icon)                                          // 设置初始图标
        .build()?;                                                // 构建托盘图标（失败则传播错误）

    // Menu event loop (runs on the main thread). TrayIcon is not Send, so the // 菜单事件循环运行在主线程，因为 TrayIcon 不是 Send
    // tooltip is refreshed here rather than in a background thread. // 因此悬浮提示在此刷新，而非后台线程
    let event_rx = MenuEvent::receiver();                         // 获取全局菜单事件接收端
    let mut last_rate = 0u64;                                     // 记录上次显示的轮询率，避免重复刷新
    let mut last_title_tick = std::time::Instant::now();          // 记录上次定时刷新时间
    loop {                                                        // 主线程事件循环
        let rate = title_rate.load(Ordering::Relaxed);            // 读取引擎当前轮询率
        if rate != last_rate || last_title_tick.elapsed() >= Duration::from_secs(2) { // 速率变化或每 2 秒刷新提示
            last_rate = rate;                                     // 更新缓存速率
            last_title_tick = std::time::Instant::now();          // 重置计时器
            let _ = tray.set_tooltip(Some(&format!("WinRazer - {} - {} Hz", device_name, rate))); // 更新悬浮文字
        }                                                         // 刷新判断结束
        if let Ok(event) = event_rx.try_recv() {                  // 非阻塞检查是否有菜单点击事件
            let id = event.id;                                    // 取出被点击项的 ID
            if id == quit_item.id() {                             // 用户点击退出
                stop.store(true, Ordering::Relaxed);              // 通知后台线程停止
                break;                                            // 跳出事件循环
            }                                                     // 退出判断结束
            if id == config_item.id() {                           // 用户点击打开配置
                let _ = std::process::Command::new("notepad").arg(Config::path()).spawn(); // 用记事本打开 JSON
            }                                                     // 配置判断结束
            if id == smart_item.id() {                            // 用户点击智能轮询开关
                log::info!("Smart polling toggle requested");     // 记录操作日志
                // Toggle by rewriting config; the daemon picks up settings on restart. // 通过改写配置切换，重启后守护线程读取新值
                let mut cfg = Config::load_or_default();          // 重新加载最新配置，避免覆盖其他改动
                cfg.smart_polling.enabled = !cfg.smart_polling.enabled; // 翻转启用开关
                let _ = cfg.save();                               // 保存回磁盘
            }                                                     // 开关判断结束
        }                                                         // 事件处理结束
        std::thread::sleep(Duration::from_millis(100));           // 100 ms 轮询一次事件，CPU 占用极低
    }                                                             // 事件循环结束

    status_item.set_text("Stopped");                              // 更新状态项为已停止
    Ok(())                                                        // 正常返回
}                                                                 // run 结束
