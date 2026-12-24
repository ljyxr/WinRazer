// SPDX-License-Identifier: GPL-2.0-or-later
// WinRazer Leptos UI (CSR / WASM). Talks to the local Axum server only.

use leptos::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{spawn_local, JsFuture};
use web_sys::RequestInit;
use winrazer_api_types::*;

// ---------- HTTP helpers ----------

// Turn a JS exception into a short, human-readable message instead of dumping
// its full WASM stack trace (which used to leak raw `JsValue(TypeError...)`).
fn js_err(e: &wasm_bindgen::JsValue) -> String {
    if let Some(s) = e.as_string() {
        return s;
    }
    if let Ok(msg) = js_sys::Reflect::get(e, &wasm_bindgen::JsValue::from_str("message")) {
        if let Some(s) = msg.as_string() {
            return s;
        }
    }
    "网络请求失败".to_string()
}

async fn api_call<T: serde::de::DeserializeOwned>(
    path: &str,
    method: &str,
    body: Option<&str>,
) -> Result<T, String> {
    let window = web_sys::window().ok_or_else(|| "no browser window".to_string())?;
    let mut init = RequestInit::new();
    init.set_method(method);
    if let Some(b) = body {
        init.set_body(&wasm_bindgen::JsValue::from_str(b));
        let headers = web_sys::Headers::new().map_err(|e| js_err(&e))?;
        headers
            .set("Content-Type", "application/json")
            .map_err(|e| js_err(&e))?;
        init.set_headers(&headers.into());
    }
    let url = format!("/{}", path.strip_prefix('/').unwrap_or(path));
    let req = web_sys::Request::new_with_str_and_init(&url, &init)
        .map_err(|e| js_err(&e))?;
    let resp_val = js_sys::Promise::from(
        web_sys::window().unwrap().fetch_with_request(&req),
    );
    let resp_val = wasm_bindgen_futures::JsFuture::from(resp_val)
        .await
        .map_err(|e| js_err(&e))?;
    let resp: web_sys::Response = resp_val
        .dyn_into()
        .map_err(|_| "invalid response".to_string())?;
    let text_js = wasm_bindgen_futures::JsFuture::from(
        resp.text().map_err(|e| js_err(&e))?,
    )
    .await
    .map_err(|e| js_err(&e))?;
    let text = text_js.as_string().ok_or_else(|| "non-utf8 response".to_string())?;
    let wrapper: ApiResult<T> = serde_json::from_str(&text)
        .map_err(|e| format!("parse error: {e}"))?;
    if wrapper.ok {
        wrapper.data.ok_or_else(|| "response has no data".to_string())
    } else {
        Err(wrapper.error.unwrap_or_else(|| "unknown error".to_string()))
    }
}

async fn get_status() -> Result<DeviceStatus, String> {
    api_call("api/status", "GET", None).await
}
async fn get_settings() -> Result<SettingsDto, String> {
    api_call("api/settings", "GET", None).await
}
async fn get_buttons() -> Result<ButtonConfigDto, String> {
    api_call("api/buttons", "GET", None).await
}
async fn get_mouse_image_meta(refresh: bool) -> Result<MouseImageMetaDto, String> {
    let path = if refresh {
        "api/mouse-image?meta=1&refresh=1"
    } else {
        "api/mouse-image?meta=1"
    };
    api_call(path, "GET", None).await
}
async fn get_button_layout(refresh: bool) -> Result<ButtonLayoutDto, String> {
    let path = if refresh {
        "api/button-layout?refresh=1"
    } else {
        "api/button-layout"
    };
    api_call(path, "GET", None).await
}
async fn post_empty(path: &str, body: &str) -> Result<Empty, String> {
    api_call(path, "POST", Some(body)).await
}
async fn post_json<T: serde::de::DeserializeOwned>(path: &str, body: &str) -> Result<T, String> {
    api_call(path, "POST", Some(body)).await
}
async fn put_empty(path: &str, body: &str) -> Result<Empty, String> {
    api_call(path, "PUT", Some(body)).await
}
async fn get_store_status() -> Result<StoreStatusDto, String> {
    api_call("api/store", "GET", None).await
}

// ---------- UnsavedManager (Synapse-style per-device drafts) ----------
// Synapse stages edits in an UnsavedManager keyed by the device window
// (`usb_5426_192_{GUID}_ui`), clears leftovers on init / beforeunload, and
// removes a draft once its save commits.
const UNSAVED_PREFIX: &str = "winrazer.unsaved.";
const UNSAVED_DEVICE_KEY: &str = "winrazer.unsaved.device";

fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

// The sensitivity-level switch is a user preference that must survive both
// tab switches and full page reloads, even if Synapse rewrites the hardware
// DPI table to 5 stages in the meantime.
const DPI_LEVELS_PREF_PREFIX: &str = "winrazer.dpi_levels.";

fn dpi_levels_pref_key(serial: &str) -> String {
    format!("{DPI_LEVELS_PREF_PREFIX}{serial}")
}

fn load_dpi_levels_pref(serial: &str) -> Option<bool> {
    if serial.is_empty() {
        return None;
    }
    local_storage()
        .and_then(|s| s.get_item(&dpi_levels_pref_key(serial)).ok().flatten())
        .map(|v| v == "1")
}

fn save_dpi_levels_pref(serial: &str, on: bool) {
    if serial.is_empty() {
        return;
    }
    if let Some(s) = local_storage() {
        let _ = s.set_item(&dpi_levels_pref_key(serial), if on { "1" } else { "0" });
    }
}

fn storage_keys(s: &web_sys::Storage) -> Vec<String> {
    let mut keys = Vec::new();
    for i in 0..s.length().unwrap_or(0) {
        if let Ok(Some(k)) = s.key(i) {
            keys.push(k);
        }
    }
    keys
}

fn unsaved_init(device_key: &str) {
    if let Some(s) = local_storage() {
        for k in storage_keys(&s) {
            if k.starts_with(UNSAVED_PREFIX) {
                let _ = s.remove_item(&k);
            }
        }
        let _ = s.set_item(UNSAVED_DEVICE_KEY, device_key);
    }
}

fn unsaved_key(device_key: &str, field: &str) -> String {
    format!("{UNSAVED_PREFIX}{device_key}.{field}")
}

fn unsaved_set(device_key: &str, field: &str, value: &str) {
    if device_key.is_empty() {
        return;
    }
    if let Some(s) = local_storage() {
        let _ = s.set_item(&unsaved_key(device_key, field), value);
    }
}

fn unsaved_clear(device_key: &str, field: Option<&str>) {
    if let Some(s) = local_storage() {
        match field {
            Some(f) => {
                let _ = s.remove_item(&unsaved_key(device_key, f));
            }
            None => {
                let prefix = format!("{UNSAVED_PREFIX}{device_key}.");
                for k in storage_keys(&s) {
                    if k.starts_with(&prefix) {
                        let _ = s.remove_item(&k);
                    }
                }
            }
        }
    }
}

fn unsaved_has_any(device_key: &str) -> bool {
    let prefix = format!("{UNSAVED_PREFIX}{device_key}.");
    local_storage()
        .map(|s| storage_keys(&s).iter().any(|k| k.starts_with(&prefix)))
        .unwrap_or(false)
}

fn unsaved_before_unload() {
    let Some(window) = web_sys::window() else { return };
    let cb = wasm_bindgen::closure::Closure::wrap(Box::new(move |_ev: web_sys::Event| {
        if let Some(s) = local_storage() {
            let device_key = s
                .get_item(UNSAVED_DEVICE_KEY)
                .unwrap_or_default()
                .unwrap_or_default();
            if !device_key.is_empty() {
                let prefix = format!("{UNSAVED_PREFIX}{device_key}.");
                for k in storage_keys(&s) {
                    if k.starts_with(&prefix) {
                        let _ = s.remove_item(&k);
                    }
                }
            }
        }
    }) as Box<dyn FnMut(web_sys::Event)>);
    window.set_onbeforeunload(Some(cb.as_ref().unchecked_ref()));
    cb.forget();
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

// ---------- shared notification ----------

type Toast = Option<(String, bool)>; // (message, is_error)

fn show_toast(set_toast: WriteSignal<Toast>, msg: String, is_err: bool) {
    set_toast.set(Some((msg, is_err)));
    let set2 = set_toast;
    spawn_local(async move {
        wasm_bindgen_futures::JsFuture::from(js_sys::Promise::new(&mut |resolve, _| {
            let window = web_sys::window().unwrap();
            let mut cb = None;
            let resolve = resolve.clone();
            cb = Some(closure_once(move || {
                let _ = resolve.call0(&wasm_bindgen::JsValue::NULL);
            }));
            window
                .set_timeout_with_callback_and_timeout_and_arguments_0(
                    cb.as_ref().unwrap().as_ref().unchecked_ref(),
                    2600,
                )
                .ok();
            cb.unwrap().forget();
        }))
        .await
        .ok();
        set2.set(None);
    });
}

fn closure_once<F: FnMut() + 'static>(mut f: F) -> wasm_bindgen::closure::Closure<dyn FnMut()> {
    wasm_bindgen::closure::Closure::new(move || f())
}

fn result_toast<T>(res: Result<T, String>, set_toast: WriteSignal<Toast>, ok_msg: &str) {
    match res {
        Ok(_) => show_toast(set_toast, ok_msg.to_string(), false),
        Err(e) => show_toast(set_toast, e, true),
    }
}

// ---------- small UI helpers ----------

fn hex(r: u8, g: u8, b: u8) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[component]
fn Card(title: &'static str, hint: &'static str, children: Children) -> impl IntoView {
    view! {
        <div class="card">
            <h2>{title}{move || if hint.is_empty() { view! {}.into_view() } else { view! { <span class="hint">{hint}</span> }.into_view() }}</h2>
            {children()}
        </div>
    }
}

#[component]
fn Modal(title: &'static str, on_close: Callback<()>, children: Children) -> impl IntoView {
    view! {
        <div class="modal-backdrop" on:click=move |_| on_close.call(())>
            <div class="modal" on:click=move |ev| ev.stop_propagation()>
                <div class="modal-head">
                    <div class="syn-title">{title}</div>
                    <button class="modal-x" on:click=move |_| on_close.call(())>"×"</button>
                </div>
                {children()}
            </div>
        </div>
    }
}

#[component]
fn Kv<V>(k: &'static str, v: V, class: &'static str) -> impl IntoView
where
    V: Into<MaybeSignal<String>>,
{
    let v: MaybeSignal<String> = v.into();
    view! {
        <div class="kv"><span class="k">{k}</span><span class={format!("v {}", class)}>{v}</span></div>
    }
}

/// Synapse 4 battery badge: the exact 20x20 SVG icons extracted from Razer
/// Synapse 4's product UI, including its SMIL stepped charging animation.
#[component]
fn BatteryBadge(
    status: ReadSignal<Option<DeviceStatus>>,
    #[prop(optional)] detailed: bool,
) -> impl IntoView {
    let icon = move || {
        let s = status.get();
        let pct = s.as_ref().map(|v| v.battery_percent).unwrap_or(0);
        let charging = s.as_ref().map(|v| v.charging).unwrap_or(false);
        if charging {
            if pct >= 100 {
                "battery_charging_100.svg"
            } else {
                "battery_charging.svg"
            }
        } else {
            let step = ((pct + 5) / 10 * 10).min(100);
            match step {
                0 => "battery_0.svg",
                10 => "battery_10.svg",
                20 => "battery_20.svg",
                30 => "battery_30.svg",
                40 => "battery_40.svg",
                50 => "battery_50.svg",
                60 => "battery_60.svg",
                70 => "battery_70.svg",
                80 => "battery_80.svg",
                90 => "battery_90.svg",
                _ => "battery_100.svg",
            }
        }
    };
    let charging = move || status.get().map(|s| s.charging).unwrap_or(false);
    view! {
        <div class="battery-badge"
            class:charging=charging
            class:detailed=detailed
            attr:title=move || match status.get() {
                Some(s) if s.charging => format!("充电中 · {}%", s.battery_percent),
                Some(s) => format!("电池电量 {}%", s.battery_percent),
                None => "正在读取电量…".to_string(),
            }
        >
            <img class="battery-icon" attr:src=move || icon().to_string() alt="电量" />
            <span class="battery-pct">
                {move || status.get().map(|s| format!("{}%", s.battery_percent)).unwrap_or_else(|| "—".into())}
            </span>
            {move || if detailed {
                view! {
                    <span class="battery-state">
                        {move || if charging() { "充电中" } else { "剩余电量" }}
                    </span>
                }.into_view()
            } else {
                view! {}.into_view()
            }}
        </div>
    }
}

// ---------- Dashboard ----------

#[component]
fn Dashboard(
    status: ReadSignal<Option<DeviceStatus>>,
    set_toast: WriteSignal<Toast>,
    reload: WriteSignal<u32>,
    set_tab: WriteSignal<usize>,
) -> impl IntoView {
    let reload_quick = reload.clone();
    let quick = move |hz: u32| {
        let set_toast = set_toast;
        let reload = reload_quick.clone();
        spawn_local(async move {
            let body = serde_json::to_string(&SetPollingRequest { hz }).unwrap();
            let res = post_empty("api/polling", &body).await;
            result_toast(res, set_toast, &format!("轮询率已切换为 {hz} Hz"));
            reload.update(|v| *v += 1);
        });
    };
    let reload_btn = reload.clone();

    let to_dpi = set_tab;
    let to_poll = set_tab;

    view! {
        <div class="ov-layout">
            // 设备条（雷云概述页顶部）
            <div class="syn-card ov-device">
                <div class="ov-device-info">
                    <div class="syn-title">{move || status.get().map(|s| s.product_name).unwrap_or_else(|| "未连接设备".into())}</div>
                    <div class="syn-sub">
                        {move || match status.get() {
                            Some(s) => format!("PID {:#06x}  ·  固件 {}  ·  序列号 {}", s.product_id, s.firmware, s.serial.unwrap_or_else(|| "—".into())),
                            None => "正在读取设备…".to_string(),
                        }}
                    </div>
                    <div class="ov-badges">
                        <span class="badge"
                            class:sim=move || status.get().map(|s| s.simulated).unwrap_or(false)
                            class:live=move || status.get().map(|s| !s.simulated).unwrap_or(false)
                        >{move || match status.get() {
                            Some(s) if s.simulated => "虚拟设备".to_string(),
                            Some(_) => "真机已连接".to_string(),
                            None => "连接中…".to_string(),
                        }}</span>
                        <span class="badge">{move || match status.get() {
                            Some(s) if s.has_lighting => format!("灯效 {}%", s.brightness),
                            _ => "无灯设备".to_string(),
                        }}</span>
                    </div>
                </div>
                <BatteryBadge status=status detailed=true />
            </div>

            // 概述模块卡片
            <div class="ov-modules">
                <div class="syn-card ov-module">
                    <div class="syn-title">"灵敏度" <span class="poll-hint">"Sensitivity"</span></div>
                    <div class="syn-sub">"当前生效档位 · 点击卡片编辑每一档"</div>
                    <div class="ov-metric">
                        {move || match status.get() {
                            Some(s) => {
                                let idx = s.active_dpi_stage.min(s.dpi_stages.len().saturating_sub(1));
                                let x = s.dpi_stages.get(idx).copied().unwrap_or(0);
                                let y = s.dpi_y_stages.get(idx).copied().unwrap_or(x);
                                if !s.dpi_y_stages.is_empty() && y != x { format!("X {x} / Y {y}") } else { format!("{x} DPI") }
                            },
                            None => "—".to_string(),
                        }}
                    </div>
                    <div class="ov-dots">
                        {move || match status.get() {
                            Some(s) => (0..s.dpi_stages.len()).map(|i| {
                                let active = i == s.active_dpi_stage;
                                view! { <span class="ov-dot" class:active=active /> }
                            }).collect_view(),
                            None => view! {}.into_view(),
                        }}
                    </div>
                    <div class="ov-sub">{move || format!("活动档位 {}", status.get().map(|s| s.active_dpi_stage + 1).unwrap_or(0))}</div>
                    <button class="btn syn-action" on:click=move |_| to_dpi.set(1)>"进入灵敏度设置 →"</button>
                </div>

                <div class="syn-card ov-module">
                    <div class="syn-title">"轮询率" <span class="poll-hint">"Polling Rate"</span></div>
                    <div class="syn-sub">"即时写入并回读；空闲时作为智能轮询的基准"</div>
                    <div class="ov-metric">
                        {move || status.get().map(|s| s.polling_hz.to_string()).unwrap_or_else(|| "—".into())}
                        <small>"Hz"</small>
                    </div>
                    <div class="ov-sub">
                        {move || match status.get() {
                            Some(s) if s.uses_rate2 => "rate2 (0xC0)".to_string(),
                            Some(_) => "classic (0x85)".to_string(),
                            None => "—".to_string(),
                        }}
                    </div>
                    <div class="seg rate-grid">
                        {[125u32, 500, 1000, 2000, 4000, 8000].into_iter().map(|hz| {
                            let quick = quick.clone();
                            view! {
                                <button class="chip rate"
                                    class:active=move || status.get().map(|s| s.polling_hz == hz).unwrap_or(false)
                                    on:click=move |_| quick(hz)
                                >{hz}</button>
                            }
                        }).collect_view()}
                    </div>
                    <button class="btn syn-action" on:click=move |_| to_poll.set(2)>"轮询设置 →"</button>
                </div>

                <div class="syn-card ov-module">
                    <div class="syn-title">"智能轮询" <span class="poll-hint">"Smart Polling"</span></div>
                    <div class="syn-sub">"按游戏自动切换，空闲回到上方轮询率"</div>
                    <div class="ov-metric sm">
                        {move || match status.get() {
                            Some(s) if s.smart_enabled => "已开启".to_string(),
                            Some(_) => "已关闭".to_string(),
                            None => "—".to_string(),
                        }}
                    </div>
                    <div class="ov-sub">{move || status.get().map(|s| s.smart_state).unwrap_or_else(|| "—".into())}</div>
                    <button class="btn syn-action" on:click=move |_| to_poll.set(2)>"配置游戏规则 →"</button>
                </div>

                {move || if status.get().map(|s| s.has_lighting).unwrap_or(false) {
                    view! {
                        <div class="syn-card ov-module">
                            <div class="syn-title">"灯效" <span class="poll-hint">"Lighting"</span></div>
                            <div class="syn-sub">"当前亮度与灯效配置"</div>
                            <div class="ov-metric">
                                {move || status.get().map(|s| format!("{}%", s.brightness)).unwrap_or_else(|| "—".into())}
                            </div>
                            <button class="btn syn-action" on:click=move |_| set_tab.set(3)>"进入灯效设置 →"</button>
                        </div>
                    }.into_view()
                } else {
                    view! {}.into_view()
                }}
            </div>

            <div class="syn-card ov-actions">
                <button class="btn primary" on:click=move |_| reload_btn.update(|v| *v += 1)>"刷新设备"</button>
                <p class="syn-note">"设置页可即时修改并回读。"</p>
            </div>
        </div>
    }
}

// ---------- Polling + smart polling ----------

#[component]
fn PollingPanel(
    status: ReadSignal<Option<DeviceStatus>>,
    settings: ReadSignal<Option<SettingsDto>>,
    store_status: ReadSignal<Option<StoreStatusDto>>,
    set_toast: WriteSignal<Toast>,
    reload: WriteSignal<u32>,
) -> impl IntoView {
    let rates = [125u32, 250, 500, 1000, 2000, 4000, 8000];
    let current = move || status.get().map(|s| s.polling_hz).unwrap_or(0);

    let (enabled, set_enabled) = create_signal(true);
    let (idle_hz, set_idle_hz) = create_signal(125u32);
    let (scan_ms, set_scan_ms) = create_signal(1000u64);
    let (enter, set_enter) = create_signal(1u8);
    let (leave, set_leave) = create_signal(2u8);
    let (fg_only, set_fg_only) = create_signal(false);
    let (games, set_games) = create_signal(Vec::<GameRuleDto>::new());
    let configured = move || idle_hz.get();

    create_effect(move |_| {
        if let Some(s) = settings.get() {
            let sp = s.smart_polling;
            set_enabled.set(sp.enabled);
            set_idle_hz.set(sp.idle_hz);
            set_scan_ms.set(sp.scan_interval_ms);
            set_enter.set(sp.enter_debounce);
            set_leave.set(sp.leave_debounce);
            set_fg_only.set(sp.foreground_only);
            set_games.set(sp.games);
        }
    });

    // Each smart-polling scope has its own endpoint so saving one area never
    // overwrites another: master switch / dialog tuning / game rules.
    let save_enabled = move |on: bool| {
        let body = serde_json::to_string(&SmartPollEnabledDto { enabled: on }).unwrap();
        let set_toast = set_toast;
        let reload = reload.clone();
        let device_key = store_status.get().map(|s| s.device_key).unwrap_or_default();
        spawn_local(async move {
            unsaved_set(&device_key, "smart-poll-enabled", &body);
            let res = put_empty("api/smart-poll/enabled", &body).await;
            if res.is_ok() {
                unsaved_clear(&device_key, Some("smart-poll-enabled"));
            }
            result_toast(res, set_toast, "智能轮询已切换");
            reload.update(|v| *v += 1);
        });
    };

    let save_tuning = move |_| {
        let body = serde_json::to_string(&SmartPollTuningDto {
            scan_interval_ms: scan_ms.get(),
            enter_debounce: enter.get(),
            leave_debounce: leave.get(),
            foreground_only: fg_only.get(),
        }).unwrap();
        let set_toast = set_toast;
        let reload = reload.clone();
        let device_key = store_status.get().map(|s| s.device_key).unwrap_or_default();
        spawn_local(async move {
            unsaved_set(&device_key, "smart-poll-config", &body);
            let res = put_empty("api/smart-poll/config", &body).await;
            if res.is_ok() {
                unsaved_clear(&device_key, Some("smart-poll-config"));
            }
            result_toast(res, set_toast, "智能轮询配置已保存");
            reload.update(|v| *v += 1);
        });
    };

    let save_games = move |list: Vec<GameRuleDto>, label: String| {
        let body = serde_json::to_string(&GameRulesDto { games: list }).unwrap();
        let set_toast = set_toast;
        let reload = reload.clone();
        let device_key = store_status.get().map(|s| s.device_key).unwrap_or_default();
        spawn_local(async move {
            unsaved_set(&device_key, "smart-poll-games", &body);
            let res = put_empty("api/smart-poll/games", &body).await;
            if res.is_ok() {
                unsaved_clear(&device_key, Some("smart-poll-games"));
            }
            // Always reload: sync on success, revert local draft on failure.
            result_toast(res, set_toast, &label);
            reload.update(|v| *v += 1);
        });
    };

    let set = move |hz: u32| {
        let set_toast = set_toast;
        let reload = reload.clone();
        spawn_local(async move {
            let body = serde_json::to_string(&SetPollingRequest { hz }).unwrap();
            let res = post_empty("api/polling", &body).await;
            result_toast(res, set_toast, &format!("已设置为 {hz} Hz"));
            reload.update(|v| *v += 1);
        });
    };

    let toggle = {
        let save_enabled = save_enabled;
        move |_| {
            let next = !enabled.get();
            set_enabled.set(next);
            save_enabled(next);
        }
    };

    // Config dialog and the manual-add dialog. The game picker is the browser's
    // native file dialog, triggered by a hidden <input type="file">.
    let (show_config, set_show_config) = create_signal(false);
    let (show_add, set_show_add) = create_signal(false);
    let (picked, set_picked) = create_signal(Option::<GameInfoDto>::None);
    let (pick_hz, set_pick_hz) = create_signal(1000u32);
    let (pick_err, set_pick_err) = create_signal(String::new());
    let file_input: NodeRef<leptos::html::Input> = create_node_ref();

    let open_add = move |_| {
        set_picked.set(None);
        set_pick_hz.set(1000);
        set_pick_err.set(String::new());
        set_show_add.set(true);
    };

    let open_picker = move |_| {
        if let Some(el) = file_input.get() {
            el.set_value("");
            el.click();
        }
    };

    // Upload the chosen exe to the local server for real name/icon extraction.
    let on_file = {
        let set_picked = set_picked;
        let set_pick_err = set_pick_err;
        move |ev: leptos::ev::Event| {
            let input = match ev.target() {
                Some(t) => t.unchecked_into::<web_sys::HtmlInputElement>(),
                None => return,
            };
            let file = match input.files().and_then(|l| l.get(0)) {
                Some(f) => f,
                None => return,
            };
            let name = file.name();
            set_pick_err.set(String::new());
            set_picked.set(None);
            spawn_local(async move {
                let result: Result<GameInfoDto, String> = async {
                    let buf = JsFuture::from(file.array_buffer())
                        .await
                        .map_err(|e| format!("读取文件失败: {}", js_err(&e)))?;
                    let bytes = js_sys::Uint8Array::new(&buf).to_vec();
                    let body = serde_json::to_string(&InspectUploadRequest {
                        name: name.clone(),
                        data: base64_encode(&bytes),
                    })
                    .unwrap();
                    post_json::<GameInfoDto>("api/games/inspect_upload", &body).await
                }
                .await;
                match result {
                    Ok(info) => set_picked.set(Some(info)),
                    Err(e) => set_pick_err.set(format!("识别失败：{e}。文件过大或读取失败，请换一个较小的 exe 重试。")),
                }
            });
        }
    };

    let confirm_game = {
        let save_games = save_games;
        let set_toast = set_toast;
        move |_| {
            match picked.get() {
                Some(info) => {
                    let mut list = games.get();
                    list.push(GameRuleDto {
                        process: info.process.clone(),
                        label: Some(info.name.clone()),
                        polling_hz: pick_hz.get(),
                    });
                    set_games.set(list.clone());
                    set_show_add.set(false);
                    save_games(list, "已添加游戏并保存".to_string());
                }
                None => set_toast.set(Some(("请先点“选择游戏”并选中一个 exe。".to_string(), true))),
            }
        }
    };

    let close_config = Callback::new(move |_| set_show_config.set(false));
    let close_add = Callback::new(move |_| set_show_add.set(false));

    view! {
        <div class="poll-merge">
            <div class="syn-card">
                <div class="syn-title">"轮询率" <span class="poll-hint">"Polling Rate"</span></div>
                <div class="syn-sub">"选择鼠标向电脑报告位置的频率。越高越跟手，但也越耗电。"</div>
                <div class="seg rate-grid rate-grid-all">
                    {rates.into_iter().map(|hz| {
                        let active = configured;
                        view! {
                            <button class="chip rate" class:active=move || active() == hz
                                on:click=move |_| set(hz)>{hz}</button>
                        }
                    }).collect_view()}
                </div>
                <div class="poll-meta">
                    <span>"设置值 " <strong>{move || configured().to_string()}</strong></span>
                    <span>"设备当前值 " <strong>{move || current().to_string()}</strong></span>
                    <span>"协议 " <strong>{move || match status.get() {
                        Some(s) if s.uses_rate2 => "rate2 (0xC0)".to_string(),
                        Some(_) => "classic (0x85)".to_string(),
                        None => "—".to_string(),
                    }}</strong></span>
                    <span>"智能状态 " <strong>{move || status.get().map(|s| s.smart_state.replace(" Hz", "")).unwrap_or_else(|| "—".into())}</strong></span>
                </div>
            </div>

            <div class="smart-master">
                <div>
                    <div class="syn-title">"智能轮询"</div>
                    <div class="syn-sub">"开启时：空闲用上方轮询率并固定显示设置值，游戏用下方规则；关闭时：始终使用上方轮询率。"</div>
                </div>
                <div class="master-actions">
                    <button class="btn cfg-btn" on:click=move |ev| {
                        ev.stop_propagation();
                        set_show_config.set(true);
                    }>"配置"</button>
                    <div class="toggle master-toggle" on:click=toggle>
                        <span>{move || if enabled.get() { "已开启" } else { "已关闭" }}</span>
                        <div class="switch" class:on=enabled></div>
                    </div>
                </div>
            </div>
            <Show when=move || enabled.get() fallback=|| view! {
                <div class="poll-state-note">"智能轮询已关闭，设备保持上方选择的轮询率。"</div>
            }>
            <div class="poll-state-note">"已开启：空闲使用上方设置值，游戏使用下方规则；点“配置”仅编辑扫描与防抖。"</div>

            <div class="syn-card game-rules-card">
                <div class="syn-title">"游戏规则" <span class="poll-hint">"首个匹配生效"</span></div>
                <div>
                    {move || games.get().into_iter().enumerate().map(|(i, g)| {
                        let save_games = save_games;
                        view! {
                            <div class="game-row">
                                <div class="name">
                                    {g.label.clone().unwrap_or_else(|| g.process.clone())}
                                    <small>{g.process.clone()}</small>
                                </div>
                                <span class="badge live">{g.polling_hz}</span>
                                <button class="btn danger" on:click=move |_| {
                                    let mut list = games.get();
                                    if i < list.len() {
                                        list.remove(i);
                                        set_games.set(list.clone());
                                        save_games(list, "游戏规则已删除并保存".to_string());
                                    }
                                }>"删除"</button>
                            </div>
                        }
                    }).collect_view()}
                </div>
                <div class="row" style="margin-top:14px;">
                    <button class="btn" on:click=open_add>"手动添加"</button>
                </div>
                <p class="syn-note">"进程名支持通配符，例如 *valorant*；添加或删除后立即保存。"</p>
            </div>
            </Show>

            <Show when=move || show_config.get() fallback=|| view! {}>
                <Modal title="智能轮询配置" on_close=close_config>
                    <div class="syn-card">
                        <div class="syn-title">"扫描与防抖"</div>
                        <div class="syn-sub">"每秒轻量扫描进程名；仅在状态切换时写入 HID，空闲热路径零设备访问。"</div>
                        <div class="poll-idle-note">
                            {move || format!("空闲固定使用上方设置值 {}；游戏使用下方规则。", idle_hz.get())}
                        </div>
                        <label class="field">"扫描间隔 (ms)"</label>
                        <input type="number" min="100" step="100"
                            prop:value=move || scan_ms.get().to_string()
                            on:input=move |ev| set_scan_ms.set(event_target_value(&ev).parse().unwrap_or(1000)) />
                        <div class="row" style="margin-top:12px;">
                            <div class="grow">
                                <label class="field">"进入防抖 (次)"</label>
                                <input type="number" min="1" max="10"
                                    prop:value=move || enter.get().to_string()
                                    on:input=move |ev| set_enter.set(event_target_value(&ev).parse().unwrap_or(1)) />
                            </div>
                            <div class="grow">
                                <label class="field">"离开防抖 (次)"</label>
                                <input type="number" min="1" max="10"
                                    prop:value=move || leave.get().to_string()
                                    on:input=move |ev| set_leave.set(event_target_value(&ev).parse().unwrap_or(2)) />
                            </div>
                        </div>
                        <div class="toggle" style="margin-top:14px;" on:click=move |_| set_fg_only.update(|v| *v = !*v)>
                            <div class="switch" class:on=fg_only></div>
                            <span>"仅前台窗口时切换（更精准，多一次窗口查询）"</span>
                        </div>
                        <p class="syn-note">"此处仅保存本弹窗内的扫描与防抖设置，不影响游戏规则与上方轮询率。"</p>
                        <button class="btn primary" style="margin-top:18px;" on:click=save_tuning>"保存配置"</button>
                    </div>
                </Modal>
            </Show>

            <Show when=move || show_add.get() fallback=|| view! {}>
                <Modal title="手动添加游戏" on_close=close_add>
                    <div class="manual-add">
                        <input node_ref=file_input type="file" accept=".exe" style="display:none" on:change=on_file />
                        <button class="btn" on:click=open_picker>"选择游戏"</button>
                        {move || if pick_err.get().is_empty() {
                            view! {}.into_view()
                        } else {
                            view! { <p class="errbox">{pick_err.get()}</p> }.into_view()
                        }}
                        {move || match picked.get() {
                            Some(info) => view! {
                                <div class="picked-head">
                                    {if info.icon.is_empty() {
                                        view! { <div class="game-icon placeholder">{info.name.chars().next().unwrap_or('?').to_string()}</div> }.into_view()
                                    } else {
                                        view! { <img class="game-icon" src=info.icon.clone() /> }.into_view()
                                    }}
                                    <div>
                                        <div class="syn-title">{info.name.clone()}</div>
                                        <div class="syn-sub">{info.process.clone()}</div>
                                    </div>
                                </div>
                            }.into_view(),
                            None => view! { <div class="picker-empty">"尚未选择游戏，请点上方“选择游戏”。"</div> }.into_view(),
                        }}
                        <label class="field">"轮询率（单选）"</label>
                        <div class="seg rate-grid rate-grid-all">
                            {rates.into_iter().map(|hz| {
                                let set_pick_hz = set_pick_hz;
                                view! {
                                    <button class="chip rate" class:active=move || pick_hz.get() == hz
                                        on:click=move |_| set_pick_hz.set(hz)>{hz}</button>
                                }
                            }).collect_view()}
                        </div>
                        <button class="btn primary" on:click=confirm_game>"添加"</button>
                    </div>
                </Modal>
            </Show>
        </div>
    }
}

// ---------- DPI (Synapse-style sensitivity) ----------

// Same non-linear scale as Razer Synapse: dense at low DPI, sparse at high DPI.
const DPI_STOPS: [(u32, f64); 6] = [
    (100, 0.0),
    (500, 0.12),
    (1500, 0.32),
    (10000, 0.55),
    (15000, 0.72),
    (35000, 1.0),
];

fn dpi_to_pos(dpi: u32) -> f64 {
    let d = dpi.clamp(100, 35000) as f64;
    for pair in DPI_STOPS.windows(2) {
        let (d0, p0) = pair[0];
        let (d1, p1) = pair[1];
        if d <= d1 as f64 {
            let t = (d - d0 as f64) / (d1 as f64 - d0 as f64);
            return p0 + t * (p1 - p0);
        }
    }
    1.0
}

fn pos_to_dpi(pos: f64) -> u32 {
    let p = pos.clamp(0.0, 1.0);
    for pair in DPI_STOPS.windows(2) {
        let (d0, p0) = pair[0];
        let (d1, p1) = pair[1];
        if p <= p1 {
            let t = (p - p0) / (p1 - p0);
            return ((d0 as f64 + t * (d1 as f64 - d0 as f64)).round() as u32)
                .clamp(100, 35000);
        }
    }
    35000
}

/// Build the exact X/Y payload written to the device. For any stage whose
/// per-stage XY split is OFF, Y is forced to mirror X. In single-stage mode
/// the table is written with count=1 (the same way Synapse disables DPI
/// stages); writing 5 identical entries would leave the stage switch ON.
fn dpi_payload(
    xs: &[u32],
    ys: &[u32],
    flags: &[bool],
    single: bool,
    active_idx: usize,
) -> (Vec<u32>, Vec<u32>, usize) {
    let mut out_x = xs.to_vec();
    let mut out_y: Vec<u32> = xs
        .iter()
        .enumerate()
        .map(|(i, &x)| {
            if flags.get(i).copied().unwrap_or(false) {
                ys.get(i).copied().unwrap_or(x)
            } else {
                x
            }
        })
        .collect();
    while out_y.len() < out_x.len() {
        let last = out_y.last().copied().unwrap_or(400);
        out_y.push(last);
    }
    let idx = active_idx.min(out_x.len().saturating_sub(1));
    if single {
        // Single-stage mode keeps the currently effective stage's DPI, not
        // necessarily the first stage in the table.
        let x = out_x.get(idx).copied().unwrap_or(400);
        let y = out_y.get(idx).copied().unwrap_or(x);
        out_x = vec![x];
        out_y = vec![y];
        0
    } else {
        idx
    };
    (out_x, out_y, idx)
}

fn write_dpi_request(
    list: Vec<u32>,
    list_y: Vec<u32>,
    idx: usize,
    levels_enabled: Option<bool>,
    xy_y_saved: Vec<u32>,
    set_toast: WriteSignal<Toast>,
    reload: WriteSignal<u32>,
) {
    spawn_local(async move {
        let body = serde_json::to_string(&SetDpiRequest {
            stages: list,
            stages_y: list_y,
            xy_y_saved,
            active: idx,
            levels_enabled,
        })
        .unwrap();
        let res = post_empty("api/dpi", &body).await;
        result_toast(res, set_toast, "DPI 档位已写入");
        reload.update(|v| *v += 1);
    });
}

fn post_dpi_cycle(set_toast: WriteSignal<Toast>, reload: WriteSignal<u32>) {
    spawn_local(async move {
        let res = post_empty("api/dpi/cycle", "{}").await;
        result_toast(res, set_toast, "已切换到下一档");
        reload.update(|v| *v += 1);
    });
}

/// A click-to-edit numeric DPI field with +/− steppers. Saving happens on
/// blur, change, or Enter; Escape cancels. The value is committed through a
/// Copy Callback so it works from every event handler.
#[component]
fn DpiNumber(
    value: u32,
    enabled: bool,
    #[prop(into)] on_commit: Callback<u32>,
    #[prop(into)] on_edit_change: Callback<bool>,
) -> impl IntoView {
    let (editing, set_editing) = create_signal(false);
    let (draft, set_draft) = create_signal(value.to_string());
    create_effect(move |_| {
        if !editing.get() {
            set_draft.set(value.to_string());
        }
    });

    let finish_edit = move || {
        set_editing.set(false);
        on_edit_change.call(false);
    };
    let save = move || {
        // Guard against blur + change firing for the same edit.
        if !editing.get_untracked() {
            return;
        }
        // Read the draft BEFORE leaving edit mode: the reset effect clears
        // `draft` back to `value` as soon as `editing` becomes false.
        let text = draft.get_untracked();
        finish_edit();
        if let Ok(parsed) = text.trim().parse::<u32>() {
            let parsed = parsed.clamp(100, 35000);
            if parsed != value {
                on_commit.call(parsed);
            }
        }
    };
    let save_enter = save;
    let save_blur = save;
    let save_change = save;
    let step = move |delta: i32| {
        let next = (value as i64 + delta as i64).clamp(100, 35000) as u32;
        if next != value {
            on_commit.call(next);
        }
    };
    let step_up = step;
    let step_down = step;
    let begin_edit = move || {
        set_draft.set(value.to_string());
        set_editing.set(true);
        on_edit_change.call(true);
    };
    let cancel_edit = {
        let finish_edit = finish_edit;
        move || {
            set_draft.set(value.to_string());
            finish_edit();
        }
    };

    view! {
        <div class="dpi-number-edit">
            {move || if editing.get() {
                view! {
                    <input
                        class="dpi-num-input"
                        type="number"
                        min="100"
                        max="35000"
                        prop:value=draft
                        on:input=move |ev| set_draft.set(event_target_value(&ev))
                        on:blur=move |_| save_blur()
                        on:change=move |_| save_change()
                        on:keydown=move |ev: web_sys::KeyboardEvent| {
                            match ev.key().as_str() {
                                "Enter" => save_enter(),
                                "Escape" => cancel_edit(),
                                _ => {}
                            }
                        }
                    />
                }.into_view()
            } else {
                view! {
                    <button
                        class="dpi-value"
                        class:editable=enabled
                        disabled=move || !enabled
                        title="点击编辑 DPI"
                        on:click=move |_| begin_edit()
                    >{value}</button>
                }.into_view()
            }}
            <span class="dpi-step">
                <button
                    class="dpi-step-btn"
                    aria-label="降低 DPI"
                    disabled=move || !enabled
                    on:click=move |_| step_down(-50)
                >"−"</button>
                <button
                    class="dpi-step-btn"
                    aria-label="提高 DPI"
                    disabled=move || !enabled
                    on:click=move |_| step_up(50)
                >"+"</button>
            </span>
        </div>
    }
}

#[component]
fn DpiAxis(
    label: &'static str,
    value: u32,
    enabled: bool,
    dot_color: Option<String>,
    #[prop(into)] on_commit: Callback<u32>,
    #[prop(into)] on_edit_change: Callback<bool>,
) -> impl IntoView {
    // Keep a local value so slider dragging only updates the display; the
    // device is written on `change` (drag release). This avoids spurious
    // writes from input events fired during hydration.
    let (local, set_local) = create_signal(value);
    create_effect(move |_| set_local.set(value));
    let pos = Signal::derive(move || dpi_to_pos(local.get()));
    let color = dot_color.unwrap_or_else(|| "var(--green)".to_string());
    let commit = on_commit;
    view! {
        <div class="dpi-axis">
            <div class="dpi-axis-label">
                {move || if !label.is_empty() {
                    view! {
                        <span class="axis-dot" attr:style=format!("background:{color}")></span>
                        {label}
                    }.into_view()
                } else {
                    view! {}.into_view()
                }}
            </div>
            <div class="dpi-main">
                <div class="dpi-line">
                    <DpiNumber value=local.get() enabled=enabled on_commit=commit on_edit_change=on_edit_change />
                    <span class="dpi-unit">"DPI"</span>
                </div>
                <div class="dpi-track">
                    <input
                        type="range"
                        min="0"
                        max="1000"
                        step="1"
                        class="dpi-range"
                        disabled=move || !enabled
                        attr:style=move || format!("--fill:{:.2}%", pos.get() * 100.0)
                        prop:value=move || (pos.get() * 1000.0).round().to_string()
                        on:input=move |ev| {
                            let p = event_target_value(&ev).parse::<f64>().unwrap_or(0.0) / 1000.0;
                            set_local.set(pos_to_dpi(p));
                        }
                        on:change=move |_| {
                            commit.call(local.get());
                        }
                    />
                    <div class="dpi-ticks"></div>
                </div>
                {move || if label == "X" || label == "Y" {
                    view! {}.into_view()
                } else {
                    view! {
                        <div class="dpi-scale">
                            <span>"100"</span><span>"500"</span><span>"1500"</span>
                            <span>"10000"</span><span>"15000"</span><span>"35000"</span>
                        </div>
                    }.into_view()
                }}
            </div>
        </div>
    }
}

#[component]
fn DpiStageRow(
    index: usize,
    saved_index: usize,
    dot_index: usize,
    dpi: u32,
    dpi_y: u32,
    xy_enabled: bool,
    #[prop(into)] on_toggle_xy: Callback<usize>,
    #[prop(into)] on_push: Callback<()>,
    active: Signal<bool>,
    enabled: Signal<bool>,
    single_device: bool,
    allow_stage_zero: bool,
    set_stages: WriteSignal<Vec<u32>>,
    set_stages_y: WriteSignal<Vec<u32>>,
    set_xy_y_saved: WriteSignal<Vec<u32>>,
    set_active: WriteSignal<usize>,
    set_toast: WriteSignal<Toast>,
    #[prop(into)] on_edit_change: Callback<bool>,
) -> impl IntoView {
    let dot_color = ["#ff4d4f", "#44d62c", "#44d62c", "#3a9fe0", "#f5a623"][dot_index.min(4)];

    // Update only the local signal; the parent's `on_push` builds the full
    // payload (mirroring Y to X on stages that have XY split disabled) and
    // writes it to the device.
    let make_commit = move |is_y: bool| -> Callback<u32> {
        let set_stages = set_stages;
        let set_stages_y = set_stages_y;
        let set_xy_y_saved = set_xy_y_saved;
        let on_push = on_push;
        Callback::new(move |value: u32| {
            if is_y {
                set_stages_y.update(|v| {
                    if index < v.len() {
                        v[index] = value;
                    }
                });
                set_xy_y_saved.update(|v| {
                    while v.len() <= saved_index {
                        v.push(0);
                    }
                    v[saved_index] = value;
                });
            } else {
                set_stages.update(|v| {
                    if index < v.len() {
                        v[index] = value;
                    }
                });
            }
            on_push.call(());
        })
    };
    let commit_x = make_commit(false);
    let commit_y = make_commit(true);
    let toggle_xy = on_toggle_xy;
    let push = on_push;

    view! {
        <div class="dpi-row" class:active=move || active.get()>
            <button
                class="dpi-badge"
                class:active=move || active.get()
                on:click=move |_| {
                    if !enabled.get() || single_device {
                        return;
                    }
                    if index == 0 && !allow_stage_zero {
                        show_toast(
                            set_toast,
                            "固件不允许第 1 档作为活动档，已保留当前档".into(),
                            true,
                        );
                        return;
                    }
                    set_active.set(index);
                    push.call(());
                }
            >
                <span class="badge-dot" attr:style=format!("background:{dot_color}")></span>
                {index + 1}
            </button>
            <div class="dpi-axes" class:xy=xy_enabled>
                <div class="dpi-axis-head">
                    <span class="dpi-axis-hint">
                        {move || if xy_enabled { "X / Y 独立" } else { "单轴" }}
                    </span>
                    <button
                        class="xy-toggle"
                        class:on=xy_enabled
                        disabled=move || !enabled.get()
                        title=move || if xy_enabled { "关闭该档 X/Y 独立" } else { "为该档启用 X/Y 独立" }
                        on:click=move |_| toggle_xy.call(index)
                    >"X/Y"</button>
                </div>
                <DpiAxis
                    label=if xy_enabled { "X" } else { "" }
                    value=dpi
                    enabled=enabled.get()
                    dot_color=Some(dot_color.to_string())
                    on_commit=commit_x
                    on_edit_change=on_edit_change
                />
                {move || if xy_enabled {
                    view! {
                        <DpiAxis
                            label="Y"
                            value=dpi_y
                            enabled=enabled.get()
                            dot_color=Some("#3a9fe0".to_string())
                            on_commit=commit_y
                            on_edit_change=on_edit_change
                        />
                    }.into_view()
                } else {
                    view! {}.into_view()
                }}
            </div>
        </div>
    }
}

#[component]
fn DpiPanel(
    status: ReadSignal<Option<DeviceStatus>>,
    set_toast: WriteSignal<Toast>,
    reload: WriteSignal<u32>,
    levels_on: ReadSignal<bool>,
    set_levels_on: WriteSignal<bool>,
) -> impl IntoView {
    let (stages, set_stages) = create_signal(Vec::<u32>::new());
    let (stages_y, set_stages_y) = create_signal(Vec::<u32>::new());
    let (active, set_active) = create_signal(0usize);
    // Per-stage X/Y independence: one flag per DPI stage (not global).
    let (xy_flags, set_xy_flags) = create_signal(Vec::<bool>::new());
    // Remembered independent Y per stage (0 = none), so turning a stage's X/Y
    // switch OFF then back ON restores Y instead of the mirrored X value.
    let (xy_y_saved, set_xy_y_saved) = create_signal(Vec::<u32>::new());
    // Keep the 5-stage table while the user is in single-stage mode.
    let (saved_stages, set_saved_stages) = create_signal(Vec::<u32>::new());
    let (saved_stages_y, set_saved_stages_y) = create_signal(Vec::<u32>::new());
    let (saved_xy_flags, set_saved_xy_flags) = create_signal(Vec::<bool>::new());
    let (saved_active, set_saved_active) = create_signal(0usize);
    // Track the last hardware snapshot we applied and the last local write, so
    // external DPI changes (Synapse, physical DPI button) refresh the UI while
    // our own write-through readback never clobbers an in-progress edit.
    let last_sig: Rc<RefCell<Option<(Vec<u32>, Vec<u32>, usize)>>> = Rc::new(RefCell::new(None));
    let last_write = Rc::new(Cell::new(0f64));
    let mark_write = {
        let last_write = last_write.clone();
        move || last_write.set(js_sys::Date::now())
    };
    let last_sig_for_reload = last_sig.clone();
    let last_write_for_reload = last_write.clone();

    // While a DPI text box is being edited, freeze hardware snapshot sync so
    // an external stage change (Synapse / physical DPI key) cannot tear down
    // the input and discard the draft before blur/Enter commits it.
    let (dpi_editing, set_dpi_editing) = create_signal(false);
    let on_edit_change = {
        let last_write_for_edit = last_write.clone();
        Callback::new(move |editing: bool| {
            if !editing {
                // Protect the value being committed from an immediate status
                // snapshot restore before toggling editing back off.
                last_write_for_edit.set(js_sys::Date::now());
            }
            set_dpi_editing.set(editing);
        })
    };

    create_effect(move |_| {
        if let Some(s) = status.get() {
            if s.dpi_stages.is_empty() {
                return;
            }
            let sig = (
                s.dpi_stages.clone(),
                s.dpi_y_stages.clone(),
                s.active_dpi_stage,
            );
            if dpi_editing.get() {
                *last_sig.borrow_mut() = Some(sig);
                return;
            }
            if last_write.get() > 0.0 && js_sys::Date::now() - last_write.get() < 1500.0 {
                // Only track external active-stage changes while editing; a
                // local write or switch toggle must not be overwritten by a
                // stale status snapshot arriving during the protection window.
                if dpi_editing.get() {
                    let len = stages.get().len().max(1);
                    set_active.set(s.active_dpi_stage.min(len - 1));
                }
                return;
            }
            if last_sig.borrow().as_ref() == Some(&sig) {
                return;
            }
            *last_sig.borrow_mut() = Some(sig);

            // The server-persisted `levels_on` switch is authoritative. Synapse
            // can normalize count=1 into a 5-stage table; the OFF preference
            // keeps the UI on a single stage until the user explicitly turns ON.
            let single = !s.simulated && s.dpi_stages.len() == 1;
            let treat_single = single || !levels_on.get();
            let mut list = s.dpi_stages.clone();
            while list.len() < 5 {
                list.push(*list.last().unwrap_or(&400));
            }
            let mut ylist = if s.dpi_y_stages.is_empty() {
                list.clone()
            } else {
                let mut v = s.dpi_y_stages.clone();
                while v.len() < list.len() {
                    v.push(*v.last().unwrap_or(&400));
                }
                v
            };
            // A stage starts out XY-split only if the device reports a
            // different Y value than X for it.
            let flags: Vec<bool> = (0..list.len())
                .map(|i| ylist.get(i).copied().unwrap_or(list[i]) != list[i])
                .collect();
            if xy_y_saved.get().is_empty() {
                if let Some(v) = s.saved_dpi_stages.as_ref().filter(|v| !v.xy_y_saved.is_empty()) {
                    set_xy_y_saved.set(v.xy_y_saved.clone());
                }
            }
            if treat_single {
                // count=1, or Synapse normalized it to a 5-stage table while
                // the user's OFF preference is active: keep the currently
                // effective stage, not blindly the first stage.
                let idx = s.active_dpi_stage.min(list.len() - 1);
                let x = list[idx];
                let y = ylist[idx];
                // The server-persisted multi-stage table is authoritative:
                // Synapse normalization never erases its per-stage X/Y values.
                if let Some(v) = s.saved_dpi_stages.as_ref().filter(|v| v.stages_x.len() >= 2) {
                    let mut sy = v.stages_y.clone();
                    while sy.len() < v.stages_x.len() {
                        sy.push(*sy.last().unwrap_or(&400));
                    }
                    if saved_stages.get() != v.stages_x || saved_stages_y.get() != sy {
                        set_saved_stages.set(v.stages_x.clone());
                        set_saved_stages_y.set(sy);
                        set_saved_active.set(v.active.min(v.stages_x.len() - 1));
                    }
                } else if saved_stages.get().len() < 2 || list.iter().any(|&v| v != list[0]) {
                    set_saved_stages.set(list.clone());
                    set_saved_stages_y.set(ylist.clone());
                    set_saved_active.set(idx);
                }
                // A single-stage hardware report only has one X/Y pair; pad the
                // 5-stage snapshot to 5 identical values above, so remember the
                // independent Y only for the active stage (never all stages).
                let slot = saved_active.get();
                if y != x || xy_flags.get().first().copied().unwrap_or(false) {
                    set_xy_y_saved.update(|v| {
                        while v.len() <= slot {
                            v.push(0);
                        }
                        v[slot] = y;
                    });
                }
                // levels_on is owned by App pref + toggle_levels only. Never
                // flip it here from a status snapshot, or a poll arriving
                // between the click and the HID write cancels the toggle.
                set_stages.set(vec![x]);
                set_stages_y.set(vec![y]);
                set_xy_flags.set(vec![flags[idx]]);
                set_active.set(0);
            } else {
                set_xy_y_saved.update(|v| {
                    while v.len() < flags.len() {
                        v.push(0);
                    }
                    for i in 0..flags.len() {
                        if flags[i] && ylist[i] != list[i] {
                            v[i] = ylist[i];
                        }
                    }
                });
                let idx = s.active_dpi_stage.min(list.len() - 1);
                set_stages.set(list.clone());
                set_stages_y.set(ylist.clone());
                set_saved_xy_flags.set(flags.clone());
                set_xy_flags.set(flags);
                set_saved_stages.set(list);
                set_saved_stages_y.set(ylist);
                set_saved_active.set(idx);
                set_active.set(idx);
            }
        }
    });

    // Single source of truth for writing the current UI state to the device.
    // `levels_enabled` is carried in the same POST as the DPI table so the
    // server commits the switch and hardware atomically under its write lock.
    let write_dpi = {
        let set_toast = set_toast;
        let reload = reload;
        let mark_write = mark_write.clone();
        move |levels_enabled: Option<bool>| {
            let (x, y, idx) = dpi_payload(
                &stages.get(),
                &stages_y.get(),
                &xy_flags.get(),
                !levels_on.get(),
                active.get(),
            );
            mark_write();
            write_dpi_request(x, y, idx, levels_enabled, xy_y_saved.get(), set_toast, reload);
        }
    };
    let push = {
        let write_dpi = write_dpi.clone();
        Callback::new(move |_| write_dpi(None))
    };

    // Toggle X/Y independence for ONE stage. Turning it off mirrors Y to X in
    // hardware but remembers the independent Y; turning it back on restores
    // that Y instead of the mirrored X value.
    let toggle_xy = {
        let set_stages_y = set_stages_y;
        let write_dpi = write_dpi.clone();
        let mark_write = mark_write.clone();
        Callback::new(move |index: usize| {
            let mut flags = xy_flags.get();
            while flags.len() < stages.get().len() {
                flags.push(false);
            }
            if index >= flags.len() {
                return;
            }
            let turning_on = !flags[index];
            let x = stages.get().get(index).copied().unwrap_or(400);
            let cur_y = stages_y.get().get(index).copied().unwrap_or(x);
            // In single-stage mode the visible row is index 0 but maps to the
            // active stage in the remembered 5-stage table.
            let slot = if !levels_on.get() {
                saved_active.get()
            } else {
                index
            };
            flags[index] = turning_on;
            if turning_on {
                let saved_y = xy_y_saved.get().get(slot).copied().unwrap_or(0);
                let restored_y = if saved_y != 0 { saved_y } else { cur_y };
                set_stages_y.update(|v| {
                    if index < v.len() {
                        v[index] = restored_y;
                    }
                });
            } else {
                if cur_y != x {
                    set_xy_y_saved.update(|v| {
                        while v.len() <= slot {
                            v.push(0);
                        }
                        v[slot] = cur_y;
                    });
                } else {
                    set_xy_y_saved.update(|v| {
                        if slot < v.len() {
                            v[slot] = 0;
                        }
                    });
                }
                set_stages_y.update(|v| {
                    if index < v.len() {
                        v[index] = x;
                    }
                });
            }
            // Freeze status sync while committing the toggle so a stale poll
            // cannot rebuild the Y value from the pre-toggle hardware snapshot.
            mark_write();
            set_xy_flags.set(flags);
            write_dpi(None);
        })
    };

    let last_sig_for_toggle = last_sig_for_reload.clone();
    let last_write_for_toggle = last_write_for_reload.clone();

    let last_toggle = Rc::new(Cell::new(0f64));
    let toggle_levels = {
        let reload = reload;
        let write_dpi = write_dpi.clone();
        let mark_write = mark_write.clone();
        let status = status;
        let last_toggle = last_toggle.clone();
        move || {
            // Ignore touch/mouse bounce that would immediately undo the toggle.
            let now = js_sys::Date::now();
            if now - last_toggle.get() < 350.0 {
                return;
            }
            last_toggle.set(now);
            // Freeze status-driven sync while rewriting the DPI table: a poll
            // from before the switch (single-stage) must not rebuild the
            // 5-stage table from the stale hardware snapshot mid-toggle.
            mark_write();
            *last_sig_for_toggle.borrow_mut() = status
                .get()
                .map(|s| (s.dpi_stages.clone(), s.dpi_y_stages.clone(), s.active_dpi_stage));
            let serial = status
                .get()
                .and_then(|s| s.serial)
                .unwrap_or_default();
            let next_on = !levels_on.get();
            save_dpi_levels_pref(&serial, next_on);
            if levels_on.get() {
                // Turning levels OFF: keep only the currently effective stage,
                // and snapshot the full multi-stage X/Y table + XY flags.
                let list = stages.get();
                let ylist = stages_y.get();
                let idx = active.get().min(list.len().saturating_sub(1));
                let current = list.get(idx).copied().unwrap_or(400);
                let current_y = ylist.get(idx).copied().unwrap_or(current);
                let prev_x = saved_stages.get();
                let prev_y = saved_stages_y.get();
                let prev_flags = xy_flags.get();
                let mut full_flags = prev_flags.clone();
                while full_flags.len() < prev_x.len() {
                    full_flags.push(false);
                }
                set_saved_stages.set(prev_x);
                set_saved_stages_y.set(prev_y);
                set_saved_xy_flags.set(full_flags);
                set_saved_active.set(idx);
                set_stages.set(vec![current]);
                set_stages_y.set(vec![current_y]);
                set_xy_flags.set(vec![prev_flags.get(idx).copied().unwrap_or(false)]);
                set_active.set(0);
                set_levels_on.set(false);
                write_dpi(Some(false));
            } else {
                // Turning levels ON: prefer the live hardware's distinct 5-stage
                // table (e.g. set by Synapse), restoring per-stage X/Y values and
                // XY-split flags from the saved snapshot when single-stage mode
                // normalized them away.
                let live = status.get().filter(|s| {
                    s.dpi_stages.len() >= 2 && s.dpi_stages.iter().any(|&v| v != s.dpi_stages[0])
                });
                let (saved, saved_y, saved_flags, idx) = match live {
                    Some(s) => {
                        let mut xs = s.dpi_stages.clone();
                        let mut ys = if s.dpi_y_stages.len() == xs.len() {
                            s.dpi_y_stages.clone()
                        } else {
                            xs.clone()
                        };
                        while xs.len() < 5 {
                            xs.push(*xs.last().unwrap_or(&400));
                            ys.push(*ys.last().unwrap_or(&400));
                        }
                        let prev_x = saved_stages.get();
                        let prev_y = saved_stages_y.get();
                        let prev_flags = saved_xy_flags.get();
                        let prev_xy_y = xy_y_saved.get();
                        for i in 0..xs.len() {
                            if prev_flags.get(i).copied().unwrap_or(false)
                                && prev_x.get(i) == xs.get(i)
                                && ys.get(i) == xs.get(i)
                            {
                                let py = prev_xy_y
                                    .get(i)
                                    .copied()
                                    .filter(|&v| v != 0)
                                    .or_else(|| prev_y.get(i).copied());
                                if let Some(py) = py {
                                    ys[i] = py;
                                }
                            }
                        }
                        let flags: Vec<bool> = (0..xs.len())
                            .map(|i| ys.get(i).copied().unwrap_or(xs[i]) != xs[i])
                            .collect();
                        let idx = s.active_dpi_stage.min(xs.len() - 1);
                        (xs, ys, flags, idx)
                    }
                    None => {
                        let mut saved = saved_stages.get();
                        let mut saved_y = saved_stages_y.get();
                        while saved_y.len() < saved.len() {
                            saved_y.push(saved[saved_y.len()]);
                        }
                        let mut flags = saved_xy_flags.get();
                        while flags.len() < saved.len() {
                            let i = flags.len();
                            flags.push(saved_y.get(i).copied().unwrap_or(saved[i]) != saved[i]);
                        }
                        // Merge any single-stage edits made while levels were OFF
                        // into the currently effective stage.
                        let idx = saved_active.get().min(saved.len().saturating_sub(1));
                        if idx < saved.len() {
                            if let Some(&single_x) = stages.get().first() {
                                saved[idx] = single_x;
                                saved_y[idx] = stages_y.get().first().copied().unwrap_or(single_x);
                            }
                            if let Some(&single_flag) = xy_flags.get().first() {
                                flags[idx] = single_flag;
                                if single_flag && saved_y[idx] == saved[idx] {
                                    if let Some(&sy) = xy_y_saved.get().get(idx) {
                                        if sy != 0 {
                                            saved_y[idx] = sy;
                                        }
                                    }
                                }
                            }
                        }
                        (saved, saved_y, flags, idx)
                    }
                };
                set_levels_on.set(true);
                if saved.is_empty() {
                    *last_sig_for_toggle.borrow_mut() = None;
                    last_write_for_toggle.set(0.0);
                    set_stages.set(Vec::new());
                    set_stages_y.set(Vec::new());
                    set_xy_flags.set(Vec::new());
                    reload.update(|v| *v += 1);
                } else {
                    set_saved_stages.set(saved.clone());
                    set_saved_stages_y.set(saved_y.clone());
                    set_saved_xy_flags.set(saved_flags.clone());
                    set_saved_active.set(idx);
                    set_stages.set(saved.clone());
                    set_stages_y.set(saved_y.clone());
                    set_xy_flags.set(saved_flags);
                    set_active.set(idx);
                    write_dpi(Some(true));
                }
            }
        }
    };

    let last_sig_for_btn = last_sig_for_reload.clone();
    let last_write_for_btn = last_write_for_reload.clone();

    let stage_rows = {
        let push = push;
        let toggle_xy = toggle_xy;
        move || {
            let list = stages.get();
            let single = !levels_on.get();
            let ylist = stages_y.get();
            let flags = xy_flags.get();
            let single_dpi = list.first().copied().unwrap_or(400);
            let single_dpi_y = ylist.first().copied().unwrap_or(single_dpi);
            let single_dot = saved_active.get();

            if single {
                let xy = flags.first().copied().unwrap_or(false);
                view! {
                    <DpiStageRow
                        index=0
                        saved_index=single_dot
                        dot_index=single_dot
                        dpi=single_dpi
                        dpi_y=single_dpi_y
                        xy_enabled=xy
                        on_toggle_xy=toggle_xy
                        on_push=push
                        active=Signal::derive(move || true)
                        enabled=Signal::derive(move || true)
                        single_device=true
                        allow_stage_zero=true
                        set_stages=set_stages
                        set_stages_y=set_stages_y
                        set_xy_y_saved=set_xy_y_saved
                        set_active=set_active
                        set_toast=set_toast
                        on_edit_change=on_edit_change
                    />
                }
                .into_view()
            } else {
                list.into_iter()
                    .enumerate()
                    .map(|(index, dpi)| {
                        let dpi_y = ylist.get(index).copied().unwrap_or(dpi);
                        let xy = flags.get(index).copied().unwrap_or(false);
                        view! {
                            <DpiStageRow
                                index=index
                                saved_index=index
                                dot_index=index
                                dpi=dpi
                                dpi_y=dpi_y
                                xy_enabled=xy
                                on_toggle_xy=toggle_xy
                                on_push=push
                                active=Signal::derive(move || active.get() == index)
                                enabled=Signal::derive(move || true)
                                single_device=false
                                allow_stage_zero=true
                                set_stages=set_stages
                                set_stages_y=set_stages_y
                                set_xy_y_saved=set_xy_y_saved
                                set_active=set_active
                                set_toast=set_toast
                                on_edit_change=on_edit_change
                            />
                        }
                    })
                    .collect_view()
            }
        }
    };

    view! {
        <div class="dpi-solo">
            <div class="syn-card">
                <div class="syn-title">"灵敏度"</div>
                <div class="syn-sub">
                    {move || if levels_on.get() {
                        "点击数字编辑 DPI，或用 +/- 微调；离开输入框或按回车保存。"
                    } else {
                        "单档模式：只保留当前生效档位，修改直接写入该档。"
                    }}
                </div>
                <div class="syn-toggle" on:click=move |_| toggle_levels()>
                    <span>"灵敏度等级"</span>
                    <div class="switch" class:on=levels_on></div>
                </div>
                <div class="dpi-list">{stage_rows}</div>
                <p class="syn-note">
                    "每档右上角的 X/Y 按钮可为该档单独开启双轴独立；关闭时该档 Y 跟随 X。"
                </p>
            </div>

            <div class="syn-side">
                <div class="syn-card">
                    <div class="syn-title">"档位同步"</div>
                    <div class="syn-sub">
                        {move || {
                            let idx = active.get();
                            let x = stages.get().get(idx).copied().unwrap_or(0);
                            let y = stages_y.get().get(idx).copied().unwrap_or(x);
                            let xy = xy_flags.get().get(idx).copied().unwrap_or(false);
                            if !levels_on.get() {
                                format!("单档模式 · {} DPI", x)
                            } else if xy {
                                format!("活动档位 {} · X {} / Y {} DPI", idx + 1, x, y)
                            } else {
                                format!("活动档位 {} · {} DPI", idx + 1, x)
                            }
                        }}
                    </div>
                    <button
                        class="btn primary syn-action"
                        disabled=move || !levels_on.get()
                        on:click=move |_| {
                            mark_write();
                            post_dpi_cycle(set_toast, reload);
                        }
                    >
                        "切换下一档"
                    </button>
                    <button
                        class="btn syn-action"
                        on:click=move |_| {
                            *last_sig_for_btn.borrow_mut() = None;
                            last_write_for_btn.set(0.0);
                            set_stages.set(Vec::new());
                            set_stages_y.set(Vec::new());
                            set_xy_flags.set(Vec::new());
                            reload.update(|v| *v += 1);
                        }
                    >
                        "从设备重新读取"
                    </button>
                    <p class="syn-note">
                        {move || if levels_on.get() {
                            "真机使用 0x04/0x86 VARSTORE 命令，5 档独立写入。"
                        } else {
                            "单档模式把 DPI 表写为 1 档（count=1），与雷云关闭「灵敏度等级」一致。"
                        }}
                    </p>
                </div>
            </div>
        </div>
    }
}

// ---------- Lighting ----------

#[component]
fn LightingPanel(
    set_toast: WriteSignal<Toast>,
    reload: WriteSignal<u32>,
) -> impl IntoView {
    let effects = ["off", "static", "breathing", "spectrum", "wave"];
    let labels = ["关闭", "静态", "呼吸", "光谱", "波浪"];
    let (effect, set_effect) = create_signal("static".to_string());
    let (color, set_color) = create_signal("00ff00".to_string());
    let (bright, set_bright) = create_signal(80u32);

    let apply = move || {
        let body = serde_json::to_string(&SetLightingRequest {
            effect: effect.get(),
            color: color.get(),
            brightness: bright.get(),
        }).unwrap();
        let set_toast = set_toast;
        let reload = reload.clone();
        spawn_local(async move {
            let res = post_empty("api/lighting", &body).await;
            result_toast(res, set_toast, "灯效已应用");
            reload.update(|v| *v += 1);
        });
    };

    let set_brightness = move || {
        let body = serde_json::to_string(&SetBrightnessRequest { percent: bright.get() }).unwrap();
        let set_toast = set_toast;
        let reload = reload.clone();
        spawn_local(async move {
            let res = post_empty("api/brightness", &body).await;
            result_toast(res, set_toast, "亮度已更新");
            reload.update(|v| *v += 1);
        });
    };

    view! {
        <Card title="RGB 灯效" hint="Lighting">
            <label class="field">"效果模式"</label>
            <div class="seg">
                {effects.iter().zip(labels.iter()).map(|(e, l)| {
                    let set_effect = set_effect;
                    let e = e.to_string();
                    let e_click = e.clone();
                    view! {
                        <button
                            class="chip sm"
                            class:active=move || effect.get() == e
                            on:click=move |_| set_effect.set(e_click.clone())
                        >{*l}</button>
                    }
                }).collect_view()}
            </div>
            <label class="field">"颜色"</label>
            <div class="row">
                <input
                    type="color"
                    prop:value=move || format!("#{}", color.get())
                    on:input=move |ev| {
                        let v = event_target_value(&ev);
                        set_color.set(v.trim_start_matches('#').to_string());
                    }
                />
                <input
                    class="grow"
                    type="text"
                    prop:value=color
                    on:input=move |ev| set_color.set(event_target_value(&ev))
                    placeholder="00ff00"
                />
            </div>
            <label class="field">
                "亮度 " {move || format!("{}%", bright.get())}
            </label>
            <input
                type="range" min="0" max="100"
                prop:value=move || bright.get().to_string()
                on:input=move |ev| set_bright.set(event_target_value(&ev).parse().unwrap_or(0))
            />
            <div class="row" style="margin-top:18px;">
                <button class="btn primary" on:click=move |_| apply()>"应用灯效"</button>
                <button class="btn" on:click=move |_| set_brightness()>"仅调亮度"</button>
            </div>
        </Card>
    }
}

// ---------- Settings ----------

#[component]
fn SettingsPanel(
    status: ReadSignal<Option<DeviceStatus>>,
    settings: ReadSignal<Option<SettingsDto>>,
    store_status: ReadSignal<Option<StoreStatusDto>>,
    set_toast: WriteSignal<Toast>,
    reload: WriteSignal<u32>,
) -> impl IntoView {
    let (theme, set_theme) = create_signal("system".to_string());
    let (idle_s, set_idle_s) = create_signal(300u16);
    let (low_batt, set_low_batt) = create_signal(15u8);
    let (dev_mode, set_dev_mode) = create_signal(0u8);
    let (profiles, set_profiles) = create_signal(Vec::<ProfileDto>::new());
    let (start_with_windows, set_start_with_windows) = create_signal(true);
    let (start_in_background, set_start_in_background) = create_signal(false);

    create_effect(move |_| {
        if let Some(s) = settings.get() {
            set_theme.set(s.theme);
            set_start_with_windows.set(s.start_with_windows);
            set_start_in_background.set(s.start_in_background);
        }
    });

    let load_profiles = {
        let reload_done = reload.clone();
        move || {
            let set_profiles = set_profiles;
            let set_toast = set_toast;
            let _ = reload_done;
            spawn_local(async move {
                match api_call::<Vec<ProfileDto>>("api/profiles", "GET", None).await {
                    Ok(p) => set_profiles.set(p),
                    Err(e) => show_toast(set_toast, e, true),
                }
            });
        }
    };
    load_profiles();

    let save_theme = move || {
        let cur = settings.get();
        let dto = SettingsDto {
            theme: theme.get(),
            start_with_windows: cur.as_ref().map(|s| s.start_with_windows).unwrap_or(true),
            start_in_background: cur.as_ref().map(|s| s.start_in_background).unwrap_or(false),
            play_sounds_on_connect: cur.as_ref().map(|s| s.play_sounds_on_connect).unwrap_or(true),
            smart_polling: cur.as_ref().map(|s| s.smart_polling.clone()).unwrap_or_else(|| SmartPollingDto {
                enabled: true, idle_hz: 125, scan_interval_ms: 1000,
                enter_debounce: 1, leave_debounce: 2, foreground_only: false, games: vec![],
            }),
        };
        let body = serde_json::to_string(&dto).unwrap();
        let set_toast = set_toast;
        let reload = reload.clone();
        spawn_local(async move {
            let res = put_empty("api/settings", &body).await;
            result_toast(res, set_toast, "设置已保存");
            reload.update(|v| *v += 1);
        });
    };

    let save_startup = move |enabled: bool| {
        set_start_with_windows.set(enabled);
        set_start_in_background.set(enabled);
        let body = serde_json::to_string(&StartupSettingsDto { enabled }).unwrap();
        let label = if enabled {
            "已开启开机启动（后台运行，仅任务栏托盘图标）"
        } else {
            "已关闭开机启动"
        };
        let set_toast = set_toast;
        let reload = reload.clone();
        spawn_local(async move {
            let res = put_empty("api/startup", &body).await;
            if res.is_err() {
                set_start_with_windows.set(!enabled);
                set_start_in_background.set(!enabled);
            }
            result_toast(res, set_toast, label);
            reload.update(|v| *v += 1);
        });
    };

    let apply_idle = {
        let set_toast = set_toast;
        let reload = reload.clone();
        move || {
            let body = serde_json::to_string(&IdleRequest { seconds: idle_s.get() }).unwrap();
            let set_toast = set_toast;
            let reload = reload.clone();
            spawn_local(async move {
                let res = post_empty("api/idle", &body).await;
                result_toast(res, set_toast, "空闲时间已设置");
                reload.update(|v| *v += 1);
            });
        }
    };
    let apply_low = {
        let set_toast = set_toast;
        let reload = reload.clone();
        move || {
            let body = serde_json::to_string(&LowBatteryRequest { percent: low_batt.get() }).unwrap();
            let set_toast = set_toast;
            let reload = reload.clone();
            spawn_local(async move {
                let res = post_empty("api/low-battery", &body).await;
                result_toast(res, set_toast, "低电量阈值已设置");
                reload.update(|v| *v += 1);
            });
        }
    };
    let apply_mode = {
        let set_toast = set_toast;
        let reload = reload.clone();
        move || {
            let body = serde_json::to_string(&DeviceModeRequest { mode: dev_mode.get() }).unwrap();
            let set_toast = set_toast;
            let reload = reload.clone();
            spawn_local(async move {
                let res = post_empty("api/device-mode", &body).await;
                result_toast(res, set_toast, "设备模式已设置");
                reload.update(|v| *v += 1);
            });
        }
    };

    let export_config = {
        let set_toast = set_toast;
        move |_| {
            let set_toast = set_toast;
            spawn_local(async move {
                match api_call::<serde_json::Value>("api/store/export", "GET", None).await {
                    Ok(data) => {
                        let text = serde_json::to_string_pretty(&data).unwrap_or_default();
                        let arr = js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(&text));
                        if let Ok(blob) = web_sys::Blob::new_with_str_sequence(&arr) {
                            if let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) {
                                if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
                                    if let Ok(a) = doc.create_element("a") {
                                        let _ = a.set_attribute("href", &url);
                                        let _ = a.set_attribute("download", "winrazer-config.json");
                                        let _ = a.dyn_into::<web_sys::HtmlElement>().map(|e| e.click());
                                    }
                                }
                                let _ = web_sys::Url::revoke_object_url(&url);
                            }
                        }
                        show_toast(set_toast, "配置已导出".to_string(), false);
                    }
                    Err(e) => show_toast(set_toast, format!("导出失败：{e}"), true),
                }
            });
        }
    };

    let import_config = {
        let set_toast = set_toast;
        let reload = reload.clone();
        move |ev: leptos::ev::Event| {
            let input = event_target::<web_sys::HtmlInputElement>(&ev);
            let file = input.files().and_then(|f| f.item(0));
            let Some(file) = file else { return };
            let set_toast = set_toast;
            let reload = reload.clone();
            spawn_local(async move {
                let text = match wasm_bindgen_futures::JsFuture::from(file.text()).await {
                    Ok(v) => v.as_string().unwrap_or_default(),
                    Err(e) => {
                        show_toast(set_toast, format!("读取文件失败：{}", js_err(&e)), true);
                        return;
                    }
                };
                match api_call::<StoreStatusDto>("api/store/import", "POST", Some(&text)).await {
                    Ok(_) => {
                        show_toast(set_toast, "配置已导入并同步".to_string(), false);
                        reload.update(|v| *v += 1);
                    }
                    Err(e) => show_toast(set_toast, format!("导入失败：{e}"), true),
                }
            });
        }
    };

    view! {
        <div class="grid">
            <Card title="外观" hint="Theme">
                <label class="field">"主题"</label>
                <select prop:value=theme on:change=move |ev| set_theme.set(event_target_value(&ev))>
                    <option value="system">"跟随系统"</option>
                    <option value="dark">"深色"</option>
                    <option value="light">"浅色"</option>
                    <option value="razer-green">"雷蛇绿"</option>
                </select>
                <button class="btn primary" style="margin-top:14px;" on:click=move |_| save_theme()>"保存"</button>
            </Card>

            <Card title="启动" hint="Startup">
                <div class="toggle" on:click=move |_| save_startup(!start_with_windows.get())>
                    <div class="switch" class:on=start_with_windows></div>
                    <div>
                        <div>"开机启动"</div>
                        <div class="syn-note">"勾选后随 Windows 启动，在后台运行且只在任务栏显示托盘图标；双击图标打开主界面，右键菜单可打开主界面或退出"</div>
                    </div>
                </div>
            </Card>

            <Card title="电源与设备" hint="Power">
                <label class="field">"空闲休眠时间（秒）"</label>
                <input type="number" min="0"
                    prop:value=move || idle_s.get().to_string()
                    on:input=move |ev| set_idle_s.set(event_target_value(&ev).parse().unwrap_or(300)) />
                <button class="btn" style="margin-top:8px;" on:click=move |_| apply_idle()>"应用"</button>

                <label class="field">"低电量提醒阈值 (%)"</label>
                <input type="number" min="0" max="100"
                    prop:value=move || low_batt.get().to_string()
                    on:input=move |ev| set_low_batt.set(event_target_value(&ev).parse().unwrap_or(15)) />
                <button class="btn" style="margin-top:8px;" on:click=move |_| apply_low()>"应用"</button>

                <label class="field">"设备模式 (0=普通, 3=驱动)"</label>
                <div class="row">
                    <input type="number" min="0" max="3" class="grow"
                        prop:value=move || dev_mode.get().to_string()
                        on:input=move |ev| set_dev_mode.set(event_target_value(&ev).parse().unwrap_or(0)) />
                    <button class="btn" on:click=move |_| apply_mode()>"设置"</button>
                </div>
            </Card>

            <div class="card wide">
                <h2>"设备配置档" <span class="hint">"一键应用轮询 + DPI + 灯效"</span></h2>
                <div class="seg">
                    {move || profiles.get().into_iter().map(|p| {
                        let set_toast = set_toast;
                        let reload = reload.clone();
                        let body = serde_json::to_string(&ApplyProfileRequest { name: p.name.clone() }).unwrap();
                        view! {
                            <button class="chip" on:click=move |_| {
                                let body = body.clone();
                                let set_toast = set_toast;
                                let reload = reload.clone();
                                spawn_local(async move {
                                    let res = post_empty("api/profiles/apply", &body).await;
                                    result_toast(res, set_toast, &format!("已应用配置档"));
                                    reload.update(|v| *v += 1);
                                });
                            }>
                                {p.name.clone()}
                                <small style="color:#8b929e;margin-left:6px;">{format!("{} Hz", p.polling_hz)}</small>
                            </button>
                        }
                    }).collect_view()}
                </div>
                <p class="section-note" style="margin-top:14px;">
                    "全局配置在 %APPDATA%/WinRazer/config.json；各设备缓存按序列号存于 %LOCALAPPDATA%/WinRazer/device-store。"
                </p>
            </div>

            <div class="card wide">
                <h2>"设备配置缓存" <span class="hint">"Synapse-style Device Store"</span></h2>
                <div class="kv-grid">
                    <Kv k="设备缓存键" v=Signal::derive(move || store_status.get().map(|s| s.device_key).unwrap_or_else(|| "—".into())) class="" />
                    <Kv k="Schema" v=Signal::derive(move || store_status.get().map(|s| format!("v{}", s.schema_version)).unwrap_or_else(|| "—".into())) class="" />
                    <Kv k="当前配置档" v=Signal::derive(move || store_status.get().map(|s| s.active_profile).unwrap_or_else(|| "—".into())) class="" />
                    <Kv k="运行时修订" v=Signal::derive(move || store_status.get().map(|s| s.runtime_revision.to_string()).unwrap_or_else(|| "—".into())) class="" />
                    <Kv k="已记录设备" v=Signal::derive(move || store_status.get().map(|s| s.devices.to_string()).unwrap_or_else(|| "—".into())) class="" />
                    <Kv k="未保存草稿" v=Signal::derive(move || {
                        let key = store_status.get().map(|s| s.device_key).unwrap_or_default();
                        if unsaved_has_any(&key) { "有".to_string() } else { "无".to_string() }
                    }) class="" />
                </div>
                <p class="store-path" style="margin-top:10px;">
                    {move || store_status.get().map(|s| s.path).unwrap_or_default()}
                </p>
                <div class="row" style="margin-top:12px;">
                    <button class="btn" on:click=export_config>"导出配置"</button>
                    <label class="btn" style="cursor:pointer;">
                        "导入配置"
                        <input type="file" accept=".json,application/json" style="display:none;"
                            on:change=import_config />
                    </label>
                </div>
            </div>

            <Card title="连接状态" hint="Connection">
                <Kv k="设备" v=Signal::derive(move || status.get().map(|s| s.product_name).unwrap_or_else(|| "—".into())) class="" />
                <Kv k="模式" v=Signal::derive(move || match status.get() {
                    Some(s) if s.simulated => "模拟器".to_string(),
                    Some(_) => "真机 HID".to_string(),
                    None => "—".to_string(),
                }) class="" />
                <Kv k="轮询协议" v=Signal::derive(move || match status.get() {
                    Some(s) if s.uses_rate2 => "rate2".to_string(),
                    Some(_) => "classic".to_string(),
                    None => "—".to_string(),
                }) class="" />
            </Card>
        </div>
    }
}

// ---------- Custom keys (Synapse-style) ----------

/// Physical buttons shown around the mouse diagram, in display order.
const BTN_CATALOG: [(&str, &str); 8] = [
    ("left", "左键单击"),
    ("right", "右键单击"),
    ("scroll_click", "滚轮单击"),
    ("scroll_up", "向上滚动"),
    ("scroll_down", "向下滚动"),
    ("button4", "鼠标按键 4"),
    ("button5", "鼠标按键 5"),
    ("dpi", "向上循环灵敏度等级"),
];

fn btn_label(id: &str) -> &'static str {
    BTN_CATALOG.iter()
        .find(|(i, _)| *i == id)
        .map(|(_, l)| *l)
        .unwrap_or("")
}

/// Bundled 8-button layout used until the device-specific Synapse 4 layout is
/// fetched from the local server.
fn default_button_layout() -> ButtonLayoutDto {
    let raw = [
        ("LeftClick", "left", 114.0, 58.0, false),
        ("RightClick", "right", 181.0, 58.0, true),
        ("ScrollClick", "left", 147.0, 88.0, true),
        ("ScrollUp", "right", 148.0, 75.0, true),
        ("ScrollDown", "right", 148.0, 105.0, true),
        ("MouseButton5", "left", 88.0, 145.0, true),
        ("MouseButton4", "left", 88.0, 175.0, true),
        ("CycleUpSensitivityStages", "right", 207.0, 166.0, true),
    ];
    let mut left_rows = 0usize;
    let mut right_rows = 0usize;
    let buttons = raw
        .iter()
        .map(|(key, side, x, y, enabled)| {
            let row = if *side == "left" {
                let r = left_rows;
                left_rows += 1;
                r
            } else {
                let r = right_rows;
                right_rows += 1;
                r
            };
            let id = match *key {
                "LeftClick" => "left",
                "RightClick" => "right",
                "ScrollClick" => "scroll_click",
                "ScrollUp" => "scroll_up",
                "ScrollDown" => "scroll_down",
                "MouseButton4" => "button4",
                "MouseButton5" => "button5",
                _ => "dpi",
            };
            let label = btn_label(id);
            ButtonLayoutItemDto {
                id: id.to_string(),
                key: key.to_string(),
                label: label.to_string(),
                side: side.to_string(),
                row,
                x: *x,
                y: *y,
                enabled: *enabled,
            }
        })
        .collect();
    ButtonLayoutDto {
        cvs_w: 310.0,
        cvs_h: 340.0,
        dot_radius: 2.5,
        circle_radius: 5.5,
        x_left: 3.0,
        x_right: 307.0,
        y_start: 16.0,
        line_length: 53.0,
        dot_gap: 50.0,
        dot_color: "#9aa1ac".to_string(),
        active_color: "#44d62c".to_string(),
        hyper_color: "#fd8611".to_string(),
        buttons,
        source: "内置通用布局".to_string(),
        product_id: 0,
        button_image_url: String::new(),
    }
}

/// Actions the UI can assign to a button. Codes are stable strings persisted
/// in config.json; the label is what the user sees in the dropdown.
const ACTION_CATALOG: [(&str, &str); 18] = [
    ("default", "默认（原生功能）"),
    ("disabled", "禁用此按键"),
    ("dpi_cycle_up", "向上循环灵敏度等级"),
    ("dpi_cycle_down", "向下循环灵敏度等级"),
    ("dpi_next", "下一灵敏度档"),
    ("dpi_prev", "上一灵敏度档"),
    ("key:ctrl+c", "复制 (Ctrl+C)"),
    ("key:ctrl+v", "粘贴 (Ctrl+V)"),
    ("key:ctrl+x", "剪切 (Ctrl+X)"),
    ("key:alt+tab", "切换窗口 (Alt+Tab)"),
    ("key:win+d", "显示桌面 (Win+D)"),
    ("key:win+l", "锁定屏幕 (Win+L)"),
    ("media:vol_up", "音量 +"),
    ("media:vol_down", "音量 −"),
    ("media:mute", "静音切换"),
    ("media:play_pause", "播放 / 暂停"),
    ("click:left", "模拟鼠标左键"),
    ("click:right", "模拟鼠标右键"),
];

const LED_CATALOG: [(&str, &str, &str); 3] = [
    ("connection", "连接状态", "只有当设备连接到接收器时才会点亮并保持白色常亮。"),
    ("battery", "电池状态", "根据当前电量显示：绿色 (100%)、黄色 (66%)、橙色 (33%)、红色 (0%)。"),
    ("charging", "仅电池警告", "始终保持熄灭，仅在设备需要充电时闪烁红色。"),
];

fn normalize_bindings(
    mut list: Vec<ButtonBindingDto>,
    extra_ids: &[String],
) -> Vec<ButtonBindingDto> {
    for (id, _) in BTN_CATALOG.iter() {
        if !list.iter().any(|b| b.id == *id) {
            list.push(ButtonBindingDto { id: id.to_string(), action: "default".to_string() });
        }
    }
    for id in extra_ids {
        if !list.iter().any(|b| b.id == *id) {
            list.push(ButtonBindingDto { id: id.clone(), action: "default".to_string() });
        }
    }
    list
}

fn action_label(code: &str) -> String {
    ACTION_CATALOG.iter()
        .find(|(c, _)| *c == code)
        .map(|(_, l)| l.to_string())
        .unwrap_or_else(|| code.to_string())
}

fn stage_button_draft(
    store_status: ReadSignal<Option<StoreStatusDto>>,
    standard: &[ButtonBindingDto],
    hypershift: &[ButtonBindingDto],
    led: &str,
) {
    let key = store_status.get().map(|s| s.device_key).unwrap_or_default();
    if let Ok(body) = serde_json::to_string(&ButtonConfigDto {
        standard: standard.to_vec(),
        hypershift: hypershift.to_vec(),
        led_indicator: led.to_string(),
    }) {
        unsaved_set(&key, "buttons", &body);
    }
}

#[component]
fn CustomPanel(
    status: ReadSignal<Option<DeviceStatus>>,
    store_status: ReadSignal<Option<StoreStatusDto>>,
    set_toast: WriteSignal<Toast>,
) -> impl IntoView {
    let (standard, set_standard) = create_signal::<Vec<ButtonBindingDto>>(Vec::new());
    let (hypershift, set_hypershift) = create_signal::<Vec<ButtonBindingDto>>(Vec::new());
    let (led, set_led) = create_signal("battery".to_string());
    let (layer, set_layer) = create_signal(0usize); // 0 = standard, 1 = hypershift
    let (selected, set_selected) = create_signal("left".to_string());
    let (hovered, set_hovered) = create_signal(String::new());
    let (dirty, set_dirty) = create_signal(false);
    let (img_meta, set_img_meta) = create_signal::<Option<MouseImageMetaDto>>(None);
    let (img_state, set_img_state) = create_signal("loading".to_string());
    let (img_version, set_img_version) = create_signal(0u32);
    let (layout, set_layout) = create_signal(default_button_layout());

    // Download the official product render and the device-specific Synapse 4
    // button diagram whenever the device identity changes. Both are cached
    // locally by the server.
    let device_identity = move || {
        status
            .get()
            .map(|s| format!("{}:{:04x}", s.product_name, s.product_id))
            .unwrap_or_default()
    };
    create_effect(move |_| {
        let _device = device_identity();
        let _ver = img_version.get();
        let set_img_meta = set_img_meta;
        let set_img_state = set_img_state;
        let set_layout = set_layout;
        spawn_local(async move {
            set_img_state.set("loading".to_string());
            if let Ok(l) = get_button_layout(false).await {
                set_layout.set(l);
            }
            match get_mouse_image_meta(false).await {
                Ok(meta) => {
                    set_img_meta.set(Some(meta));
                    set_img_state.set("ready".to_string());
                }
                Err(_) => {
                    set_img_meta.set(None);
                    set_img_state.set("fallback".to_string());
                }
            }
        });
    });

    let redownload = {
        let set_img_meta = set_img_meta;
        let set_img_state = set_img_state;
        let set_img_version = set_img_version;
        let set_layout = set_layout;
        move |_| {
            set_img_state.set("loading".to_string());
            spawn_local(async move {
                if let Ok(l) = get_button_layout(true).await {
                    set_layout.set(l);
                }
                match get_mouse_image_meta(true).await {
                    Ok(meta) => {
                        set_img_meta.set(Some(meta));
                        set_img_version.update(|v| *v += 1);
                        set_img_state.set("ready".to_string());
                        show_toast(set_toast, "已重新下载鼠标图片与按键布局".to_string(), false);
                    }
                    Err(e) => {
                        set_img_meta.set(None);
                        set_img_state.set("fallback".to_string());
                        show_toast(set_toast, format!("下载失败，使用默认图片：{e}"), true);
                    }
                }
            });
        }
    };

    let layout_ids = move || {
        layout
            .get()
            .buttons
            .iter()
            .map(|b| b.id.clone())
            .collect::<Vec<String>>()
    };
    create_effect(move |_| {
        let ids = layout_ids();
        let set_standard = set_standard;
        let set_hypershift = set_hypershift;
        let set_led = set_led;
        spawn_local(async move {
            match get_buttons().await {
                Ok(cfg) => {
                    set_standard.set(normalize_bindings(cfg.standard, &ids));
                    set_hypershift.set(normalize_bindings(cfg.hypershift, &ids));
                    let led_code = if LED_CATALOG.iter().any(|(c, _, _)| *c == cfg.led_indicator) {
                        cfg.led_indicator
                    } else {
                        "battery".to_string()
                    };
                    set_led.set(led_code);
                }
                Err(e) => show_toast(set_toast, format!("读取按键配置失败：{e}"), true),
            }
        });
    });

    let change_action = {
        let set_standard = set_standard;
        let set_hypershift = set_hypershift;
        move |id: String, action: String| {
            let is_hs = layer.get() == 1;
            if is_hs {
                set_hypershift.update(|v| {
                    if let Some(b) = v.iter_mut().find(|b| b.id == id) { b.action = action; }
                });
            } else {
                set_standard.update(|v| {
                    if let Some(b) = v.iter_mut().find(|b| b.id == id) { b.action = action; }
                });
            }
            stage_button_draft(store_status, &standard.get(), &hypershift.get(), &led.get());
            set_dirty.set(true);
        }
    };

    let save = {
        let standard = standard;
        let hypershift = hypershift;
        let led = led;
        let set_dirty = set_dirty;
        move |_| {
            let body = serde_json::to_string(&ButtonConfigDto {
                standard: standard.get(),
                hypershift: hypershift.get(),
                led_indicator: led.get(),
            }).unwrap();
            let device_key = store_status.get().map(|s| s.device_key).unwrap_or_default();
            spawn_local(async move {
                let res = put_empty("api/buttons", &body).await;
                if res.is_ok() {
                    unsaved_clear(&device_key, Some("buttons"));
                }
                match res {
                    Ok(_) => {
                        set_dirty.set(false);
                        show_toast(set_toast, "按键配置已保存".to_string(), false);
                    }
                    Err(e) => show_toast(set_toast, format!("保存失败：{e}"), true),
                }
            });
        }
    };

    let bindings = move || if layer.get() == 1 { hypershift.get() } else { standard.get() };
    let action_of = move |id: &str| -> String {
        bindings().iter().find(|b| b.id == id).map(|b| b.action.clone()).unwrap_or_else(|| "default".to_string())
    };

    view! {
        <div class="custom-page">
            <div class="syn-card">
                <div class="syn-title">"按键分配" <span class="poll-hint">"Button Mapping"</span></div>
                <div class="syn-sub">"点击鼠标上的按键或左侧名称进行选中，在下方为其指定功能。"</div>

                <div class="key-mode-switch">
                    <button class:on=move || layer.get() == 0 on:click=move |_| set_layer.set(0)>"标准"</button>
                    <button class:on=move || layer.get() == 1 on:click=move |_| set_layer.set(1)>"Hypershift"</button>
                </div>
                <div class="key-mode-note">
                    {move || if layer.get() == 1 {
                        "Hypershift：按住侧键并点击其他按键时触发的第二套功能。"
                    } else {
                        "标准：鼠标常规按键的默认功能层。"
                    }}
                </div>

                {move || {
                    let l = layout.get();
                    let s = 230.0 / l.cvs_w.max(1.0);
                    let canvas_left = 72.0;
                    let canvas_top = (280.0 - l.cvs_h * s).max(0.0) / 2.0;
                    let canvas_w = l.cvs_w * s;
                    let canvas_h = l.cvs_h * s;
                    let photo_h_px = l.cvs_h * 0.79 * s;
                    let photo_w_px = photo_h_px * (164.0 / 326.0);
                    let photo_left_px = canvas_left + (canvas_w - photo_w_px) / 2.0;
                    let photo_top_px = canvas_top + (canvas_h - photo_h_px) / 2.0;
                    let label_right_x = canvas_left + canvas_w + 4.0;
                    let label_right_w = (414.0 - label_right_x).max(106.0);
                    let diagram_style = format!(
                        "--line-active:{};--line-hyper:{}",
                        l.active_color, l.hyper_color
                    );
                    let svg_style = format!(
                        "left:{canvas_left}px;top:{canvas_top}px;width:{canvas_w}px;height:{canvas_h}px"
                    );
                    let viewbox = format!("0 0 {} {}", l.cvs_w, l.cvs_h);
                    let photo_style = format!(
                        "left:{photo_left_px}px;top:{photo_top_px}px;width:{photo_w_px}px;height:{photo_h_px}px"
                    );
                    let img_ver = img_version.get();
                    let img_src = if img_meta.get().is_some() {
                        format!("/api/mouse-image?v={img_ver}")
                    } else {
                        "/mouse.png".to_string()
                    };
                    view! {
                        <div class="mouse-diagram" class:hyper=move || layer.get() == 1 style=diagram_style>
                            <div class="dim-corner"></div>
                            <div class="mouse-photo" style=photo_style>
                                <img src=img_src alt="鼠标按键示意图" />
                            </div>
                            <svg class="callout-lines" attr:viewBox=viewbox style=svg_style aria-hidden="true">
                                {l.buttons.iter().map(|b| {
                                    let id = b.id.clone();
                                    let id_sel = id.clone();
                                    let id_lit = id.clone();
                                    let id_click = id.clone();
                                    let id_enter = id.clone();
                                    let start_x = if b.side == "left" { l.x_left } else { l.x_right };
                                    let start_y = l.y_start + l.dot_gap * b.row as f64;
                                    let elbow_x = if b.side == "left" {
                                        l.x_left + l.line_length
                                    } else {
                                        l.x_right - l.line_length
                                    };
                                    let end_x = b.x + 3.0 * l.dot_radius;
                                    let end_y = b.y + l.dot_radius;
                                    let path = format!(
                                        "M {} {} L {} {} L {} {}",
                                        start_x, start_y, elbow_x, start_y, end_x, end_y
                                    );
                                    let start_cy = start_y.to_string();
                                    let start_cx = start_x.to_string();
                                    let end_cx = end_x.to_string();
                                    let end_cy = end_y.to_string();
                                    let dot_r = l.dot_radius.to_string();
                                    let sel_r = l.circle_radius.to_string();
                                    let hit_cx = b.x.to_string();
                                    let hit_cy = b.y.to_string();
                                    let disabled = !b.enabled;
                                    view! {
                                        <g class="callout-line"
                                            class:disabled=disabled
                                            class:sel=move || selected.get() == id_sel
                                            class:lit=move || hovered.get() == id_lit>
                                            <path attr:d=path />
                                            <circle attr:cx=start_cx attr:cy=start_cy.clone() attr:r=dot_r.clone() />
                                            <circle attr:cx=end_cx.clone() attr:cy=end_cy.clone() attr:r=dot_r.clone() />
                                            <circle class="sel-ring" attr:cx=end_cx attr:cy=end_cy attr:r=sel_r />
                                            <circle class="hotspot-svg" attr:cx=hit_cx attr:cy=hit_cy attr:r="18"
                                                on:mouseenter=move |_| set_hovered.set(id_enter.clone())
                                                on:mouseleave=move |_| set_hovered.set(String::new())
                                                on:click=move |_| set_selected.set(id_click.clone()) />
                                        </g>
                                    }
                                }).collect_view()}
                            </svg>
                            {l.buttons.iter().filter(|b| b.side == "left").map(|b| {
                                let id = b.id.clone();
                                let id_sel = id.clone();
                                let id_lit = id.clone();
                                let id_click = id.clone();
                                let id_enter = id.clone();
                                let top = canvas_top + (l.y_start + l.dot_gap * b.row as f64 + 4.0) * s;
                                let style = format!("left:0px;top:{top}px;width:{}px;text-align:right", canvas_left);
                                let disabled = !b.enabled;
                                view! {
                                    <button class="callout-label left" class:disabled=disabled
                                        class:sel=move || selected.get() == id_sel
                                        class:lit=move || hovered.get() == id_lit
                                        style=style
                                        on:mouseenter=move |_| set_hovered.set(id_enter.clone())
                                        on:mouseleave=move |_| set_hovered.set(String::new())
                                        on:click=move |_| set_selected.set(id_click.clone())>{b.label.clone()}</button>
                                }
                            }).collect_view()}
                            {l.buttons.iter().filter(|b| b.side == "right").map(|b| {
                                let id = b.id.clone();
                                let id_sel = id.clone();
                                let id_lit = id.clone();
                                let id_click = id.clone();
                                let id_enter = id.clone();
                                let top = canvas_top + (l.y_start + l.dot_gap * b.row as f64 + 4.0) * s;
                                let style = format!("left:{label_right_x}px;top:{top}px;width:{label_right_w}px;text-align:left");
                                let disabled = !b.enabled;
                                view! {
                                    <button class="callout-label right" class:disabled=disabled
                                        class:sel=move || selected.get() == id_sel
                                        class:lit=move || hovered.get() == id_lit
                                        style=style
                                        on:mouseenter=move |_| set_hovered.set(id_enter.clone())
                                        on:mouseleave=move |_| set_hovered.set(String::new())
                                        on:click=move |_| set_selected.set(id_click.clone())>{b.label.clone()}</button>
                                }
                            }).collect_view()}
                        </div>
                    }
                }}
                <div class="mouse-image-info">
                    <span class="mouse-image-label">
                        {move || match img_state.get().as_str() {
                            "loading" => "正在联网获取对应鼠标图片…".to_string(),
                            "ready" => {
                                let m = img_meta.get();
                                match m {
                                    Some(m) => {
                                        let source = if !m.source.is_empty() {
                                            m.source.clone()
                                        } else if m.url.contains("apps.razer.com") {
                                            "雷云官方图".to_string()
                                        } else {
                                            "官网产品图".to_string()
                                        };
                                        format!(
                                            "{} · {} · {}",
                                            m.model,
                                            source,
                                            if m.cached { "本地缓存" } else { "已下载" }
                                        )
                                    }
                                    None => "已加载鼠标图片".to_string(),
                                }
                            }
                            _ => "使用内置示意图".to_string(),
                        }}
                    </span>
                    <button class="mini-btn" on:click=redownload>"重新下载"</button>
                </div>

                <div class="key-editor">
                    <div class="key-editor-head">
                        <span>"当前按键：" <strong>{move || {
                            let id = selected.get();
                            layout.get().buttons.iter().find(|b| b.id == id)
                                .map(|b| b.label.clone())
                                .or_else(|| BTN_CATALOG.iter().find(|(i, _)| *i == id).map(|(_, l)| l.to_string()))
                                .unwrap_or_else(|| "左键单击".to_string())
                        }}</strong></span>
                        <span class="poll-hint">{move || if layer.get() == 1 { "Hypershift" } else { "标准" }}</span>
                    </div>
                    <label class="field">"功能"</label>
                    <select class="key-select" prop:value=move || action_of(&selected.get())
                        on:change=move |ev| {
                            let action = event_target_value(&ev);
                            change_action(selected.get(), action);
                        }
                    >
                        {ACTION_CATALOG.iter().map(|(code, label)| view! {
                            <option value=*code>{*label}</option>
                        }).collect_view()}
                    </select>
                    <div class="key-current">
                        "当前绑定：" <strong>{move || action_label(&action_of(&selected.get()))}</strong>
                    </div>
                </div>
            </div>

            <div class="syn-card">
                <div class="syn-title">"LED 指示灯" <span class="poll-hint">"Indicator"</span></div>
                <div class="syn-sub">"选择接收器上的 LED 指示灯所传达的信息："</div>
                <div class="led-options">
                    {LED_CATALOG.iter().map(|(code, label, desc)| {
                        let code = code.to_string();
                        let code_cls = code.clone();
                        let code_chk = code.clone();
                        let code_val = code.clone();
                        let code_draft = code.clone();
                        view! {
                            <label class="led-option" class:on=move || led.get() == code_cls>
                                <input type="radio" name="led-indicator" value=code_val
                                    prop:checked=move || led.get() == code_chk
                                    on:change=move |_| {
                                        set_led.set(code.clone());
                                        stage_button_draft(store_status, &standard.get(), &hypershift.get(), &code_draft);
                                        set_dirty.set(true);
                                    } />
                                <span class="led-text">
                                    <span class="led-label">{*label}</span>
                                    <span class="led-desc">{*desc}</span>
                                </span>
                            </label>
                        }
                    }).collect_view()}
                </div>
            </div>

            <div class="custom-save">
                <button class="btn primary" on:click=save>"保存按键配置"</button>
                {move || if dirty.get() { view! { <span class="dirty-mark">"有未保存的更改"</span> }.into_view() } else { view! {}.into_view() }}
            </div>
            <p class="syn-note">"按键绑定与 LED 偏好保存在本地配置；当前设备固件未开放按键映射写入，功能码先按配置存储。"</p>
        </div>
    }
}

// ---------- App shell ----------

#[component]
fn App() -> impl IntoView {
    // Optional deep link: ?tab=1 DPI, 2 polling, 3 lighting, 4 settings, 5 custom keys.
    let initial_tab = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .and_then(|q| {
            q.trim_start_matches('?')
                .split('&')
                .find(|part| part.starts_with("tab="))
                .and_then(|part| part[4..].parse::<usize>().ok())
        })
        .filter(|raw| *raw <= 5)
        .unwrap_or(0);
    let (tab, set_tab) = create_signal(initial_tab);
    // Sensitivity-level toggle lives above the tab view so switching tabs
    // never resets the user's single-stage choice back to ON.
    let (dpi_levels_on, set_dpi_levels_on) = create_signal(true);
    let dpi_levels_loaded = Rc::new(RefCell::new(String::new()));
    let (status, set_status) = create_signal::<Option<DeviceStatus>>(None);
    let (settings, set_settings) = create_signal::<Option<SettingsDto>>(None);
    let (store_status, set_store_status) = create_signal::<Option<StoreStatusDto>>(None);
    let (toast, set_toast) = create_signal::<Toast>(None);
    // Incrementing this signal triggers a reload. Copy type => no Rc move issues.
    let (reload_sig, set_reload_sig) = create_signal(0u32);

    create_effect(move |_| {
        let _tick = reload_sig.get(); // track
        let set_status = set_status;
        let set_settings = set_settings;
        let set_store_status = set_store_status;
        spawn_local(async move {
            if let Ok(s) = get_status().await {
                set_status.set(Some(s));
            }
            if let Ok(s) = get_settings().await {
                set_settings.set(Some(s));
            }
            // On device attach, initialize UnsavedManager for that device's key.
            if let Ok(st) = get_store_status().await {
                let prev = local_storage()
                    .and_then(|s| s.get_item(UNSAVED_DEVICE_KEY).ok().flatten())
                    .unwrap_or_default();
                if prev != st.device_key {
                    unsaved_init(&st.device_key);
                    unsaved_before_unload();
                }
                set_store_status.set(Some(st));
            }
        });
    });

    // Restore the per-device sensitivity-level choice once the serial is known.
    {
        let set_dpi_levels_on = set_dpi_levels_on;
        let dpi_levels_loaded = dpi_levels_loaded.clone();
        create_effect(move |_| {
            if let Some(s) = status.get() {
                let serial = s.serial.as_deref().unwrap_or_default();
                if !serial.is_empty() && dpi_levels_loaded.borrow().as_str() != serial {
                    *dpi_levels_loaded.borrow_mut() = serial.to_string();
                    let on = s.dpi_levels_enabled;
                    set_dpi_levels_on.set(on);
                    save_dpi_levels_pref(serial, on);
                }
            }
        });
    }

    // Lightweight status poll: only updates signals when the snapshot changes,
    // so external DPI / active-stage changes (Synapse or the physical DPI key)
    // show up without reloading the page or polling disk.
    {
        let set_status = set_status;
        spawn_local(async move {
            loop {
                let _ = JsFuture::from(js_sys::Promise::new(&mut |resolve, _| {
                    let cb = wasm_bindgen::closure::Closure::once_into_js(move || {
                        let _ = resolve.call0(&wasm_bindgen::JsValue::NULL);
                    });
                    if let Some(w) = web_sys::window() {
                        let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(
                            cb.unchecked_ref(),
                            2000,
                        );
                    }
                }))
                .await;
                if let Ok(s) = get_status().await {
                    let next = serde_json::to_string(&s).unwrap_or_default();
                    let prev = status
                        .get()
                        .and_then(|p| serde_json::to_string(&p).ok())
                        .unwrap_or_default();
                    if next != prev {
                        set_status.set(Some(s));
                    }
                }
            }
        });
    }

    // The lighting tab (id 3) is only exposed when the connected hardware
    // actually has LEDs; the other tab ids stay stable when it is hidden.
    let has_lighting = move || status.get().map(|s| s.has_lighting).unwrap_or(true);
    let tabs = move || {
        let all = [(0usize, "概述"), (1, "DPI"), (2, "轮询率"), (3, "灯效"), (5, "自定义"), (4, "设置")];
        all.into_iter()
            .filter(|(id, _)| *id != 3 || has_lighting())
            .collect::<Vec<_>>()
    };

    view! {
        <div class="app">
            <div class="header">
                <div class="logo">"R"</div>
                <div>
                    <h1>"WinRazer 控制台"</h1>
                    <div class="sub">"游戏感知智能轮询 · 低开销高性能"</div>
                </div>
                <div class="spacer"></div>
                <span class="badge"
                    class:sim=move || status.get().map(|s| s.simulated).unwrap_or(false)
                    class:live=move || status.get().map(|s| !s.simulated).unwrap_or(false)
                >
                    {move || match status.get() {
                        Some(s) if s.simulated => "模拟模式".to_string(),
                        Some(_) => "真机已连接".to_string(),
                        None => "连接中…".to_string(),
                    }}
                </span>
            </div>

            <div class="tabs">
                {move || tabs().into_iter().map(|(id, label)| {
                    let set_tab = set_tab;
                    view! {
                        <button class="tab" class:active=move || tab.get() == id
                            on:click=move |_| set_tab.set(id)>{label}</button>
                    }
                }).collect_view()}
                <div class="tab-battery"><BatteryBadge status=status /></div>
            </div>

            <div class="page-wrap">
                {move || match tab.get() {
                    0 => view! { <Dashboard status=status set_toast=set_toast reload=set_reload_sig set_tab=set_tab /> }.into_view(),
                    1 => view! { <DpiPanel status=status set_toast=set_toast reload=set_reload_sig levels_on=dpi_levels_on set_levels_on=set_dpi_levels_on /> }.into_view(),
                    2 => view! { <PollingPanel status=status settings=settings store_status=store_status set_toast=set_toast reload=set_reload_sig /> }.into_view(),
                    3 if has_lighting() => view! { <LightingPanel set_toast=set_toast reload=set_reload_sig /> }.into_view(),
                    4 => view! { <SettingsPanel status=status settings=settings store_status=store_status set_toast=set_toast reload=set_reload_sig /> }.into_view(),
                    5 => view! { <CustomPanel status=status store_status=store_status set_toast=set_toast /> }.into_view(),
                    _ => view! { <Dashboard status=status set_toast=set_toast reload=set_reload_sig set_tab=set_tab /> }.into_view(),
                }}
            </div>

            {move || match toast.get() {
                Some((msg, is_err)) => view! {
                    <div class="toast" class:err=is_err>{msg}</div>
                }.into_view(),
                None => view! {}.into_view(),
            }}
        </div>
    }
}

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(|| view! { <App /> });
}
