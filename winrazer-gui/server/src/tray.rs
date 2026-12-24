// SPDX-License-Identifier: GPL-2.0-or-later
// Windows taskbar tray icon for the WinRazer GUI server.
//
// Double-click the tray icon to open the main console; right-click for the
// popup menu with "主界面" and "退出".

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

use crate::{build_status, desktop, AppState};

/// Official Razer Synapse 4 tray icon (32x32), extracted from
/// `C:\Program Files\Razer\RazerAppEngine\Apps\Synapse\icon.ico` and embedded
/// so the tray works even if Synapse is uninstalled.
fn synapse_icon() -> Icon {
    static ICON: std::sync::OnceLock<Icon> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        let decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!("assets/synapse_tray.png")));
        let mut reader = decoder.read_info().expect("embedded Synapse icon PNG");
        let mut buf = vec![0u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).expect("decode Synapse icon PNG");
        let rgba = buf[..info.buffer_size()].to_vec();
        Icon::from_rgba(rgba, info.width, info.height)
            .unwrap_or_else(|_| Icon::from_rgba(vec![0, 200, 0, 255], 1, 1).expect("fallback icon"))
    })
    .clone()
}

pub fn open_console(_url: &str) {
    // Show/focus the native WebView2 desktop window instead of a browser tab.
    desktop::show_window();
}

/// Dispatch Win32 messages for the hidden `tray_icon_app` window created on
/// this thread. `tray-icon` 0.14 registers a WndProc but does NOT run a message
/// pump; without this, Windows never delivers tray clicks or context menus.
#[cfg(windows)]
fn pump_messages() {
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
}

pub fn spawn(
    url: String,
    state: Arc<AppState>,
    shutdown: Arc<AtomicBool>,
) -> Result<(), Box<dyn std::error::Error>> {
    std::thread::Builder::new()
        .name("winrazer-tray".into())
        .spawn(move || {
            if let Err(e) = run(url, state, shutdown) {
                log::warn!("Tray icon stopped: {e}");
            }
        })?;
    Ok(())
}

fn run(
    url: String,
    state: Arc<AppState>,
    shutdown: Arc<AtomicBool>,
) -> Result<(), Box<dyn std::error::Error>> {
    let tooltip = format!("WinRazer - {} Hz", build_status(&state).polling_hz);

    let menu = Menu::new();
    let open_item = MenuItem::new("主界面", true, None);
    let quit_item = MenuItem::new("退出", true, None);
    menu.append(&open_item)?;
    menu.append(&quit_item)?;

    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(&tooltip)
        .with_icon(synapse_icon())
        .with_menu_on_left_click(false)
        .build()?;
    log::info!("Tray icon created (tooltip: {tooltip})");

    let menu_rx = MenuEvent::receiver();
    let tray_rx = TrayIconEvent::receiver();
    let mut last_tick = Instant::now() - Duration::from_secs(3);
    let mut last_left_click: Option<Instant> = None;

    loop {
        #[cfg(windows)]
        pump_messages();
        if let Ok(event) = menu_rx.try_recv() {
            let id = event.id;
            log::info!("Tray menu event: {:?}", id);
            if id == quit_item.id() {
                shutdown.store(true, Ordering::Relaxed);
                desktop::quit_app();
                break;
            }
            if id == open_item.id() {
                open_console(&url);
            }
        }
        while let Ok(ev) = tray_rx.try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                // tray-icon 0.14 does not expose WM_LBUTTONDBLCLK, so detect a
                // double-click as two left-button-up events within 500 ms.
                let now = Instant::now();
                let is_double = last_left_click
                    .map(|prev| now.duration_since(prev) <= Duration::from_millis(500))
                    .unwrap_or(false);
                log::info!("Tray left-up (double={is_double})");
                last_left_click = if is_double { None } else { Some(now) };
                if is_double {
                    open_console(&url);
                }
            }
        }
        if last_tick.elapsed() >= Duration::from_secs(2) {
            last_tick = Instant::now();
            let st = build_status(&state);
            let gaming = st.smart_state.starts_with("Gaming");
            let text = format!("WinRazer - {} - {} Hz{}", st.product_name, st.polling_hz,
                if gaming { " (游戏)" } else { "" });
            let _ = tray.set_tooltip(Some(&text));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}
