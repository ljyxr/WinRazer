// SPDX-License-Identifier: GPL-2.0-or-later
// Native Windows desktop window hosting the embedded Leptos UI via WebView2.
// The Axum backend runs on a worker thread; this module owns the UI thread.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use webview2_com::{
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationCompletedEventHandler,
};
use windows::{
    core::{w, BOOL, HRESULT, Interface, PCSTR, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            CreateBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, BITMAPINFO,
            BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        },
        Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR,
            DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
        },
        System::{
            Com::{CoInitializeEx, COINIT_APARTMENTTHREADED},
            LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW},
        },
        UI::{
            HiDpi::{SetProcessDpiAwareness, PROCESS_PER_MONITOR_DPI_AWARE},
            WindowsAndMessaging::{
                self, CreateIconIndirect, GetClassNameW, HICON, ICONINFO, MINMAXINFO,
                WM_GETMINMAXINFO, WM_SETICON, ICON_BIG, ICON_SMALL, WS_MAXIMIZEBOX,
                WS_OVERLAPPEDWINDOW, WS_THICKFRAME,
            },
        },
    },
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn com_fail() -> windows::core::Error {
    windows::core::Error::from(windows::core::HRESULT(-2147467259)) // E_FAIL
}

const WM_APP_SHOW: u32 = WindowsAndMessaging::WM_APP + 1;
const WM_APP_QUIT: u32 = WindowsAndMessaging::WM_APP + 2;

/// Fixed window width (outer pixels): keeps the 450px app content centered with
/// no horizontal scrollbar, while allowing vertical resizing only.
const FIXED_WINDOW_WIDTH: i32 = 480;
/// Background color of the Leptos UI (#0e0f12) in COLORREF (0x00BBGGRR).
const CAPTION_BG: u32 = 0x0012_0f0e;
/// Foreground text color (#ecf0f1) in COLORREF (0x00BBGGRR).
const CAPTION_TEXT: u32 = 0x00f1_f0ec;

static MAIN_HWND: AtomicUsize = AtomicUsize::new(0);

/// Bring the main desktop window to the foreground (tray double-click / "主界面").
pub fn show_window() {
    let hwnd = MAIN_HWND.load(Ordering::Relaxed);
    if hwnd != 0 {
        unsafe {
            let h = HWND(hwnd as *mut core::ffi::c_void);
            // Let the UI (STA) thread create the WebView2 controller if needed.
            let _ = WindowsAndMessaging::PostMessageW(
                Some(h),
                WM_APP_SHOW,
                WPARAM::default(),
                LPARAM::default(),
            );
        }
    }
}

/// Focus the window of an already-running WinRazer instance (cross-process).
pub fn show_existing() {
    unsafe extern "system" fn enum_cb(hwnd: HWND, _: LPARAM) -> windows::core::BOOL {
        let mut buf = [0u16; 128];
        let n = GetClassNameW(hwnd, &mut buf);
        if n > 0 && String::from_utf16_lossy(&buf[..(n as usize).min(128)]) == "WinRazerDesktopApp" {
            let _ = WindowsAndMessaging::PostMessageW(
                Some(hwnd),
                WM_APP_SHOW,
                WPARAM::default(),
                LPARAM::default(),
            );
        }
        true.into()
    }
    unsafe {
        let _ = WindowsAndMessaging::EnumWindows(Some(enum_cb), LPARAM::default());
    }
}

/// Request graceful shutdown of the desktop window and backend server.
pub fn quit_app() {
    let hwnd = MAIN_HWND.load(Ordering::Relaxed);
    if hwnd != 0 {
        unsafe {
            let h = HWND(hwnd as *mut core::ffi::c_void);
            let _ = WindowsAndMessaging::PostMessageW(
                Some(h),
                WM_APP_QUIT,
                WPARAM::default(),
                LPARAM::default(),
            );
        }
    } else {
        unsafe { WindowsAndMessaging::PostQuitMessage(0) };
    }
}

struct Desktop {
    url: String,
    env: Option<ICoreWebView2Environment>,
    controller: Option<ICoreWebView2Controller>,
    webview: Option<ICoreWebView2>,
}

impl Desktop {
    fn new(url: &str) -> Self {
        Self {
            url: url.to_string(),
            env: None,
            controller: None,
            webview: None,
        }
    }

    /// Create the WebView2 controller on demand (UI/STA thread only).
    /// When the window is hidden in the tray, no Chromium process is kept alive.
    fn ensure_webview(&mut self, hwnd: HWND) -> Result<()> {
        if self.controller.is_some() {
            return Ok(());
        }
        if self.env.is_none() {
            self.env = Some(create_webview_environment()?);
        }
        let env = self.env.as_ref().ok_or_else(com_fail)?;
        let controller = create_controller(env, hwnd)?;
        let webview = unsafe { controller.CoreWebView2()? };
        unsafe {
            let mut rect = RECT::default();
            let _ = WindowsAndMessaging::GetClientRect(hwnd, &mut rect);
            let _ = controller.SetBounds(rect);
            let _ = controller.SetIsVisible(true);
            let settings = webview.Settings()?;
            let _ = settings.SetAreDefaultContextMenusEnabled(false);
            let _ = settings.SetAreDevToolsEnabled(false);
            let wide: Vec<u16> = self.url.encode_utf16().chain(std::iter::once(0)).collect();
            webview.Navigate(PCWSTR(wide.as_ptr()))?;
        }
        self.controller = Some(controller);
        self.webview = Some(webview);
        log::info!("WebView2 controller ready (on demand)");
        Ok(())
    }

    /// Tear down the WebView2 controller so Chromium exits while in the tray.
    fn release_webview(&mut self) {
        if let Some(controller) = self.controller.take() {
            let _ = unsafe { controller.Close() };
            log::info!("WebView2 controller closed (tray idle)");
        }
        self.webview = None;
    }
}

fn app_icon() -> Result<HICON> {
    let decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!(
        "assets/synapse_tray.png"
    )));
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf)?;
    let rgba = &buf[..info.buffer_size()];
    let (w, h) = (info.width as i32, info.height as i32);

    // Build a 32-bit BGRA DIB (top-down, negative height) from RGBA pixels.
    let mut bgra = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0 as u32,
            biSizeImage: bgra.len() as u32,
            ..Default::default()
        },
        bmiColors: [Default::default(); 1],
    };
    unsafe {
        let dc = CreateCompatibleDC(None);
        let bitmap = CreateBitmap(w, h, 1, 32, Some(bgra.as_ptr() as *const core::ffi::c_void));
        let mut pixels = vec![0u8; bgra.len()];
        GetDIBits(dc, bitmap, 0, h as u32, Some(pixels.as_mut_ptr() as *mut core::ffi::c_void), &mut bmi, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        let mask = CreateBitmap(w, h, 1, 1, None);
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: true.into(),
            hbmMask: mask,
            hbmColor: bitmap,
            xHotspot: 0,
            yHotspot: 0,
        })?;
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteObject(mask.into());
        Ok(icon)
    }
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        // Sent during CreateWindowExW, before GWLP_USERDATA is assigned.
        if msg == WM_GETMINMAXINFO {
            let info = &mut *(lparam.0 as *mut MINMAXINFO);
            info.ptMinTrackSize.x = FIXED_WINDOW_WIDTH;
            info.ptMaxTrackSize.x = FIXED_WINDOW_WIDTH;
            info.ptMinTrackSize.y = 520;
            return LRESULT::default();
        }
        let ptr = WindowsAndMessaging::GetWindowLongPtrW(hwnd, WindowsAndMessaging::GWLP_USERDATA);
        if ptr == 0 {
            return WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let desktop = &mut *(ptr as *mut Desktop);

        match msg {
            WindowsAndMessaging::WM_SIZE => {
                if let Some(controller) = &desktop.controller {
                    let mut rect = RECT::default();
                    let _ = WindowsAndMessaging::GetClientRect(hwnd, &mut rect);
                    let _ = controller.SetBounds(rect);
                }
                LRESULT::default()
            }
            // Closing the window hides it to the tray and releases Chromium;
            // use "退出" to terminate the process.
            WindowsAndMessaging::WM_CLOSE => {
                let _ = WindowsAndMessaging::ShowWindow(hwnd, WindowsAndMessaging::SW_HIDE);
                desktop.release_webview();
                LRESULT::default()
            }
            WM_APP_SHOW => {
                if let Err(e) = desktop.ensure_webview(hwnd) {
                    log::error!("Failed to recreate WebView2 controller: {e}");
                }
                let _ = WindowsAndMessaging::ShowWindow(hwnd, WindowsAndMessaging::SW_RESTORE);
                let _ = WindowsAndMessaging::ShowWindow(hwnd, WindowsAndMessaging::SW_SHOW);
                let _ = WindowsAndMessaging::SetForegroundWindow(hwnd);
                LRESULT::default()
            }
            WM_APP_QUIT => {
                desktop.release_webview();
                let _ = WindowsAndMessaging::DestroyWindow(hwnd);
                WindowsAndMessaging::PostQuitMessage(0);
                LRESULT::default()
            }
            WindowsAndMessaging::WM_DESTROY => {
                desktop.release_webview();
                WindowsAndMessaging::PostQuitMessage(0);
                LRESULT::default()
            }
            WindowsAndMessaging::WM_NCDESTROY => {
                let _ = WindowsAndMessaging::SetWindowLongPtrW(
                    hwnd,
                    WindowsAndMessaging::GWLP_USERDATA,
                    0,
                );
                drop(Box::from_raw(ptr as *mut Desktop));
                LRESULT::default()
            }
            _ => WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn create_frame(title: &str, width: i32, height: i32, icon: HICON) -> Result<HWND> {
    let class_name = w!("WinRazerDesktopApp");
    let title_wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let wc = WindowsAndMessaging::WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            lpszClassName: class_name,
            hInstance: GetModuleHandleW(None).unwrap_or_default().into(),
            ..Default::default()
        };
        let _ = WindowsAndMessaging::RegisterClassW(&wc);
        let hwnd = WindowsAndMessaging::CreateWindowExW(
            Default::default(),
            class_name,
            PCWSTR(title_wide.as_ptr()),
            // Dialog-style frame: fixed width, no maximize button at all
            // (keeping WS_THICKFRAME makes Windows draw a disabled one).
            WS_OVERLAPPEDWINDOW & !(WS_MAXIMIZEBOX | WS_THICKFRAME),
            WindowsAndMessaging::CW_USEDEFAULT,
            WindowsAndMessaging::CW_USEDEFAULT,
            width,
            height,
            None,
            None,
            Some(GetModuleHandleW(None).unwrap_or_default().into()),
            None,
        )?;
        // Render the native title bar, border and caption text in the exact
        // colors of the Leptos UI so the window looks like one seamless surface.
        let dark: u32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const u32 as *const core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        for (attr, color) in [
            (DWMWA_CAPTION_COLOR, CAPTION_BG),
            (DWMWA_BORDER_COLOR, CAPTION_BG),
            (DWMWA_TEXT_COLOR, CAPTION_TEXT),
        ] {
            let _ = DwmSetWindowAttribute(
                hwnd,
                attr,
                &color as *const u32 as *const core::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }
        let _ = WindowsAndMessaging::SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_BIG as usize)),
            Some(LPARAM(icon.0 as isize)),
        );
        let _ = WindowsAndMessaging::SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_SMALL as usize)),
            Some(LPARAM(icon.0 as isize)),
        );
        // Remove SC_MAXIMIZE from the system menu and force DWM to recompute the
        // caption buttons; otherwise Windows draws a disabled maximize placeholder.
        let menu = WindowsAndMessaging::GetSystemMenu(hwnd, false);
        let _ = WindowsAndMessaging::DeleteMenu(
            menu,
            WindowsAndMessaging::SC_MAXIMIZE,
            WindowsAndMessaging::MF_BYCOMMAND,
        );
        let _ = WindowsAndMessaging::SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            WindowsAndMessaging::SWP_NOMOVE
                | WindowsAndMessaging::SWP_NOSIZE
                | WindowsAndMessaging::SWP_NOZORDER
                | WindowsAndMessaging::SWP_NOACTIVATE
                | WindowsAndMessaging::SWP_FRAMECHANGED,
        );
        Ok(hwnd)
    }
}

fn create_webview_environment() -> Result<ICoreWebView2Environment> {
    // The WebView2 loader DLL is embedded in this exe and materialized once in
    // %APPDATA%\WinRazer so distribution stays a single self-contained file.
    let dir = winrazer::config::Config::path()
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let _ = std::fs::create_dir_all(&dir);
    let dll_bytes: &[u8] = include_bytes!("assets/WebView2Loader.dll");
    let dll_path = dir.join("WebView2Loader.dll");
    let fresh = std::fs::metadata(&dll_path)
        .map(|m| m.len() == dll_bytes.len() as u64)
        .unwrap_or(false);
    if !fresh {
        std::fs::write(&dll_path, dll_bytes)?;
    }
    let dll_wide: Vec<u16> = dll_path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    log::info!("Loading WebView2 loader from {}", dll_path.display());
    let lib = unsafe { LoadLibraryW(PCWSTR(dll_wide.as_ptr())) }?;
    log::info!("WebView2 loader loaded");
    let proc = unsafe {
        GetProcAddress(
            lib,
            PCSTR(b"CreateCoreWebView2EnvironmentWithOptions\0".as_ptr()),
        )
    }
    .ok_or_else(com_fail)?;
    type CreateEnvFn = unsafe extern "system" fn(
        PCWSTR,
        PCWSTR,
        *mut core::ffi::c_void,
        *mut core::ffi::c_void,
    ) -> HRESULT;
    let create_env: CreateEnvFn = unsafe { std::mem::transmute(proc) };

    let profile_name =
        std::env::var("WINRAZER_WEBVIEW_PROFILE").unwrap_or_else(|_| "WebView2-v4".to_string());
    let data_dir = dir.join(profile_name);
    let _ = std::fs::create_dir_all(&data_dir);
    let wide: Vec<u16> = data_dir
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let data_path = PCWSTR(wide.as_ptr());

    // Full ICoreWebView2EnvironmentOptions v1..v8 implementation from webview2-com.
    // A minimal hand-written vtable makes the loader fail with E_INVALIDARG because
    // it queries the newer option interfaces (v4..v8).
    let options: ICoreWebView2EnvironmentOptions =
        webview2_com::CoreWebView2EnvironmentOptions::default().into();
    // Software SwiftShader rendering avoids GPU process crashes on virtualized /
    // driver-limited Windows hosts while keeping hardware acceleration out of the
    // only path that uses it.
    // --single-process merges browser/GPU/network/storage/renderer into one
    // Chromium process (6 -> 2 msedgewebview2.exe total, ~160 MB less RAM).
    // SwiftShader avoids GPU-process crashes on virtualized / driver-limited hosts.
    let args = std::env::var("WINRAZER_WEBVIEW_ARGS").unwrap_or_else(|_| {
        "--no-sandbox --disable-gpu-sandbox --use-angle=swiftshader --disable-features=Vulkan --single-process"
            .to_string()
    });
    let args_wide: Vec<u16> = args.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        options.SetAdditionalBrowserArguments(PCWSTR(args_wide.as_ptr()))?;
    }

    let (tx, rx) = std::sync::mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            log::info!("Calling CreateCoreWebView2EnvironmentWithOptions");
            let hr = create_env(
                PCWSTR::null(),
                data_path,
                options.as_raw() as *mut core::ffi::c_void,
                handler.as_raw() as *mut core::ffi::c_void,
            );
            HRESULT(hr.0).ok().map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |err, env| {
            err?;
            let value = env.ok_or_else(com_fail)?;
            tx.send(value).map_err(|_| com_fail())
        }),
    )?;
    Ok(rx.recv()?)
}

fn create_controller(
    env: &ICoreWebView2Environment,
    hwnd: HWND,
) -> Result<ICoreWebView2Controller> {
    let (tx, rx) = std::sync::mpsc::channel();
    let env_clone = env.clone();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            env_clone
                .CreateCoreWebView2Controller(hwnd, &handler)
                .map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |err, ctrl| {
            err?;
            let value = ctrl.ok_or_else(|| com_fail())?;
            tx.send(value).map_err(|_| com_fail())
        }),
    )?;
    Ok(rx.recv()?)
}

/// Runs the native desktop UI thread until the user exits via the tray menu.
pub fn run(url: &str, title: &str, show_on_start: bool, shutdown: Arc<AtomicBool>) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE);
    }

    let icon = app_icon()?;
    log::info!("Desktop icon ready");
    let hwnd = create_frame(title, FIXED_WINDOW_WIDTH, 760, icon)?;
    MAIN_HWND.store(hwnd.0 as usize, Ordering::Relaxed);
    log::info!("Desktop frame ready");

    let mut desktop = Box::new(Desktop::new(url));
    unsafe {
        WindowsAndMessaging::SetWindowLongPtrW(
            hwnd,
            WindowsAndMessaging::GWLP_USERDATA,
            (&*desktop as *const Desktop) as isize,
        );
    }

    if show_on_start {
        desktop.ensure_webview(hwnd)?;
        if let Some(webview) = &desktop.webview {
            // Pump messages until the document is loaded.
            let (nav_tx, nav_rx) = std::sync::mpsc::channel();
            let nav_handler = NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                let ok = args
                    .map(|a| {
                        let mut flag = BOOL(0);
                        unsafe { let _ = a.IsSuccess(&mut flag); }
                        flag.as_bool()
                    })
                    .unwrap_or(false);
                let _ = nav_tx.send(ok);
                Ok(())
            }));
            unsafe {
                let mut token = 0;
                webview.add_NavigationCompleted(&nav_handler, &mut token)?;
                let nav_result = webview2_com::wait_with_pump(nav_rx);
                let _ = webview.remove_NavigationCompleted(token);
                log::info!("Desktop navigation wait: {nav_result:?}, show_on_start=true");
            }
        }
        unsafe {
            let _ = WindowsAndMessaging::ShowWindow(hwnd, WindowsAndMessaging::SW_SHOW);
            let _ = WindowsAndMessaging::SetWindowPos(
                hwnd,
                None,
                0,
                0,
                FIXED_WINDOW_WIDTH,
                760,
                WindowsAndMessaging::SWP_NOACTIVATE
                    | WindowsAndMessaging::SWP_NOZORDER
                    | WindowsAndMessaging::SWP_NOMOVE,
            );
        }
    } else {
        // Background / tray startup: no Chromium process until the user opens UI.
        log::info!("Desktop starting in tray-only mode (no WebView2 process)");
    }

    // Keep the desktop state alive until WM_NCDESTROY releases it.
    std::mem::forget(desktop);

    let mut msg = WindowsAndMessaging::MSG::default();
    loop {
        unsafe {
            match WindowsAndMessaging::GetMessageA(&mut msg, None, 0, 0).0 {
                1 => {
                    let _ = WindowsAndMessaging::TranslateMessage(&msg);
                    WindowsAndMessaging::DispatchMessageA(&msg);
                }
                _ => break,
            }
        }
    }

    MAIN_HWND.store(0, Ordering::Relaxed);
    shutdown.store(true, Ordering::Relaxed);
    Ok(())
}
