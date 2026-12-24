// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// WinRazer entry point: CLI diagnostics + tray daemon + smart polling daemon. // 程序入口：命令行诊断、托盘守护与智能轮询守护

mod cli;                                                          // 命令行子命令实现（discover/info/poll/dpi/selftest 等）
mod tray;                                                         // 托盘守护进程与智能轮询主循环

use clap::{Parser, Subcommand};                                   // 引入 clap 派生宏，用于声明式解析命令行参数

#[derive(Parser, Debug)]                                          // 自动生成命令行解析器与调试输出
#[command(name = "winrazer", version, about = "Windows Razer mouse control with game-aware smart polling")] // 程序名、版本与帮助描述
struct Args {                                                     // 全局命令行参数
    /// Use the simulated mouse (no hardware required).           // 文档注释：使用模拟鼠标，无需真机
    #[arg(long, global = true)]                                   // --simulate 可在子命令前后任意位置出现
    simulate: bool,                                               // 为 true 时切换到 MockTransport

    /// Increase log verbosity (repeat: -v, -vv).                 // 文档注释：重复 -v 提高日志级别
    #[arg(short, long, action = clap::ArgAction::Count, global = true)] // -v/-vv 统计出现次数
    verbose: u8,                                                  // 0=Info，1=Debug，>=2=Trace

    #[command(subcommand)]                                        // 标记该字段为子命令
    command: Option<Command>,                                     // 未指定子命令时默认运行托盘模式
}

#[derive(Subcommand, Debug)]                                      // 子命令枚举，clap 自动生成 dispatch
enum Command {                                                    // 所有可用子命令
    /// Run the system tray app with smart polling (default when no subcommand). // 默认模式：托盘 + 智能轮询
    Tray,                                                         // 常驻后台并监听游戏进程
    /// Enumerate connected Razer HID devices.                    // 列出已连接的雷蛇 HID 设备
    Discover,                                                     // 打印 VID/PID/序列号/路径
    /// Diagnostic: show each HID collection's feature-report length. // 诊断：显示每个 HID 集合的 Feature Report 长度
    Hidprobe,                                                     // 用于排查真机报文长度差异
    /// Show device information, battery and current polling rate. // 显示设备信息、电量与当前轮询率
    Info,                                                         // 合并查询多项设备状态
    /// Read or set polling rate (Hz): 125, 500, 1000, 2000, 4000, 8000. // 读/写轮询率
    Poll { hz: Option<u32> },                                     // 不传 hz 则读取，传值则设置
    /// Read or set DPI stages, e.g. `dpi 400 800 1600 3200`.     // 读/写多档 DPI
    Dpi { stages: Vec<u32> },                                     // 空参数读取，非空则写入各档
    /// Read battery level (percent).                             // 读取电量百分比
    Battery,                                                      // 查询电池状态
    /// Set an RGB effect: off|static|breathing|spectrum|wave, optional hex colour. // 设置灯效
    Rgb { effect: String, color: Option<String> },                // effect 为效果名，color 为可选十六进制 RGB
    /// Read or set brightness (0-100).                           // 读/写亮度
    Brightness { percent: Option<u32> },                          // 不传则读取，传值则设置
    /// Manage game-aware smart polling: status|on|off.           // 查询或开关智能轮询
    Smartpoll { action: Option<String> },                         // action: status / on / off
    /// Open the config file in Notepad.                          // 用记事本打开配置文件
    Config,                                                       // 方便用户手动检查 JSON
    /// Run a full device self-test against the simulated mouse.  // 对模拟鼠标执行完整自检
    Selftest,                                                     // 验证协议编解码与控制闭环
}

fn main() {                                                       // 程序主入口
    let args = Args::parse();                                     // 解析并校验命令行参数
    env_logger::Builder::new()                                    // 创建日志构建器
        .filter_level(match args.verbose {                        // 根据 -v 次数选择日志级别
            0 => log::LevelFilter::Info,                          // 默认仅输出信息及以上
            1 => log::LevelFilter::Debug,                         // -v 输出调试信息
            _ => log::LevelFilter::Trace,                         // -vv 及以上输出最详细追踪
        })                                                        // 结束日志级别匹配
        .init();                                                  // 初始化全局 logger

    let command = args.command.unwrap_or(Command::Tray);          // 无子命令时默认进入托盘守护模式
    let result = match command {                                  // 按子命令分发到对应实现
        Command::Tray => tray::run(args.simulate),                // 启动托盘与智能轮询服务
        Command::Discover => cli::discover(),                     // 枚举 HID 设备
        Command::Hidprobe => cli::hidprobe(),                     // 探测 HID 报文长度
        Command::Info => cli::info(args.simulate),                // 查询设备综合信息
        Command::Poll { hz } => cli::poll(args.simulate, hz),     // 读取或设置轮询率
        Command::Dpi { stages } => cli::dpi(args.simulate, stages), // 读取或设置 DPI 档位
        Command::Battery => cli::battery(args.simulate),          // 读取电量
        Command::Rgb { effect, color } => cli::rgb(args.simulate, &effect, color.as_deref()), // 设置灯效与颜色
        Command::Brightness { percent } => cli::brightness(args.simulate, percent), // 读取或设置亮度
        Command::Smartpoll { action } => cli::smartpoll(args.simulate, action.as_deref()), // 智能轮询控制
        Command::Config => cli::open_config(),                    // 打开配置文件
        Command::Selftest => cli::selftest(),                     // 运行模拟设备自检
    };                                                            // 分发结束，result 为 Result<(), String>
    if let Err(e) = result {                                      // 若子命令返回错误
        eprintln!("error: {e}");                                  // 向标准错误打印原因
        std::process::exit(1);                                    // 以非零退出码结束进程
    }                                                             // 成功则正常返回
}                                                                 // main 结束
