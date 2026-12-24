// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Native Windows desktop window hosting the embedded Leptos UI via WebView2. // 通过 WebView2 承载内嵌 Leptos UI 的原生 Windows 桌面窗口
// The Axum backend runs on a worker thread; this module owns the UI thread.  // Axum 后端运行在工作线程，本模块独占 UI(STA) 线程

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};       // 引入原子布尔与原子指针存储
use std::sync::Arc;                                               // 引入引用计数指针

use webview2_com::{                                               // 引入 webview2-com 异步回调与 COM 接口
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler, // 环境与控制器创建完成回调
    Microsoft::Web::WebView2::Win32::*, NavigationCompletedEventHandler, // WebView2 Win32 接口与导航完成回调
};
use windows::{                                                    // 引入 windows crate
    core::{w, BOOL, HRESULT, Interface, PCSTR, PCWSTR},           // 宽字符串字面量、布尔、HRESULT、接口与字符指针
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},        // 窗口句柄、消息参数与矩形
        Graphics::Gdi::{                                          // GDI 位图与图标构造 API
            CreateBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, BITMAPINFO,
            BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        },
        Graphics::Dwm::{                                          // DWM 窗口视觉属性 API
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR,
            DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
        },
        System::{
            Com::{CoInitializeEx, COINIT_APARTMENTTHREADED},      // COM 初始化（单线程套间，WebView2 要求）
            LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW}, // 动态加载内嵌的 WebView2Loader.dll
        },
        UI::{
            HiDpi::{SetProcessDpiAwareness, PROCESS_PER_MONITOR_DPI_AWARE}, // 高 DPI 感知，避免窗口模糊
            WindowsAndMessaging::{                                // Win32 窗口管理与消息 API
                self, CreateIconIndirect, GetClassNameW, HICON, ICONINFO, MINMAXINFO,
                WM_GETMINMAXINFO, WM_SETICON, ICON_BIG, ICON_SMALL, WS_MAXIMIZEBOX,
                WS_OVERLAPPEDWINDOW, WS_THICKFRAME,
            },
        },
    },
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>; // 统一错误别名

fn com_fail() -> windows::core::Error {                            // 构造通用 COM 失败错误
    windows::core::Error::from(windows::core::HRESULT(-2147467259)) // E_FAIL = 0x80004005
}                                                                 // com_fail 结束

const WM_APP_SHOW: u32 = WindowsAndMessaging::WM_APP + 1;         // 自定义消息：显示并聚焦主窗口（跨线程/跨进程）
const WM_APP_QUIT: u32 = WindowsAndMessaging::WM_APP + 2;         // 自定义消息：优雅退出应用

/// Fixed window width (outer pixels): keeps the 450px app content centered with // 固定窗口外宽，使 450px 内容居中且无横向滚动条
/// no horizontal scrollbar, while allowing vertical resizing only. // 仅允许纵向调整高度
const FIXED_WINDOW_WIDTH: i32 = 480;                              // 固定外框宽度 480px（含边框）
/// Background color of the Leptos UI (#0e0f12) in COLORREF (0x00BBGGRR). // 标题栏/边框颜色，与 Leptos UI 背景 #0e0f12 一致
const CAPTION_BG: u32 = 0x0012_0f0e;                              // COLORREF 为 0x00BBGGRR，故 RGB=#0e0f12
/// Foreground text color (#ecf0f1) in COLORREF (0x00BBGGRR).     // 标题文字颜色 #ecf0f1
const CAPTION_TEXT: u32 = 0x00f1_f0ec;                            // COLORREF 0x00BBGGRR

static MAIN_HWND: AtomicUsize = AtomicUsize::new(0);              // 全局主窗口句柄（usize 原子存储，0 表示未创建）

/// Bring the main desktop window to the foreground (tray double-click / "主界面"). // 从托盘双击或菜单唤醒主窗口
pub fn show_window() {                                            // 向 UI 线程投递显示消息（不能跨线程直接操作 COM）
    let hwnd = MAIN_HWND.load(Ordering::Relaxed);                 // 读取主窗口句柄
    if hwnd != 0 {                                                // 窗口仍存在
        unsafe {                                                  // Win32 调用
            let h = HWND(hwnd as *mut core::ffi::c_void);         // 还原 HWND
            // Let the UI (STA) thread create the WebView2 controller if needed. // 由 UI(STA) 线程按需重建 WebView2 控制器
            let _ = WindowsAndMessaging::PostMessageW(             // 异步投递显示消息
                Some(h),                                          // 目标窗口
                WM_APP_SHOW,                                      // 消息 ID
                WPARAM::default(),                                // 附加参数 0
                LPARAM::default(),                                // 附加参数 0
            );                                                    // 投递结束
        }                                                         // unsafe 结束
    }                                                             // 句柄判断结束
}                                                                 // show_window 结束

/// Focus the window of an already-running WinRazer instance (cross-process). // 跨进程聚焦已运行的 WinRazer 实例
pub fn show_existing() {                                          // 用于单实例检测时发现已有进程
    unsafe extern "system" fn enum_cb(hwnd: HWND, _: LPARAM) -> windows::core::BOOL { // 枚举顶层窗口回调
        let mut buf = [0u16; 128];                                // 接收类名的 UTF-16 缓冲区
        let n = GetClassNameW(hwnd, &mut buf);                    // 取得窗口类名长度
        if n > 0 && String::from_utf16_lossy(&buf[..(n as usize).min(128)]) == "WinRazerDesktopApp" { // 匹配本程序窗口类
            let _ = WindowsAndMessaging::PostMessageW(             // 投递显示消息
                Some(hwnd),                                       // 目标窗口
                WM_APP_SHOW,                                      // 显示消息
                WPARAM::default(),                                // 参数 0
                LPARAM::default(),                                // 参数 0
            );                                                    // 投递结束
        }                                                         // 类名判断结束
        true.into()                                               // 返回 true 继续枚举
    }                                                             // 回调结束
    unsafe {                                                      // 枚举所有顶层窗口
        let _ = WindowsAndMessaging::EnumWindows(Some(enum_cb), LPARAM::default()); // 忽略错误
    }                                                             // unsafe 结束
}                                                                 // show_existing 结束

/// Request graceful shutdown of the desktop window and backend server. // 请求优雅关闭桌面窗口与后端服务
pub fn quit_app() {                                               // 由托盘「退出」调用
    let hwnd = MAIN_HWND.load(Ordering::Relaxed);                 // 读取主窗口句柄
    if hwnd != 0 {                                                // 窗口存在
        unsafe {                                                  // Win32 调用
            let h = HWND(hwnd as *mut core::ffi::c_void);         // 还原 HWND
            let _ = WindowsAndMessaging::PostMessageW(             // 投递退出消息
                Some(h),                                          // 目标窗口
                WM_APP_QUIT,                                      // 退出消息
                WPARAM::default(),                                // 参数 0
                LPARAM::default(),                                // 参数 0
            );                                                    // 投递结束
        }                                                         // unsafe 结束
    } else {                                                      // 窗口未创建（纯后台启动）
        unsafe { WindowsAndMessaging::PostQuitMessage(0) };       // 直接向线程投递退出消息
    }                                                             // 分支结束
}                                                                 // quit_app 结束

struct Desktop {                                                  // UI 线程持有的桌面状态（由窗口 GWLP_USERDATA 指向）
    url: String,                                                  // WebView2 加载的本地 URL
    env: Option<ICoreWebView2Environment>,                        // 复用的 WebView2 环境（含进程级配置）
    controller: Option<ICoreWebView2Controller>,                  // 当前控制器，隐藏到托盘时置 None 释放 Chromium
    webview: Option<ICoreWebView2>,                               // 当前 WebView 实例，与控制器同生命周期
}

impl Desktop {                                                    // 桌面状态管理
    fn new(url: &str) -> Self {                                   // 构造初始状态（未创建 WebView2）
        Self {                                                    // 填充字段
            url: url.to_string(),                                 // 保存 URL
            env: None,                                            // 环境延迟创建
            controller: None,                                     // 控制器延迟创建
            webview: None,                                        // WebView 延迟创建
        }                                                         // 返回新状态
    }                                                             // new 结束

    /// Create the WebView2 controller on demand (UI/STA thread only). // 按需创建 WebView2 控制器（仅 UI/STA 线程）
    /// When the window is hidden in the tray, no Chromium process is kept alive. // 隐藏到托盘时无任何 Chromium 进程存活
    fn ensure_webview(&mut self, hwnd: HWND) -> Result<()> {      // 幂等：已有控制器则直接返回
        if self.controller.is_some() {                            // 控制器已存在
            return Ok(());                                        // 无需重复创建
        }                                                         // 幂等判断结束
        if self.env.is_none() {                                   // 环境尚未创建
            self.env = Some(create_webview_environment()?);       // 创建并缓存环境
        }                                                         // 环境判断结束
        let env = self.env.as_ref().ok_or_else(com_fail)?;        // 取得环境引用
        let controller = create_controller(env, hwnd)?;           // 为窗口创建控制器
        let webview = unsafe { controller.CoreWebView2()? };      // 取得核心 WebView 接口
        unsafe {                                                  // 配置边界、可见性、设置并导航
            let mut rect = RECT::default();                       // 客户区矩形
            let _ = WindowsAndMessaging::GetClientRect(hwnd, &mut rect); // 读取客户区大小
            let _ = controller.SetBounds(rect);                   // 让 WebView 填满客户区
            let _ = controller.SetIsVisible(true);                // 显示 WebView
            let settings = webview.Settings()?;                   // 取得设置对象
            let _ = settings.SetAreDefaultContextMenusEnabled(false); // 禁用默认右键菜单
            let _ = settings.SetAreDevToolsEnabled(false);        // 禁用开发者工具，防止用户误开
            let wide: Vec<u16> = self.url.encode_utf16().chain(std::iter::once(0)).collect(); // URL 转 UTF-16
            webview.Navigate(PCWSTR(wide.as_ptr()))?;             // 导航到本地 Axum 服务
        }                                                         // unsafe 结束
        self.controller = Some(controller);                       // 保存控制器
        self.webview = Some(webview);                             // 保存 WebView
        log::info!("WebView2 controller ready (on demand)");      // 记录按需创建成功
        Ok(())                                                    // 返回成功
    }                                                             // ensure_webview 结束

    /// Tear down the WebView2 controller so Chromium exits while in the tray. // 释放控制器，使 Chromium 在托盘态退出
    fn release_webview(&mut self) {                               // 隐藏或退出时调用
        if let Some(controller) = self.controller.take() {        // 取出所有权，置 None
            let _ = unsafe { controller.Close() };                // 关闭控制器，释放 Chromium 进程
            log::info!("WebView2 controller closed (tray idle)"); // 记录释放
        }                                                         // 控制器判断结束
        self.webview = None;                                      // 清空 WebView 引用，打破循环引用
    }                                                             // release_webview 结束
}                                                                 // impl Desktop 结束

fn app_icon() -> Result<HICON> {                                  // 从内嵌官方 PNG 构造窗口 HICON
    let decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!( // 内嵌雷云托盘 PNG
        "assets/synapse_tray.png"
    )));                                                          // 构造 PNG 解码器
    let mut reader = decoder.read_info()?;                        // 读取 PNG 头
    let mut buf = vec![0u8; reader.output_buffer_size()];         // 分配解码缓冲区
    let info = reader.next_frame(&mut buf)?;                      // 解码首帧
    let rgba = &buf[..info.buffer_size()];                        // 截取有效 RGBA 数据
    let (w, h) = (info.width as i32, info.height as i32);         // 取得宽高

    // Build a 32-bit BGRA DIB (top-down, negative height) from RGBA pixels. // 将 RGBA 转为 Windows 所需的自上而下 BGRA DIB
    let mut bgra = Vec::with_capacity(rgba.len());                // 预分配 BGRA 缓冲区
    for px in rgba.chunks_exact(4) {                              // 每 4 字节一个像素
        bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);    // R 与 B 互换，A 不变
    }                                                             // 转换循环结束
    let mut bmi = BITMAPINFO {                                    // 构造位图信息头
        bmiHeader: BITMAPINFOHEADER {                             // 头字段
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, // 结构体大小
            biWidth: w,                                           // 宽度
            biHeight: -h, // top-down                             // 负高度表示自上而下存储
            biPlanes: 1,                                          // 单平面
            biBitCount: 32,                                       // 32 位色深
            biCompression: BI_RGB.0 as u32,                       // 未压缩 RGB
            biSizeImage: bgra.len() as u32,                       // 图像字节数
            ..Default::default()                                  // 其余字段清零
        },                                                        // 头结束
        bmiColors: [Default::default(); 1],                       // 调色板占位（32 位不用）
    };                                                            // BITMAPINFO 结束
    unsafe {                                                      // GDI 调用需要 unsafe
        let dc = CreateCompatibleDC(None);                        // 创建兼容内存 DC
        let bitmap = CreateBitmap(w, h, 1, 32, Some(bgra.as_ptr() as *const core::ffi::c_void)); // 由 BGRA 创建位图
        let mut pixels = vec![0u8; bgra.len()];                   // GetDIBits 输出缓冲
        GetDIBits(dc, bitmap, 0, h as u32, Some(pixels.as_mut_ptr() as *mut core::ffi::c_void), &mut bmi, DIB_RGB_COLORS); // 规范化位图数据
        let _ = DeleteDC(dc);                                     // 释放内存 DC
        let mask = CreateBitmap(w, h, 1, 1, None);                // 创建 1 位掩码位图（32 位图标透明通道由颜色位图决定）
        let icon = CreateIconIndirect(&ICONINFO {                 // 由颜色位图与掩码构造图标
            fIcon: true.into(),                                   // 标识为图标而非光标
            hbmMask: mask,                                        // 掩码位图
            hbmColor: bitmap,                                     // 颜色位图
            xHotspot: 0,                                          // 热点 X（图标忽略）
            yHotspot: 0,                                          // 热点 Y（图标忽略）
        })?;                                                      // 失败返回错误
        let _ = DeleteObject(bitmap.into());                      // 释放颜色位图（图标已持有副本）
        let _ = DeleteObject(mask.into());                        // 释放掩码位图
        Ok(icon)                                                  // 返回 HICON
    }                                                             // unsafe 结束
}                                                                 // app_icon 结束

extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT { // Win32 窗口过程
    unsafe {                                                      // Win32 回调需要 unsafe
        // Sent during CreateWindowExW, before GWLP_USERDATA is assigned. // WM_GETMINMAXINFO 在 GWLP_USERDATA 赋值前到达
        if msg == WM_GETMINMAXINFO {                              // 限制窗口缩放尺寸
            let info = &mut *(lparam.0 as *mut MINMAXINFO);       // 转为 MINMAXINFO 可变引用
            info.ptMinTrackSize.x = FIXED_WINDOW_WIDTH;           // 最小宽度固定 480
            info.ptMaxTrackSize.x = FIXED_WINDOW_WIDTH;           // 最大宽度固定 480（禁止横向拉伸）
            info.ptMinTrackSize.y = 520;                          // 最小高度 520，避免内容过挤
            return LRESULT::default();                            // 已处理，返回 0
        }                                                         // 尺寸限制结束
        let ptr = WindowsAndMessaging::GetWindowLongPtrW(hwnd, WindowsAndMessaging::GWLP_USERDATA); // 取出 Desktop 指针
        if ptr == 0 {                                             // 尚未绑定状态
            return WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam); // 交给默认过程
        }                                                         // 指针判断结束
        let desktop = &mut *(ptr as *mut Desktop);                // 还原 Desktop 可变引用

        match msg {                                               // 分发窗口消息
            WindowsAndMessaging::WM_SIZE => {                     // 窗口尺寸变化
                if let Some(controller) = &desktop.controller {   // 控制器存在
                    let mut rect = RECT::default();               // 客户区矩形
                    let _ = WindowsAndMessaging::GetClientRect(hwnd, &mut rect); // 读取新客户区
                    let _ = controller.SetBounds(rect);           // 同步 WebView 边界
                }                                                 // 控制器判断结束
                LRESULT::default()                                // 返回 0
            }                                                     // WM_SIZE 结束
            // Closing the window hides it to the tray and releases Chromium; // 关闭按钮隐藏到托盘并释放 Chromium
            // use "退出" to terminate the process.                // 真正退出需点击托盘「退出」
            WindowsAndMessaging::WM_CLOSE => {                    // 用户点击右上角关闭
                let _ = WindowsAndMessaging::ShowWindow(hwnd, WindowsAndMessaging::SW_HIDE); // 隐藏窗口
                desktop.release_webview();                        // 释放 WebView2，降至 0 个 Chromium 进程
                LRESULT::default()                                // 不销毁窗口，返回 0
            }                                                     // WM_CLOSE 结束
            WM_APP_SHOW => {                                      // 托盘唤醒
                if let Err(e) = desktop.ensure_webview(hwnd) {    // 按需重建控制器
                    log::error!("Failed to recreate WebView2 controller: {e}"); // 记录重建失败
                }                                                 // 重建结果结束
                let _ = WindowsAndMessaging::ShowWindow(hwnd, WindowsAndMessaging::SW_RESTORE); // 恢复窗口
                let _ = WindowsAndMessaging::ShowWindow(hwnd, WindowsAndMessaging::SW_SHOW);    // 显示窗口
                let _ = WindowsAndMessaging::SetForegroundWindow(hwnd); // 置前聚焦
                LRESULT::default()                                // 返回 0
            }                                                     // WM_APP_SHOW 结束
            WM_APP_QUIT => {                                      // 托盘退出
                desktop.release_webview();                        // 释放 WebView2
                let _ = WindowsAndMessaging::DestroyWindow(hwnd); // 销毁主窗口
                WindowsAndMessaging::PostQuitMessage(0);          // 结束消息循环
                LRESULT::default()                                // 返回 0
            }                                                     // WM_APP_QUIT 结束
            WindowsAndMessaging::WM_DESTROY => {                  // 窗口销毁
                desktop.release_webview();                        // 兜底释放 WebView2
                WindowsAndMessaging::PostQuitMessage(0);          // 投递退出
                LRESULT::default()                                // 返回 0
            }                                                     // WM_DESTROY 结束
            WindowsAndMessaging::WM_NCDESTROY => {                // 非客户区销毁，最后一条窗口消息
                let _ = WindowsAndMessaging::SetWindowLongPtrW(   // 清空 GWLP_USERDATA
                    hwnd,                                         // 窗口句柄
                    WindowsAndMessaging::GWLP_USERDATA,           // 索引
                    0,                                            // 清零
                );                                                // 清空结束
                drop(Box::from_raw(ptr as *mut Desktop));         // 释放 Box<Desktop>，避免内存泄漏
                LRESULT::default()                                // 返回 0
            }                                                     // WM_NCDESTROY 结束
            _ => WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam), // 其余消息交默认过程
        }                                                         // match 结束
    }                                                             // unsafe 结束
}                                                                 // window_proc 结束

fn create_frame(title: &str, width: i32, height: i32, icon: HICON) -> Result<HWND> { // 创建并美化原生窗口框架
    let class_name = w!("WinRazerDesktopApp");                    // 窗口类名（show_existing 按此查找）
    let title_wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect(); // 标题转 UTF-16
    unsafe {                                                      // Win32 调用
        let wc = WindowsAndMessaging::WNDCLASSW {                 // 窗口类注册结构
            lpfnWndProc: Some(window_proc),                       // 绑定窗口过程
            lpszClassName: class_name,                            // 类名
            hInstance: GetModuleHandleW(None).unwrap_or_default().into(), // 当前进程实例句柄
            ..Default::default()                                  // 其余字段清零
        };                                                        // 结构结束
        let _ = WindowsAndMessaging::RegisterClassW(&wc);         // 注册窗口类（重复注册忽略）
        let hwnd = WindowsAndMessaging::CreateWindowExW(          // 创建窗口
            Default::default(),                                   // 无扩展样式
            class_name,                                           // 窗口类名
            PCWSTR(title_wide.as_ptr()),                          // 标题
            // Dialog-style frame: fixed width, no maximize button at all // 固定宽度且彻底去掉最大化按钮
            // (keeping WS_THICKFRAME makes Windows draw a disabled one).  // 保留 WS_THICKFRAME 会让 Windows 画灰色占位按钮
            WS_OVERLAPPEDWINDOW & !(WS_MAXIMIZEBOX | WS_THICKFRAME), // 清除最大化框与可拉伸边框
            WindowsAndMessaging::CW_USEDEFAULT,                   // 默认 X 位置
            WindowsAndMessaging::CW_USEDEFAULT,                   // 默认 Y 位置
            width,                                                // 宽度 480
            height,                                               // 高度 760
            None,                                                 // 无父窗口
            None,                                                 // 无菜单
            Some(GetModuleHandleW(None).unwrap_or_default().into()), // 所属实例
            None,                                                 // 无附加参数
        )?;                                                       // 失败返回错误
        // Render the native title bar, border and caption text in the exact // 用与 Leptos UI 完全相同的颜色渲染标题栏
        // colors of the Leptos UI so the window looks like one seamless surface. // 使原生标题栏与页面无缝融合
        let dark: u32 = 1;                                        // 启用沉浸式深色模式
        let _ = DwmSetWindowAttribute(                            // 设置 DWM 深色属性
            hwnd,                                                 // 窗口
            DWMWA_USE_IMMERSIVE_DARK_MODE,                        // 属性：沉浸式深色
            &dark as *const u32 as *const core::ffi::c_void,      // 值指针
            std::mem::size_of::<u32>() as u32,                    // 值大小
        );                                                        // 设置结束
        for (attr, color) in [                                    // 逐项设置标题栏/边框/文字颜色
            (DWMWA_CAPTION_COLOR, CAPTION_BG),                    // 标题栏背景
            (DWMWA_BORDER_COLOR, CAPTION_BG),                     // 窗口边框
            (DWMWA_TEXT_COLOR, CAPTION_TEXT),                     // 标题文字
        ] {                                                       // 循环开始
            let _ = DwmSetWindowAttribute(                        // 设置 DWM 属性
                hwnd,                                             // 窗口
                attr,                                             // 当前属性
                &color as *const u32 as *const core::ffi::c_void, // COLORREF 指针
                std::mem::size_of::<u32>() as u32,                // 大小 4 字节
            );                                                    // 设置结束
        }                                                         // 颜色循环结束
        let _ = WindowsAndMessaging::SendMessageW(                // 设置大图标（Alt+Tab/任务栏）
            hwnd,                                                 // 窗口
            WM_SETICON,                                           // 消息：设置图标
            Some(WPARAM(ICON_BIG as usize)),                      // 大图标
            Some(LPARAM(icon.0 as isize)),                        // 图标句柄
        );                                                        // 发送结束
        let _ = WindowsAndMessaging::SendMessageW(                // 设置小图标（标题栏）
            hwnd,                                                 // 窗口
            WM_SETICON,                                           // 消息：设置图标
            Some(WPARAM(ICON_SMALL as usize)),                    // 小图标
            Some(LPARAM(icon.0 as isize)),                        // 图标句柄
        );                                                        // 发送结束
        // Remove SC_MAXIMIZE from the system menu and force DWM to recompute the // 从系统菜单移除 SC_MAXIMIZE 并强制 DWM 重算标题按钮
        // caption buttons; otherwise Windows draws a disabled maximize placeholder. // 否则仍会绘制禁用的最大化占位按钮
        let menu = WindowsAndMessaging::GetSystemMenu(hwnd, false); // 获取系统菜单（不重置）
        let _ = WindowsAndMessaging::DeleteMenu(                  // 删除最大化菜单项
            menu,                                                 // 系统菜单
            WindowsAndMessaging::SC_MAXIMIZE,                     // 最大化命令
            WindowsAndMessaging::MF_BYCOMMAND,                    // 按命令 ID 删除
        );                                                        // 删除结束
        let _ = WindowsAndMessaging::SetWindowPos(                // 触发非客户区重绘
            hwnd,                                                 // 窗口
            None,                                                 // Z 序不变
            0, 0, 0, 0,                                           // 位置尺寸不变
            WindowsAndMessaging::SWP_NOMOVE                       // 不移动
                | WindowsAndMessaging::SWP_NOSIZE                 // 不改尺寸
                | WindowsAndMessaging::SWP_NOZORDER               // 不改 Z 序
                | WindowsAndMessaging::SWP_NOACTIVATE             // 不激活
                | WindowsAndMessaging::SWP_FRAMECHANGED,          // 强制重算边框与标题按钮
        );                                                        // 设置结束
        Ok(hwnd)                                                  // 返回窗口句柄
    }                                                             // unsafe 结束
}                                                                 // create_frame 结束

fn create_webview_environment() -> Result<ICoreWebView2Environment> { // 动态加载内嵌 Loader 并创建 WebView2 环境
    // The WebView2 loader DLL is embedded in this exe and materialized once in // WebView2Loader.dll 内嵌于 EXE，运行时释放到 %APPDATA%\WinRazer
    // %APPDATA%\WinRazer so distribution stays a single self-contained file.  // 从而保持单文件分发
    let dir = winrazer::config::Config::path()                    // 取得 config.json 路径
        .parent()                                                 // 取其父目录
        .map(std::path::Path::to_path_buf)                        // 转为 PathBuf
        .unwrap_or_else(|| std::path::PathBuf::from("."));        // 异常时回退当前目录
    let _ = std::fs::create_dir_all(&dir);                        // 确保目录存在
    let dll_bytes: &[u8] = include_bytes!("assets/WebView2Loader.dll"); // 编译期内嵌 Loader DLL
    let dll_path = dir.join("WebView2Loader.dll");                // 释放目标路径
    let fresh = std::fs::metadata(&dll_path)                      // 检查已有 DLL
        .map(|m| m.len() == dll_bytes.len() as u64)               // 仅按长度判断是否同版本
        .unwrap_or(false);                                        // 缺失视为不新鲜
    if !fresh {                                                   // 首次运行或版本变化
        std::fs::write(&dll_path, dll_bytes)?;                    // 写出 DLL
    }                                                             // 释放判断结束
    let dll_wide: Vec<u16> = dll_path                             // 路径转宽字符串
        .to_string_lossy()                                        // 有损转 UTF-8
        .encode_utf16()                                           // 编码 UTF-16
        .chain(std::iter::once(0))                                // 追加结尾 0
        .collect();                                               // 收集为 Vec
    log::info!("Loading WebView2 loader from {}", dll_path.display()); // 记录 DLL 路径
    let lib = unsafe { LoadLibraryW(PCWSTR(dll_wide.as_ptr())) }?; // 动态加载 DLL
    log::info!("WebView2 loader loaded");                         // 记录加载成功
    let proc = unsafe {                                           // 按导出名查找创建环境的函数
        GetProcAddress(                                           // 取得函数地址
            lib,                                                  // 模块句柄
            PCSTR(b"CreateCoreWebView2EnvironmentWithOptions\0".as_ptr()), // 导出函数名（空结尾）
        )                                                         // 查找结束
    }                                                             // unsafe 结束
    .ok_or_else(com_fail)?;                                       // 找不到返回 E_FAIL
    type CreateEnvFn = unsafe extern "system" fn(                 // 定义导出函数签名
        PCWSTR,                                                   // browserExecutableFolder（可空）
        PCWSTR,                                                   // userDataFolder
        *mut core::ffi::c_void,                                   // ICoreWebView2EnvironmentOptions*
        *mut core::ffi::c_void,                                   // ICreateCoreWebView2EnvironmentCompletedHandler*
    ) -> HRESULT;                                                 // 返回 HRESULT
    let create_env: CreateEnvFn = unsafe { std::mem::transmute(proc) }; // 将裸地址转为函数指针

    let profile_name =                                            // 允许通过环境变量覆盖用户数据目录名
        std::env::var("WINRAZER_WEBVIEW_PROFILE").unwrap_or_else(|_| "WebView2-v4".to_string()); // 默认目录名
    let data_dir = dir.join(profile_name);                        // 完整用户数据目录
    let _ = std::fs::create_dir_all(&data_dir);                   // 确保目录存在
    let wide: Vec<u16> = data_dir                                 // 目录转宽字符串
        .to_string_lossy()                                        // 有损转 UTF-8
        .encode_utf16()                                           // 编码 UTF-16
        .chain(std::iter::once(0))                                // 结尾 0
        .collect();                                               // 收集
    let data_path = PCWSTR(wide.as_ptr());                        // 构造 PCWSTR

    // Full ICoreWebView2EnvironmentOptions v1..v8 implementation from webview2-com. // 使用 crate 提供的完整 v1..v8 选项接口实现
    // A minimal hand-written vtable makes the loader fail with E_INVALIDARG because // 手写精简 vtable 会因缺失高版本接口查询而报 E_INVALIDARG
    // it queries the newer option interfaces (v4..v8).
    let options: ICoreWebView2EnvironmentOptions =               // 构造选项对象
        webview2_com::CoreWebView2EnvironmentOptions::default().into(); // 转换为 COM 接口
    // Software SwiftShader rendering avoids GPU process crashes on virtualized / // SwiftShader 软件渲染避免虚拟机/驱动受限环境 GPU 崩溃
    // driver-limited Windows hosts while keeping hardware acceleration out of the // 同时绕开唯一需要硬件加速的路径
    // only path that uses it.
    // --single-process merges browser/GPU/network/storage/renderer into one       // --single-process 将多进程合并为单一 Chromium 进程
    // Chromium process (6 -> 2 msedgewebview2.exe total, ~160 MB less RAM).       // 总进程从 6 降到 2，内存减少约 160 MB
    // SwiftShader avoids GPU-process crashes on virtualized / driver-limited hosts. // SwiftShader 降低 GPU 进程崩溃风险
    let args = std::env::var("WINRAZER_WEBVIEW_ARGS").unwrap_or_else(|_| { // 支持环境变量覆盖启动参数
        "--no-sandbox --disable-gpu-sandbox --use-angle=swiftshader --disable-features=Vulkan --single-process" // 默认低开销稳定参数
            .to_string()                                          // 转 String
    });                                                           // 参数确定
    let args_wide: Vec<u16> = args.encode_utf16().chain(std::iter::once(0)).collect(); // 转 UTF-16 空结尾
    unsafe {                                                      // 设置 COM 选项
        options.SetAdditionalBrowserArguments(PCWSTR(args_wide.as_ptr()))?; // 写入附加浏览器参数
    }                                                             // unsafe 结束

    let (tx, rx) = std::sync::mpsc::channel();                    // 异步回调 → 同步等待通道
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation( // 将异步创建转为同步等待
        Box::new(move |handler| unsafe {                          // 启动异步操作的闭包
            log::info!("Calling CreateCoreWebView2EnvironmentWithOptions"); // 记录调用
            let hr = create_env(                                  // 调用 DLL 导出函数
                PCWSTR::null(),                                   // 使用系统默认 WebView2 运行时
                data_path,                                        // 用户数据目录
                options.as_raw() as *mut core::ffi::c_void,       // 传 COM 选项裸指针（关键：用 as_raw）
                handler.as_raw() as *mut core::ffi::c_void,       // 传完成回调裸指针
            );                                                    // 调用结束
            HRESULT(hr.0).ok().map_err(webview2_com::Error::WindowsError) // 将 HRESULT 转为 Result
        }),                                                       // 启动闭包结束
        Box::new(move |err, env| {                                // 完成回调闭包
            err?;                                                 // 有错直接向上传递
            let value = env.ok_or_else(com_fail)?;                // 取出环境，缺失报 E_FAIL
            tx.send(value).map_err(|_| com_fail())                // 通过通道发送结果
        }),                                                       // 完成回调结束
    )?;                                                           // 等待异步操作完成
    Ok(rx.recv()?)                                                // 接收创建好的环境
}                                                                 // create_webview_environment 结束

fn create_controller(                                             // 为窗口异步创建 WebView2 控制器并同步等待
    env: &ICoreWebView2Environment,                               // 已创建的环境
    hwnd: HWND,                                                   // 宿主窗口句柄
) -> Result<ICoreWebView2Controller> {                            // 返回控制器
    let (tx, rx) = std::sync::mpsc::channel();                    // 结果通道
    let env_clone = env.clone();                                  // 克隆 COM 引用供闭包使用
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation( // 同步等待异步回调
        Box::new(move |handler| unsafe {                          // 启动闭包
            env_clone                                             // 环境
                .CreateCoreWebView2Controller(hwnd, &handler)     // 发起创建
                .map_err(webview2_com::Error::WindowsError)       // 错误转换
        }),                                                       // 启动闭包结束
        Box::new(move |err, ctrl| {                               // 完成回调
            err?;                                                 // 传递错误
            let value = ctrl.ok_or_else(|| com_fail())?;          // 取出控制器
            tx.send(value).map_err(|_| com_fail())                // 发送到通道
        }),                                                       // 完成回调结束
    )?;                                                           // 等待完成
    Ok(rx.recv()?)                                                // 返回控制器
}                                                                 // create_controller 结束

/// Runs the native desktop UI thread until the user exits via the tray menu. // 运行原生 UI 线程，直到用户从托盘菜单退出
pub fn run(url: &str, title: &str, show_on_start: bool, shutdown: Arc<AtomicBool>) -> Result<()> { // UI 线程主入口
    unsafe {                                                      // COM 与 DPI 初始化
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);   // 初始化 STA COM（WebView2 必需）
        let _ = SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE); // 设置每显示器 DPI 感知
    }                                                             // unsafe 结束

    let icon = app_icon()?;                                       // 从内嵌 PNG 生成窗口图标
    log::info!("Desktop icon ready");                             // 记录图标就绪
    let hwnd = create_frame(title, FIXED_WINDOW_WIDTH, 760, icon)?; // 创建原生窗口（480x760）
    MAIN_HWND.store(hwnd.0 as usize, Ordering::Relaxed);          // 发布主窗口句柄供托盘使用
    log::info!("Desktop frame ready");                            // 记录窗口就绪

    let mut desktop = Box::new(Desktop::new(url));                // 创建 UI 状态并装箱以固定堆地址
    unsafe {                                                      // 写入窗口用户数据指针
        WindowsAndMessaging::SetWindowLongPtrW(                   // 绑定 Desktop 指针
            hwnd,                                                 // 窗口
            WindowsAndMessaging::GWLP_USERDATA,                   // 槽位
            (&*desktop as *const Desktop) as isize,               // 堆地址转为 isize
        );                                                        // 绑定结束
    }                                                             // unsafe 结束

    if show_on_start {                                            // 前台启动分支
        desktop.ensure_webview(hwnd)?;                            // 立即创建 WebView2 控制器
        if let Some(webview) = &desktop.webview {                 // 取得 WebView
            // Pump messages until the document is loaded.        // 在等待导航完成时继续泵消息，避免 COM 回调死锁
            let (nav_tx, nav_rx) = std::sync::mpsc::channel();    // 导航结果通道
            let nav_handler = NavigationCompletedEventHandler::create(Box::new(move |_, args| { // 注册导航完成回调
                let ok = args                                     // 事件参数
                    .map(|a| {                                    // 有参数时读取 IsSuccess
                        let mut flag = BOOL(0);                   // 输出标志
                        unsafe { let _ = a.IsSuccess(&mut flag); } // 调用 COM 方法
                        flag.as_bool()                            // 转 bool
                    })                                            // map 结束
                    .unwrap_or(false);                            // 无参数视为失败
                let _ = nav_tx.send(ok);                          // 发送结果
                Ok(())                                            // 回调返回成功
            }));                                                  // 回调创建结束
            unsafe {                                              // 注册并等待导航完成
                let mut token = 0;                                // 事件令牌
                webview.add_NavigationCompleted(&nav_handler, &mut token)?; // 注册事件
                let nav_result = webview2_com::wait_with_pump(nav_rx); // 带消息泵的同步等待
                let _ = webview.remove_NavigationCompleted(token); // 注销事件，避免悬垂回调
                log::info!("Desktop navigation wait: {nav_result:?}, show_on_start=true"); // 记录导航结果
            }                                                     // unsafe 结束
        }                                                         // WebView 判断结束
        unsafe {                                                  // 显示窗口并强制固定尺寸
            let _ = WindowsAndMessaging::ShowWindow(hwnd, WindowsAndMessaging::SW_SHOW); // 显示
            let _ = WindowsAndMessaging::SetWindowPos(             // 强制 480x760
                hwnd,                                             // 窗口
                None,                                             // Z 序不变
                0, 0, FIXED_WINDOW_WIDTH, 760,                    // 位置与尺寸
                WindowsAndMessaging::SWP_NOACTIVATE               // 不抢焦点
                    | WindowsAndMessaging::SWP_NOZORDER           // 不改 Z 序
                    | WindowsAndMessaging::SWP_NOMOVE,            // 不改位置
            );                                                    // 设置结束
        }                                                         // unsafe 结束
    } else {                                                      // 后台/仅托盘启动
        // Background / tray startup: no Chromium process until the user opens UI. // 用户打开界面前不产生任何 Chromium 进程
        log::info!("Desktop starting in tray-only mode (no WebView2 process)"); // 记录后台模式
    }                                                             // 启动分支结束

    // Keep the desktop state alive until WM_NCDESTROY releases it. // 将 Box 所有权交给窗口生命周期，WM_NCDESTROY 时释放
    std::mem::forget(desktop);                                    // 防止栈退出时提前释放

    let mut msg = WindowsAndMessaging::MSG::default();            // 消息结构体
    loop {                                                        // Win32 消息循环
        unsafe {                                                  // GetMessage 等调用
            match WindowsAndMessaging::GetMessageA(&mut msg, None, 0, 0).0 { // 阻塞取出消息
                1 => {                                            // 有消息需要派发
                    let _ = WindowsAndMessaging::TranslateMessage(&msg); // 翻译键盘消息
                    WindowsAndMessaging::DispatchMessageA(&msg);  // 派发到 window_proc
                }                                                 // 正常消息结束
                _ => break,                                       // 0(WM_QUIT) 或 -1(错误)：退出循环
            }                                                     // match 结束
        }                                                         // unsafe 结束
    }                                                             // 消息循环结束

    MAIN_HWND.store(0, Ordering::Relaxed);                        // 清零全局窗口句柄
    shutdown.store(true, Ordering::Relaxed);                      // 设置全局退出标志，通知后端收尾
    Ok(())                                                        // 正常返回
}                                                                 // run 结束
