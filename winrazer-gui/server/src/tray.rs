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

// --- Win32 tray balloon (Shell_NotifyIconW NIF_INFO) ------------------------- // --- Win32 托盘气泡通知（Shell_NotifyIconW NIF_INFO） ---
// `tray-icon` 0.14 does not expose a notification API. Calling Shell_NotifyIconW // tray-icon 0.14 不提供通知接口。直接向托盘图标所属的隐藏窗口
// with the hidden `tray_icon_app` window owned by our tray icon shows a native // 发送 NIF_INFO 即可弹出 Windows 原生任务栏气泡提醒，
// taskbar balloon without spawning a toast helper process or adding dependencies. // 无需额外进程或依赖，保持单 EXE 低开销。
#[cfg(windows)]                                                   // 仅 Windows 平台编译
#[repr(C)]                                                        // 与 C 结构体内存布局保持一致
struct NotifyIconDataW {                                          // NOTIFYICONDATAW 最小兼容布局（x86/x64）
    cb_size: u32,                                                 // cbSize：结构体大小
    h_wnd: isize,                                                 // hWnd：接收回调的窗口句柄
    u_id: u32,                                                    // uID：托盘图标 ID（本进程仅 1 个，为 1）
    u_flags: u32,                                                 // uFlags：有效字段掩码
    u_callback_message: u32,                                      // uCallbackMessage：回调消息号
    h_icon: isize,                                                // hIcon：图标句柄
    sz_tip: [u16; 128],                                           // szTip：悬浮提示
    dw_state: u32,                                                // dwState：图标状态
    dw_state_mask: u32,                                           // dwStateMask：状态掩码
    sz_info: [u16; 256],                                          // szInfo：气泡正文
    u_timeout: u32,                                               // uTimeout：显示时长（Vista+ 忽略）
    sz_info_title: [u16; 64],                                     // szInfoTitle：气泡标题
    dw_info_flags: u32,                                           // dwInfoFlags：气泡图标标志
    guid_item: [u8; 16],                                          // guidItem：GUID 占位
    h_balloon_icon: isize,                                        // hBalloonIcon：自定义气泡图标
}                                                                 // 结构体定义结束

#[cfg(windows)]                                                   // 仅 Windows 平台编译
#[link(name = "user32")]                                          // FindWindowW 位于 user32.dll
extern "system" {                                                 // 声明系统函数
    fn FindWindowW(class_name: *const u16, window_name: *const u16) -> isize; // 按窗口类名查找句柄
}                                                                 // 声明结束

#[cfg(windows)]                                                   // 仅 Windows 平台编译
#[repr(C)]                                                        // 与 C 结构体内存布局保持一致
struct NotifyIconIdentifier {                                     // NOTIFYICONIDENTIFIER：用于探测托盘图标 ID
    cb_size: u32,                                                 // cbSize
    h_wnd: isize,                                                 // hWnd
    u_id: u32,                                                    // uID
    guid_item: [u8; 16],                                          // guidItem
}                                                                 // 结构体定义结束

#[cfg(windows)]                                                   // 仅 Windows 平台编译
#[repr(C)]                                                        // 与 C 结构体内存布局保持一致
struct Rect {                                                     // RECT：接收图标位置
    left: i32,                                                    // left
    top: i32,                                                     // top
    right: i32,                                                   // right
    bottom: i32,                                                  // bottom
}                                                                 // 结构体定义结束

#[cfg(windows)]                                                   // 仅 Windows 平台编译
#[link(name = "shell32")]                                         // Shell_NotifyIconW 位于 shell32.dll
extern "system" {                                                 // 声明系统函数
    fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconDataW) -> i32; // 修改/通知托盘图标
    fn Shell_NotifyIconGetRect(id: *const NotifyIconIdentifier, rect: *mut Rect) -> i32; // 查询图标是否存在
}                                                                 // 声明结束

#[cfg(windows)]                                                   // 仅 Windows 平台编译
const NIM_MODIFY: u32 = 0x0000_0001;                              // 修改已有托盘图标
#[cfg(windows)]                                                   // 仅 Windows 平台编译
const NIF_INFO: u32 = 0x0000_0020;                                // 显示气泡通知
#[cfg(windows)]                                                   // 仅 Windows 平台编译
const NIIF_WARNING: u32 = 0x0000_0002;                            // 气泡显示警告图标

#[cfg(windows)]                                                   // 仅 Windows 平台编译
fn copy_utf16(src: &str, dst: &mut [u16]) {                       // 将 UTF-8 文本安全拷入定长 UTF-16 缓冲区
    for (slot, unit) in dst.iter_mut().zip(src.encode_utf16()) {  // 逐字符填充，末尾自动留 0
        *slot = unit;                                             // 写入 UTF-16 码元
    }                                                             // 循环结束
}                                                                 // copy_utf16 结束

#[cfg(windows)]                                                   // 仅 Windows 平台编译
fn escape_xml(input: &str) -> String {                            // 转义 Toast XML 文本中的特殊字符
    let mut out = String::with_capacity(input.len());             // 预分配输出缓冲区
    for ch in input.chars() {                                     // 逐字符扫描
        match ch {                                                // 按字符分支转义
            '&' => out.push_str("&amp;"),                         // 与号
            '<' => out.push_str("&lt;"),                          // 小于号
            '>' => out.push_str("&gt;"),                          // 大于号
            '"' => out.push_str("&quot;"),                        // 双引号
            '\'' => out.push_str("&apos;"),                       // 单引号
            _ => out.push(ch),                                    // 其余原样保留
        }                                                         // 分支结束
    }                                                             // 循环结束
    out                                                           // 返回转义后的文本
}                                                                 // escape_xml 结束

/// Show a modern Windows 10/11 taskbar toast notification.        // 弹出 Windows 10/11 现代任务栏通知
/// Windows 11 silently discards legacy Shell_NotifyIconW NIF_INFO // Windows 11 会静默丢弃旧式 Shell_NotifyIconW 气泡，
/// balloons (returns TRUE without creating any notification), so  // 虽返回成功却不产生任何通知，因此改用 WinRT Toast，
/// WinRT toast is the reliable path for the taskbar alert.        // 这是任务栏提醒的可靠通道。
#[cfg(windows)]                                                   // 仅 Windows 平台编译
fn show_winrt_toast(title: &str, body: &str) -> bool {            // 发送原生 Toast 通知
    use windows_toast::{                                          // 引入 windows 0.58 WinRT 绑定
        core::HSTRING,                                            // WinRT 字符串类型
        Data::Xml::Dom::XmlDocument,                              // XML 文档类型
        UI::Notifications::{ToastNotification, ToastNotificationManager}, // Toast 通知类型
        Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED}, // COM 初始化
    };                                                            // 引入结束

    // Toast activation requires COM to be initialized on the calling thread. // Toast 激活要求当前线程已初始化 COM
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }; // 初始化多线程套间
    let com_owned = hr.is_ok();                                   // 仅当本线程首次初始化时才需要反初始化
    let result = (|| -> windows_toast::core::Result<()> {         // 在闭包内执行 WinRT 调用
        let xml = format!(                                        // 构造标准 ToastText02 模板 XML
            "<toast scenario=\"reminder\"><visual><binding template=\"ToastText02\">\
             <text id=\"1\">{}</text><text id=\"2\">{}</text>\
             </binding></visual></toast>",                        // 模板结束
            escape_xml(title),                                    // 转义标题
            escape_xml(body),                                     // 转义正文
        );                                                        // XML 构造结束
        let doc = XmlDocument::new()?;                            // 创建空 XML 文档
        doc.LoadXml(&HSTRING::from(&xml))?;                       // 载入 Toast XML
        let toast = ToastNotification::CreateToastNotification(&doc)?; // 构造 Toast 通知对象
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from("WinRazer"))?; // 绑定 WinRazer 应用标识
        notifier.Show(&toast)                                     // 弹出任务栏通知
    })();                                                         // 闭包执行结束
    if com_owned {                                                // 若由本函数初始化 COM
        unsafe { CoUninitialize() };                              // 对称释放 COM 套间
    }                                                             // 释放结束
    match result {                                                // 处理发送结果
        Ok(()) => true,                                           // Toast 发送成功
        Err(e) => {                                               // 发送失败
            log::warn!("WinRT toast notification failed: {e}");   // 记录错误便于排查
            false                                                 // 交由调用方回退到旧式气泡
        }                                                         // 失败分支结束
    }                                                             // 匹配结束
}                                                                 // show_winrt_toast 结束

/// Show a low-battery alert on the taskbar.                       // 在任务栏弹出低电量提醒
/// Prefers modern WinRT toast (Windows 10/11) and falls back to   // 优先使用现代 WinRT Toast（Win10/11），
/// legacy Shell_NotifyIconW balloon on older systems.             // 老系统回退到旧式托盘气泡
pub fn show_low_battery_balloon(title: &str, body: &str) {        // 弹出低电量提醒
    #[cfg(windows)]                                               // 仅 Windows 平台执行
    {
        if show_winrt_toast(title, body) {                        // 先尝试现代 Toast 通知
            log::info!("Low-battery taskbar toast shown: true ({body})"); // 记录成功日志
            return;                                               // 成功则直接返回，避免重复弹窗
        }                                                         // 失败则继续旧式气泡兜底
        let class: Vec<u16> = "tray_icon_app\0".encode_utf16().collect(); // tray-icon 创建的隐藏窗口类名
        let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) }; // 查找该窗口句柄
        if hwnd == 0 {                                            // 未找到（如 --no-tray）
            log::debug!("No tray window for low-battery balloon"); // 记录调试信息
            return;                                               // 提前返回
        }                                                         // 查找判断结束
        // Discover the actual tray icon uID: tray-icon 0.14 consumes one COUNTER // 探测真实 uID：tray-icon 0.14 构建器与实现各取一次计数，
        // value in TrayIconBuilder::new and another in the platform impl, so the // 因此本进程图标 ID 通常为 2；动态查询可兼容不同版本
        // first icon is usually 2 rather than 1.                                 // 而不依赖写死的编号
        let mut uid = 2u32;                                       // 缺省使用 tray-icon 0.14 的首个 ID
        for candidate in 1..=16u32 {                              // 遍历可能的图标 ID
            let mut ident: NotifyIconIdentifier = unsafe { std::mem::zeroed() }; // 零初始化查询结构
            ident.cb_size = std::mem::size_of::<NotifyIconIdentifier>() as u32; // 填写大小
            ident.h_wnd = hwnd;                                   // 绑定托盘窗口
            ident.u_id = candidate;                               // 候选 ID
            let mut rect: Rect = unsafe { std::mem::zeroed() };   // 接收图标矩形
            if unsafe { Shell_NotifyIconGetRect(&ident, &mut rect) } == 0 { // S_OK 表示存在该图标
                uid = candidate;                                  // 命中真实 ID
                break;                                            // 停止探测
            }                                                     // 查询判断结束
        }                                                         // 探测循环结束
        let mut nid: NotifyIconDataW = unsafe { std::mem::zeroed() }; // 零初始化 NOTIFYICONDATAW
        nid.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32; // 填写结构体大小
        nid.h_wnd = hwnd;                                         // 绑定托盘窗口
        nid.u_id = uid;                                           // 使用探测到的真实 uID
        nid.u_flags = NIF_INFO;                                   // 仅更新气泡通知字段，不干扰图标/提示
        nid.u_timeout = 10_000;                                   // 请求显示约 10 秒
        nid.dw_info_flags = NIIF_WARNING;                         // 使用警告图标引起注意
        copy_utf16(title, &mut nid.sz_info_title);                // 填充标题
        copy_utf16(body, &mut nid.sz_info);                       // 填充正文
        let ok = unsafe { Shell_NotifyIconW(NIM_MODIFY, &mut nid) } != 0; // 发送气泡通知
        log::info!("Low-battery tray balloon shown: {ok} ({body})"); // 记录结果便于排错
    }                                                             // Windows 分支结束
    #[cfg(not(windows))]                                          // 非 Windows 平台
    {                                                             // 语句块开始
        let _ = (title, body);                                    // 抑制未使用参数警告
    }                                                             // 语句块结束
}                                                                 // show_low_battery_balloon 结束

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
            let threshold = state.config.lock().unwrap().low_battery_alert_percent; // 读取低电量提醒阈值
            let low_batt = threshold > 0 && !st.charging && st.battery_percent <= u32::from(threshold); // 是否处于低电量
            let text = format!("WinRazer - {} - {} Hz{}{}", st.product_name, st.polling_hz, // 提示文本
                if gaming { " (游戏)" } else { "" },              // 游戏态追加标记
                if low_batt { format!(" - 电量 {}%（低电量）", st.battery_percent) } else { String::new() }); // 低电量时追加提示
            let _ = tray.set_tooltip(Some(&text));                // 更新悬浮提示，忽略失败
        }                                                         // 定时刷新结束
        std::thread::sleep(Duration::from_millis(20));            // 20 ms 休眠，CPU 占用极低且响应及时
    }                                                             // 事件循环结束
    Ok(())                                                        // 正常返回
}                                                                 // run 结束
