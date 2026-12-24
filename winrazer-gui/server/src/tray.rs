// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Windows taskbar tray icon for the WinRazer GUI server.          // WinRazer GUI 服务端的 Windows 任务栏托盘图标
//
// Double-click the tray icon to open the main console; right-click for the    // 双击托盘图标打开主界面；右键弹出菜单
// popup menu with "主界面" and "退出".                             // 包含「主界面」与「退出」两项

use std::sync::atomic::{AtomicBool, Ordering};                    // 引入原子布尔与内存序
use std::sync::Arc;                                               // 引入引用计数指针
use std::time::{Duration, Instant};                               // 引入时长与时间点类型
use tray_icon::menu::{Menu, MenuEvent, MenuItem};                 // 引入菜单组件
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent}; // 引入托盘图标与事件类型

use crate::{build_status, desktop, AppState};                     // 引入应用状态、桌面窗口与状态构建函数

/// Official Razer Synapse 4 tray icon (32x32), extracted from     // 从雷云安装目录提取并内嵌的官方 32x32 托盘图标
/// `C:\Program Files\Razer\RazerAppEngine\Apps\Synapse\icon.ico` and embedded // 内嵌后即使卸载雷云托盘也能正常显示
/// so the tray works even if Synapse is uninstalled.
fn synapse_icon() -> Icon {                                       // 懒加载并缓存官方图标
    static ICON: std::sync::OnceLock<Icon> = std::sync::OnceLock::new(); // 进程内只解码一次
    ICON.get_or_init(|| {                                         // 首次调用执行解码闭包
        let decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!("assets/synapse_tray.png"))); // 从内嵌 PNG 字节构造解码器
        let mut reader = decoder.read_info().expect("embedded Synapse icon PNG"); // 读取 PNG 头信息
        let mut buf = vec![0u8; reader.output_buffer_size()];     // 按输出缓冲区大小分配内存
        let info = reader.next_frame(&mut buf).expect("decode Synapse icon PNG"); // 解码第一帧
        let rgba = buf[..info.buffer_size()].to_vec();            // 截取有效 RGBA 字节
        Icon::from_rgba(rgba, info.width, info.height)            // 构造托盘图标
            .unwrap_or_else(|_| Icon::from_rgba(vec![0, 200, 0, 255], 1, 1).expect("fallback icon")) // 失败回退 1x1 绿色
    })                                                            // 缓存获取结束
    .clone()                                                      // 克隆图标返回（Icon 可克隆）
}                                                                 // synapse_icon 结束

pub fn open_console(_url: &str) {                                 // 打开/聚焦主界面（兼容旧签名，忽略 URL）
    // Show/focus the native WebView2 desktop window instead of a browser tab. // 显示原生 WebView2 窗口而非浏览器标签页
    desktop::show_window();                                       // 向 UI 线程投递显示消息
}                                                                 // open_console 结束

/// Dispatch Win32 messages for the hidden `tray_icon_app` window created on   // 为当前线程上 tray-icon 创建的隐藏窗口派发 Win32 消息
/// this thread. `tray-icon` 0.14 registers a WndProc but does NOT run a message // tray-icon 0.14 只注册 WndProc 而不自带消息泵
/// pump; without this, Windows never delivers tray clicks or context menus.    // 缺少它时 Windows 不会投递托盘点击与右键菜单
#[cfg(windows)]                                                   // 仅 Windows 平台编译
fn pump_messages() {                                              // 非阻塞排空当前线程消息队列
    use windows::Win32::UI::WindowsAndMessaging::{                // 引入 Win32 消息 API
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, // 取消息/翻译/派发/消息结构/移除标志
    };                                                            // 引入结束
    let mut msg = MSG::default();                                 // 准备接收消息的结构体
    unsafe {                                                      // Win32 调用需要 unsafe
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { // 非阻塞取出任意窗口消息
            let _ = TranslateMessage(&msg);                       // 翻译键盘消息（如需要）
            let _ = DispatchMessageW(&msg);                       // 派发到对应 WndProc
        }                                                         // 队列排空结束
    }                                                             // unsafe 结束
}                                                                 // pump_messages 结束

pub fn spawn(                                                     // 在独立线程启动托盘监听
    url: String,                                                  // WebView2 加载地址（保留参数兼容）
    state: Arc<AppState>,                                         // 共享应用状态，用于刷新提示
    shutdown: Arc<AtomicBool>,                                    // 全局退出标志
) -> Result<(), Box<dyn std::error::Error>> {                     // 线程创建失败则返回错误
    std::thread::Builder::new()                                   // 创建命名线程
        .name("winrazer-tray".into())                             // 线程名便于调试
        .spawn(move || {                                          // 线程闭包捕获参数
            if let Err(e) = run(url, state, shutdown) {           // 执行托盘主循环
                log::warn!("Tray icon stopped: {e}");             // 异常退出仅告警
            }                                                     // 结果判断结束
        })?;                                                      // 线程启动失败传播错误
    Ok(())                                                        // 启动成功
}                                                                 // spawn 结束

fn run(                                                           // 托盘线程主循环
    url: String,                                                  // 传给 open_console 的地址（未直接使用）
    state: Arc<AppState>,                                         // 共享状态
    shutdown: Arc<AtomicBool>,                                    // 退出标志
) -> Result<(), Box<dyn std::error::Error>> {                     // 正常退出返回 Ok
    let tooltip = format!("WinRazer - {} Hz", build_status(&state).polling_hz); // 初始悬浮提示含轮询率

    let menu = Menu::new();                                       // 创建右键菜单
    let open_item = MenuItem::new("主界面", true, None);          // 「主界面」菜单项
    let quit_item = MenuItem::new("退出", true, None);            // 「退出」菜单项
    menu.append(&open_item)?;                                     // 添加主界面项
    menu.append(&quit_item)?;                                     // 添加退出项

    let tray = TrayIconBuilder::new()                             // 创建托盘图标
        .with_menu(Box::new(menu))                                // 绑定右键菜单
        .with_tooltip(&tooltip)                                   // 设置初始提示
        .with_icon(synapse_icon())                                // 设置官方雷云图标
        .with_menu_on_left_click(false)                           // 左键不弹菜单（留给双击打开主界面）
        .build()?;                                                // 构建托盘图标
    log::info!("Tray icon created (tooltip: {tooltip})");         // 记录创建成功

    let menu_rx = MenuEvent::receiver();                          // 获取菜单事件接收端
    let tray_rx = TrayIconEvent::receiver();                      // 获取托盘图标事件接收端
    let mut last_tick = Instant::now() - Duration::from_secs(3);  // 预置 3 秒前，使首次循环立即刷新提示
    let mut last_left_click: Option<Instant> = None;              // 记录上次左键抬起时间，用于双击判定

    loop {                                                        // 托盘事件循环
        #[cfg(windows)]                                           // 仅 Windows 需要
        pump_messages();                                          // 排空 Win32 消息，驱动托盘 WndProc
        if let Ok(event) = menu_rx.try_recv() {                   // 非阻塞检查菜单事件
            let id = event.id;                                    // 取出被点击项 ID
            log::info!("Tray menu event: {:?}", id);              // 记录菜单操作
            if id == quit_item.id() {                             // 点击「退出」
                shutdown.store(true, Ordering::Relaxed);          // 设置全局退出标志
                desktop::quit_app();                              // 通知主线程释放 WebView2 并退出
                break;                                            // 结束托盘循环
            }                                                     // 退出判断结束
            if id == open_item.id() {                             // 点击「主界面」
                open_console(&url);                               // 显示原生窗口
            }                                                     // 主界面判断结束
        }                                                         // 菜单事件处理结束
        while let Ok(ev) = tray_rx.try_recv() {                   // 排空所有托盘图标事件
            if let TrayIconEvent::Click {                         // 匹配点击事件
                button: MouseButton::Left,                        // 左键
                button_state: MouseButtonState::Up,               // 抬起阶段
                ..                                                // 忽略坐标等字段
            } = ev                                                // 模式匹配结束
            {                                                     // 左键抬起分支
                // tray-icon 0.14 does not expose WM_LBUTTONDBLCLK, so detect a // 0.14 未暴露 WM_LBUTTONDBLCLK
                // double-click as two left-button-up events within 500 ms.     // 用 500 ms 内两次左键抬起模拟双击
                let now = Instant::now();                         // 当前时间
                let is_double = last_left_click                   // 上次点击时间
                    .map(|prev| now.duration_since(prev) <= Duration::from_millis(500)) // 间隔不超过 500 ms
                    .unwrap_or(false);                            // 无上次点击则非双击
                log::info!("Tray left-up (double={is_double})");  // 记录双击判定
                last_left_click = if is_double { None } else { Some(now) }; // 双击后清空，否则记录本次
                if is_double {                                    // 判定为双击
                    open_console(&url);                           // 显示主界面
                }                                                 // 双击判断结束
            }                                                     // 点击匹配结束
        }                                                         // 托盘事件循环结束
        if last_tick.elapsed() >= Duration::from_secs(2) {        // 每 2 秒刷新悬浮提示
            last_tick = Instant::now();                           // 重置计时
            let st = build_status(&state);                        // 构建当前设备与轮询状态
            let gaming = st.smart_state.starts_with("Gaming");    // 判断是否命中游戏
            let text = format!("WinRazer - {} - {} Hz{}", st.product_name, st.polling_hz, // 提示文本
                if gaming { " (游戏)" } else { "" });             // 游戏态追加标记
            let _ = tray.set_tooltip(Some(&text));                // 更新悬浮提示，忽略失败
        }                                                         // 定时刷新结束
        std::thread::sleep(Duration::from_millis(20));            // 20 ms 休眠，CPU 占用极低且响应及时
    }                                                             // 事件循环结束
    Ok(())                                                        // 正常返回
}                                                                 // run 结束
