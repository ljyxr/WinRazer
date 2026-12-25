// SPDX-License-Identifier: GPL-2.0-or-later                                        // 开源许可证标识 GPL-2.0-or-later
// WinRazer Leptos UI (CSR / WASM). Talks to the local Axum server only.            // WinRazer Leptos UI (CSR / WASM). Talks 到 本地 Axum 服务端 仅

use leptos::*;                                                                      // 引入 leptos::*
use std::cell::{Cell, RefCell};                                                     // 引入 std::cell::{Cell, RefCell}
use std::rc::Rc;                                                                    // 引入 std::rc::Rc
use wasm_bindgen::JsCast;                                                           // 引入 wasm_bindgen::JsCast
use wasm_bindgen_futures::{spawn_local, JsFuture};                                  // 引入 wasm_bindgen_futures::{spawn_local, JsFuture}
use web_sys::RequestInit;                                                           // 引入 web_sys::RequestInit
use winrazer_api_types::*;                                                          // 引入 winrazer_api_types::*

// ---------- HTTP helpers ----------                                               // ---------- HTTP 辅助 ----------

// Turn a JS exception into a short, human-readable message instead of dumping      // 转换 JS 异常 到 简短 可读 消息 改为 的 倾倒
// its full WASM stack trace (which used to leak raw `JsValue(TypeError...)`).      // 其 完整 WASM stack trace (该 用于 到 泄露 原始 `JsValue(TypeError...)`).
fn js_err(e: &wasm_bindgen::JsValue) -> String {                                    // 私有函数 js_err：js错误
    if let Some(s) = e.as_string() {                                                // 若 e.as_string() 为 Some，取出 s
        return s;                                                                   // 提前返回：s
    }                                                                               // 当前代码块结束
    if let Ok(msg) = js_sys::Reflect::get(e, &wasm_bindgen::JsValue::from_str("message")) {  // 若 js_sys::Reflect::get(e, &wasm_bindgen::JsVal 成功，取出 msg
        if let Some(s) = msg.as_string() {                                          // 若 msg.as_string() 为 Some，取出 s
            return s;                                                               // 提前返回：s
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    "网络请求失败".to_string()                                                            // 字符串字面量条目
}                                                                                   // 当前代码块结束

async fn api_call<T: serde::de::DeserializeOwned>(                                  // 私有异步函数 api_call：接口call
    path: &str,                                                                     // 函数参数 path：路径
    method: &str,                                                                   // 函数参数 method：method
    body: Option<&str>,                                                             // 函数参数 body：请求体
) -> Result<T, String> {                                                            // 参数/表达式列表结束
    let window = web_sys::window().ok_or_else(|| "no browser window".to_string())?;  // 声明 window（窗口）：调用 web_sys::window（websys::window）
    let mut init = RequestInit::new();                                              // 声明可变变量 init（初始化）：调用 RequestInit::new（RequestInit::new）
    init.set_method(method);                                                        // 调用 init.set_method 处理结果
    if let Some(b) = body {                                                         // 若 body 为 Some，取出 b
        init.set_body(&wasm_bindgen::JsValue::from_str(b));                         // 调用 init.set_body 处理结果
        let headers = web_sys::Headers::new().map_err(|e| js_err(&e))?;             // 声明 headers（headers）：调用 web_sys::Headers::new（websys::Headers::new）
        headers                                                                     // 语句：headers
            .set("Content-Type", "application/json")                                // 链式调用 set
            .map_err(|e| js_err(&e))?;                                              // map_err：映射错误并补充上下文
        init.set_headers(&headers.into());                                          // 调用 init.set_headers 处理结果
    }                                                                               // 当前代码块结束
    let url = format!("/{}", path.strip_prefix('/').unwrap_or(path));               // 声明 url（网址）：格式化生成字符串
    let req = web_sys::Request::new_with_str_and_init(&url, &init)                  // 声明 req（请求）：调用 web_sys::Request::new_with_str_and_init（websys::Request::newwith字符串and初始化）
        .map_err(|e| js_err(&e))?;                                                  // map_err：映射错误并补充上下文
    let resp_val = js_sys::Promise::from(                                           // 声明 resp_val（响应值）：调用 js_sys::Promise::from（jssys::Promise::from）
        web_sys::window().unwrap().fetch_with_request(&req),                        // 调用 web_sys::window（websys::window）
    );                                                                              // 参数/表达式列表结束
    let resp_val = wasm_bindgen_futures::JsFuture::from(resp_val)                   // 声明 resp_val（响应值）：调用 wasm_bindgen_futures::JsFuture::from（wasmbindgenfutures::JsFuture::from）
        .await                                                                      // 异步等待该 Future 完成
        .map_err(|e| js_err(&e))?;                                                  // map_err：映射错误并补充上下文
    let resp: web_sys::Response = resp_val                                          // 声明 resp（web_sys::Response）：响应值
        .dyn_into()                                                                 // 链式调用 dyn_into
        .map_err(|_| "invalid response".to_string())?;                              // map_err：映射错误并补充上下文
    let text_js = wasm_bindgen_futures::JsFuture::from(                             // 声明 text_js（文本js）：调用 wasm_bindgen_futures::JsFuture::from（wasmbindgenfutures::JsFuture::from）
        resp.text().map_err(|e| js_err(&e))?,                                       // 调用 resp.text 处理结果
    )                                                                               // 参数/表达式列表结束
    .await                                                                          // 异步等待该 Future 完成
    .map_err(|e| js_err(&e))?;                                                      // map_err：映射错误并补充上下文
    let text = text_js.as_string().ok_or_else(|| "non-utf8 response".to_string())?;  // 声明 text（文本）：调用 as_string（as字符串）
    let wrapper: ApiResult<T> = serde_json::from_str(&text)                         // 声明 wrapper（ApiResult<T>）：反序列化 JSON
        .map_err(|e| format!("parse error: {e}"))?;                                 // map_err：映射错误并补充上下文
    if wrapper.ok {                                                                 // 若 wrapper.ok 成立
        wrapper.data.ok_or_else(|| "response has no data".to_string())              // 调用 wrapper.data.ok_or_else（成功orelse）
    } else {                                                                        // 否则执行备选分支
        Err(wrapper.error.unwrap_or_else(|| "unknown error".to_string()))           // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

async fn get_status() -> Result<DeviceStatus, String> {                             // 私有异步函数 get_status：获取状态
    api_call("api/status", "GET", None).await                                       // 调用 api_call（接口call）
}                                                                                   // 当前代码块结束
async fn get_settings() -> Result<SettingsDto, String> {                            // 私有异步函数 get_settings：获取设置
    api_call("api/settings", "GET", None).await                                     // 调用 api_call（接口call）
}                                                                                   // 当前代码块结束
async fn get_buttons() -> Result<ButtonConfigDto, String> {                         // 私有异步函数 get_buttons：获取buttons
    api_call("api/buttons", "GET", None).await                                      // 调用 api_call（接口call）
}                                                                                   // 当前代码块结束
async fn get_mouse_image_meta(refresh: bool) -> Result<MouseImageMetaDto, String> {  // 私有异步函数 get_mouse_image_meta：获取鼠标图片元数据
    let path = if refresh {                                                         // 声明 path（路径）：if refresh {
        "api/mouse-image?meta=1&refresh=1"                                          // 字符串字面量条目
    } else {                                                                        // 否则执行备选分支
        "api/mouse-image?meta=1"                                                    // 字符串字面量条目
    };                                                                              // 当前代码块结束
    api_call(path, "GET", None).await                                               // 调用 api_call（接口call）
}                                                                                   // 当前代码块结束
async fn get_button_layout(refresh: bool) -> Result<ButtonLayoutDto, String> {      // 私有异步函数 get_button_layout：获取按键布局
    let path = if refresh {                                                         // 声明 path（路径）：if refresh {
        "api/button-layout?refresh=1"                                               // 字符串字面量条目
    } else {                                                                        // 否则执行备选分支
        "api/button-layout"                                                         // 字符串字面量条目
    };                                                                              // 当前代码块结束
    api_call(path, "GET", None).await                                               // 调用 api_call（接口call）
}                                                                                   // 当前代码块结束
async fn post_empty(path: &str, body: &str) -> Result<Empty, String> {              // 私有异步函数 post_empty：postempty
    api_call(path, "POST", Some(body)).await                                        // 调用 api_call（接口call）
}                                                                                   // 当前代码块结束
async fn post_json<T: serde::de::DeserializeOwned>(path: &str, body: &str) -> Result<T, String> {  // 私有异步函数 post_json：postJSON 数据
    api_call(path, "POST", Some(body)).await                                        // 调用 api_call（接口call）
}                                                                                   // 当前代码块结束
async fn put_empty(path: &str, body: &str) -> Result<Empty, String> {               // 私有异步函数 put_empty：putempty
    api_call(path, "PUT", Some(body)).await                                         // 调用 api_call（接口call）
}                                                                                   // 当前代码块结束
async fn get_store_status() -> Result<StoreStatusDto, String> {                     // 私有异步函数 get_store_status：获取存储状态
    api_call("api/store", "GET", None).await                                        // 调用 api_call（接口call）
}                                                                                   // 当前代码块结束

// ---------- UnsavedManager (Synapse-style per-device drafts) ----------           // ---------- UnsavedManager (雷云风格 按设备 drafts) ----------
// Synapse stages edits in an UnsavedManager keyed by the device window             // 雷云 档位 edits 在 UnsavedManager keyed 通过 设备 窗口
// (`usb_5426_192_{GUID}_ui`), clears leftovers on init / beforeunload, and         // (`usb_5426_192_{GUID}_ui`), clears leftovers 在 init / beforeunload 并
// removes a draft once its save commits.                                           // removes 草稿 once 其 保存 commits.
const UNSAVED_PREFIX: &str = "winrazer.unsaved.";                                   // 常量 UNSAVED_PREFIX = "winrazer.unsaved."
const UNSAVED_DEVICE_KEY: &str = "winrazer.unsaved.device";                         // 常量 UNSAVED_DEVICE_KEY = "winrazer.unsaved.device"

fn local_storage() -> Option<web_sys::Storage> {                                    // 私有函数 local_storage：本地storage
    web_sys::window()?.local_storage().ok().flatten()                               // 调用 web_sys::window（websys::window）
}                                                                                   // 当前代码块结束

// The sensitivity-level switch is a user preference that must survive both         // sensitivity-level 开关 是 user 用户偏好 该 必须 survive 两者
// tab switches and full page reloads, even if Synapse rewrites the hardware        // 页签 switches 并 完整 page reloads even if 雷云 rewrites 硬件
// DPI table to 5 stages in the meantime.                                           // DPI 表 到 5 档位 在 meantime.
const DPI_LEVELS_PREF_PREFIX: &str = "winrazer.dpi_levels.";                        // 常量 DPI_LEVELS_PREF_PREFIX = "winrazer.dpi_levels."

fn dpi_levels_pref_key(serial: &str) -> String {                                    // 私有函数 dpi_levels_pref_key：DPI 灵敏度levelspref键
    format!("{DPI_LEVELS_PREF_PREFIX}{serial}")                                     // 格式化生成字符串
}                                                                                   // 当前代码块结束

fn load_dpi_levels_pref(serial: &str) -> Option<bool> {                             // 私有函数 load_dpi_levels_pref：加载DPI 灵敏度levelspref
    if serial.is_empty() {                                                          // 若 serial.is_empty() 成立
        return None;                                                                // 提前返回 None 表示无结果
    }                                                                               // 当前代码块结束
    local_storage()                                                                 // 调用 local_storage（本地storage）
        .and_then(|s| s.get_item(&dpi_levels_pref_key(serial)).ok().flatten())      // 链式调用 and_then
        .map(|v| v == "1")                                                          // map：逐项映射转换
}                                                                                   // 当前代码块结束

fn save_dpi_levels_pref(serial: &str, on: bool) {                                   // 私有函数 save_dpi_levels_pref：保存DPI 灵敏度levelspref
    if serial.is_empty() {                                                          // 若 serial.is_empty() 成立
        return;                                                                     // 提前结束当前函数，无返回值
    }                                                                               // 当前代码块结束
    if let Some(s) = local_storage() {                                              // 若 local_storage() 为 Some，取出 s
        let _ = s.set_item(&dpi_levels_pref_key(serial), if on { "1" } else { "0" });  // 声明 _（_）：调用 set_item（设置项目）
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

fn storage_keys(s: &web_sys::Storage) -> Vec<String> {                              // 私有函数 storage_keys：storagekeys
    let mut keys = Vec::new();                                                      // 声明可变变量 keys（keys）：调用 Vec::new（Vec::new）
    for i in 0..s.length().unwrap_or(0) {                                           // 遍历 0..s.length().unwrap_or(0)，逐项记为 i
        if let Ok(Some(k)) = s.key(i) {                                             // 模式匹配 Ok(Some(k))
            keys.push(k);                                                           // keys 追加 k 到末尾
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    keys                                                                            // 语句：keys
}                                                                                   // 当前代码块结束

fn unsaved_init(device_key: &str) {                                                 // 私有函数 unsaved_init：unsaved初始化
    if let Some(s) = local_storage() {                                              // 若 local_storage() 为 Some，取出 s
        for k in storage_keys(&s) {                                                 // 遍历 storage_keys(&s)，逐项记为 k
            if k.starts_with(UNSAVED_PREFIX) {                                      // 若 k.starts_with(UNSAVED_PREFIX) 成立
                let _ = s.remove_item(&k);                                          // 声明 _（_）：调用 remove_item（remove项目）
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
        let _ = s.set_item(UNSAVED_DEVICE_KEY, device_key);                         // 声明 _（_）：调用 set_item（设置项目）
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

fn unsaved_key(device_key: &str, field: &str) -> String {                           // 私有函数 unsaved_key：unsaved键
    format!("{UNSAVED_PREFIX}{device_key}.{field}")                                 // 格式化生成字符串
}                                                                                   // 当前代码块结束

fn unsaved_set(device_key: &str, field: &str, value: &str) {                        // 私有函数 unsaved_set：unsaved设置
    if device_key.is_empty() {                                                      // 若 device_key.is_empty() 成立
        return;                                                                     // 提前结束当前函数，无返回值
    }                                                                               // 当前代码块结束
    if let Some(s) = local_storage() {                                              // 若 local_storage() 为 Some，取出 s
        let _ = s.set_item(&unsaved_key(device_key, field), value);                 // 声明 _（_）：调用 set_item（设置项目）
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

fn unsaved_clear(device_key: &str, field: Option<&str>) {                           // 私有函数 unsaved_clear：unsavedclear
    if let Some(s) = local_storage() {                                              // 若 local_storage() 为 Some，取出 s
        match field {                                                               // 按 field 分支匹配
            Some(f) => {                                                            // 构造 Some 值
                let _ = s.remove_item(&unsaved_key(device_key, f));                 // 声明 _（_）：调用 remove_item（remove项目）
            }                                                                       // 当前代码块结束
            None => {                                                               // 分支 None 返回 {
                let prefix = format!("{UNSAVED_PREFIX}{device_key}.");              // 声明 prefix（prefix）：格式化生成字符串
                for k in storage_keys(&s) {                                         // 遍历 storage_keys(&s)，逐项记为 k
                    if k.starts_with(&prefix) {                                     // 若 k.starts_with(&prefix) 成立
                        let _ = s.remove_item(&k);                                  // 声明 _（_）：调用 remove_item（remove项目）
                    }                                                               // 当前代码块结束
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

fn unsaved_has_any(device_key: &str) -> bool {                                      // 私有函数 unsaved_has_any：unsavedhasany
    let prefix = format!("{UNSAVED_PREFIX}{device_key}.");                          // 声明 prefix（prefix）：格式化生成字符串
    local_storage()                                                                 // 调用 local_storage（本地storage）
        .map(|s| storage_keys(&s).iter().any(|k| k.starts_with(&prefix)))           // map：逐项映射转换
        .unwrap_or(false)                                                           // unwrap_or：失败时退回 false
}                                                                                   // 当前代码块结束

fn unsaved_before_unload() {                                                        // 私有函数 unsaved_before_unload：unsavedbeforeunload
    let Some(window) = web_sys::window() else { return };                           // 解构 web_sys::window() else { return }; 的 Some 值到 window
    let cb = wasm_bindgen::closure::Closure::wrap(Box::new(move |_ev: web_sys::Event| {  // 声明 cb（cb）：调用 wasm_bindgen::closure::Closure::wrap（wasmbindgen::closure::Closure::wrap）
        if let Some(s) = local_storage() {                                          // 若 local_storage() 为 Some，取出 s
            let device_key = s                                                      // 声明 device_key（设备键）：s
                .get_item(UNSAVED_DEVICE_KEY)                                       // 链式调用 get_item
                .unwrap_or_default()                                                // unwrap_or_default：失败时取类型默认值
                .unwrap_or_default();                                               // unwrap_or_default：失败时取类型默认值
            if !device_key.is_empty() {                                             // 若 !device_key.is_empty() 成立
                let prefix = format!("{UNSAVED_PREFIX}{device_key}.");              // 声明 prefix（prefix）：格式化生成字符串
                for k in storage_keys(&s) {                                         // 遍历 storage_keys(&s)，逐项记为 k
                    if k.starts_with(&prefix) {                                     // 若 k.starts_with(&prefix) 成立
                        let _ = s.remove_item(&k);                                  // 声明 _（_）：调用 remove_item（remove项目）
                    }                                                               // 当前代码块结束
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    }) as Box<dyn FnMut(web_sys::Event)>);                                          // 当前代码块结束
    window.set_onbeforeunload(Some(cb.as_ref().unchecked_ref()));                   // 调用 window.set_onbeforeunload 处理结果
    cb.forget();                                                                    // 调用 cb.forget 处理结果
}                                                                                   // 当前代码块结束

fn base64_encode(data: &[u8]) -> String {                                           // 私有函数 base64_encode：base64encode
    const TABLE: &[u8; 64] =                                                        // 语句：const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";        // 语句：b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);                  // 声明可变变量 out（输出）：调用 String::with_capacity（String::withcapacity）
    for chunk in data.chunks(3) {                                                   // 遍历 data.chunks(3)，逐项记为 chunk
        let b0 = chunk[0];                                                          // 声明 b0（b0）：chunk[0]
        let b1 = chunk.get(1).copied().unwrap_or(0);                                // 声明 b1（b1）：失败时退回 0
        let b2 = chunk.get(2).copied().unwrap_or(0);                                // 声明 b2（b2）：失败时退回 0
        out.push(TABLE[(b0 >> 2) as usize] as char);                                // out 追加 TABLE[(b0 >> 2) as usi 到末尾
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);         // out 追加 TABLE[(((b0 & 0x03) << 到末尾
        if chunk.len() > 1 {                                                        // 若 chunk.len() > 1 成立
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);     // out 追加 TABLE[(((b1 & 0x0f) << 到末尾
        } else {                                                                    // 否则执行备选分支
            out.push('=');                                                          // out 追加 '=' 到末尾
        }                                                                           // 当前代码块结束
        if chunk.len() > 2 {                                                        // 若 chunk.len() > 2 成立
            out.push(TABLE[(b2 & 0x3f) as usize] as char);                          // out 追加 TABLE[(b2 & 0x3f) as u 到末尾
        } else {                                                                    // 否则执行备选分支
            out.push('=');                                                          // out 追加 '=' 到末尾
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    out                                                                             // 语句：out
}                                                                                   // 当前代码块结束

// ---------- shared notification ----------                                        // ---------- 共享 notification ----------

type Toast = Option<(String, bool)>; // (message, is_error)                         // 类型别名 Toast

fn show_toast(set_toast: WriteSignal<Toast>, msg: String, is_err: bool) {           // 私有函数 show_toast：showtoast
    set_toast.set(Some((msg, is_err)));                                             // 调用 set_toast.set 处理结果
    let set2 = set_toast;                                                           // 声明 set2（set2）：设置toast
    spawn_local(async move {                                                        // 在 WASM 当前线程启动异步任务
        wasm_bindgen_futures::JsFuture::from(js_sys::Promise::new(&mut |resolve, _| {  // 调用 wasm_bindgen_futures::JsFuture::from（wasmbindgenfutures::JsFuture::from）
            let window = web_sys::window().unwrap();                                // 声明 window（窗口）：取出内部值（失败会 panic）
            let mut cb = None;                                                      // 声明可变变量 cb（cb）：None
            let resolve = resolve.clone();                                          // 声明 resolve（resolve）：创建副本
            cb = Some(closure_once(move || {                                        // 将 调用 Some（Some） 赋给 cb
                let _ = resolve.call0(&wasm_bindgen::JsValue::NULL);                // 声明 _（_）：调用 call0（call0）
            }));                                                                    // 当前代码块结束
            window                                                                  // 语句：window
                .set_timeout_with_callback_and_timeout_and_arguments_0(             // 调用 .set_timeout_with_callback_and_timeo（设置超时withcallbackand超时andarguments0）
                    cb.as_ref().unwrap().as_ref().unchecked_ref(),                  // cb 转为引用
                    2600,                                                           // 枚举值或表项编号
                )                                                                   // 参数/表达式列表结束
                .ok();                                                              // ok：把 Result 转为 Option（丢弃错误）
            cb.unwrap().forget();                                                   // cb 取出内部值（失败会 panic）
        }))                                                                         // 当前代码块结束
        .await                                                                      // 异步等待该 Future 完成
        .ok();                                                                      // ok：把 Result 转为 Option（丢弃错误）
        set2.set(None);                                                             // 调用 set2.set 处理结果
    });                                                                             // 当前代码块结束
}                                                                                   // 当前代码块结束

fn closure_once<F: FnMut() + 'static>(mut f: F) -> wasm_bindgen::closure::Closure<dyn FnMut()> {  // 私有函数 closure_once：closureonce
    wasm_bindgen::closure::Closure::new(move || f())                                // 调用 wasm_bindgen::closure::Closure::new（wasmbindgen::closure::Closure::new）
}                                                                                   // 当前代码块结束

fn result_toast<T>(res: Result<T, String>, set_toast: WriteSignal<Toast>, ok_msg: &str) {  // 私有函数 result_toast：结果toast
    match res {                                                                     // 按 res 分支匹配
        Ok(_) => show_toast(set_toast, ok_msg.to_string(), false),                  // 返回成功结果
        Err(e) => show_toast(set_toast, e, true),                                   // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

// ---------- small UI helpers ----------                                           // ---------- 小 UI 辅助 ----------

fn hex(r: u8, g: u8, b: u8) -> String {                                             // 私有函数 hex：hex
    format!("#{r:02x}{g:02x}{b:02x}")                                               // 格式化生成字符串
}                                                                                   // 当前代码块结束

#[component]                                                                        // 编译器或框架属性
fn Card(title: &'static str, hint: &'static str, children: Children) -> impl IntoView {  // 私有函数 Card：Card
    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <div class="card">                                                          // div 元素标签开始
            <h2>{title}{move || if hint.is_empty() { view! {}.into_view() } else { view! { <span class="hint">{hint}</span> }.into_view() }}</h2>  // h2 元素标签开始
            {children()}                                                            // 调用 {children（{children）
        </div>                                                                      // 结束 div 元素标签
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

#[component]                                                                        // 编译器或框架属性
fn Modal(title: &'static str, on_close: Callback<()>, children: Children) -> impl IntoView {  // 私有函数 Modal：Modal
    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <div class="modal-backdrop" on:click=move |_| on_close.call(())>            // div 元素标签开始
            <div class="modal" on:click=move |ev| ev.stop_propagation()>            // div 元素标签开始
                <div class="modal-head">                                            // div 元素标签开始
                    <div class="syn-title">{title}</div>                            // div 元素标签开始
                    <button class="modal-x" on:click=move |_| on_close.call(())>"×"</button>  // button 元素标签开始
                </div>                                                              // 结束 div 元素标签
                {children()}                                                        // 调用 {children（{children）
            </div>                                                                  // 结束 div 元素标签
        </div>                                                                      // 结束 div 元素标签
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

#[component]                                                                        // 编译器或框架属性
fn Kv<V>(k: &'static str, v: V, class: &'static str) -> impl IntoView               // 私有函数 Kv：Kv
where                                                                               // 语句：where
    V: Into<MaybeSignal<String>>,                                                   // 语句：V: Into<MaybeSignal<String>>,
{                                                                                   // 语句：{
    let v: MaybeSignal<String> = v.into();                                          // 声明 v（MaybeSignal<String>）：转换为目标类型
    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <div class="kv"><span class="k">{k}</span><span class={format!("v {}", class)}>{v}</span></div>  // div 元素标签开始
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

/// Synapse 4 battery badge: the exact 20x20 SVG icons extracted from Razer         // 雷云 4 电量 badge 精确 20x20 SVG icons extracted 从 Razer
/// Synapse 4's product UI, including its SMIL stepped charging animation.          // 雷云 4的 产品 UI including 其 SMIL stepped 充电 animation.
#[component]                                                                        // 编译器或框架属性
fn BatteryBadge(                                                                    // 私有函数 BatteryBadge：BatteryBadge
    status: ReadSignal<Option<DeviceStatus>>,                                       // 语句：status: ReadSignal<Option<DeviceStatus>>,
    #[prop(optional)] detailed: bool,                                               // 编译器或框架属性
) -> impl IntoView {                                                                // 参数/表达式列表结束
    let icon = move || {                                                            // 声明 icon（图标）：move || {
        let s = status.get();                                                       // 声明 s（s）：安全读取 下标
        let pct = s.as_ref().map(|v| v.battery_percent).unwrap_or(0);               // 声明 pct（pct）：失败时退回 0
        let charging = s.as_ref().map(|v| v.charging).unwrap_or(false);             // 声明 charging（charging）：失败时退回 false
        if charging {                                                               // 若 charging 成立
            if pct >= 100 {                                                         // 若 pct >= 100 成立
                "battery_charging_100.svg"                                          // 字符串字面量条目
            } else {                                                                // 否则执行备选分支
                "battery_charging.svg"                                              // 字符串字面量条目
            }                                                                       // 当前代码块结束
        } else {                                                                    // 否则执行备选分支
            let step = ((pct + 5) / 10 * 10).min(100);                              // 声明 step（step）：取较小值
            match step {                                                            // 按 step 分支匹配
                0 => "battery_0.svg",                                               // 分支 0 返回 "battery_0.svg",
                10 => "battery_10.svg",                                             // 分支 10 返回 "battery_10.svg",
                20 => "battery_20.svg",                                             // 分支 20 返回 "battery_20.svg",
                30 => "battery_30.svg",                                             // 分支 30 返回 "battery_30.svg",
                40 => "battery_40.svg",                                             // 分支 40 返回 "battery_40.svg",
                50 => "battery_50.svg",                                             // 分支 50 返回 "battery_50.svg",
                60 => "battery_60.svg",                                             // 分支 60 返回 "battery_60.svg",
                70 => "battery_70.svg",                                             // 分支 70 返回 "battery_70.svg",
                80 => "battery_80.svg",                                             // 分支 80 返回 "battery_80.svg",
                90 => "battery_90.svg",                                             // 分支 90 返回 "battery_90.svg",
                _ => "battery_100.svg",                                             // 分支 _ 返回 "battery_100.svg",
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束
    let charging = move || status.get().map(|s| s.charging).unwrap_or(false);       // 声明 charging（charging）：调用 get（获取）
    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <div class="battery-badge"                                                  // div 元素标签开始
            class:charging=charging                                                 // 语句：class:charging=charging
            class:detailed=detailed                                                 // 语句：class:detailed=detailed
            attr:title=move || match status.get() {                                 // 调用 attr:title=move || match status.get（获取）
                Some(s) if s.charging => format!("充电中 · {}%", s.battery_percent),   // 构造 Some 值
                Some(s) => format!("电池电量 {}%", s.battery_percent),                  // 构造 Some 值
                None => "正在读取电量…".to_string(),                                      // 分支 None 返回 调用 to_string（to字符串）
            }                                                                       // 当前代码块结束
        >                                                                           // 语句：>
            <img class="battery-icon" attr:src=move || icon().to_string() alt="电量" />  // img 元素标签开始
            <span class="battery-pct">                                              // span 元素标签开始
                {move || status.get().map(|s| format!("{}%", s.battery_percent)).unwrap_or_else(|| "—".into())}  // 调用 {move || status.get（获取）
            </span>                                                                 // 结束 span 元素标签
            {move || if detailed {                                                  // 语句：{move || if detailed {
                view! {                                                             // Leptos 视图宏：声明响应式 DOM 结构
                    <span class="battery-state">                                    // span 元素标签开始
                        {move || if charging() { "充电中" } else { "剩余电量" }}           // 调用 {move || if charging（{move || if charging）
                    </span>                                                         // 结束 span 元素标签
                }.into_view()                                                       // 当前代码块结束
            } else {                                                                // 否则执行备选分支
                view! {}.into_view()                                                // Leptos 视图宏：声明响应式 DOM 结构
            }}                                                                      // 当前代码块结束
        </div>                                                                      // 结束 div 元素标签
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

// ---------- Dashboard ----------                                                  // ---------- 仪表盘 ----------

#[component]                                                                        // 编译器或框架属性
fn Dashboard(                                                                       // 私有函数 Dashboard：Dashboard
    status: ReadSignal<Option<DeviceStatus>>,                                       // 语句：status: ReadSignal<Option<DeviceStatus>>,
    set_toast: WriteSignal<Toast>,                                                  // 语句：set_toast: WriteSignal<Toast>,
    reload: WriteSignal<u32>,                                                       // 语句：reload: WriteSignal<u32>,
    set_tab: WriteSignal<usize>,                                                    // 语句：set_tab: WriteSignal<usize>,
) -> impl IntoView {                                                                // 参数/表达式列表结束
    let reload_quick = reload.clone();                                              // 声明 reload_quick（reloadquick）：创建副本
    let quick = move |hz: u32| {                                                    // 声明 quick（quick）：move |hz: u32| {
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload_quick.clone();                                          // 声明 reload（reload）：创建副本
        spawn_local(async move {                                                    // 在 WASM 当前线程启动异步任务
            let body = serde_json::to_string(&SetPollingRequest { hz }).unwrap();   // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
            let res = post_empty("api/polling", &body).await;                       // 声明 res（结果）：调用 post_empty（postempty）
            result_toast(res, set_toast, &format!("轮询率已切换为 {hz} Hz"));              // 调用 result_toast（结果toast）
            reload.update(|v| *v += 1);                                             // 触发响应式信号更新
        });                                                                         // 当前代码块结束
    };                                                                              // 当前代码块结束
    let reload_btn = reload.clone();                                                // 声明 reload_btn（reload按钮）：创建副本

    let to_dpi = set_tab;                                                           // 声明 to_dpi（toDPI 灵敏度）：设置tab
    let to_poll = set_tab;                                                          // 声明 to_poll（to轮询）：设置tab

    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <div class="ov-layout">                                                     // div 元素标签开始
            // 设备条（雷云概述页顶部）
            <div class="syn-card ov-device">                                        // div 元素标签开始
                <div class="ov-device-info">                                        // div 元素标签开始
                    <div class="syn-title">{move || status.get().map(|s| s.product_name).unwrap_or_else(|| "未连接设备".into())}</div>  // div 元素标签开始
                    <div class="syn-sub">                                           // div 元素标签开始
                        {move || match status.get() {                               // 调用 {move || match status.get（获取）
                            Some(s) => format!("PID {:#06x}  ·  固件 {}  ·  序列号 {}", s.product_id, s.firmware, s.serial.unwrap_or_else(|| "—".into())),  // 构造 Some 值
                            None => "正在读取设备…".to_string(),                          // 分支 None 返回 调用 to_string（to字符串）
                        }}                                                          // 当前代码块结束
                    </div>                                                          // 结束 div 元素标签
                    <div class="ov-badges">                                         // div 元素标签开始
                        <span class="badge"                                         // span 元素标签开始
                            class:sim=move || status.get().map(|s| s.simulated).unwrap_or(false)  // 调用 class:sim=move || status.get（获取）
                            class:live=move || status.get().map(|s| !s.simulated).unwrap_or(false)  // 调用 class:live=move || status.get（获取）
                        >{move || match status.get() {                              // 调用 >{move || match status.get（获取）
                            Some(s) if s.simulated => "虚拟设备".to_string(),           // 构造 Some 值
                            Some(_) => "设备已连接".to_string(),                         // 构造 Some 值
                            None => "连接中…".to_string(),                             // 分支 None 返回 调用 to_string（to字符串）
                        }}</span>                                                   // 当前代码块结束
                        <span class="badge">{move || match status.get() {           // span 元素标签开始
                            Some(s) if s.has_lighting => format!("灯效 {}%", s.brightness),  // 构造 Some 值
                            _ => "无灯设备".to_string(),                                // 分支 _ 返回 调用 to_string（to字符串）
                        }}</span>                                                   // 当前代码块结束
                    </div>                                                          // 结束 div 元素标签
                </div>                                                              // 结束 div 元素标签
                <BatteryBadge status=status detailed=true />                        // BatteryBadge 元素标签开始
            </div>                                                                  // 结束 div 元素标签

            // 概述模块卡片
            <div class="ov-modules">                                                // div 元素标签开始
                <div class="syn-card ov-module">                                    // div 元素标签开始
                    <div class="syn-title">"灵敏度" <span class="poll-hint">"Sensitivity"</span></div>  // div 元素标签开始
                    <div class="syn-sub">"当前生效档位 · 点击卡片编辑每一档"</div>                 // div 元素标签开始
                    <div class="ov-metric">                                         // div 元素标签开始
                        {move || match status.get() {                               // 调用 {move || match status.get（获取）
                            Some(s) => {                                            // 构造 Some 值
                                let idx = s.active_dpi_stage.min(s.dpi_stages.len().saturating_sub(1));  // 声明 idx（索引）：调用 min（最小值）
                                let x = s.dpi_stages.get(idx).copied().unwrap_or(0);  // 声明 x（X 轴）：失败时退回 0
                                let y = s.dpi_y_stages.get(idx).copied().unwrap_or(x);  // 声明 y（Y 轴）：失败时退回 x
                                if !s.dpi_y_stages.is_empty() && y != x { format!("X {x} / Y {y}") } else { format!("{x} DPI") }  // 若 !s.dpi_y_stages.is_empty() && y != x { format!("X {x}  成立
                            },                                                      // 当前代码块结束
                            None => "—".to_string(),                                // 分支 None 返回 调用 to_string（to字符串）
                        }}                                                          // 当前代码块结束
                    </div>                                                          // 结束 div 元素标签
                    <div class="ov-dots">                                           // div 元素标签开始
                        {move || match status.get() {                               // 调用 {move || match status.get（获取）
                            Some(s) => (0..s.dpi_stages.len()).map(|i| {            // 构造 Some 值
                                let active = i == s.active_dpi_stage;               // 声明 active（active）：i == s.active_dpi_stage
                                view! { <span class="ov-dot" class:active=active /> }  // Leptos 视图宏：声明响应式 DOM 结构
                            }).collect_view(),                                      // 当前代码块结束
                            None => view! {}.into_view(),                           // 分支 None 返回 调用 into_view（intoview）
                        }}                                                          // 当前代码块结束
                    </div>                                                          // 结束 div 元素标签
                    <div class="ov-sub">{move || format!("活动档位 {}", status.get().map(|s| s.active_dpi_stage + 1).unwrap_or(0))}</div>  // div 元素标签开始
                    <button class="btn syn-action" on:click=move |_| to_dpi.set(1)>"进入灵敏度设置 →"</button>  // button 元素标签开始
                </div>                                                              // 结束 div 元素标签

                <div class="syn-card ov-module">                                    // div 元素标签开始
                    <div class="syn-title">"轮询率" <span class="poll-hint">"Polling Rate"</span></div>  // div 元素标签开始
                    <div class="syn-sub">"即时写入并回读；空闲时作为智能轮询的基准"</div>               // div 元素标签开始
                    <div class="ov-metric">                                         // div 元素标签开始
                        {move || status.get().map(|s| s.polling_hz.to_string()).unwrap_or_else(|| "—".into())}  // 调用 {move || status.get（获取）
                        <small>"Hz"</small>                                         // small 元素标签开始
                    </div>                                                          // 结束 div 元素标签
                    <div class="ov-sub">                                            // div 元素标签开始
                        {move || match status.get() {                               // 调用 {move || match status.get（获取）
                            Some(s) if s.uses_rate2 => "rate2 (0xC0)".to_string(),  // 构造 Some 值
                            Some(_) => "classic (0x85)".to_string(),                // 构造 Some 值
                            None => "—".to_string(),                                // 分支 None 返回 调用 to_string（to字符串）
                        }}                                                          // 当前代码块结束
                    </div>                                                          // 结束 div 元素标签
                    <div class="seg rate-grid">                                     // div 元素标签开始
                        {[125u32, 500, 1000, 2000, 4000, 8000].into_iter().map(|hz| {  // 调用 {[125u32, 500, 1000, 2000, 4000, 800（intoiter）
                            let quick = quick.clone();                              // 声明 quick（quick）：创建副本
                            view! {                                                 // Leptos 视图宏：声明响应式 DOM 结构
                                <button class="chip rate"                           // button 元素标签开始
                                    class:active=move || status.get().map(|s| s.polling_hz == hz).unwrap_or(false)  // 调用 class:active=move || status.get（获取）
                                    on:click=move |_| quick(hz)                     // 调用 on:click=move |_| quick（on:click=move || quick）
                                >{hz}</button>                                      // 语句：>{hz}</button>
                            }                                                       // 当前代码块结束
                        }).collect_view()}                                          // 当前代码块结束
                    </div>                                                          // 结束 div 元素标签
                    <button class="btn syn-action" on:click=move |_| to_poll.set(2)>"轮询设置 →"</button>  // button 元素标签开始
                </div>                                                              // 结束 div 元素标签

                <div class="syn-card ov-module">                                    // div 元素标签开始
                    <div class="syn-title">"智能轮询" <span class="poll-hint">"Smart Polling"</span></div>  // div 元素标签开始
                    <div class="syn-sub">"按游戏自动切换，空闲回到上方轮询率"</div>                  // div 元素标签开始
                    <div class="ov-metric sm">                                      // div 元素标签开始
                        {move || match status.get() {                               // 调用 {move || match status.get（获取）
                            Some(s) if s.smart_enabled => "已开启".to_string(),        // 构造 Some 值
                            Some(_) => "已关闭".to_string(),                           // 构造 Some 值
                            None => "—".to_string(),                                // 分支 None 返回 调用 to_string（to字符串）
                        }}                                                          // 当前代码块结束
                    </div>                                                          // 结束 div 元素标签
                    <div class="ov-sub">{move || status.get().map(|s| s.smart_state).unwrap_or_else(|| "—".into())}</div>  // div 元素标签开始
                    <button class="btn syn-action" on:click=move |_| to_poll.set(2)>"配置游戏规则 →"</button>  // button 元素标签开始
                </div>                                                              // 结束 div 元素标签

                {move || if status.get().map(|s| s.has_lighting).unwrap_or(false) {  // 调用 {move || if status.get（获取）
                    view! {                                                         // Leptos 视图宏：声明响应式 DOM 结构
                        <div class="syn-card ov-module">                            // div 元素标签开始
                            <div class="syn-title">"灯效" <span class="poll-hint">"Lighting"</span></div>  // div 元素标签开始
                            <div class="syn-sub">"当前亮度与灯效配置"</div>                  // div 元素标签开始
                            <div class="ov-metric">                                 // div 元素标签开始
                                {move || status.get().map(|s| format!("{}%", s.brightness)).unwrap_or_else(|| "—".into())}  // 调用 {move || status.get（获取）
                            </div>                                                  // 结束 div 元素标签
                            <button class="btn syn-action" on:click=move |_| set_tab.set(3)>"进入灯效设置 →"</button>  // button 元素标签开始
                        </div>                                                      // 结束 div 元素标签
                    }.into_view()                                                   // 当前代码块结束
                } else {                                                            // 否则执行备选分支
                    view! {}.into_view()                                            // Leptos 视图宏：声明响应式 DOM 结构
                }}                                                                  // 当前代码块结束
            </div>                                                                  // 结束 div 元素标签

            <div class="syn-card ov-actions">                                       // div 元素标签开始
                <button class="btn primary" on:click=move |_| reload_btn.update(|v| *v += 1)>"刷新设备"</button>  // button 元素标签开始
                <p class="syn-note">"设置页可即时修改并回读。"</p>                              // p 元素标签开始
            </div>                                                                  // 结束 div 元素标签
        </div>                                                                      // 结束 div 元素标签
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

// ---------- Polling + smart polling ----------                                    // ---------- 轮询 + 智能 轮询 ----------

#[component]                                                                        // 编译器或框架属性
fn PollingPanel(                                                                    // 私有函数 PollingPanel：PollingPanel
    status: ReadSignal<Option<DeviceStatus>>,                                       // 语句：status: ReadSignal<Option<DeviceStatus>>,
    settings: ReadSignal<Option<SettingsDto>>,                                      // 语句：settings: ReadSignal<Option<SettingsDto>>,
    store_status: ReadSignal<Option<StoreStatusDto>>,                               // 语句：store_status: ReadSignal<Option<StoreStatusDto>>,
    set_toast: WriteSignal<Toast>,                                                  // 语句：set_toast: WriteSignal<Toast>,
    reload: WriteSignal<u32>,                                                       // 语句：reload: WriteSignal<u32>,
) -> impl IntoView {                                                                // 参数/表达式列表结束
    let rates = [125u32, 250, 500, 1000, 2000, 4000, 8000];                         // 声明 rates（rates）：[125u32, 250, 500, 1000, 2000, 4000, 8000]
    let current = move || status.get().map(|s| s.polling_hz).unwrap_or(0);          // 声明 current（current）：失败时退回 0

    let (enabled, set_enabled) = create_signal(true);                               // 创建 Leptos 响应式信号 enabled 与写句柄 set_enabled，初值 true
    let (idle_hz, set_idle_hz) = create_signal(125u32);                             // 创建 Leptos 响应式信号 idle_hz 与写句柄 set_idle_hz，初值 125u32
    let (scan_ms, set_scan_ms) = create_signal(1000u64);                            // 创建 Leptos 响应式信号 scan_ms 与写句柄 set_scan_ms，初值 1000u64
    let (enter, set_enter) = create_signal(1u8);                                    // 创建 Leptos 响应式信号 enter 与写句柄 set_enter，初值 1u8
    let (leave, set_leave) = create_signal(2u8);                                    // 创建 Leptos 响应式信号 leave 与写句柄 set_leave，初值 2u8
    let (fg_only, set_fg_only) = create_signal(false);                              // 创建 Leptos 响应式信号 fg_only 与写句柄 set_fg_only，初值 false
    let (games, set_games) = create_signal(Vec::<GameRuleDto>::new());              // 创建 Leptos 响应式信号 games 与写句柄 set_games，初值 Vec::<GameRuleDto>::new()
    let configured = move || idle_hz.get();                                         // 声明 configured（configured）：安全读取 下标

    create_effect(move |_| {                                                        // 调用 create_effect（createeffect）
        if let Some(s) = settings.get() {                                           // 若 settings.get() 为 Some，取出 s
            let sp = s.smart_polling;                                               // 声明 sp（sp）：s.smart_polling
            set_enabled.set(sp.enabled);                                            // 调用 set_enabled.set 处理结果
            set_idle_hz.set(sp.idle_hz);                                            // 调用 set_idle_hz.set 处理结果
            set_scan_ms.set(sp.scan_interval_ms);                                   // 调用 set_scan_ms.set 处理结果
            set_enter.set(sp.enter_debounce);                                       // 调用 set_enter.set 处理结果
            set_leave.set(sp.leave_debounce);                                       // 调用 set_leave.set 处理结果
            set_fg_only.set(sp.foreground_only);                                    // 调用 set_fg_only.set 处理结果
            set_games.set(sp.games);                                                // 调用 set_games.set 处理结果
        }                                                                           // 当前代码块结束
    });                                                                             // 当前代码块结束

    // Each smart-polling scope has its own endpoint so saving one area never       // 每个 智能轮询 scope 具有 其 own 端点 因此 saving 一个 area 从不
    // overwrites another: master switch / dialog tuning / game rules.              // overwrites another 主 开关 / 对话框 tuning / game 规则
    let save_enabled = move |on: bool| {                                            // 声明 save_enabled（保存已启用）：move |on: bool| {
        let body = serde_json::to_string(&SmartPollEnabledDto { enabled: on }).unwrap();  // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload.clone();                                                // 声明 reload（reload）：创建副本
        let device_key = store_status.get().map(|s| s.device_key).unwrap_or_default();  // 声明 device_key（设备键）：调用 get（获取）
        spawn_local(async move {                                                    // 在 WASM 当前线程启动异步任务
            unsaved_set(&device_key, "smart-poll-enabled", &body);                  // 调用 unsaved_set（unsaved设置）
            let res = put_empty("api/smart-poll/enabled", &body).await;             // 声明 res（结果）：调用 put_empty（putempty）
            if res.is_ok() {                                                        // 若 res.is_ok() 成立
                unsaved_clear(&device_key, Some("smart-poll-enabled"));             // 调用 unsaved_clear（unsavedclear）
            }                                                                       // 当前代码块结束
            result_toast(res, set_toast, "智能轮询已切换");                                // 调用 result_toast（结果toast）
            reload.update(|v| *v += 1);                                             // 触发响应式信号更新
        });                                                                         // 当前代码块结束
    };                                                                              // 当前代码块结束

    let save_tuning = move |_| {                                                    // 声明 save_tuning（保存tuning）：move |_| {
        let body = serde_json::to_string(&SmartPollTuningDto {                      // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
            scan_interval_ms: scan_ms.get(),                                        // 调用 scan_interval_ms: scan_ms.get（获取）
            enter_debounce: enter.get(),                                            // 调用 enter_debounce: enter.get（获取）
            leave_debounce: leave.get(),                                            // 调用 leave_debounce: leave.get（获取）
            foreground_only: fg_only.get(),                                         // 调用 foreground_only: fg_only.get（获取）
        }).unwrap();                                                                // 当前代码块结束
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload.clone();                                                // 声明 reload（reload）：创建副本
        let device_key = store_status.get().map(|s| s.device_key).unwrap_or_default();  // 声明 device_key（设备键）：调用 get（获取）
        spawn_local(async move {                                                    // 在 WASM 当前线程启动异步任务
            unsaved_set(&device_key, "smart-poll-config", &body);                   // 调用 unsaved_set（unsaved设置）
            let res = put_empty("api/smart-poll/config", &body).await;              // 声明 res（结果）：调用 put_empty（putempty）
            if res.is_ok() {                                                        // 若 res.is_ok() 成立
                unsaved_clear(&device_key, Some("smart-poll-config"));              // 调用 unsaved_clear（unsavedclear）
            }                                                                       // 当前代码块结束
            result_toast(res, set_toast, "智能轮询配置已保存");                              // 调用 result_toast（结果toast）
            reload.update(|v| *v += 1);                                             // 触发响应式信号更新
        });                                                                         // 当前代码块结束
    };                                                                              // 当前代码块结束

    let save_games = move |list: Vec<GameRuleDto>, label: String| {                 // 声明 save_games（保存games）：move |list: Vec<GameRuleDto>, label: String| {
        let body = serde_json::to_string(&GameRulesDto { games: list }).unwrap();   // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload.clone();                                                // 声明 reload（reload）：创建副本
        let device_key = store_status.get().map(|s| s.device_key).unwrap_or_default();  // 声明 device_key（设备键）：调用 get（获取）
        spawn_local(async move {                                                    // 在 WASM 当前线程启动异步任务
            unsaved_set(&device_key, "smart-poll-games", &body);                    // 调用 unsaved_set（unsaved设置）
            let res = put_empty("api/smart-poll/games", &body).await;               // 声明 res（结果）：调用 put_empty（putempty）
            if res.is_ok() {                                                        // 若 res.is_ok() 成立
                unsaved_clear(&device_key, Some("smart-poll-games"));               // 调用 unsaved_clear（unsavedclear）
            }                                                                       // 当前代码块结束
            // Always reload: sync on success, revert local draft on failure.       // Always 重新加载 同步 在 成功 revert 本地 草稿 在 失败
            result_toast(res, set_toast, &label);                                   // 调用 result_toast（结果toast）
            reload.update(|v| *v += 1);                                             // 触发响应式信号更新
        });                                                                         // 当前代码块结束
    };                                                                              // 当前代码块结束

    let set = move |hz: u32| {                                                      // 声明 set（设置）：move |hz: u32| {
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload.clone();                                                // 声明 reload（reload）：创建副本
        spawn_local(async move {                                                    // 在 WASM 当前线程启动异步任务
            let body = serde_json::to_string(&SetPollingRequest { hz }).unwrap();   // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
            let res = post_empty("api/polling", &body).await;                       // 声明 res（结果）：调用 post_empty（postempty）
            result_toast(res, set_toast, &format!("已设置为 {hz} Hz"));                 // 调用 result_toast（结果toast）
            reload.update(|v| *v += 1);                                             // 触发响应式信号更新
        });                                                                         // 当前代码块结束
    };                                                                              // 当前代码块结束

    let toggle = {                                                                  // 声明 toggle（toggle）：{
        let save_enabled = save_enabled;                                            // 声明 save_enabled（保存已启用）：保存已启用
        move |_| {                                                                  // 语句：move |_| {
            let next = !enabled.get();                                              // 声明 next（next）：安全读取 下标
            set_enabled.set(next);                                                  // 调用 set_enabled.set 处理结果
            save_enabled(next);                                                     // 调用 save_enabled（保存已启用）
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    // Config dialog and the manual-add dialog. The game picker is the browser's    // Config 对话框 并 manual-add 对话框 game picker 是 browser的
    // native file dialog, triggered by a hidden <input type="file">.               // 原生 文件 对话框 triggered 通过 隐藏 <input type="文件">.
    let (show_config, set_show_config) = create_signal(false);                      // 创建 Leptos 响应式信号 show_config 与写句柄 set_show_config，初值 false
    let (show_add, set_show_add) = create_signal(false);                            // 创建 Leptos 响应式信号 show_add 与写句柄 set_show_add，初值 false
    let (picked, set_picked) = create_signal(Option::<GameInfoDto>::None);          // 创建 Leptos 响应式信号 picked 与写句柄 set_picked，初值 Option::<GameInfoDto>::None
    let (pick_hz, set_pick_hz) = create_signal(1000u32);                            // 创建 Leptos 响应式信号 pick_hz 与写句柄 set_pick_hz，初值 1000u32
    let (pick_err, set_pick_err) = create_signal(String::new());                    // 创建 Leptos 响应式信号 pick_err 与写句柄 set_pick_err，初值 String::new()
    let file_input: NodeRef<leptos::html::Input> = create_node_ref();               // 声明 file_input（NodeRef<leptos::html::Input>）：调用 create_node_ref（createnoderef）

    let open_add = move |_| {                                                       // 声明 open_add（openadd）：move |_| {
        set_picked.set(None);                                                       // 调用 set_picked.set 处理结果
        set_pick_hz.set(1000);                                                      // 调用 set_pick_hz.set 处理结果
        set_pick_err.set(String::new());                                            // 调用 set_pick_err.set 处理结果
        set_show_add.set(true);                                                     // 调用 set_show_add.set 处理结果
    };                                                                              // 当前代码块结束

    let open_picker = move |_| {                                                    // 声明 open_picker（openpicker）：move |_| {
        if let Some(el) = file_input.get() {                                        // 若 file_input.get() 为 Some，取出 el
            el.set_value("");                                                       // 调用 el.set_value 处理结果
            el.click();                                                             // 调用 el.click 处理结果
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    // Upload the chosen exe to the local server for real name/icon extraction.     // Upload chosen EXE 到 本地 服务端 为 真机 名称/icon extraction.
    let on_file = {                                                                 // 声明 on_file（on文件）：{
        let set_picked = set_picked;                                                // 声明 set_picked（设置picked）：设置picked
        let set_pick_err = set_pick_err;                                            // 声明 set_pick_err（设置pick错误）：设置pick错误
        move |ev: leptos::ev::Event| {                                              // 语句：move |ev: leptos::ev::Event| {
            let input = match ev.target() {                                         // 声明 input（输入）：调用 target（target）
                Some(t) => t.unchecked_into::<web_sys::HtmlInputElement>(),         // 构造 Some 值
                None => return,                                                     // 分支 None 返回 return,
            };                                                                      // 当前代码块结束
            let file = match input.files().and_then(|l| l.get(0)) {                 // 声明 file（文件）：调用 files（files）
                Some(f) => f,                                                       // 构造 Some 值
                None => return,                                                     // 分支 None 返回 return,
            };                                                                      // 当前代码块结束
            let name = file.name();                                                 // 声明 name（名称）：调用 name（名称）
            set_pick_err.set(String::new());                                        // 调用 set_pick_err.set 处理结果
            set_picked.set(None);                                                   // 调用 set_picked.set 处理结果
            spawn_local(async move {                                                // 在 WASM 当前线程启动异步任务
                let result: Result<GameInfoDto, String> = async {                   // 声明 result（Result<GameInfoDto, String>）：async {
                    let buf = JsFuture::from(file.array_buffer())                   // 声明 buf（缓冲区）：调用 JsFuture::from（JsFuture::from）
                        .await                                                      // 异步等待该 Future 完成
                        .map_err(|e| format!("读取文件失败: {}", js_err(&e)))?;           // map_err：映射错误并补充上下文
                    let bytes = js_sys::Uint8Array::new(&buf).to_vec();             // 声明 bytes（字节序列）：调用 js_sys::Uint8Array::new（jssys::Uint8Array::new）
                    let body = serde_json::to_string(&InspectUploadRequest {        // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
                        name: name.clone(),                                         // 调用 name: name.clone（clone）
                        data: base64_encode(&bytes),                                // 调用 data: base64_encode（data: base64encode）
                    })                                                              // 当前代码块结束
                    .unwrap();                                                      // unwrap：取出内部值（失败会 panic）
                    post_json::<GameInfoDto>("api/games/inspect_upload", &body).await  // 调用 post_json::<GameInfoDto>（postjson::<GameInfoDto>）
                }                                                                   // 当前代码块结束
                .await;                                                             // 异步等待该 Future 完成
                match result {                                                      // 按 result 分支匹配
                    Ok(info) => set_picked.set(Some(info)),                         // 返回成功结果
                    Err(e) => set_pick_err.set(format!("识别失败：{e}。文件过大或读取失败，请换一个较小的 exe 重试。")),  // 返回错误结果
                }                                                                   // 当前代码块结束
            });                                                                     // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    let confirm_game = {                                                            // 声明 confirm_game（confirm游戏）：{
        let save_games = save_games;                                                // 声明 save_games（保存games）：保存games
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        move |_| {                                                                  // 语句：move |_| {
            match picked.get() {                                                    // 按 picked.get() 分支匹配
                Some(info) => {                                                     // 构造 Some 值
                    let mut list = games.get();                                     // 声明可变变量 list（列表）：安全读取 下标
                    list.push(GameRuleDto {                                         // 调用 list.push（push）
                        process: info.process.clone(),                              // 调用 process: info.process.clone（clone）
                        label: Some(info.name.clone()),                             // 调用 label: Some（label: Some）
                        polling_hz: pick_hz.get(),                                  // 调用 polling_hz: pick_hz.get（获取）
                    });                                                             // 当前代码块结束
                    set_games.set(list.clone());                                    // 调用 set_games.set 处理结果
                    set_show_add.set(false);                                        // 调用 set_show_add.set 处理结果
                    save_games(list, "已添加游戏并保存".to_string());                       // 调用 save_games（保存games）
                }                                                                   // 当前代码块结束
                None => set_toast.set(Some(("请先点“选择游戏”并选中一个 exe。".to_string(), true))),  // 分支 None 返回 调用 set（设置）
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    let close_config = Callback::new(move |_| set_show_config.set(false));          // 声明 close_config（close配置）：调用 Callback::new（Callback::new）
    let close_add = Callback::new(move |_| set_show_add.set(false));                // 声明 close_add（closeadd）：调用 Callback::new（Callback::new）

    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <div class="poll-merge">                                                    // div 元素标签开始
            <div class="syn-card">                                                  // div 元素标签开始
                <div class="syn-title">"轮询率" <span class="poll-hint">"Polling Rate"</span></div>  // div 元素标签开始
                <div class="syn-sub">"选择鼠标向电脑报告位置的频率。越高越跟手，但也越耗电。"</div>            // div 元素标签开始
                <div class="seg rate-grid rate-grid-all">                           // div 元素标签开始
                    {rates.into_iter().map(|hz| {                                   // 调用 {rates.into_iter（intoiter）
                        let active = configured;                                    // 声明 active（active）：configured
                        view! {                                                     // Leptos 视图宏：声明响应式 DOM 结构
                            <button class="chip rate" class:active=move || active() == hz  // button 元素标签开始
                                on:click=move |_| set(hz)>{hz}</button>             // 调用 on:click=move |_| set（on:click=move || set）
                        }                                                           // 当前代码块结束
                    }).collect_view()}                                              // 当前代码块结束
                </div>                                                              // 结束 div 元素标签
                <div class="poll-meta">                                             // div 元素标签开始
                    <span>"设置值 " <strong>{move || configured().to_string()}</strong></span>  // span 元素标签开始
                    <span>"设备当前值 " <strong>{move || current().to_string()}</strong></span>  // span 元素标签开始
                    <span>"协议 " <strong>{move || match status.get() {               // span 元素标签开始
                        Some(s) if s.uses_rate2 => "rate2 (0xC0)".to_string(),      // 构造 Some 值
                        Some(_) => "classic (0x85)".to_string(),                    // 构造 Some 值
                        None => "—".to_string(),                                    // 分支 None 返回 调用 to_string（to字符串）
                    }}</strong></span>                                              // 当前代码块结束
                    <span>"智能状态 " <strong>{move || status.get().map(|s| s.smart_state.replace(" Hz", "")).unwrap_or_else(|| "—".into())}</strong></span>  // span 元素标签开始
                </div>                                                              // 结束 div 元素标签
            </div>                                                                  // 结束 div 元素标签

            <div class="smart-master">                                              // div 元素标签开始
                <div>                                                               // div 元素标签开始
                    <div class="syn-title">"智能轮询"</div>                             // div 元素标签开始
                    <div class="syn-sub">"开启时：空闲用上方轮询率，游戏用下方规则；关闭时始终使用上方轮询率。"</div>  // div 元素标签开始
                </div>                                                              // 结束 div 元素标签
                <div class="master-actions">                                        // div 元素标签开始
                    <button class="btn cfg-btn" on:click=move |ev| {                // button 元素标签开始
                        ev.stop_propagation();                                      // 调用 ev.stop_propagation 处理结果
                        set_show_config.set(true);                                  // 调用 set_show_config.set 处理结果
                    }>"配置"</button>                                                 // 当前代码块结束
                    <div class="toggle master-toggle" on:click=toggle>              // div 元素标签开始
                        <span>{move || if enabled.get() { "已开启" } else { "已关闭" }}</span>  // span 元素标签开始
                        <div class="switch" class:on=enabled></div>                 // div 元素标签开始
                    </div>                                                          // 结束 div 元素标签
                </div>                                                              // 结束 div 元素标签
            </div>                                                                  // 结束 div 元素标签
            <Show when=move || enabled.get() fallback=|| view! {                    // Show 元素标签开始
                <div class="poll-state-note">"智能轮询已关闭，设备保持上方选择的轮询率。"</div>          // div 元素标签开始
            }>                                                                      // 当前代码块结束
            <div class="syn-card game-rules-card">                                  // div 元素标签开始
                <div class="syn-title">"游戏规则" <span class="poll-hint">"首个匹配生效"</span></div>  // div 元素标签开始
                <div>                                                               // div 元素标签开始
                    {move || games.get().into_iter().enumerate().map(|(i, g)| {     // 调用 {move || games.get（获取）
                        let save_games = save_games;                                // 声明 save_games（保存games）：保存games
                        view! {                                                     // Leptos 视图宏：声明响应式 DOM 结构
                            <div class="game-row">                                  // div 元素标签开始
                                <div class="name">                                  // div 元素标签开始
                                    {g.label.clone().unwrap_or_else(|| g.process.clone())}  // 调用 {g.label.clone（clone）
                                    <small>{g.process.clone()}</small>              // small 元素标签开始
                                </div>                                              // 结束 div 元素标签
                                <span class="badge live">{g.polling_hz}</span>      // span 元素标签开始
                                <button class="btn danger" on:click=move |_| {      // button 元素标签开始
                                    let mut list = games.get();                     // 声明可变变量 list（列表）：安全读取 下标
                                    if i < list.len() {                             // 若 i < list.len() 成立
                                        list.remove(i);                             // list 移除 i
                                        set_games.set(list.clone());                // 调用 set_games.set 处理结果
                                        save_games(list, "游戏规则已删除并保存".to_string());  // 调用 save_games（保存games）
                                    }                                               // 当前代码块结束
                                }>"删除"</button>                                     // 当前代码块结束
                            </div>                                                  // 结束 div 元素标签
                        }                                                           // 当前代码块结束
                    }).collect_view()}                                              // 当前代码块结束
                </div>                                                              // 结束 div 元素标签
                <div class="row" style="margin-top:14px;">                          // div 元素标签开始
                    <button class="btn" on:click=open_add>"手动添加"</button>           // button 元素标签开始
                </div>                                                              // 结束 div 元素标签
                <p class="syn-note">"进程名支持通配符，例如 *valorant*；添加或删除后立即保存。"</p>        // p 元素标签开始
            </div>                                                                  // 结束 div 元素标签
            </Show>                                                                 // 结束 Show 元素标签

            <Show when=move || show_config.get() fallback=|| view! {}>              // Show 元素标签开始
                <Modal title="智能轮询配置" on_close=close_config>                        // Modal 元素标签开始
                    <div class="syn-card">                                          // div 元素标签开始
                        <div class="syn-title">"扫描与防抖"</div>                        // div 元素标签开始
                        <div class="syn-sub">"每秒轻量扫描进程名；仅在状态切换时写入 HID，空闲热路径零设备访问。"</div>  // div 元素标签开始
                        <div class="poll-idle-note">                                // div 元素标签开始
                            {move || format!("空闲固定使用上方设置值 {}；游戏使用下方规则。", idle_hz.get())}  // 调用 {move || format!（{move || format!）
                        </div>                                                      // 结束 div 元素标签
                        <label class="field">"扫描间隔 (ms)"</label>                    // label 元素标签开始
                        <input type="number" min="100" step="100"                   // input 元素标签开始
                            prop:value=move || scan_ms.get().to_string()            // 调用 prop:value=move || scan_ms.get（获取）
                            on:input=move |ev| set_scan_ms.set(event_target_value(&ev).parse().unwrap_or(1000)) />  // 调用 on:input=move |ev| set_scan_ms.set（设置）
                        <div class="row" style="margin-top:12px;">                  // div 元素标签开始
                            <div class="grow">                                      // div 元素标签开始
                                <label class="field">"进入防抖 (次)"</label>             // label 元素标签开始
                                <input type="number" min="1" max="10"               // input 元素标签开始
                                    prop:value=move || enter.get().to_string()      // 调用 prop:value=move || enter.get（获取）
                                    on:input=move |ev| set_enter.set(event_target_value(&ev).parse().unwrap_or(1)) />  // 调用 on:input=move |ev| set_enter.set（设置）
                            </div>                                                  // 结束 div 元素标签
                            <div class="grow">                                      // div 元素标签开始
                                <label class="field">"离开防抖 (次)"</label>             // label 元素标签开始
                                <input type="number" min="1" max="10"               // input 元素标签开始
                                    prop:value=move || leave.get().to_string()      // 调用 prop:value=move || leave.get（获取）
                                    on:input=move |ev| set_leave.set(event_target_value(&ev).parse().unwrap_or(2)) />  // 调用 on:input=move |ev| set_leave.set（设置）
                            </div>                                                  // 结束 div 元素标签
                        </div>                                                      // 结束 div 元素标签
                        <div class="toggle" style="margin-top:14px;" on:click=move |_| set_fg_only.update(|v| *v = !*v)>  // div 元素标签开始
                            <div class="switch" class:on=fg_only></div>             // div 元素标签开始
                            <span>"仅前台窗口时切换（更精准，多一次窗口查询）"</span>                    // span 元素标签开始
                        </div>                                                      // 结束 div 元素标签
                        <p class="syn-note">"此处仅保存本弹窗内的扫描与防抖设置，不影响游戏规则与上方轮询率。"</p>  // p 元素标签开始
                        <button class="btn primary" style="margin-top:18px;" on:click=save_tuning>"保存配置"</button>  // button 元素标签开始
                    </div>                                                          // 结束 div 元素标签
                </Modal>                                                            // 结束 Modal 元素标签
            </Show>                                                                 // 结束 Show 元素标签

            <Show when=move || show_add.get() fallback=|| view! {}>                 // Show 元素标签开始
                <Modal title="手动添加游戏" on_close=close_add>                           // Modal 元素标签开始
                    <div class="manual-add">                                        // div 元素标签开始
                        <input node_ref=file_input type="file" accept=".exe" style="display:none" on:change=on_file />  // input 元素标签开始
                        <button class="btn" on:click=open_picker>"选择游戏"</button>    // button 元素标签开始
                        {move || if pick_err.get().is_empty() {                     // 调用 {move || if pick_err.get（获取）
                            view! {}.into_view()                                    // Leptos 视图宏：声明响应式 DOM 结构
                        } else {                                                    // 否则执行备选分支
                            view! { <p class="errbox">{pick_err.get()}</p> }.into_view()  // Leptos 视图宏：声明响应式 DOM 结构
                        }}                                                          // 当前代码块结束
                        {move || match picked.get() {                               // 调用 {move || match picked.get（获取）
                            Some(info) => view! {                                   // 构造 Some 值
                                <div class="picked-head">                           // div 元素标签开始
                                    {if info.icon.is_empty() {                      // 调用 {if info.icon.is_empty（isempty）
                                        view! { <div class="game-icon placeholder">{info.name.chars().next().unwrap_or('?').to_string()}</div> }.into_view()  // Leptos 视图宏：声明响应式 DOM 结构
                                    } else {                                        // 否则执行备选分支
                                        view! { <img class="game-icon" src=info.icon.clone() /> }.into_view()  // Leptos 视图宏：声明响应式 DOM 结构
                                    }}                                              // 当前代码块结束
                                    <div>                                           // div 元素标签开始
                                        <div class="syn-title">{info.name.clone()}</div>  // div 元素标签开始
                                        <div class="syn-sub">{info.process.clone()}</div>  // div 元素标签开始
                                    </div>                                          // 结束 div 元素标签
                                </div>                                              // 结束 div 元素标签
                            }.into_view(),                                          // 当前代码块结束
                            None => view! { <div class="picker-empty">"尚未选择游戏，请点上方“选择游戏”。"</div> }.into_view(),  // 分支 None 返回 view! { <div class="picker-empty">"尚未选择游戏，请点上方“选择游戏”。...
                        }}                                                          // 当前代码块结束
                        <label class="field">"轮询率（单选）"</label>                      // label 元素标签开始
                        <div class="seg rate-grid rate-grid-all">                   // div 元素标签开始
                            {rates.into_iter().map(|hz| {                           // 调用 {rates.into_iter（intoiter）
                                let set_pick_hz = set_pick_hz;                      // 声明 set_pick_hz（设置pickHz 轮询率）：设置pickHz 轮询率
                                view! {                                             // Leptos 视图宏：声明响应式 DOM 结构
                                    <button class="chip rate" class:active=move || pick_hz.get() == hz  // button 元素标签开始
                                        on:click=move |_| set_pick_hz.set(hz)>{hz}</button>  // 调用 on:click=move |_| set_pick_hz.set（设置）
                                }                                                   // 当前代码块结束
                            }).collect_view()}                                      // 当前代码块结束
                        </div>                                                      // 结束 div 元素标签
                        <button class="btn primary" on:click=confirm_game>"添加"</button>  // button 元素标签开始
                    </div>                                                          // 结束 div 元素标签
                </Modal>                                                            // 结束 Modal 元素标签
            </Show>                                                                 // 结束 Show 元素标签
        </div>                                                                      // 结束 div 元素标签
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

// ---------- DPI (Synapse-style sensitivity) ----------                            // ---------- DPI (雷云风格 灵敏度) ----------

// Same non-linear scale as Razer Synapse: dense at low DPI, sparse at high DPI.    // 相同 non-linear 缩放 作为 Razer 雷云 dense 在 low DPI sparse 在 high DPI.
const DPI_STOPS: [(u32, f64); 6] = [                                                // 调用 const DPI_STOPS: [（const DPISTOPS: [）
    (100, 0.0),                                                                     // 调用 （）
    (500, 0.12),                                                                    // 调用 （）
    (1500, 0.32),                                                                   // 调用 （）
    (10000, 0.55),                                                                  // 调用 （）
    (15000, 0.72),                                                                  // 调用 （）
    (35000, 1.0),                                                                   // 调用 （）
];                                                                                  // 数组/列表结束

fn dpi_to_pos(dpi: u32) -> f64 {                                                    // 私有函数 dpi_to_pos：DPI 灵敏度to位置
    let d = dpi.clamp(100, 35000) as f64;                                           // 声明 d（d）：调用 clamp（clamp）
    for pair in DPI_STOPS.windows(2) {                                              // 遍历 DPI_STOPS.windows(2)，逐项记为 pair
        let (d0, p0) = pair[0];                                                     // 调用 let（let）
        let (d1, p1) = pair[1];                                                     // 调用 let（let）
        if d <= d1 as f64 {                                                         // 若 d <= d1 as f64 成立
            let t = (d - d0 as f64) / (d1 as f64 - d0 as f64);                      // 声明 t（t）：调用 （）
            return p0 + t * (p1 - p0);                                              // 提前返回：调用 p0 + t *（p0 + t *）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    1.0                                                                             // 语句：1.0
}                                                                                   // 当前代码块结束

fn pos_to_dpi(pos: f64) -> u32 {                                                    // 私有函数 pos_to_dpi：位置toDPI 灵敏度
    let p = pos.clamp(0.0, 1.0);                                                    // 声明 p（p）：调用 clamp（clamp）
    for pair in DPI_STOPS.windows(2) {                                              // 遍历 DPI_STOPS.windows(2)，逐项记为 pair
        let (d0, p0) = pair[0];                                                     // 调用 let（let）
        let (d1, p1) = pair[1];                                                     // 调用 let（let）
        if p <= p1 {                                                                // 若 p <= p1 成立
            let t = (p - p0) / (p1 - p0);                                           // 声明 t（t）：调用 （）
            return ((d0 as f64 + t * (d1 as f64 - d0 as f64)).round() as u32)       // 提前返回：调用 （）
                .clamp(100, 35000);                                                 // 链式调用 clamp
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    35000                                                                           // 语句：35000
}                                                                                   // 当前代码块结束

/// Build the exact X/Y payload written to the device. For any stage whose          // 构造 精确 X/Y 负载 已写入 到 设备 为 任意 档位 whose
/// per-stage XY split is OFF, Y is forced to mirror X. In single-stage mode        // 按档位 XY split 是 OFF Y 是 forced 到 mirror X. 在 单档 模式
/// the table is written with count=1 (the same way Synapse disables DPI            // 表 是 已写入 带 数量=1 ( 相同 way 雷云 disables DPI
/// stages); writing 5 identical entries would leave the stage switch ON.           // 档位); 写入 5 完全一致 entries 将 leave 档位 开关 在
fn dpi_payload(                                                                     // 私有函数 dpi_payload：DPI 灵敏度payload
    xs: &[u32],                                                                     // 函数参数 xs：xs
    ys: &[u32],                                                                     // 函数参数 ys：ys
    flags: &[bool],                                                                 // 函数参数 flags：flags
    single: bool,                                                                   // 函数参数 single：single
    active_idx: usize,                                                              // 函数参数 active_idx：active索引
) -> (Vec<u32>, Vec<u32>, usize) {                                                  // 参数/表达式列表结束
    let mut out_x = xs.to_vec();                                                    // 声明可变变量 out_x（输出X 轴）：调用 to_vec（to向量）
    let mut out_y: Vec<u32> = xs                                                    // 声明可变 out_y（Vec<u32>）：xs
        .iter()                                                                     // iter：创建借用迭代器
        .enumerate()                                                                // enumerate：附带从 0 开始的下标
        .map(|(i, &x)| {                                                            // map：逐项映射转换
            if flags.get(i).copied().unwrap_or(false) {                             // 若 flags.get(i).copied().unwrap_or(false) 成立
                ys.get(i).copied().unwrap_or(x)                                     // ys 安全读取 i).copied().unwrap_or(
            } else {                                                                // 否则执行备选分支
                x                                                                   // 语句：x
            }                                                                       // 当前代码块结束
        })                                                                          // 当前代码块结束
        .collect();                                                                 // collect：收集为集合
    while out_y.len() < out_x.len() {                                               // 当 out_y.len() < out_x.len() 时循环
        let last = out_y.last().copied().unwrap_or(400);                            // 声明 last（last）：失败时退回 400
        out_y.push(last);                                                           // out_y 追加 last 到末尾
    }                                                                               // 当前代码块结束
    let idx = active_idx.min(out_x.len().saturating_sub(1));                        // 声明 idx（索引）：调用 min（最小值）
    if single {                                                                     // 若 single 成立
        // Single-stage mode keeps the currently effective stage's DPI, not         // 单档 模式 保持 当前 生效 档位的 DPI 不
        // necessarily the first stage in the table.                                // necessarily 首个 档位 在 表
        let x = out_x.get(idx).copied().unwrap_or(400);                             // 声明 x（X 轴）：失败时退回 400
        let y = out_y.get(idx).copied().unwrap_or(x);                               // 声明 y（Y 轴）：失败时退回 x
        out_x = vec![x];                                                            // 将 vec![x] 赋给 out_x
        out_y = vec![y];                                                            // 将 vec![y] 赋给 out_y
        0                                                                           // 语句：0
    } else {                                                                        // 否则执行备选分支
        idx                                                                         // 语句：idx
    };                                                                              // 当前代码块结束
    (out_x, out_y, idx)                                                             // 调用 （）
}                                                                                   // 当前代码块结束

fn write_dpi_request(                                                               // 私有函数 write_dpi_request：写入DPI 灵敏度请求
    list: Vec<u32>,                                                                 // 函数参数 list：列表
    list_y: Vec<u32>,                                                               // 函数参数 list_y：列表Y 轴
    idx: usize,                                                                     // 函数参数 idx：索引
    levels_enabled: Option<bool>,                                                   // 函数参数 levels_enabled：levels已启用
    xy_y_saved: Vec<u32>,                                                           // 函数参数 xy_y_saved：xyY 轴saved
    set_toast: WriteSignal<Toast>,                                                  // 语句：set_toast: WriteSignal<Toast>,
    reload: WriteSignal<u32>,                                                       // 语句：reload: WriteSignal<u32>,
) {                                                                                 // 参数/表达式列表结束
    spawn_local(async move {                                                        // 在 WASM 当前线程启动异步任务
        let body = serde_json::to_string(&SetDpiRequest {                           // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
            stages: list,                                                           // 语句：stages: list,
            stages_y: list_y,                                                       // 语句：stages_y: list_y,
            xy_y_saved,                                                             // 语句：xy_y_saved,
            active: idx,                                                            // 语句：active: idx,
            levels_enabled,                                                         // 语句：levels_enabled,
        })                                                                          // 当前代码块结束
        .unwrap();                                                                  // unwrap：取出内部值（失败会 panic）
        let res = post_empty("api/dpi", &body).await;                               // 声明 res（结果）：调用 post_empty（postempty）
        result_toast(res, set_toast, "DPI 档位已写入");                                  // 调用 result_toast（结果toast）
        reload.update(|v| *v += 1);                                                 // 触发响应式信号更新
    });                                                                             // 当前代码块结束
}                                                                                   // 当前代码块结束

fn post_dpi_cycle(set_toast: WriteSignal<Toast>, reload: WriteSignal<u32>) {        // 私有函数 post_dpi_cycle：postDPI 灵敏度cycle
    spawn_local(async move {                                                        // 在 WASM 当前线程启动异步任务
        let res = post_empty("api/dpi/cycle", "{}").await;                          // 声明 res（结果）：调用 post_empty（postempty）
        result_toast(res, set_toast, "已切换到下一档");                                    // 调用 result_toast（结果toast）
        reload.update(|v| *v += 1);                                                 // 触发响应式信号更新
    });                                                                             // 当前代码块结束
}                                                                                   // 当前代码块结束

/// A click-to-edit numeric DPI field with +/− steppers. Saving happens on          // click-to-edit numeric DPI 字段 带 +/− steppers. Saving happens 在
/// blur, change, or Enter; Escape cancels. The value is committed through a        // blur change 或 Enter Escape cancels. 值 是 已提交 通过
/// Copy Callback so it works from every event handler.                             // 复制 回调 因此 它 works 从 每个 event 处理器
#[component]                                                                        // 编译器或框架属性
fn DpiNumber(                                                                       // 私有函数 DpiNumber：DpiNumber
    value: u32,                                                                     // 函数参数 value：值
    enabled: bool,                                                                  // 函数参数 enabled：已启用
    #[prop(into)] on_commit: Callback<u32>,                                         // 编译器或框架属性
    #[prop(into)] on_edit_change: Callback<bool>,                                   // 编译器或框架属性
) -> impl IntoView {                                                                // 参数/表达式列表结束
    let (editing, set_editing) = create_signal(false);                              // 创建 Leptos 响应式信号 editing 与写句柄 set_editing，初值 false
    let (draft, set_draft) = create_signal(value.to_string());                      // 创建 Leptos 响应式信号 draft 与写句柄 set_draft，初值 value.to_string()
    create_effect(move |_| {                                                        // 调用 create_effect（createeffect）
        if !editing.get() {                                                         // 若 !editing.get() 成立
            set_draft.set(value.to_string());                                       // 调用 set_draft.set 处理结果
        }                                                                           // 当前代码块结束
    });                                                                             // 当前代码块结束

    let finish_edit = move || {                                                     // 声明 finish_edit（finishedit）：move || {
        set_editing.set(false);                                                     // 调用 set_editing.set 处理结果
        on_edit_change.call(false);                                                 // 调用 on_edit_change.call 处理结果
    };                                                                              // 当前代码块结束
    let save = move || {                                                            // 声明 save（保存）：move || {
        // Guard against blur + change firing for the same edit.                    // 守卫 against blur + change firing 为 相同 edit.
        if !editing.get_untracked() {                                               // 若 !editing.get_untracked() 成立
            return;                                                                 // 提前结束当前函数，无返回值
        }                                                                           // 当前代码块结束
        // Read the draft BEFORE leaving edit mode: the reset effect clears         // 读取 草稿 之前 leaving edit 模式 reset 灯效 clears
        // `draft` back to `value` as soon as `editing` becomes false.              // `draft` 回 到 `value` 作为 soon 作为 `editing` becomes false.
        let text = draft.get_untracked();                                           // 声明 text（文本）：调用 get_untracked（获取untracked）
        finish_edit();                                                              // 调用 finish_edit（finishedit）
        if let Ok(parsed) = text.trim().parse::<u32>() {                            // 若 text.trim().parse::<u32>() 成功，取出 parsed
            let parsed = parsed.clamp(100, 35000);                                  // 声明 parsed（parsed）：调用 clamp（clamp）
            if parsed != value {                                                    // 若 parsed != value 成立
                on_commit.call(parsed);                                             // 调用 on_commit.call 处理结果
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束
    let save_enter = save;                                                          // 声明 save_enter（保存enter）：保存
    let save_blur = save;                                                           // 声明 save_blur（保存blur）：保存
    let save_change = save;                                                         // 声明 save_change（保存change）：保存
    let step = move |delta: i32| {                                                  // 声明 step（step）：move |delta: i32| {
        let next = (value as i64 + delta as i64).clamp(100, 35000) as u32;          // 声明 next（next）：调用 （）
        if next != value {                                                          // 若 next != value 成立
            on_commit.call(next);                                                   // 调用 on_commit.call 处理结果
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束
    let step_up = step;                                                             // 声明 step_up（stepup）：step
    let step_down = step;                                                           // 声明 step_down（stepdown）：step
    let begin_edit = move || {                                                      // 声明 begin_edit（beginedit）：move || {
        set_draft.set(value.to_string());                                           // 调用 set_draft.set 处理结果
        set_editing.set(true);                                                      // 调用 set_editing.set 处理结果
        on_edit_change.call(true);                                                  // 调用 on_edit_change.call 处理结果
    };                                                                              // 当前代码块结束
    let cancel_edit = {                                                             // 声明 cancel_edit（canceledit）：{
        let finish_edit = finish_edit;                                              // 声明 finish_edit（finishedit）：finishedit
        move || {                                                                   // 语句：move || {
            set_draft.set(value.to_string());                                       // 调用 set_draft.set 处理结果
            finish_edit();                                                          // 调用 finish_edit（finishedit）
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <div class="dpi-number-edit">                                               // div 元素标签开始
            {move || if editing.get() {                                             // 调用 {move || if editing.get（获取）
                view! {                                                             // Leptos 视图宏：声明响应式 DOM 结构
                    <input                                                          // 语句：<input
                        class="dpi-num-input"                                       // 将 "dpi-num-input" 赋给 class
                        type="number"                                               // 将 "number" 赋给 type
                        min="100"                                                   // 将 "100" 赋给 min
                        max="35000"                                                 // 将 "35000" 赋给 max
                        prop:value=draft                                            // 语句：prop:value=draft
                        on:input=move |ev| set_draft.set(event_target_value(&ev))   // 调用 on:input=move |ev| set_draft.set（设置）
                        on:blur=move |_| save_blur()                                // 调用 on:blur=move |_| save_blur（on:blur=move || saveblur）
                        on:change=move |_| save_change()                            // 调用 on:change=move |_| save_change（on:change=move || savechange）
                        on:keydown=move |ev: web_sys::KeyboardEvent| {              // 语句：on:keydown=move |ev: web_sys::KeyboardEvent| {
                            match ev.key().as_str() {                               // 按 ev.key().as_str() 分支匹配
                                "Enter" => save_enter(),                            // 字符串字面量条目
                                "Escape" => cancel_edit(),                          // 字符串字面量条目
                                _ => {}                                             // 分支 _ 返回 {}
                            }                                                       // 当前代码块结束
                        }                                                           // 当前代码块结束
                    />                                                              // 语句：/>
                }.into_view()                                                       // 当前代码块结束
            } else {                                                                // 否则执行备选分支
                view! {                                                             // Leptos 视图宏：声明响应式 DOM 结构
                    <button                                                         // 语句：<button
                        class="dpi-value"                                           // 将 "dpi-value" 赋给 class
                        class:editable=enabled                                      // 语句：class:editable=enabled
                        disabled=move || !enabled                                   // 将 move || !enabled 赋给 disabled
                        title="点击编辑 DPI"                                            // 将 "点击编辑 DPI" 赋给 title
                        on:click=move |_| begin_edit()                              // 调用 on:click=move |_| begin_edit（on:click=move || beginedit）
                    >{value}</button>                                               // 语句：>{value}</button>
                }.into_view()                                                       // 当前代码块结束
            }}                                                                      // 当前代码块结束
            <span class="dpi-step">                                                 // span 元素标签开始
                <button                                                             // 语句：<button
                    class="dpi-step-btn"                                            // 将 "dpi-step-btn" 赋给 class
                    aria-label="降低 DPI"                                             // 语句：aria-label="降低 DPI"
                    disabled=move || !enabled                                       // 将 move || !enabled 赋给 disabled
                    on:click=move |_| step_down(-50)                                // 调用 on:click=move |_| step_down（on:click=move || stepdown）
                >"−"</button>                                                       // 语句：>"−"</button>
                <button                                                             // 语句：<button
                    class="dpi-step-btn"                                            // 将 "dpi-step-btn" 赋给 class
                    aria-label="提高 DPI"                                             // 语句：aria-label="提高 DPI"
                    disabled=move || !enabled                                       // 将 move || !enabled 赋给 disabled
                    on:click=move |_| step_up(50)                                   // 调用 on:click=move |_| step_up（on:click=move || stepup）
                >"+"</button>                                                       // 语句：>"+"</button>
            </span>                                                                 // 结束 span 元素标签
        </div>                                                                      // 结束 div 元素标签
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

#[component]                                                                        // 编译器或框架属性
fn DpiAxis(                                                                         // 私有函数 DpiAxis：DpiAxis
    label: &'static str,                                                            // 函数参数 label：label
    value: u32,                                                                     // 函数参数 value：值
    enabled: bool,                                                                  // 函数参数 enabled：已启用
    dot_color: Option<String>,                                                      // 函数参数 dot_color：dot颜色
    #[prop(into)] on_commit: Callback<u32>,                                         // 编译器或框架属性
    #[prop(into)] on_edit_change: Callback<bool>,                                   // 编译器或框架属性
) -> impl IntoView {                                                                // 参数/表达式列表结束
    // Keep a local value so slider dragging only updates the display; the          // 保持 本地 值 因此 slider dragging 仅 更新 display
    // device is written on `change` (drag release). This avoids spurious           // 设备 是 已写入 在 `change` (drag 释放). 此 避免 spurious
    // writes from input events fired during hydration.                             // 写入 从 input events fired during hydration.
    let (local, set_local) = create_signal(value);                                  // 创建 Leptos 响应式信号 local 与写句柄 set_local，初值 value
    create_effect(move |_| set_local.set(value));                                   // 调用 create_effect（createeffect）
    let pos = Signal::derive(move || dpi_to_pos(local.get()));                      // 声明 pos（位置）：调用 Signal::derive（Signal::derive）
    let color = dot_color.unwrap_or_else(|| "var(--green)".to_string());            // 声明 color（颜色）：调用 unwrap_or_else（unwraporelse）
    let commit = on_commit;                                                         // 声明 commit（commit）：oncommit
    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <div class="dpi-axis">                                                      // div 元素标签开始
            <div class="dpi-axis-label">                                            // div 元素标签开始
                {move || if !label.is_empty() {                                     // 调用 {move || if !label.is_empty（isempty）
                    view! {                                                         // Leptos 视图宏：声明响应式 DOM 结构
                        <span class="axis-dot" attr:style=format!("background:{color}")></span>  // span 元素标签开始
                        {label}                                                     // 语句：{label}
                    }.into_view()                                                   // 当前代码块结束
                } else {                                                            // 否则执行备选分支
                    view! {}.into_view()                                            // Leptos 视图宏：声明响应式 DOM 结构
                }}                                                                  // 当前代码块结束
            </div>                                                                  // 结束 div 元素标签
            <div class="dpi-main">                                                  // div 元素标签开始
                <div class="dpi-line">                                              // div 元素标签开始
                    <DpiNumber value=local.get() enabled=enabled on_commit=commit on_edit_change=on_edit_change />  // DpiNumber 元素标签开始
                    <span class="dpi-unit">"DPI"</span>                             // span 元素标签开始
                </div>                                                              // 结束 div 元素标签
                <div class="dpi-track">                                             // div 元素标签开始
                    <input                                                          // 语句：<input
                        type="range"                                                // 将 "range" 赋给 type
                        min="0"                                                     // 将 "0" 赋给 min
                        max="1000"                                                  // 将 "1000" 赋给 max
                        step="1"                                                    // 将 "1" 赋给 step
                        class="dpi-range"                                           // 将 "dpi-range" 赋给 class
                        disabled=move || !enabled                                   // 将 move || !enabled 赋给 disabled
                        attr:style=move || format!("--fill:{:.2}%", pos.get() * 100.0)  // 调用 attr:style=move || format!（attr:style=move || format!）
                        prop:value=move || (pos.get() * 1000.0).round().to_string()  // 调用 prop:value=move ||（prop:value=move ||）
                        on:input=move |ev| {                                        // 语句：on:input=move |ev| {
                            let p = event_target_value(&ev).parse::<f64>().unwrap_or(0.0) / 1000.0;  // 声明 p（p）：调用 event_target_value（事件target值）
                            set_local.set(pos_to_dpi(p));                           // 调用 set_local.set 处理结果
                        }                                                           // 当前代码块结束
                        on:change=move |_| {                                        // 语句：on:change=move |_| {
                            commit.call(local.get());                               // 调用 commit.call 处理结果
                        }                                                           // 当前代码块结束
                    />                                                              // 语句：/>
                    <div class="dpi-ticks"></div>                                   // div 元素标签开始
                </div>                                                              // 结束 div 元素标签
                {move || if label == "X" || label == "Y" {                          // 语句：{move || if label == "X" || label == "Y" {
                    view! {}.into_view()                                            // Leptos 视图宏：声明响应式 DOM 结构
                } else {                                                            // 否则执行备选分支
                    view! {                                                         // Leptos 视图宏：声明响应式 DOM 结构
                        <div class="dpi-scale">                                     // div 元素标签开始
                            <span>"100"</span><span>"500"</span><span>"1500"</span>  // span 元素标签开始
                            <span>"10000"</span><span>"15000"</span><span>"35000"</span>  // span 元素标签开始
                        </div>                                                      // 结束 div 元素标签
                    }.into_view()                                                   // 当前代码块结束
                }}                                                                  // 当前代码块结束
            </div>                                                                  // 结束 div 元素标签
        </div>                                                                      // 结束 div 元素标签
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

#[component]                                                                        // 编译器或框架属性
fn DpiStageRow(                                                                     // 私有函数 DpiStageRow：DpiStageRow
    index: usize,                                                                   // 函数参数 index：索引
    saved_index: usize,                                                             // 函数参数 saved_index：saved索引
    dot_index: usize,                                                               // 函数参数 dot_index：dot索引
    dpi: u32,                                                                       // 函数参数 dpi：DPI 灵敏度
    dpi_y: u32,                                                                     // 函数参数 dpi_y：DPI 灵敏度Y 轴
    xy_enabled: bool,                                                               // 函数参数 xy_enabled：xy已启用
    #[prop(into)] on_toggle_xy: Callback<usize>,                                    // 编译器或框架属性
    #[prop(into)] on_push: Callback<()>,                                            // 编译器或框架属性
    active: Signal<bool>,                                                           // 语句：active: Signal<bool>,
    enabled: Signal<bool>,                                                          // 语句：enabled: Signal<bool>,
    single_device: bool,                                                            // 函数参数 single_device：single设备
    allow_stage_zero: bool,                                                         // 函数参数 allow_stage_zero：allow档位zero
    set_stages: WriteSignal<Vec<u32>>,                                              // 语句：set_stages: WriteSignal<Vec<u32>>,
    set_stages_y: WriteSignal<Vec<u32>>,                                            // 语句：set_stages_y: WriteSignal<Vec<u32>>,
    set_xy_y_saved: WriteSignal<Vec<u32>>,                                          // 语句：set_xy_y_saved: WriteSignal<Vec<u32>>,
    set_active: WriteSignal<usize>,                                                 // 语句：set_active: WriteSignal<usize>,
    set_toast: WriteSignal<Toast>,                                                  // 语句：set_toast: WriteSignal<Toast>,
    #[prop(into)] on_edit_change: Callback<bool>,                                   // 编译器或框架属性
) -> impl IntoView {                                                                // 参数/表达式列表结束
    let dot_color = ["#ff4d4f", "#44d62c", "#44d62c", "#3a9fe0", "#f5a623"][dot_index.min(4)];  // 声明 dot_color（dot颜色）：["#ff4d4f", "#44d62c", "#44d62c", "#3a9fe0", "#f5a623...

    // Update only the local signal; the parent's `on_push` builds the full         // 更新 仅 本地 signal parent的 `on_push` 构造 完整
    // payload (mirroring Y to X on stages that have XY split disabled) and         // 负载 (mirroring Y 到 X 在 档位 该 具有 XY split 禁用) 并
    // writes it to the device.                                                     // 写入 它 到 设备
    let make_commit = move |is_y: bool| -> Callback<u32> {                          // 声明 make_commit（makecommit）：move |is_y: bool| -> Callback<u32> {
        let set_stages = set_stages;                                                // 声明 set_stages（设置stages）：设置stages
        let set_stages_y = set_stages_y;                                            // 声明 set_stages_y（设置stagesY 轴）：设置stagesY 轴
        let set_xy_y_saved = set_xy_y_saved;                                        // 声明 set_xy_y_saved（设置xyY 轴saved）：设置xyY 轴saved
        let on_push = on_push;                                                      // 声明 on_push（onpush）：onpush
        Callback::new(move |value: u32| {                                           // 调用 Callback::new（Callback::new）
            if is_y {                                                               // 若 is_y 成立
                set_stages_y.update(|v| {                                           // 触发响应式信号更新
                    if index < v.len() {                                            // 若 index < v.len() 成立
                        v[index] = value;                                           // 语句：v[index] = value;
                    }                                                               // 当前代码块结束
                });                                                                 // 当前代码块结束
                set_xy_y_saved.update(|v| {                                         // 触发响应式信号更新
                    while v.len() <= saved_index {                                  // 当 v.len() <= saved_index 时循环
                        v.push(0);                                                  // v 追加 0 到末尾
                    }                                                               // 当前代码块结束
                    v[saved_index] = value;                                         // 语句：v[saved_index] = value;
                });                                                                 // 当前代码块结束
            } else {                                                                // 否则执行备选分支
                set_stages.update(|v| {                                             // 触发响应式信号更新
                    if index < v.len() {                                            // 若 index < v.len() 成立
                        v[index] = value;                                           // 语句：v[index] = value;
                    }                                                               // 当前代码块结束
                });                                                                 // 当前代码块结束
            }                                                                       // 当前代码块结束
            on_push.call(());                                                       // 调用 on_push.call 处理结果
        })                                                                          // 当前代码块结束
    };                                                                              // 当前代码块结束
    let commit_x = make_commit(false);                                              // 声明 commit_x（commitX 轴）：调用 make_commit（makecommit）
    let commit_y = make_commit(true);                                               // 声明 commit_y（commitY 轴）：调用 make_commit（makecommit）
    let toggle_xy = on_toggle_xy;                                                   // 声明 toggle_xy（togglexy）：ontogglexy
    let push = on_push;                                                             // 声明 push（push）：onpush

    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <div class="dpi-row" class:active=move || active.get()>                     // div 元素标签开始
            <button                                                                 // 语句：<button
                class="dpi-badge"                                                   // 将 "dpi-badge" 赋给 class
                class:active=move || active.get()                                   // 调用 class:active=move || active.get（获取）
                on:click=move |_| {                                                 // 语句：on:click=move |_| {
                    if !enabled.get() || single_device {                            // 若 !enabled.get() || single_device 成立
                        return;                                                     // 提前结束当前函数，无返回值
                    }                                                               // 当前代码块结束
                    if index == 0 && !allow_stage_zero {                            // 若 index == 0 && !allow_stage_zero 成立
                        show_toast(                                                 // 调用 show_toast（showtoast）
                            set_toast,                                              // 语句：set_toast,
                            "固件不允许第 1 档作为活动档，已保留当前档".into(),                        // 字符串字面量条目
                            true,                                                   // 布尔真
                        );                                                          // 参数/表达式列表结束
                        return;                                                     // 提前结束当前函数，无返回值
                    }                                                               // 当前代码块结束
                    set_active.set(index);                                          // 调用 set_active.set 处理结果
                    push.call(());                                                  // 调用 push.call 处理结果
                }                                                                   // 当前代码块结束
            >                                                                       // 语句：>
                <span class="badge-dot" attr:style=format!("background:{dot_color}")></span>  // span 元素标签开始
                {index + 1}                                                         // 语句：{index + 1}
            </button>                                                               // 结束 button 元素标签
            <div class="dpi-axes" class:xy=xy_enabled>                              // div 元素标签开始
                <div class="dpi-axis-head">                                         // div 元素标签开始
                    <span class="dpi-axis-hint">                                    // span 元素标签开始
                        {move || if xy_enabled { "X / Y 独立" } else { "单轴" }}        // 语句：{move || if xy_enabled { "X / Y 独立" } else { "单轴" }}
                    </span>                                                         // 结束 span 元素标签
                    <button                                                         // 语句：<button
                        class="xy-toggle"                                           // 将 "xy-toggle" 赋给 class
                        class:on=xy_enabled                                         // 语句：class:on=xy_enabled
                        disabled=move || !enabled.get()                             // 将 安全读取 下标 赋给 disabled
                        title=move || if xy_enabled { "关闭该档 X/Y 独立" } else { "为该档启用 X/Y 独立" }  // 将 move || if xy_enabled { "关闭该档 X/Y 独立" } else { "为该档启用... 赋给 title
                        on:click=move |_| toggle_xy.call(index)                     // 调用 on:click=move |_| toggle_xy.call（call）
                    >"X/Y"</button>                                                 // 语句：>"X/Y"</button>
                </div>                                                              // 结束 div 元素标签
                <DpiAxis                                                            // 语句：<DpiAxis
                    label=if xy_enabled { "X" } else { "" }                         // 将 if xy_enabled { "X" } else { "" } 赋给 label
                    value=dpi                                                       // 将 DPI 灵敏度 赋给 value
                    enabled=enabled.get()                                           // 将 安全读取 下标 赋给 enabled
                    dot_color=Some(dot_color.to_string())                           // 将 调用 Some（Some） 赋给 dot_color
                    on_commit=commit_x                                              // 将 commitX 轴 赋给 on_commit
                    on_edit_change=on_edit_change                                   // 将 oneditchange 赋给 on_edit_change
                />                                                                  // 语句：/>
                {move || if xy_enabled {                                            // 语句：{move || if xy_enabled {
                    view! {                                                         // Leptos 视图宏：声明响应式 DOM 结构
                        <DpiAxis                                                    // 语句：<DpiAxis
                            label="Y"                                               // 将 "Y" 赋给 label
                            value=dpi_y                                             // 将 DPI 灵敏度Y 轴 赋给 value
                            enabled=enabled.get()                                   // 将 安全读取 下标 赋给 enabled
                            dot_color=Some("#3a9fe0".to_string())                   // 将 调用 Some（Some） 赋给 dot_color
                            on_commit=commit_y                                      // 将 commitY 轴 赋给 on_commit
                            on_edit_change=on_edit_change                           // 将 oneditchange 赋给 on_edit_change
                        />                                                          // 语句：/>
                    }.into_view()                                                   // 当前代码块结束
                } else {                                                            // 否则执行备选分支
                    view! {}.into_view()                                            // Leptos 视图宏：声明响应式 DOM 结构
                }}                                                                  // 当前代码块结束
            </div>                                                                  // 结束 div 元素标签
        </div>                                                                      // 结束 div 元素标签
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

#[component]                                                                        // 编译器或框架属性
fn DpiPanel(                                                                        // 私有函数 DpiPanel：DpiPanel
    status: ReadSignal<Option<DeviceStatus>>,                                       // 语句：status: ReadSignal<Option<DeviceStatus>>,
    set_toast: WriteSignal<Toast>,                                                  // 语句：set_toast: WriteSignal<Toast>,
    reload: WriteSignal<u32>,                                                       // 语句：reload: WriteSignal<u32>,
    levels_on: ReadSignal<bool>,                                                    // 语句：levels_on: ReadSignal<bool>,
    set_levels_on: WriteSignal<bool>,                                               // 语句：set_levels_on: WriteSignal<bool>,
) -> impl IntoView {                                                                // 参数/表达式列表结束
    let (stages, set_stages) = create_signal(Vec::<u32>::new());                    // 创建 Leptos 响应式信号 stages 与写句柄 set_stages，初值 Vec::<u32>::new()
    let (stages_y, set_stages_y) = create_signal(Vec::<u32>::new());                // 创建 Leptos 响应式信号 stages_y 与写句柄 set_stages_y，初值 Vec::<u32>::new()
    let (active, set_active) = create_signal(0usize);                               // 创建 Leptos 响应式信号 active 与写句柄 set_active，初值 0usize
    // Per-stage X/Y independence: one flag per DPI stage (not global).             // 按档位 X/Y independence 一个 flag per DPI 档位 (不 global).
    let (xy_flags, set_xy_flags) = create_signal(Vec::<bool>::new());               // 创建 Leptos 响应式信号 xy_flags 与写句柄 set_xy_flags，初值 Vec::<bool>::new()
    // Remembered independent Y per stage (0 = none), so turning a stage's X/Y      // Remembered 独立 Y per 档位 (0 = none), 因此 切换 档位的 X/Y
    // switch OFF then back ON restores Y instead of the mirrored X value.          // 开关 OFF 再 回 在 恢复 Y 改为 的 mirrored X 值
    let (xy_y_saved, set_xy_y_saved) = create_signal(Vec::<u32>::new());            // 创建 Leptos 响应式信号 xy_y_saved 与写句柄 set_xy_y_saved，初值 Vec::<u32>::new()
    // Keep the 5-stage table while the user is in single-stage mode.               // 保持 5-档位 表 同时 user 是 在 单档 模式
    let (saved_stages, set_saved_stages) = create_signal(Vec::<u32>::new());        // 创建 Leptos 响应式信号 saved_stages 与写句柄 set_saved_stages，初值 Vec::<u32>::new()
    let (saved_stages_y, set_saved_stages_y) = create_signal(Vec::<u32>::new());    // 创建 Leptos 响应式信号 saved_stages_y 与写句柄 set_saved_stages_y，初值 Vec::<u32>::new()
    let (saved_xy_flags, set_saved_xy_flags) = create_signal(Vec::<bool>::new());   // 创建 Leptos 响应式信号 saved_xy_flags 与写句柄 set_saved_xy_flags，初值 Vec::<bool>::new()
    let (saved_active, set_saved_active) = create_signal(0usize);                   // 创建 Leptos 响应式信号 saved_active 与写句柄 set_saved_active，初值 0usize
    // Track the last hardware snapshot we applied and the last local write, so     // Track 最后 硬件 快照 we applied 并 最后 本地 写入 因此
    // external DPI changes (Synapse, physical DPI button) refresh the UI while     // 外部 DPI 变更 (雷云 物理 DPI 按钮) 刷新 UI 同时
    // our own write-through readback never clobbers an in-progress edit.           // our own write-through readback 从不 clobbers in-progress edit.
    let last_sig: Rc<RefCell<Option<(Vec<u32>, Vec<u32>, usize)>>> = Rc::new(RefCell::new(None));  // 声明 last_sig（Rc<RefCell<Option<(Vec<u32>, Vec<u32>, usize)>>>）：调用 Rc::new（Rc::new）
    let last_write = Rc::new(Cell::new(0f64));                                      // 声明 last_write（last写入）：调用 Rc::new（Rc::new）
    let mark_write = {                                                              // 声明 mark_write（mark写入）：{
        let last_write = last_write.clone();                                        // 声明 last_write（last写入）：创建副本
        move || last_write.set(js_sys::Date::now())                                 // 调用 move || last_write.set（设置）
    };                                                                              // 当前代码块结束
    let last_sig_for_reload = last_sig.clone();                                     // 声明 last_sig_for_reload（lastsigforreload）：创建副本
    let last_write_for_reload = last_write.clone();                                 // 声明 last_write_for_reload（last写入forreload）：创建副本

    // While a DPI text box is being edited, freeze hardware snapshot sync so       // 同时 DPI text box 是 being edited freeze 硬件 快照 同步 因此
    // an external stage change (Synapse / physical DPI key) cannot tear down       // 外部 档位 change (雷云 / 物理 DPI 键) 不能 tear 向下
    // the input and discard the draft before blur/Enter commits it.                // input 并 discard 草稿 之前 blur/Enter commits 它
    let (dpi_editing, set_dpi_editing) = create_signal(false);                      // 创建 Leptos 响应式信号 dpi_editing 与写句柄 set_dpi_editing，初值 false
    let on_edit_change = {                                                          // 声明 on_edit_change（oneditchange）：{
        let last_write_for_edit = last_write.clone();                               // 声明 last_write_for_edit（last写入foredit）：创建副本
        Callback::new(move |editing: bool| {                                        // 调用 Callback::new（Callback::new）
            if !editing {                                                           // 若 !editing 成立
                // Protect the value being committed from an immediate status       // Protect 值 being 已提交 从 immediate 状态码
                // snapshot restore before toggling editing back off.               // 快照 恢复 之前 toggling editing 回 off.
                last_write_for_edit.set(js_sys::Date::now());                       // 调用 last_write_for_edit.set 处理结果
            }                                                                       // 当前代码块结束
            set_dpi_editing.set(editing);                                           // 调用 set_dpi_editing.set 处理结果
        })                                                                          // 当前代码块结束
    };                                                                              // 当前代码块结束

    create_effect(move |_| {                                                        // 调用 create_effect（createeffect）
        if let Some(s) = status.get() {                                             // 若 status.get() 为 Some，取出 s
            if s.dpi_stages.is_empty() {                                            // 若 s.dpi_stages.is_empty() 成立
                return;                                                             // 提前结束当前函数，无返回值
            }                                                                       // 当前代码块结束
            let sig = (                                                             // 声明 sig（sig）：调用 （）
                s.dpi_stages.clone(),                                               // 调用 s.dpi_stages.clone（clone）
                s.dpi_y_stages.clone(),                                             // 调用 s.dpi_y_stages.clone（clone）
                s.active_dpi_stage,                                                 // 语句：s.active_dpi_stage,
            );                                                                      // 参数/表达式列表结束
            if dpi_editing.get() {                                                  // 若 dpi_editing.get() 成立
                *last_sig.borrow_mut() = Some(sig);                                 // 调用 *last_sig.borrow_mut（borrowmut）
                return;                                                             // 提前结束当前函数，无返回值
            }                                                                       // 当前代码块结束
            if last_write.get() > 0.0 && js_sys::Date::now() - last_write.get() < 1500.0 {  // 若 last_write.get() > 0.0 && js_sys::Date::now() - last_w 成立
                // Only track external active-stage changes while editing; a        // 仅 track 外部 active-stage 变更 同时 editing
                // local write or switch toggle must not be overwritten by a        // 本地 写入 或 开关 切换 必须 不 为 overwritten 通过
                // stale status snapshot arriving during the protection window.     // 过期 状态码 快照 arriving during protection 窗口
                if dpi_editing.get() {                                              // 若 dpi_editing.get() 成立
                    let len = stages.get().len().max(1);                            // 声明 len（长度）：取较大值
                    set_active.set(s.active_dpi_stage.min(len - 1));                // 调用 set_active.set 处理结果
                }                                                                   // 当前代码块结束
                return;                                                             // 提前结束当前函数，无返回值
            }                                                                       // 当前代码块结束
            if last_sig.borrow().as_ref() == Some(&sig) {                           // 若 last_sig.borrow().as_ref() == Some(&sig) 成立
                return;                                                             // 提前结束当前函数，无返回值
            }                                                                       // 当前代码块结束
            *last_sig.borrow_mut() = Some(sig);                                     // 调用 *last_sig.borrow_mut（borrowmut）

            // The server-persisted `levels_on` switch is authoritative. Synapse    // server-persisted `levels_on` 开关 是 权威 雷云
            // can normalize count=1 into a 5-stage table; the OFF preference       // 可以 归一化 数量=1 到 5-档位 表 OFF 用户偏好
            // keeps the UI on a single stage until the user explicitly turns ON.   // 保持 UI 在 单个 档位 until user explicitly turns 在
            let single = !s.simulated && s.dpi_stages.len() == 1;                   // 声明 single（single）：调用 len（长度）
            let treat_single = single || !levels_on.get();                          // 声明 treat_single（treatsingle）：安全读取 下标
            let mut list = s.dpi_stages.clone();                                    // 声明可变变量 list（列表）：创建副本
            while list.len() < 5 {                                                  // 当 list.len() < 5 时循环
                list.push(*list.last().unwrap_or(&400));                            // list 追加 *list.last().unwrap_or 到末尾
            }                                                                       // 当前代码块结束
            let mut ylist = if s.dpi_y_stages.is_empty() {                          // 声明可变变量 ylist（ylist）：调用 is_empty（isempty）
                list.clone()                                                        // list 创建副本
            } else {                                                                // 否则执行备选分支
                let mut v = s.dpi_y_stages.clone();                                 // 声明可变变量 v（v）：创建副本
                while v.len() < list.len() {                                        // 当 v.len() < list.len() 时循环
                    v.push(*v.last().unwrap_or(&400));                              // v 追加 *v.last().unwrap_or(&4 到末尾
                }                                                                   // 当前代码块结束
                v                                                                   // 语句：v
            };                                                                      // 当前代码块结束
            // A stage starts out XY-split only if the device reports a             // 档位 starts out XY-split 仅 if 设备 上报
            // different Y value than X for it.                                     // 不同 Y 值 than X 为 它
            let flags: Vec<bool> = (0..list.len())                                  // 声明 flags（Vec<bool>）：调用 （）
                .map(|i| ylist.get(i).copied().unwrap_or(list[i]) != list[i])       // map：逐项映射转换
                .collect();                                                         // collect：收集为集合
            if xy_y_saved.get().is_empty() {                                        // 若 xy_y_saved.get().is_empty() 成立
                if let Some(v) = s.saved_dpi_stages.as_ref().filter(|v| !v.xy_y_saved.is_empty()) {  // 若 s.saved_dpi_stages.as_ref().filter(|v| !v.xy 为 Some，取出 v
                    set_xy_y_saved.set(v.xy_y_saved.clone());                       // 调用 set_xy_y_saved.set 处理结果
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
            if treat_single {                                                       // 若 treat_single 成立
                // count=1, or Synapse normalized it to a 5-stage table while       // 数量=1 或 雷云 归一化 它 到 5-档位 表 同时
                // the user's OFF preference is active: keep the currently          // user的 OFF 用户偏好 是 活动 保持 当前
                // effective stage, not blindly the first stage.                    // 生效 档位 不 blindly 首个 档位
                let idx = s.active_dpi_stage.min(list.len() - 1);                   // 声明 idx（索引）：调用 min（最小值）
                let x = list[idx];                                                  // 声明 x（X 轴）：list[idx]
                let y = ylist[idx];                                                 // 声明 y（Y 轴）：ylist[idx]
                // The server-persisted multi-stage table is authoritative:         // server-persisted multi-stage 表 是 权威
                // Synapse normalization never erases its per-stage X/Y values.     // 雷云 normalization 从不 erases 其 按档位 X/Y 取值
                if let Some(v) = s.saved_dpi_stages.as_ref().filter(|v| v.stages_x.len() >= 2) {  // 若 s.saved_dpi_stages.as_ref().filter(|v| v.sta 为 Some，取出 v
                    let mut sy = v.stages_y.clone();                                // 声明可变变量 sy（sy）：创建副本
                    while sy.len() < v.stages_x.len() {                             // 当 sy.len() < v.stages_x.len() 时循环
                        sy.push(*sy.last().unwrap_or(&400));                        // sy 追加 *sy.last().unwrap_or(& 到末尾
                    }                                                               // 当前代码块结束
                    if saved_stages.get() != v.stages_x || saved_stages_y.get() != sy {  // 若 saved_stages.get() != v.stages_x || saved_stages_y.get 成立
                        set_saved_stages.set(v.stages_x.clone());                   // 调用 set_saved_stages.set 处理结果
                        set_saved_stages_y.set(sy);                                 // 调用 set_saved_stages_y.set 处理结果
                        set_saved_active.set(v.active.min(v.stages_x.len() - 1));   // 调用 set_saved_active.set 处理结果
                    }                                                               // 当前代码块结束
                } else if saved_stages.get().len() < 2 || list.iter().any(|&v| v != list[0]) {  // 否则若 saved_stages.get().len() < 2 || list.iter().any(|&v| 成立
                    set_saved_stages.set(list.clone());                             // 调用 set_saved_stages.set 处理结果
                    set_saved_stages_y.set(ylist.clone());                          // 调用 set_saved_stages_y.set 处理结果
                    set_saved_active.set(idx);                                      // 调用 set_saved_active.set 处理结果
                }                                                                   // 当前代码块结束
                // A single-stage hardware report only has one X/Y pair; pad the    // 单档 硬件 报文 仅 具有 一个 X/Y 键值对 留白
                // 5-stage snapshot to 5 identical values above, so remember the    // 5-档位 快照 到 5 完全一致 取值 above 因此 remember
                // independent Y only for the active stage (never all stages).      // 独立 Y 仅 为 活动 档位 (从不 全部 档位).
                let slot = saved_active.get();                                      // 声明 slot（slot）：安全读取 下标
                if y != x || xy_flags.get().first().copied().unwrap_or(false) {     // 若 y != x || xy_flags.get().first().copied().unwrap_or(fa 成立
                    set_xy_y_saved.update(|v| {                                     // 触发响应式信号更新
                        while v.len() <= slot {                                     // 当 v.len() <= slot 时循环
                            v.push(0);                                              // v 追加 0 到末尾
                        }                                                           // 当前代码块结束
                        v[slot] = y;                                                // 语句：v[slot] = y;
                    });                                                             // 当前代码块结束
                }                                                                   // 当前代码块结束
                // levels_on is owned by App pref + toggle_levels only. Never       // levels_on 是 owned 通过 App pref + toggle_levels 仅 从不
                // flip it here from a status snapshot, or a poll arriving          // flip 它 here 从 状态码 快照 或 poll arriving
                // between the click and the HID write cancels the toggle.          // between 点击 并 HID 写入 cancels 切换
                set_stages.set(vec![x]);                                            // 调用 set_stages.set 处理结果
                set_stages_y.set(vec![y]);                                          // 调用 set_stages_y.set 处理结果
                set_xy_flags.set(vec![flags[idx]]);                                 // 调用 set_xy_flags.set 处理结果
                set_active.set(0);                                                  // 调用 set_active.set 处理结果
            } else {                                                                // 否则执行备选分支
                set_xy_y_saved.update(|v| {                                         // 触发响应式信号更新
                    while v.len() < flags.len() {                                   // 当 v.len() < flags.len() 时循环
                        v.push(0);                                                  // v 追加 0 到末尾
                    }                                                               // 当前代码块结束
                    for i in 0..flags.len() {                                       // 遍历 0..flags.len()，逐项记为 i
                        if flags[i] && ylist[i] != list[i] {                        // 若 flags[i] && ylist[i] != list[i] 成立
                            v[i] = ylist[i];                                        // 语句：v[i] = ylist[i];
                        }                                                           // 当前代码块结束
                    }                                                               // 当前代码块结束
                });                                                                 // 当前代码块结束
                let idx = s.active_dpi_stage.min(list.len() - 1);                   // 声明 idx（索引）：调用 min（最小值）
                set_stages.set(list.clone());                                       // 调用 set_stages.set 处理结果
                set_stages_y.set(ylist.clone());                                    // 调用 set_stages_y.set 处理结果
                set_saved_xy_flags.set(flags.clone());                              // 调用 set_saved_xy_flags.set 处理结果
                set_xy_flags.set(flags);                                            // 调用 set_xy_flags.set 处理结果
                set_saved_stages.set(list);                                         // 调用 set_saved_stages.set 处理结果
                set_saved_stages_y.set(ylist);                                      // 调用 set_saved_stages_y.set 处理结果
                set_saved_active.set(idx);                                          // 调用 set_saved_active.set 处理结果
                set_active.set(idx);                                                // 调用 set_active.set 处理结果
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    });                                                                             // 当前代码块结束

    // Single source of truth for writing the current UI state to the device.       // 单个 source 的 truth 为 写入 当前 UI 状态 到 设备
    // `levels_enabled` is carried in the same POST as the DPI table so the         // `levels_enabled` 是 carried 在 相同 POST 作为 DPI 表 因此
    // server commits the switch and hardware atomically under its write lock.      // 服务端 commits 开关 并 硬件 atomically 在…下 其 写入 锁
    let write_dpi = {                                                               // 声明 write_dpi（写入DPI 灵敏度）：{
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload;                                                        // 声明 reload（reload）：reload
        let mark_write = mark_write.clone();                                        // 声明 mark_write（mark写入）：创建副本
        move |levels_enabled: Option<bool>| {                                       // 语句：move |levels_enabled: Option<bool>| {
            let (x, y, idx) = dpi_payload(                                          // 调用 let（let）
                &stages.get(),                                                      // 调用 &stages.get（获取）
                &stages_y.get(),                                                    // 调用 &stages_y.get（获取）
                &xy_flags.get(),                                                    // 调用 &xy_flags.get（获取）
                !levels_on.get(),                                                   // 调用 !levels_on.get（获取）
                active.get(),                                                       // active 安全读取 下标
            );                                                                      // 参数/表达式列表结束
            mark_write();                                                           // 调用 mark_write（mark写入）
            write_dpi_request(x, y, idx, levels_enabled, xy_y_saved.get(), set_toast, reload);  // 调用 write_dpi_request（写入DPI 灵敏度请求）
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束
    let push = {                                                                    // 声明 push（push）：{
        let write_dpi = write_dpi.clone();                                          // 声明 write_dpi（写入DPI 灵敏度）：创建副本
        Callback::new(move |_| write_dpi(None))                                     // 调用 Callback::new（Callback::new）
    };                                                                              // 当前代码块结束

    // Toggle X/Y independence for ONE stage. Turning it off mirrors Y to X in      // 切换 X/Y independence 为 一个 档位 切换 它 off mirrors Y 到 X 在
    // hardware but remembers the independent Y; turning it back on restores        // 硬件 but remembers 独立 Y 切换 它 回 在 恢复
    // that Y instead of the mirrored X value.                                      // 该 Y 改为 的 mirrored X 值
    let toggle_xy = {                                                               // 声明 toggle_xy（togglexy）：{
        let set_stages_y = set_stages_y;                                            // 声明 set_stages_y（设置stagesY 轴）：设置stagesY 轴
        let write_dpi = write_dpi.clone();                                          // 声明 write_dpi（写入DPI 灵敏度）：创建副本
        let mark_write = mark_write.clone();                                        // 声明 mark_write（mark写入）：创建副本
        Callback::new(move |index: usize| {                                         // 调用 Callback::new（Callback::new）
            let mut flags = xy_flags.get();                                         // 声明可变变量 flags（flags）：安全读取 下标
            while flags.len() < stages.get().len() {                                // 当 flags.len() < stages.get().len() 时循环
                flags.push(false);                                                  // flags 追加 false 到末尾
            }                                                                       // 当前代码块结束
            if index >= flags.len() {                                               // 若 index >= flags.len() 成立
                return;                                                             // 提前结束当前函数，无返回值
            }                                                                       // 当前代码块结束
            let turning_on = !flags[index];                                         // 声明 turning_on（turningon）：!flags[index]
            let x = stages.get().get(index).copied().unwrap_or(400);                // 声明 x（X 轴）：失败时退回 400
            let cur_y = stages_y.get().get(index).copied().unwrap_or(x);            // 声明 cur_y（curY 轴）：失败时退回 x
            // In single-stage mode the visible row is index 0 but maps to the      // 在 单档 模式 可见 行 是 索引 0 but maps 到
            // active stage in the remembered 5-stage table.                        // 活动 档位 在 remembered 5-档位 表
            let slot = if !levels_on.get() {                                        // 声明 slot（slot）：调用 get（获取）
                saved_active.get()                                                  // saved_active 安全读取 下标
            } else {                                                                // 否则执行备选分支
                index                                                               // 语句：index
            };                                                                      // 当前代码块结束
            flags[index] = turning_on;                                              // 语句：flags[index] = turning_on;
            if turning_on {                                                         // 若 turning_on 成立
                let saved_y = xy_y_saved.get().get(slot).copied().unwrap_or(0);     // 声明 saved_y（savedY 轴）：失败时退回 0
                let restored_y = if saved_y != 0 { saved_y } else { cur_y };        // 声明 restored_y（restoredY 轴）：if saved_y != 0 { saved_y } else { cur_y }
                set_stages_y.update(|v| {                                           // 触发响应式信号更新
                    if index < v.len() {                                            // 若 index < v.len() 成立
                        v[index] = restored_y;                                      // 语句：v[index] = restored_y;
                    }                                                               // 当前代码块结束
                });                                                                 // 当前代码块结束
            } else {                                                                // 否则执行备选分支
                if cur_y != x {                                                     // 若 cur_y != x 成立
                    set_xy_y_saved.update(|v| {                                     // 触发响应式信号更新
                        while v.len() <= slot {                                     // 当 v.len() <= slot 时循环
                            v.push(0);                                              // v 追加 0 到末尾
                        }                                                           // 当前代码块结束
                        v[slot] = cur_y;                                            // 语句：v[slot] = cur_y;
                    });                                                             // 当前代码块结束
                } else {                                                            // 否则执行备选分支
                    set_xy_y_saved.update(|v| {                                     // 触发响应式信号更新
                        if slot < v.len() {                                         // 若 slot < v.len() 成立
                            v[slot] = 0;                                            // 语句：v[slot] = 0;
                        }                                                           // 当前代码块结束
                    });                                                             // 当前代码块结束
                }                                                                   // 当前代码块结束
                set_stages_y.update(|v| {                                           // 触发响应式信号更新
                    if index < v.len() {                                            // 若 index < v.len() 成立
                        v[index] = x;                                               // 语句：v[index] = x;
                    }                                                               // 当前代码块结束
                });                                                                 // 当前代码块结束
            }                                                                       // 当前代码块结束
            // Freeze status sync while committing the toggle so a stale poll       // Freeze 状态码 同步 同时 committing 切换 因此 过期 poll
            // cannot rebuild the Y value from the pre-toggle hardware snapshot.    // 不能 rebuild Y 值 从 pre-toggle 硬件 快照
            mark_write();                                                           // 调用 mark_write（mark写入）
            set_xy_flags.set(flags);                                                // 调用 set_xy_flags.set 处理结果
            write_dpi(None);                                                        // 调用 write_dpi（写入DPI 灵敏度）
        })                                                                          // 当前代码块结束
    };                                                                              // 当前代码块结束

    let last_sig_for_toggle = last_sig_for_reload.clone();                          // 声明 last_sig_for_toggle（lastsigfortoggle）：创建副本
    let last_write_for_toggle = last_write_for_reload.clone();                      // 声明 last_write_for_toggle（last写入fortoggle）：创建副本

    let last_toggle = Rc::new(Cell::new(0f64));                                     // 声明 last_toggle（lasttoggle）：调用 Rc::new（Rc::new）
    let toggle_levels = {                                                           // 声明 toggle_levels（togglelevels）：{
        let reload = reload;                                                        // 声明 reload（reload）：reload
        let write_dpi = write_dpi.clone();                                          // 声明 write_dpi（写入DPI 灵敏度）：创建副本
        let mark_write = mark_write.clone();                                        // 声明 mark_write（mark写入）：创建副本
        let status = status;                                                        // 声明 status（状态）：状态
        let last_toggle = last_toggle.clone();                                      // 声明 last_toggle（lasttoggle）：创建副本
        move || {                                                                   // 语句：move || {
            // Ignore touch/mouse bounce that would immediately undo the toggle.    // 忽略 touch/鼠标 bounce 该 将 immediately undo 切换
            let now = js_sys::Date::now();                                          // 声明 now（now）：调用 js_sys::Date::now（jssys::Date::now）
            if now - last_toggle.get() < 350.0 {                                    // 若 now - last_toggle.get() < 350.0 成立
                return;                                                             // 提前结束当前函数，无返回值
            }                                                                       // 当前代码块结束
            last_toggle.set(now);                                                   // 调用 last_toggle.set 处理结果
            // Freeze status-driven sync while rewriting the DPI table: a poll      // Freeze status-driven 同步 同时 rewriting DPI 表 poll
            // from before the switch (single-stage) must not rebuild the           // 从 之前 开关 (单档) 必须 不 rebuild
            // 5-stage table from the stale hardware snapshot mid-toggle.           // 5-档位 表 从 过期 硬件 快照 mid-toggle.
            mark_write();                                                           // 调用 mark_write（mark写入）
            *last_sig_for_toggle.borrow_mut() = status                              // 调用 *last_sig_for_toggle.borrow_mut（borrowmut）
                .get()                                                              // get：安全读取 下标
                .map(|s| (s.dpi_stages.clone(), s.dpi_y_stages.clone(), s.active_dpi_stage));  // map：逐项映射转换
            let serial = status                                                     // 声明 serial（序列号）：状态
                .get()                                                              // get：安全读取 下标
                .and_then(|s| s.serial)                                             // 链式调用 and_then
                .unwrap_or_default();                                               // unwrap_or_default：失败时取类型默认值
            let next_on = !levels_on.get();                                         // 声明 next_on（nexton）：安全读取 下标
            save_dpi_levels_pref(&serial, next_on);                                 // 调用 save_dpi_levels_pref（保存DPI 灵敏度levelspref）
            if levels_on.get() {                                                    // 若 levels_on.get() 成立
                // Turning levels OFF: keep only the currently effective stage,     // 切换 等级 OFF 保持 仅 当前 生效 档位
                // and snapshot the full multi-stage X/Y table + XY flags.          // 并 快照 完整 multi-stage X/Y 表 + XY 标志位
                let list = stages.get();                                            // 声明 list（列表）：安全读取 下标
                let ylist = stages_y.get();                                         // 声明 ylist（ylist）：安全读取 下标
                let idx = active.get().min(list.len().saturating_sub(1));           // 声明 idx（索引）：调用 get（获取）
                let current = list.get(idx).copied().unwrap_or(400);                // 声明 current（current）：失败时退回 400
                let current_y = ylist.get(idx).copied().unwrap_or(current);         // 声明 current_y（currentY 轴）：失败时退回 current
                let prev_x = saved_stages.get();                                    // 声明 prev_x（prevX 轴）：安全读取 下标
                let prev_y = saved_stages_y.get();                                  // 声明 prev_y（prevY 轴）：安全读取 下标
                let prev_flags = xy_flags.get();                                    // 声明 prev_flags（prevflags）：安全读取 下标
                let mut full_flags = prev_flags.clone();                            // 声明可变变量 full_flags（fullflags）：创建副本
                while full_flags.len() < prev_x.len() {                             // 当 full_flags.len() < prev_x.len() 时循环
                    full_flags.push(false);                                         // full_flags 追加 false 到末尾
                }                                                                   // 当前代码块结束
                set_saved_stages.set(prev_x);                                       // 调用 set_saved_stages.set 处理结果
                set_saved_stages_y.set(prev_y);                                     // 调用 set_saved_stages_y.set 处理结果
                set_saved_xy_flags.set(full_flags);                                 // 调用 set_saved_xy_flags.set 处理结果
                set_saved_active.set(idx);                                          // 调用 set_saved_active.set 处理结果
                set_stages.set(vec![current]);                                      // 调用 set_stages.set 处理结果
                set_stages_y.set(vec![current_y]);                                  // 调用 set_stages_y.set 处理结果
                set_xy_flags.set(vec![prev_flags.get(idx).copied().unwrap_or(false)]);  // 调用 set_xy_flags.set 处理结果
                set_active.set(0);                                                  // 调用 set_active.set 处理结果
                set_levels_on.set(false);                                           // 调用 set_levels_on.set 处理结果
                write_dpi(Some(false));                                             // 调用 write_dpi（写入DPI 灵敏度）
            } else {                                                                // 否则执行备选分支
                // Turning levels ON: prefer the live hardware's distinct 5-stage   // 切换 等级 在 优先 实时 硬件的 distinct 5-档位
                // table (e.g. set by Synapse), restoring per-stage X/Y values and  // 表 (e.g. 设置 通过 雷云), restoring 按档位 X/Y 取值 并
                // XY-split flags from the saved snapshot when single-stage mode    // XY-split 标志位 从 已保存 快照 当…时 单档 模式
                // normalized them away.                                            // 归一化 them away.
                let live = status.get().filter(|s| {                                // 声明 live（live）：调用 get（获取）
                    s.dpi_stages.len() >= 2 && s.dpi_stages.iter().any(|&v| v != s.dpi_stages[0])  // 调用 s.dpi_stages.len（长度）
                });                                                                 // 当前代码块结束
                let (saved, saved_y, saved_flags, idx) = match live {               // 调用 let（let）
                    Some(s) => {                                                    // 构造 Some 值
                        let mut xs = s.dpi_stages.clone();                          // 声明可变变量 xs（xs）：创建副本
                        let mut ys = if s.dpi_y_stages.len() == xs.len() {          // 声明可变变量 ys（ys）：调用 len（长度）
                            s.dpi_y_stages.clone()                                  // 调用 s.dpi_y_stages.clone（clone）
                        } else {                                                    // 否则执行备选分支
                            xs.clone()                                              // xs 创建副本
                        };                                                          // 当前代码块结束
                        while xs.len() < 5 {                                        // 当 xs.len() < 5 时循环
                            xs.push(*xs.last().unwrap_or(&400));                    // xs 追加 *xs.last().unwrap_or(& 到末尾
                            ys.push(*ys.last().unwrap_or(&400));                    // ys 追加 *ys.last().unwrap_or(& 到末尾
                        }                                                           // 当前代码块结束
                        let prev_x = saved_stages.get();                            // 声明 prev_x（prevX 轴）：安全读取 下标
                        let prev_y = saved_stages_y.get();                          // 声明 prev_y（prevY 轴）：安全读取 下标
                        let prev_flags = saved_xy_flags.get();                      // 声明 prev_flags（prevflags）：安全读取 下标
                        let prev_xy_y = xy_y_saved.get();                           // 声明 prev_xy_y（prevxyY 轴）：安全读取 下标
                        for i in 0..xs.len() {                                      // 遍历 0..xs.len()，逐项记为 i
                            if prev_flags.get(i).copied().unwrap_or(false)          // 若 prev_flags.get(i).copied().unwrap_or(false) 成立
                                && prev_x.get(i) == xs.get(i)                       // 调用 && prev_x.get（获取）
                                && ys.get(i) == xs.get(i)                           // 调用 && ys.get（获取）
                            {                                                       // 语句：{
                                let py = prev_xy_y                                  // 声明 py（py）：prevxyY 轴
                                    .get(i)                                         // get：安全读取 i
                                    .copied()                                       // 链式调用 copied
                                    .filter(|&v| v != 0)                            // filter：按条件过滤
                                    .or_else(|| prev_y.get(i).copied());            // 链式调用 or_else
                                if let Some(py) = py {                              // 若 py 为 Some，取出 py
                                    ys[i] = py;                                     // 语句：ys[i] = py;
                                }                                                   // 当前代码块结束
                            }                                                       // 当前代码块结束
                        }                                                           // 当前代码块结束
                        let flags: Vec<bool> = (0..xs.len())                        // 声明 flags（Vec<bool>）：调用 （）
                            .map(|i| ys.get(i).copied().unwrap_or(xs[i]) != xs[i])  // map：逐项映射转换
                            .collect();                                             // collect：收集为集合
                        let idx = s.active_dpi_stage.min(xs.len() - 1);             // 声明 idx（索引）：调用 min（最小值）
                        (xs, ys, flags, idx)                                        // 调用 （）
                    }                                                               // 当前代码块结束
                    None => {                                                       // 分支 None 返回 {
                        let mut saved = saved_stages.get();                         // 声明可变变量 saved（saved）：安全读取 下标
                        let mut saved_y = saved_stages_y.get();                     // 声明可变变量 saved_y（savedY 轴）：安全读取 下标
                        while saved_y.len() < saved.len() {                         // 当 saved_y.len() < saved.len() 时循环
                            saved_y.push(saved[saved_y.len()]);                     // saved_y 追加 saved[saved_y.len()] 到末尾
                        }                                                           // 当前代码块结束
                        let mut flags = saved_xy_flags.get();                       // 声明可变变量 flags（flags）：安全读取 下标
                        while flags.len() < saved.len() {                           // 当 flags.len() < saved.len() 时循环
                            let i = flags.len();                                    // 声明 i（i）：取长度
                            flags.push(saved_y.get(i).copied().unwrap_or(saved[i]) != saved[i]);  // flags 追加 saved_y.get(i).copied( 到末尾
                        }                                                           // 当前代码块结束
                        // Merge any single-stage edits made while levels were OFF  // Merge 任意 单档 edits made 同时 等级 是 OFF
                        // into the currently effective stage.                      // 到 当前 生效 档位
                        let idx = saved_active.get().min(saved.len().saturating_sub(1));  // 声明 idx（索引）：调用 get（获取）
                        if idx < saved.len() {                                      // 若 idx < saved.len() 成立
                            if let Some(&single_x) = stages.get().first() {         // 若 stages.get().first() 为 Some，取出 &single_x
                                saved[idx] = single_x;                              // 语句：saved[idx] = single_x;
                                saved_y[idx] = stages_y.get().first().copied().unwrap_or(single_x);  // 调用 saved_y[idx] = stages_y.get（获取）
                            }                                                       // 当前代码块结束
                            if let Some(&single_flag) = xy_flags.get().first() {    // 若 xy_flags.get().first() 为 Some，取出 &single_flag
                                flags[idx] = single_flag;                           // 语句：flags[idx] = single_flag;
                                if single_flag && saved_y[idx] == saved[idx] {      // 若 single_flag && saved_y[idx] == saved[idx] 成立
                                    if let Some(&sy) = xy_y_saved.get().get(idx) {  // 若 xy_y_saved.get().get(idx) 为 Some，取出 &sy
                                        if sy != 0 {                                // 若 sy != 0 成立
                                            saved_y[idx] = sy;                      // 语句：saved_y[idx] = sy;
                                        }                                           // 当前代码块结束
                                    }                                               // 当前代码块结束
                                }                                                   // 当前代码块结束
                            }                                                       // 当前代码块结束
                        }                                                           // 当前代码块结束
                        (saved, saved_y, flags, idx)                                // 调用 （）
                    }                                                               // 当前代码块结束
                };                                                                  // 当前代码块结束
                set_levels_on.set(true);                                            // 调用 set_levels_on.set 处理结果
                if saved.is_empty() {                                               // 若 saved.is_empty() 成立
                    *last_sig_for_toggle.borrow_mut() = None;                       // 调用 *last_sig_for_toggle.borrow_mut（borrowmut）
                    last_write_for_toggle.set(0.0);                                 // 调用 last_write_for_toggle.set 处理结果
                    set_stages.set(Vec::new());                                     // 调用 set_stages.set 处理结果
                    set_stages_y.set(Vec::new());                                   // 调用 set_stages_y.set 处理结果
                    set_xy_flags.set(Vec::new());                                   // 调用 set_xy_flags.set 处理结果
                    reload.update(|v| *v += 1);                                     // 触发响应式信号更新
                } else {                                                            // 否则执行备选分支
                    set_saved_stages.set(saved.clone());                            // 调用 set_saved_stages.set 处理结果
                    set_saved_stages_y.set(saved_y.clone());                        // 调用 set_saved_stages_y.set 处理结果
                    set_saved_xy_flags.set(saved_flags.clone());                    // 调用 set_saved_xy_flags.set 处理结果
                    set_saved_active.set(idx);                                      // 调用 set_saved_active.set 处理结果
                    set_stages.set(saved.clone());                                  // 调用 set_stages.set 处理结果
                    set_stages_y.set(saved_y.clone());                              // 调用 set_stages_y.set 处理结果
                    set_xy_flags.set(saved_flags);                                  // 调用 set_xy_flags.set 处理结果
                    set_active.set(idx);                                            // 调用 set_active.set 处理结果
                    write_dpi(Some(true));                                          // 调用 write_dpi（写入DPI 灵敏度）
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    let last_sig_for_btn = last_sig_for_reload.clone();                             // 声明 last_sig_for_btn（lastsigfor按钮）：创建副本
    let last_write_for_btn = last_write_for_reload.clone();                         // 声明 last_write_for_btn（last写入for按钮）：创建副本

    let stage_rows = {                                                              // 声明 stage_rows（档位rows）：{
        let push = push;                                                            // 声明 push（push）：push
        let toggle_xy = toggle_xy;                                                  // 声明 toggle_xy（togglexy）：togglexy
        move || {                                                                   // 语句：move || {
            let list = stages.get();                                                // 声明 list（列表）：安全读取 下标
            let single = !levels_on.get();                                          // 声明 single（single）：安全读取 下标
            let ylist = stages_y.get();                                             // 声明 ylist（ylist）：安全读取 下标
            let flags = xy_flags.get();                                             // 声明 flags（flags）：安全读取 下标
            let single_dpi = list.first().copied().unwrap_or(400);                  // 声明 single_dpi（singleDPI 灵敏度）：失败时退回 400
            let single_dpi_y = ylist.first().copied().unwrap_or(single_dpi);        // 声明 single_dpi_y（singleDPI 灵敏度Y 轴）：失败时退回 single_dpi
            let single_dot = saved_active.get();                                    // 声明 single_dot（singledot）：安全读取 下标

            if single {                                                             // 若 single 成立
                let xy = flags.first().copied().unwrap_or(false);                   // 声明 xy（xy）：失败时退回 false
                view! {                                                             // Leptos 视图宏：声明响应式 DOM 结构
                    <DpiStageRow                                                    // 语句：<DpiStageRow
                        index=0                                                     // 将 0 赋给 index
                        saved_index=single_dot                                      // 将 singledot 赋给 saved_index
                        dot_index=single_dot                                        // 将 singledot 赋给 dot_index
                        dpi=single_dpi                                              // 将 singleDPI 灵敏度 赋给 dpi
                        dpi_y=single_dpi_y                                          // 将 singleDPI 灵敏度Y 轴 赋给 dpi_y
                        xy_enabled=xy                                               // 将 xy 赋给 xy_enabled
                        on_toggle_xy=toggle_xy                                      // 将 togglexy 赋给 on_toggle_xy
                        on_push=push                                                // 将 push 赋给 on_push
                        active=Signal::derive(move || true)                         // 将 调用 Signal::derive（Signal::derive） 赋给 active
                        enabled=Signal::derive(move || true)                        // 将 调用 Signal::derive（Signal::derive） 赋给 enabled
                        single_device=true                                          // 将 true 赋给 single_device
                        allow_stage_zero=true                                       // 将 true 赋给 allow_stage_zero
                        set_stages=set_stages                                       // 将 设置stages 赋给 set_stages
                        set_stages_y=set_stages_y                                   // 将 设置stagesY 轴 赋给 set_stages_y
                        set_xy_y_saved=set_xy_y_saved                               // 将 设置xyY 轴saved 赋给 set_xy_y_saved
                        set_active=set_active                                       // 将 设置active 赋给 set_active
                        set_toast=set_toast                                         // 将 设置toast 赋给 set_toast
                        on_edit_change=on_edit_change                               // 将 oneditchange 赋给 on_edit_change
                    />                                                              // 语句：/>
                }                                                                   // 当前代码块结束
                .into_view()                                                        // 链式调用 into_view
            } else {                                                                // 否则执行备选分支
                list.into_iter()                                                    // list 创建所有权迭代器
                    .enumerate()                                                    // enumerate：附带从 0 开始的下标
                    .map(|(index, dpi)| {                                           // map：逐项映射转换
                        let dpi_y = ylist.get(index).copied().unwrap_or(dpi);       // 声明 dpi_y（DPI 灵敏度Y 轴）：失败时退回 dpi
                        let xy = flags.get(index).copied().unwrap_or(false);        // 声明 xy（xy）：失败时退回 false
                        view! {                                                     // Leptos 视图宏：声明响应式 DOM 结构
                            <DpiStageRow                                            // 语句：<DpiStageRow
                                index=index                                         // 将 索引 赋给 index
                                saved_index=index                                   // 将 索引 赋给 saved_index
                                dot_index=index                                     // 将 索引 赋给 dot_index
                                dpi=dpi                                             // 将 DPI 灵敏度 赋给 dpi
                                dpi_y=dpi_y                                         // 将 DPI 灵敏度Y 轴 赋给 dpi_y
                                xy_enabled=xy                                       // 将 xy 赋给 xy_enabled
                                on_toggle_xy=toggle_xy                              // 将 togglexy 赋给 on_toggle_xy
                                on_push=push                                        // 将 push 赋给 on_push
                                active=Signal::derive(move || active.get() == index)  // 将 调用 Signal::derive（Signal::derive） 赋给 active
                                enabled=Signal::derive(move || true)                // 将 调用 Signal::derive（Signal::derive） 赋给 enabled
                                single_device=false                                 // 将 false 赋给 single_device
                                allow_stage_zero=true                               // 将 true 赋给 allow_stage_zero
                                set_stages=set_stages                               // 将 设置stages 赋给 set_stages
                                set_stages_y=set_stages_y                           // 将 设置stagesY 轴 赋给 set_stages_y
                                set_xy_y_saved=set_xy_y_saved                       // 将 设置xyY 轴saved 赋给 set_xy_y_saved
                                set_active=set_active                               // 将 设置active 赋给 set_active
                                set_toast=set_toast                                 // 将 设置toast 赋给 set_toast
                                on_edit_change=on_edit_change                       // 将 oneditchange 赋给 on_edit_change
                            />                                                      // 语句：/>
                        }                                                           // 当前代码块结束
                    })                                                              // 当前代码块结束
                    .collect_view()                                                 // 链式调用 collect_view
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <div class="dpi-solo">                                                      // div 元素标签开始
            <div class="syn-card">                                                  // div 元素标签开始
                <div class="syn-title">"灵敏度"</div>                                  // div 元素标签开始
                <div class="syn-sub">                                               // div 元素标签开始
                    {move || if levels_on.get() {                                   // 调用 {move || if levels_on.get（获取）
                        "点击数字编辑 DPI，或用 +/- 微调；离开输入框或按回车保存。"                         // 字符串字面量条目
                    } else {                                                        // 否则执行备选分支
                        "单档模式：只保留当前生效档位，修改直接写入该档。"                                  // 字符串字面量条目
                    }}                                                              // 当前代码块结束
                </div>                                                              // 结束 div 元素标签
                <div class="syn-toggle" on:click=move |_| toggle_levels()>          // div 元素标签开始
                    <span>"灵敏度等级"</span>                                            // span 元素标签开始
                    <div class="switch" class:on=levels_on></div>                   // div 元素标签开始
                </div>                                                              // 结束 div 元素标签
                <div class="dpi-list">{stage_rows}</div>                            // div 元素标签开始
                <p class="syn-note">                                                // p 元素标签开始
                    "每档右上角的 X/Y 按钮可为该档单独开启双轴独立；关闭时该档 Y 跟随 X。"                       // 字符串字面量条目
                </p>                                                                // 结束 p 元素标签
            </div>                                                                  // 结束 div 元素标签

            <div class="syn-side">                                                  // div 元素标签开始
                <div class="syn-card">                                              // div 元素标签开始
                    <div class="syn-title">"档位同步"</div>                             // div 元素标签开始
                    <div class="syn-sub">                                           // div 元素标签开始
                        {move || {                                                  // 语句：{move || {
                            let idx = active.get();                                 // 声明 idx（索引）：安全读取 下标
                            let x = stages.get().get(idx).copied().unwrap_or(0);    // 声明 x（X 轴）：失败时退回 0
                            let y = stages_y.get().get(idx).copied().unwrap_or(x);  // 声明 y（Y 轴）：失败时退回 x
                            let xy = xy_flags.get().get(idx).copied().unwrap_or(false);  // 声明 xy（xy）：失败时退回 false
                            if !levels_on.get() {                                   // 若 !levels_on.get() 成立
                                format!("单档模式 · {} DPI", x)                         // 格式化生成字符串
                            } else if xy {                                          // 否则若 xy 成立
                                format!("活动档位 {} · X {} / Y {} DPI", idx + 1, x, y)  // 格式化生成字符串
                            } else {                                                // 否则执行备选分支
                                format!("活动档位 {} · {} DPI", idx + 1, x)             // 格式化生成字符串
                            }                                                       // 当前代码块结束
                        }}                                                          // 当前代码块结束
                    </div>                                                          // 结束 div 元素标签
                    <button                                                         // 语句：<button
                        class="btn primary syn-action"                              // 将 "btn primary syn-action" 赋给 class
                        disabled=move || !levels_on.get()                           // 将 安全读取 下标 赋给 disabled
                        on:click=move |_| {                                         // 语句：on:click=move |_| {
                            mark_write();                                           // 调用 mark_write（mark写入）
                            post_dpi_cycle(set_toast, reload);                      // 调用 post_dpi_cycle（postDPI 灵敏度cycle）
                        }                                                           // 当前代码块结束
                    >                                                               // 语句：>
                        "切换下一档"                                                     // 字符串字面量条目
                    </button>                                                       // 结束 button 元素标签
                    <button                                                         // 语句：<button
                        class="btn syn-action"                                      // 将 "btn syn-action" 赋给 class
                        on:click=move |_| {                                         // 语句：on:click=move |_| {
                            *last_sig_for_btn.borrow_mut() = None;                  // 调用 *last_sig_for_btn.borrow_mut（borrowmut）
                            last_write_for_btn.set(0.0);                            // 调用 last_write_for_btn.set 处理结果
                            set_stages.set(Vec::new());                             // 调用 set_stages.set 处理结果
                            set_stages_y.set(Vec::new());                           // 调用 set_stages_y.set 处理结果
                            set_xy_flags.set(Vec::new());                           // 调用 set_xy_flags.set 处理结果
                            reload.update(|v| *v += 1);                             // 触发响应式信号更新
                        }                                                           // 当前代码块结束
                    >                                                               // 语句：>
                        "从设备重新读取"                                                   // 字符串字面量条目
                    </button>                                                       // 结束 button 元素标签
                    <p class="syn-note">                                            // p 元素标签开始
                        {move || if levels_on.get() {                               // 调用 {move || if levels_on.get（获取）
                            "真机使用 0x04/0x86 VARSTORE 命令，5 档独立写入。"                   // 字符串字面量条目
                        } else {                                                    // 否则执行备选分支
                            "单档模式把 DPI 表写为 1 档（count=1），与雷云关闭「灵敏度等级」一致。"            // 字符串字面量条目
                        }}                                                          // 当前代码块结束
                    </p>                                                            // 结束 p 元素标签
                </div>                                                              // 结束 div 元素标签
            </div>                                                                  // 结束 div 元素标签
        </div>                                                                      // 结束 div 元素标签
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

// ---------- Lighting ----------                                                   // ---------- 灯效 ----------

#[component]                                                                        // 编译器或框架属性
fn LightingPanel(                                                                   // 私有函数 LightingPanel：LightingPanel
    set_toast: WriteSignal<Toast>,                                                  // 语句：set_toast: WriteSignal<Toast>,
    reload: WriteSignal<u32>,                                                       // 语句：reload: WriteSignal<u32>,
) -> impl IntoView {                                                                // 参数/表达式列表结束
    let effects = ["off", "static", "breathing", "spectrum", "wave"];               // 声明 effects（effects）：["off", "static", "breathing", "spectrum", "wave"]
    let labels = ["关闭", "静态", "呼吸", "光谱", "波浪"];                                    // 声明 labels（labels）：["关闭", "静态", "呼吸", "光谱", "波浪"]
    let (effect, set_effect) = create_signal("static".to_string());                 // 创建 Leptos 响应式信号 effect 与写句柄 set_effect，初值 "static".to_string()
    let (color, set_color) = create_signal("00ff00".to_string());                   // 创建 Leptos 响应式信号 color 与写句柄 set_color，初值 "00ff00".to_string()
    let (bright, set_bright) = create_signal(80u32);                                // 创建 Leptos 响应式信号 bright 与写句柄 set_bright，初值 80u32

    let apply = move || {                                                           // 声明 apply（apply）：move || {
        let body = serde_json::to_string(&SetLightingRequest {                      // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
            effect: effect.get(),                                                   // 调用 effect: effect.get（获取）
            color: color.get(),                                                     // 调用 color: color.get（获取）
            brightness: bright.get(),                                               // 调用 brightness: bright.get（获取）
        }).unwrap();                                                                // 当前代码块结束
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload.clone();                                                // 声明 reload（reload）：创建副本
        spawn_local(async move {                                                    // 在 WASM 当前线程启动异步任务
            let res = post_empty("api/lighting", &body).await;                      // 声明 res（结果）：调用 post_empty（postempty）
            result_toast(res, set_toast, "灯效已应用");                                  // 调用 result_toast（结果toast）
            reload.update(|v| *v += 1);                                             // 触发响应式信号更新
        });                                                                         // 当前代码块结束
    };                                                                              // 当前代码块结束

    let set_brightness = move || {                                                  // 声明 set_brightness（设置brightness）：move || {
        let body = serde_json::to_string(&SetBrightnessRequest { percent: bright.get() }).unwrap();  // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload.clone();                                                // 声明 reload（reload）：创建副本
        spawn_local(async move {                                                    // 在 WASM 当前线程启动异步任务
            let res = post_empty("api/brightness", &body).await;                    // 声明 res（结果）：调用 post_empty（postempty）
            result_toast(res, set_toast, "亮度已更新");                                  // 调用 result_toast（结果toast）
            reload.update(|v| *v += 1);                                             // 触发响应式信号更新
        });                                                                         // 当前代码块结束
    };                                                                              // 当前代码块结束

    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <Card title="RGB 灯效" hint="Lighting">                                       // Card 元素标签开始
            <label class="field">"效果模式"</label>                                     // label 元素标签开始
            <div class="seg">                                                       // div 元素标签开始
                {effects.iter().zip(labels.iter()).map(|(e, l)| {                   // 调用 {effects.iter（iter）
                    let set_effect = set_effect;                                    // 声明 set_effect（设置effect）：设置effect
                    let e = e.to_string();                                          // 声明 e（e）：转为 String
                    let e_click = e.clone();                                        // 声明 e_click（eclick）：创建副本
                    view! {                                                         // Leptos 视图宏：声明响应式 DOM 结构
                        <button                                                     // 语句：<button
                            class="chip sm"                                         // 将 "chip sm" 赋给 class
                            class:active=move || effect.get() == e                  // 调用 class:active=move || effect.get（获取）
                            on:click=move |_| set_effect.set(e_click.clone())       // 调用 on:click=move |_| set_effect.set（设置）
                        >{*l}</button>                                              // 语句：>{*l}</button>
                    }                                                               // 当前代码块结束
                }).collect_view()}                                                  // 当前代码块结束
            </div>                                                                  // 结束 div 元素标签
            <label class="field">"颜色"</label>                                       // label 元素标签开始
            <div class="row">                                                       // div 元素标签开始
                <input                                                              // 语句：<input
                    type="color"                                                    // 将 "color" 赋给 type
                    prop:value=move || format!("#{}", color.get())                  // 调用 prop:value=move || format!（prop:value=move || format!）
                    on:input=move |ev| {                                            // 语句：on:input=move |ev| {
                        let v = event_target_value(&ev);                            // 声明 v（v）：调用 event_target_value（事件target值）
                        set_color.set(v.trim_start_matches('#').to_string());       // 调用 set_color.set 处理结果
                    }                                                               // 当前代码块结束
                />                                                                  // 语句：/>
                <input                                                              // 语句：<input
                    class="grow"                                                    // 将 "grow" 赋给 class
                    type="text"                                                     // 将 "text" 赋给 type
                    prop:value=color                                                // 语句：prop:value=color
                    on:input=move |ev| set_color.set(event_target_value(&ev))       // 调用 on:input=move |ev| set_color.set（设置）
                    placeholder="00ff00"                                            // 将 "00ff00" 赋给 placeholder
                />                                                                  // 语句：/>
            </div>                                                                  // 结束 div 元素标签
            <label class="field">                                                   // label 元素标签开始
                "亮度 " {move || format!("{}%", bright.get())}                        // 字符串字面量条目
            </label>                                                                // 结束 label 元素标签
            <input                                                                  // 语句：<input
                type="range" min="0" max="100"                                      // 将 "range" min="0" max="100" 赋给 type
                prop:value=move || bright.get().to_string()                         // 调用 prop:value=move || bright.get（获取）
                on:input=move |ev| set_bright.set(event_target_value(&ev).parse().unwrap_or(0))  // 调用 on:input=move |ev| set_bright.set（设置）
            />                                                                      // 语句：/>
            <div class="row" style="margin-top:18px;">                              // div 元素标签开始
                <button class="btn primary" on:click=move |_| apply()>"应用灯效"</button>  // button 元素标签开始
                <button class="btn" on:click=move |_| set_brightness()>"仅调亮度"</button>  // button 元素标签开始
            </div>                                                                  // 结束 div 元素标签
        </Card>                                                                     // 结束 Card 元素标签
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

// ---------- Settings ----------                                                   // 代码说明注释

#[component]                                                                        // 编译器或框架属性
fn SettingsPanel(                                                                   // 私有函数 SettingsPanel：SettingsPanel
    status: ReadSignal<Option<DeviceStatus>>,                                       // 语句：status: ReadSignal<Option<DeviceStatus>>,
    settings: ReadSignal<Option<SettingsDto>>,                                      // 语句：settings: ReadSignal<Option<SettingsDto>>,
    store_status: ReadSignal<Option<StoreStatusDto>>,                               // 语句：store_status: ReadSignal<Option<StoreStatusDto>>,
    set_toast: WriteSignal<Toast>,                                                  // 语句：set_toast: WriteSignal<Toast>,
    reload: WriteSignal<u32>,                                                       // 语句：reload: WriteSignal<u32>,
) -> impl IntoView {                                                                // 参数/表达式列表结束
    let (theme, set_theme) = create_signal("system".to_string());                   // 创建 Leptos 响应式信号 theme 与写句柄 set_theme，初值 "system".to_string()
    let (idle_s, set_idle_s) = create_signal(300u16);                               // 创建 Leptos 响应式信号 idle_s 与写句柄 set_idle_s，初值 300u16
    let (low_batt, set_low_batt) = create_signal(20u8);                             // 创建 Leptos 响应式信号 low_batt 与写句柄 set_low_batt，初值 20u8
    let (dev_mode, set_dev_mode) = create_signal(0u8);                              // 创建 Leptos 响应式信号 dev_mode 与写句柄 set_dev_mode，初值 0u8
    let (profiles, set_profiles) = create_signal(Vec::<ProfileDto>::new());         // 创建 Leptos 响应式信号 profiles 与写句柄 set_profiles，初值 Vec::<ProfileDto>::new()
    let (start_with_windows, set_start_with_windows) = create_signal(true);         // 创建 Leptos 响应式信号 start_with_windows 与写句柄 set_start_with_windows，初值 true
    let (start_in_background, set_start_in_background) = create_signal(false);      // 创建 Leptos 响应式信号 start_in_background 与写句柄 set_start_in_background，初值 false

    create_effect(move |_| {                                                        // 调用 create_effect（createeffect）
        if let Some(s) = settings.get() {                                           // 若 settings.get() 为 Some，取出 s
            set_theme.set(s.theme);                                                 // 调用 set_theme.set 处理结果
            set_start_with_windows.set(s.start_with_windows);                       // 调用 set_start_with_windows.set 处理结果
            set_start_in_background.set(s.start_in_background);                     // 调用 set_start_in_background.set 处理结果
            set_low_batt.set(s.low_battery_alert_percent);                           // 同步服务端的低电量提醒阈值
        }                                                                           // 当前代码块结束
    });                                                                             // 当前代码块结束

    let load_profiles = {                                                           // 声明 load_profiles（加载profiles）：{
        let reload_done = reload.clone();                                           // 声明 reload_done（reloaddone）：创建副本
        move || {                                                                   // 语句：move || {
            let set_profiles = set_profiles;                                        // 声明 set_profiles（设置profiles）：设置profiles
            let set_toast = set_toast;                                              // 声明 set_toast（设置toast）：设置toast
            let _ = reload_done;                                                    // 声明 _（_）：reloaddone
            spawn_local(async move {                                                // 在 WASM 当前线程启动异步任务
                match api_call::<Vec<ProfileDto>>("api/profiles", "GET", None).await {  // 按 api_call::<Vec<ProfileDto>>("api/profiles", "GET", N 分支匹配
                    Ok(p) => set_profiles.set(p),                                   // 返回成功结果
                    Err(e) => show_toast(set_toast, e, true),                       // 返回错误结果
                }                                                                   // 当前代码块结束
            });                                                                     // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束
    load_profiles();                                                                // 调用 load_profiles（加载profiles）

    let save_theme = move || {                                                      // 声明 save_theme（保存theme）：move || {
        let cur = settings.get();                                                   // 声明 cur（cur）：安全读取 下标
        let dto = SettingsDto {                                                     // 声明 dto（dto）：SettingsDto {
            theme: theme.get(),                                                     // 调用 theme: theme.get（获取）
            start_with_windows: cur.as_ref().map(|s| s.start_with_windows).unwrap_or(true),  // 调用 start_with_windows: cur.as_ref（asref）
            start_in_background: cur.as_ref().map(|s| s.start_in_background).unwrap_or(false),  // 调用 start_in_background: cur.as_ref（asref）
            play_sounds_on_connect: cur.as_ref().map(|s| s.play_sounds_on_connect).unwrap_or(true),  // 调用 play_sounds_on_connect: cur.as_ref（asref）
            low_battery_alert_percent: cur.as_ref().map(|s| s.low_battery_alert_percent).unwrap_or(20),  // 保留现有低电量提醒阈值
            smart_polling: cur.as_ref().map(|s| s.smart_polling.clone()).unwrap_or_else(|| SmartPollingDto {  // 调用 smart_polling: cur.as_ref（asref）
                enabled: true, idle_hz: 125, scan_interval_ms: 1000,                // 语句：enabled: true, idle_hz: 125, scan_interval_ms: 1000,
                enter_debounce: 1, leave_debounce: 2, foreground_only: false, games: vec![],  // 语句：enter_debounce: 1, leave_debounce: 2, foreground_only:
            }),                                                                     // 当前代码块结束
        };                                                                          // 当前代码块结束
        let body = serde_json::to_string(&dto).unwrap();                            // 声明 body（请求体）：取出内部值（失败会 panic）
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload.clone();                                                // 声明 reload（reload）：创建副本
        spawn_local(async move {                                                    // 在 WASM 当前线程启动异步任务
            let res = put_empty("api/settings", &body).await;                       // 声明 res（结果）：调用 put_empty（putempty）
            result_toast(res, set_toast, "设置已保存");                                  // 调用 result_toast（结果toast）
            reload.update(|v| *v += 1);                                             // 触发响应式信号更新
        });                                                                         // 当前代码块结束
    };                                                                              // 当前代码块结束

    let save_startup = move |enabled: bool| {                                       // 声明 save_startup（保存startup）：move |enabled: bool| {
        set_start_with_windows.set(enabled);                                        // 调用 set_start_with_windows.set 处理结果
        set_start_in_background.set(enabled);                                       // 调用 set_start_in_background.set 处理结果
        let body = serde_json::to_string(&StartupSettingsDto { enabled }).unwrap();  // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
        let label = if enabled {                                                    // 声明 label（label）：if enabled {
            "已开启开机启动（后台运行，仅任务栏托盘图标）"                                                // 字符串字面量条目
        } else {                                                                    // 否则执行备选分支
            "已关闭开机启动"                                                               // 字符串字面量条目
        };                                                                          // 当前代码块结束
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload.clone();                                                // 声明 reload（reload）：创建副本
        spawn_local(async move {                                                    // 在 WASM 当前线程启动异步任务
            let res = put_empty("api/startup", &body).await;                        // 声明 res（结果）：调用 put_empty（putempty）
            if res.is_err() {                                                       // 若 res.is_err() 成立
                set_start_with_windows.set(!enabled);                               // 调用 set_start_with_windows.set 处理结果
                set_start_in_background.set(!enabled);                              // 调用 set_start_in_background.set 处理结果
            }                                                                       // 当前代码块结束
            result_toast(res, set_toast, label);                                    // 调用 result_toast（结果toast）
            reload.update(|v| *v += 1);                                             // 触发响应式信号更新
        });                                                                         // 当前代码块结束
    };                                                                              // 当前代码块结束

    let apply_idle = {                                                              // 声明 apply_idle（applyidle）：{
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload.clone();                                                // 声明 reload（reload）：创建副本
        move || {                                                                   // 语句：move || {
            let body = serde_json::to_string(&IdleRequest { seconds: idle_s.get() }).unwrap();  // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
            let set_toast = set_toast;                                              // 声明 set_toast（设置toast）：设置toast
            let reload = reload.clone();                                            // 声明 reload（reload）：创建副本
            spawn_local(async move {                                                // 在 WASM 当前线程启动异步任务
                let res = post_empty("api/idle", &body).await;                      // 声明 res（结果）：调用 post_empty（postempty）
                result_toast(res, set_toast, "空闲时间已设置");                            // 调用 result_toast（结果toast）
                reload.update(|v| *v += 1);                                         // 触发响应式信号更新
            });                                                                     // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束
    // Persist the low-battery alert percentage together with the rest of settings. // 拖动条释放时连同其余设置一起持久化低电量提醒阈值
    let save_low_batt = {                                                           // 声明 save_low_batt（保存低电量提醒）：{
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload.clone();                                                // 声明 reload（reload）：创建副本
        move || {                                                                   // 语句：move || {
            let cur = settings.get();                                               // 读取服务端最新设置快照
            let pct = low_batt.get().min(100);                                      // 读取拖动条当前百分比
            let dto = SettingsDto {                                                 // 构造完整设置 DTO，避免覆盖其它字段
                theme: cur.as_ref().map(|s| s.theme.clone()).unwrap_or_else(|| "system".into()), // 保留主题
                start_with_windows: cur.as_ref().map(|s| s.start_with_windows).unwrap_or(true), // 保留开机启动
                start_in_background: cur.as_ref().map(|s| s.start_in_background).unwrap_or(false), // 保留后台运行
                play_sounds_on_connect: cur.as_ref().map(|s| s.play_sounds_on_connect).unwrap_or(true), // 保留连接提示音
                low_battery_alert_percent: pct,                                     // 写入新的低电量提醒百分比
                smart_polling: cur.as_ref().map(|s| s.smart_polling.clone()).unwrap_or_else(|| SmartPollingDto { // 保留智能轮询配置
                    enabled: true, idle_hz: 125, scan_interval_ms: 1000,            // 缺省智能轮询参数
                    enter_debounce: 1, leave_debounce: 2, foreground_only: false, games: vec![], // 缺省规则
                }),                                                                 // 缺省值结束
            };                                                                      // 当前代码块结束
            let body = serde_json::to_string(&dto).unwrap();                        // 序列化为 JSON 请求体
            let set_toast = set_toast;                                              // 声明 set_toast（设置toast）：设置toast
            let reload = reload.clone();                                            // 声明 reload（reload）：创建副本
            spawn_local(async move {                                                // 在 WASM 当前线程启动异步任务
                let res = put_empty("api/settings", &body).await;                   // 提交设置
                let msg = if pct == 0 { "低电量提醒已关闭".to_string() } else { format!("低电量提醒阈值已设为 {pct}%") }; // 提示文案
                result_toast(res, set_toast, &msg);                                 // 显示结果提示
                reload.update(|v| *v += 1);                                         // 触发响应式信号更新
            });                                                                     // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束
    let apply_mode = {                                                              // 声明 apply_mode（applymode）：{
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload.clone();                                                // 声明 reload（reload）：创建副本
        move || {                                                                   // 语句：move || {
            let body = serde_json::to_string(&DeviceModeRequest { mode: dev_mode.get() }).unwrap();  // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
            let set_toast = set_toast;                                              // 声明 set_toast（设置toast）：设置toast
            let reload = reload.clone();                                            // 声明 reload（reload）：创建副本
            spawn_local(async move {                                                // 在 WASM 当前线程启动异步任务
                let res = post_empty("api/device-mode", &body).await;               // 声明 res（结果）：调用 post_empty（postempty）
                result_toast(res, set_toast, "设备模式已设置");                            // 调用 result_toast（结果toast）
                reload.update(|v| *v += 1);                                         // 触发响应式信号更新
            });                                                                     // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    let export_config = {                                                           // 声明 export_config（export配置）：{
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        move |_| {                                                                  // 语句：move |_| {
            let set_toast = set_toast;                                              // 声明 set_toast（设置toast）：设置toast
            spawn_local(async move {                                                // 在 WASM 当前线程启动异步任务
                match api_call::<serde_json::Value>("api/store/export", "GET", None).await {  // 按 api_call::<serde_json::Value>("api/store/export", "G 分支匹配
                    Ok(data) => {                                                   // 返回成功结果
                        let text = serde_json::to_string_pretty(&data).unwrap_or_default();  // 声明 text（文本）：失败时取类型默认值
                        let arr = js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(&text));  // 声明 arr（arr）：调用 js_sys::Array::of1（jssys::Array::of1）
                        if let Ok(blob) = web_sys::Blob::new_with_str_sequence(&arr) {  // 若 web_sys::Blob::new_with_str_sequence(&arr) 成功，取出 blob
                            if let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) {  // 若 web_sys::Url::create_object_url_with_blob(&b 成功，取出 url
                                if let Some(doc) = web_sys::window().and_then(|w| w.document()) {  // 若 web_sys::window().and_then(|w| w.document()) 为 Some，取出 doc
                                    if let Ok(a) = doc.create_element("a") {        // 若 doc.create_element("a") 成功，取出 a
                                        let _ = a.set_attribute("href", &url);      // 声明 _（_）：调用 set_attribute（设置attribute）
                                        let _ = a.set_attribute("download", "winrazer-config.json");  // 声明 _（_）：调用 set_attribute（设置attribute）
                                        let _ = a.dyn_into::<web_sys::HtmlElement>().map(|e| e.click());  // 声明 _（_）：调用 dyn_into::<web_sys::HtmlElement>（dyninto::<websys::HtmlElement>）
                                    }                                               // 当前代码块结束
                                }                                                   // 当前代码块结束
                                let _ = web_sys::Url::revoke_object_url(&url);      // 声明 _（_）：调用 web_sys::Url::revoke_object_url（websys::Url::revokeobject网址）
                            }                                                       // 当前代码块结束
                        }                                                           // 当前代码块结束
                        show_toast(set_toast, "配置已导出".to_string(), false);          // 调用 show_toast（showtoast）
                    }                                                               // 当前代码块结束
                    Err(e) => show_toast(set_toast, format!("导出失败：{e}"), true),     // 返回错误结果
                }                                                                   // 当前代码块结束
            });                                                                     // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    let import_config = {                                                           // 声明 import_config（import配置）：{
        let set_toast = set_toast;                                                  // 声明 set_toast（设置toast）：设置toast
        let reload = reload.clone();                                                // 声明 reload（reload）：创建副本
        move |ev: leptos::ev::Event| {                                              // 语句：move |ev: leptos::ev::Event| {
            let input = event_target::<web_sys::HtmlInputElement>(&ev);             // 声明 input（输入）：调用 event_target::<web_sys::HtmlInputElement>（事件target::<websys::HtmlInputElement>）
            let file = input.files().and_then(|f| f.item(0));                       // 声明 file（文件）：调用 files（files）
            let Some(file) = file else { return };                                  // 解构 file else { return }; 的 Some 值到 file
            let set_toast = set_toast;                                              // 声明 set_toast（设置toast）：设置toast
            let reload = reload.clone();                                            // 声明 reload（reload）：创建副本
            spawn_local(async move {                                                // 在 WASM 当前线程启动异步任务
                let text = match wasm_bindgen_futures::JsFuture::from(file.text()).await {  // 声明 text（文本）：调用 match wasm_bindgen_futures::JsFuture::from（match wasmbindgenfutures::JsFuture::from）
                    Ok(v) => v.as_string().unwrap_or_default(),                     // 返回成功结果
                    Err(e) => {                                                     // 返回错误结果
                        show_toast(set_toast, format!("读取文件失败：{}", js_err(&e)), true);  // 调用 show_toast（showtoast）
                        return;                                                     // 提前结束当前函数，无返回值
                    }                                                               // 当前代码块结束
                };                                                                  // 当前代码块结束
                match api_call::<StoreStatusDto>("api/store/import", "POST", Some(&text)).await {  // 按 api_call::<StoreStatusDto>("api/store/import", "POST 分支匹配
                    Ok(_) => {                                                      // 返回成功结果
                        show_toast(set_toast, "配置已导入并同步".to_string(), false);       // 调用 show_toast（showtoast）
                        reload.update(|v| *v += 1);                                 // 触发响应式信号更新
                    }                                                               // 当前代码块结束
                    Err(e) => show_toast(set_toast, format!("导入失败：{e}"), true),     // 返回错误结果
                }                                                                   // 当前代码块结束
            });                                                                     // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <div class="grid">                                                          // div 元素标签开始
            <Card title="外观" hint="Theme">                                          // Card 元素标签开始
                <label class="field">"主题"</label>                                   // label 元素标签开始
                <select prop:value=theme on:change=move |ev| set_theme.set(event_target_value(&ev))>  // select 元素标签开始
                    <option value="system">"跟随系统"</option>                          // option 元素标签开始
                    <option value="dark">"深色"</option>                              // option 元素标签开始
                    <option value="light">"浅色"</option>                             // option 元素标签开始
                    <option value="razer-green">"雷蛇绿"</option>                      // option 元素标签开始
                </select>                                                           // 结束 select 元素标签
                <button class="btn primary" style="margin-top:14px;" on:click=move |_| save_theme()>"保存"</button>  // button 元素标签开始
            </Card>                                                                 // 结束 Card 元素标签

            <Card title="启动" hint="Startup">                                        // Card 元素标签开始
                <div class="toggle" on:click=move |_| save_startup(!start_with_windows.get())>  // div 元素标签开始
                    <div class="switch" class:on=start_with_windows></div>          // div 元素标签开始
                    <div>                                                           // div 元素标签开始
                        <div>"开机启动"</div>                                           // div 元素标签开始
                        <div class="syn-note">"勾选后随 Windows 启动，在后台运行且只在任务栏显示托盘图标；双击图标打开主界面，右键菜单可打开主界面或退出"</div>  // div 元素标签开始
                    </div>                                                          // 结束 div 元素标签
                </div>                                                              // 结束 div 元素标签
            </Card>                                                                 // 结束 Card 元素标签

            <Card title="低电量提醒" hint="Low Battery">                                  // Card 元素标签开始
                <div class="batt-alert-head">                                        // 顶部数值行
                    <span>"低于以下电量时提醒"</span>                                     // 说明文字
                    <strong>{move || if low_batt.get() == 0 { "已关闭".to_string() } else { format!("{}%", low_batt.get()) }}</strong> // 实时百分比或关闭
                </div>                                                              // 结束 div 元素标签
                <input type="range" min="0" max="100" step="1"                      // 百分比拖动条
                    class="dpi-range"                                               // 复用雷云风格绿色滑动条
                    attr:style=move || format!("--fill:{}%", low_batt.get())         // 绿色填充进度随拖动变化
                    prop:value=move || low_batt.get().to_string()                   // 当前百分比
                    on:input=move |ev| set_low_batt.set(event_target_value(&ev).parse::<u8>().unwrap_or(0)) // 拖动时实时更新显示
                    on:change=move |_| save_low_batt() />                           // 松开拖动条后自动保存
                <div class="dpi-scale"><span>"0%（关闭）"</span><span>"50%"</span><span>"100%"</span></div> // 刻度说明
                <p class="syn-note" style="margin-top:10px;">                       // 说明文字
                    "电量低于设定值时在任务栏托盘弹出提醒；设为 0% 关闭提醒。"                  // 提醒行为说明
                </p>                                                                // 结束 p 元素标签
            </Card>                                                                 // 结束 Card 元素标签

            <Card title="电源与设备" hint="Power">                                       // Card 元素标签开始
                <label class="field">"空闲休眠时间（秒）"</label>                            // label 元素标签开始
                <input type="number" min="0"                                        // input 元素标签开始
                    prop:value=move || idle_s.get().to_string()                     // 调用 prop:value=move || idle_s.get（获取）
                    on:input=move |ev| set_idle_s.set(event_target_value(&ev).parse().unwrap_or(300)) />  // 调用 on:input=move |ev| set_idle_s.set（设置）
                <button class="btn" style="margin-top:8px;" on:click=move |_| apply_idle()>"应用"</button>  // button 元素标签开始

                <label class="field">"设备模式 (0=普通, 3=驱动)"</label>                    // label 元素标签开始
                <div class="row">                                                   // div 元素标签开始
                    <input type="number" min="0" max="3" class="grow"               // input 元素标签开始
                        prop:value=move || dev_mode.get().to_string()               // 调用 prop:value=move || dev_mode.get（获取）
                        on:input=move |ev| set_dev_mode.set(event_target_value(&ev).parse().unwrap_or(0)) />  // 调用 on:input=move |ev| set_dev_mode.set（设置）
                    <button class="btn" on:click=move |_| apply_mode()>"设置"</button>  // button 元素标签开始
                </div>                                                              // 结束 div 元素标签
            </Card>                                                                 // 结束 Card 元素标签

            <div class="card wide">                                                 // div 元素标签开始
                <h2>"设备配置档" <span class="hint">"一键应用轮询 + DPI + 灯效"</span></h2>      // h2 元素标签开始
                <div class="seg">                                                   // div 元素标签开始
                    {move || profiles.get().into_iter().map(|p| {                   // 调用 {move || profiles.get（获取）
                        let set_toast = set_toast;                                  // 声明 set_toast（设置toast）：设置toast
                        let reload = reload.clone();                                // 声明 reload（reload）：创建副本
                        let body = serde_json::to_string(&ApplyProfileRequest { name: p.name.clone() }).unwrap();  // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
                        view! {                                                     // Leptos 视图宏：声明响应式 DOM 结构
                            <button class="chip" on:click=move |_| {                // button 元素标签开始
                                let body = body.clone();                            // 声明 body（请求体）：创建副本
                                let set_toast = set_toast;                          // 声明 set_toast（设置toast）：设置toast
                                let reload = reload.clone();                        // 声明 reload（reload）：创建副本
                                spawn_local(async move {                            // 在 WASM 当前线程启动异步任务
                                    let res = post_empty("api/profiles/apply", &body).await;  // 声明 res（结果）：调用 post_empty（postempty）
                                    result_toast(res, set_toast, &format!("已应用配置档"));  // 调用 result_toast（结果toast）
                                    reload.update(|v| *v += 1);                     // 触发响应式信号更新
                                });                                                 // 当前代码块结束
                            }>                                                      // 当前代码块结束
                                {p.name.clone()}                                    // 调用 {p.name.clone（clone）
                                <small style="color:#8b929e;margin-left:6px;">{format!("{} Hz", p.polling_hz)}</small>  // small 元素标签开始
                            </button>                                               // 结束 button 元素标签
                        }                                                           // 当前代码块结束
                    }).collect_view()}                                              // 当前代码块结束
                </div>                                                              // 结束 div 元素标签
                <p class="section-note" style="margin-top:14px;">                   // p 元素标签开始
                    "全局配置在 %APPDATA%/WinRazer/config.json；各设备缓存按序列号存于 %LOCALAPPDATA%/WinRazer/device-store。"  // 字符串字面量条目
                </p>                                                                // 结束 p 元素标签
            </div>                                                                  // 结束 div 元素标签

            <div class="card wide">                                                 // div 元素标签开始
                <h2>"设备配置缓存" <span class="hint">"Synapse-style Device Store"</span></h2>  // h2 元素标签开始
                <div class="kv-grid">                                               // div 元素标签开始
                    <Kv k="设备缓存键" v=Signal::derive(move || store_status.get().map(|s| s.device_key).unwrap_or_else(|| "—".into())) class="" />  // Kv 元素标签开始
                    <Kv k="Schema" v=Signal::derive(move || store_status.get().map(|s| format!("v{}", s.schema_version)).unwrap_or_else(|| "—".into())) class="" />  // Kv 元素标签开始
                    <Kv k="当前配置档" v=Signal::derive(move || store_status.get().map(|s| s.active_profile).unwrap_or_else(|| "—".into())) class="" />  // Kv 元素标签开始
                    <Kv k="运行时修订" v=Signal::derive(move || store_status.get().map(|s| s.runtime_revision.to_string()).unwrap_or_else(|| "—".into())) class="" />  // Kv 元素标签开始
                    <Kv k="已记录设备" v=Signal::derive(move || store_status.get().map(|s| s.devices.to_string()).unwrap_or_else(|| "—".into())) class="" />  // Kv 元素标签开始
                    <Kv k="未保存草稿" v=Signal::derive(move || {                        // Kv 元素标签开始
                        let key = store_status.get().map(|s| s.device_key).unwrap_or_default();  // 声明 key（键）：调用 get（获取）
                        if unsaved_has_any(&key) { "有".to_string() } else { "无".to_string() }  // 若 unsaved_has_any(&key) { "有".to_string() } else { "无".t 成立
                    }) class="" />                                                  // 当前代码块结束
                </div>                                                              // 结束 div 元素标签
                <p class="store-path" style="margin-top:10px;">                     // p 元素标签开始
                    {move || store_status.get().map(|s| s.path).unwrap_or_default()}  // 调用 {move || store_status.get（获取）
                </p>                                                                // 结束 p 元素标签
                <div class="row" style="margin-top:12px;">                          // div 元素标签开始
                    <button class="btn" on:click=export_config>"导出配置"</button>      // button 元素标签开始
                    <label class="btn" style="cursor:pointer;">                     // label 元素标签开始
                        "导入配置"                                                      // 字符串字面量条目
                        <input type="file" accept=".json,application/json" style="display:none;"  // input 元素标签开始
                            on:change=import_config />                              // 语句：on:change=import_config />
                    </label>                                                        // 结束 label 元素标签
                </div>                                                              // 结束 div 元素标签
            </div>                                                                  // 结束 div 元素标签

            <Card title="连接状态" hint="Connection">                                   // Card 元素标签开始
                <Kv k="设备" v=Signal::derive(move || status.get().map(|s| s.product_name).unwrap_or_else(|| "—".into())) class="" />  // Kv 元素标签开始
                <Kv k="模式" v=Signal::derive(move || match status.get() {            // Kv 元素标签开始
                    Some(s) if s.simulated => "模拟器".to_string(),                    // 构造 Some 值
                    Some(_) => "真机 HID".to_string(),                                // 构造 Some 值
                    None => "—".to_string(),                                        // 分支 None 返回 调用 to_string（to字符串）
                }) class="" />                                                      // 当前代码块结束
                <Kv k="轮询协议" v=Signal::derive(move || match status.get() {          // Kv 元素标签开始
                    Some(s) if s.uses_rate2 => "rate2".to_string(),                 // 构造 Some 值
                    Some(_) => "classic".to_string(),                               // 构造 Some 值
                    None => "—".to_string(),                                        // 分支 None 返回 调用 to_string（to字符串）
                }) class="" />                                                      // 当前代码块结束
            </Card>                                                                 // 结束 Card 元素标签
        </div>                                                                      // 结束 div 元素标签
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

// ---------- Custom keys (Synapse-style) ----------                                // ---------- Custom 按键 (雷云风格) ----------

/// Physical buttons shown around the mouse diagram, in display order.              // 物理 buttons shown 附近 鼠标 diagram 在 display order.
const BTN_CATALOG: [(&str, &str); 8] = [                                            // 调用 const BTN_CATALOG: [（const BTNCATALOG: [）
    ("left", "左键单击"),                                                               // 调用 （）
    ("right", "右键单击"),                                                              // 调用 （）
    ("scroll_click", "滚轮单击"),                                                       // 调用 （）
    ("scroll_up", "向上滚动"),                                                          // 调用 （）
    ("scroll_down", "向下滚动"),                                                        // 调用 （）
    ("button4", "鼠标按键 4"),                                                          // 调用 （）
    ("button5", "鼠标按键 5"),                                                          // 调用 （）
    ("dpi", "向上循环灵敏度等级"),                                                           // 调用 （）
];                                                                                  // 数组/列表结束

fn btn_label(id: &str) -> &'static str {                                            // 私有函数 btn_label：按钮label
    BTN_CATALOG.iter()                                                              // BTN_CATALOG 创建借用迭代器
        .find(|(i, _)| *i == id)                                                    // find：查找首个匹配项
        .map(|(_, l)| *l)                                                           // map：逐项映射转换
        .unwrap_or("")                                                              // unwrap_or：失败时退回 ""
}                                                                                   // 当前代码块结束

/// Bundled 8-button layout used until the device-specific Synapse 4 layout is      // 内置 8-按钮 layout 用于 until device-specific 雷云 4 layout 是
/// fetched from the local server.                                                  // fetched 从 本地 服务端
fn default_button_layout() -> ButtonLayoutDto {                                     // 私有函数 default_button_layout：默认值按键布局
    let raw = [                                                                     // 声明 raw（原始）：[
        ("LeftClick", "left", 114.0, 58.0, false),                                  // 调用 （）
        ("RightClick", "right", 181.0, 58.0, true),                                 // 调用 （）
        ("ScrollClick", "left", 147.0, 88.0, true),                                 // 调用 （）
        ("ScrollUp", "right", 148.0, 75.0, true),                                   // 调用 （）
        ("ScrollDown", "right", 148.0, 105.0, true),                                // 调用 （）
        ("MouseButton5", "left", 88.0, 145.0, true),                                // 调用 （）
        ("MouseButton4", "left", 88.0, 175.0, true),                                // 调用 （）
        ("CycleUpSensitivityStages", "right", 207.0, 166.0, true),                  // 调用 （）
    ];                                                                              // 数组/列表结束
    let mut left_rows = 0usize;                                                     // 声明可变变量 left_rows（leftrows）：0usize
    let mut right_rows = 0usize;                                                    // 声明可变变量 right_rows（rightrows）：0usize
    let buttons = raw                                                               // 声明 buttons（buttons）：原始
        .iter()                                                                     // iter：创建借用迭代器
        .map(|(key, side, x, y, enabled)| {                                         // map：逐项映射转换
            let row = if *side == "left" {                                          // 声明 row（行）：if *side == "left" {
                let r = left_rows;                                                  // 声明 r（r）：leftrows
                left_rows += 1;                                                     // left_rows 累加 1
                r                                                                   // 语句：r
            } else {                                                                // 否则执行备选分支
                let r = right_rows;                                                 // 声明 r（r）：rightrows
                right_rows += 1;                                                    // right_rows 累加 1
                r                                                                   // 语句：r
            };                                                                      // 当前代码块结束
            let id = match *key {                                                   // 声明 id（标识）：match *key {
                "LeftClick" => "left",                                              // 字符串字面量条目
                "RightClick" => "right",                                            // 字符串字面量条目
                "ScrollClick" => "scroll_click",                                    // 字符串字面量条目
                "ScrollUp" => "scroll_up",                                          // 字符串字面量条目
                "ScrollDown" => "scroll_down",                                      // 字符串字面量条目
                "MouseButton4" => "button4",                                        // 字符串字面量条目
                "MouseButton5" => "button5",                                        // 字符串字面量条目
                _ => "dpi",                                                         // 分支 _ 返回 "dpi",
            };                                                                      // 当前代码块结束
            let label = btn_label(id);                                              // 声明 label（label）：调用 btn_label（按钮label）
            ButtonLayoutItemDto {                                                   // 语句：ButtonLayoutItemDto {
                id: id.to_string(),                                                 // 调用 id: id.to_string（to字符串）
                key: key.to_string(),                                               // 调用 key: key.to_string（to字符串）
                label: label.to_string(),                                           // 调用 label: label.to_string（to字符串）
                side: side.to_string(),                                             // 调用 side: side.to_string（to字符串）
                row,                                                                // 语句：row,
                x: *x,                                                              // 语句：x: *x,
                y: *y,                                                              // 语句：y: *y,
                enabled: *enabled,                                                  // 语句：enabled: *enabled,
            }                                                                       // 当前代码块结束
        })                                                                          // 当前代码块结束
        .collect();                                                                 // collect：收集为集合
    ButtonLayoutDto {                                                               // 语句：ButtonLayoutDto {
        cvs_w: 310.0,                                                               // 语句：cvs_w: 310.0,
        cvs_h: 340.0,                                                               // 语句：cvs_h: 340.0,
        dot_radius: 2.5,                                                            // 语句：dot_radius: 2.5,
        circle_radius: 5.5,                                                         // 语句：circle_radius: 5.5,
        x_left: 3.0,                                                                // 语句：x_left: 3.0,
        x_right: 307.0,                                                             // 语句：x_right: 307.0,
        y_start: 16.0,                                                              // 语句：y_start: 16.0,
        line_length: 53.0,                                                          // 语句：line_length: 53.0,
        dot_gap: 50.0,                                                              // 语句：dot_gap: 50.0,
        dot_color: "#9aa1ac".to_string(),                                           // 调用 dot_color: "#9aa1ac".to_string（to字符串）
        active_color: "#44d62c".to_string(),                                        // 调用 active_color: "#44d62c".to_string（to字符串）
        hyper_color: "#fd8611".to_string(),                                         // 调用 hyper_color: "#fd8611".to_string（to字符串）
        buttons,                                                                    // 语句：buttons,
        source: "内置通用布局".to_string(),                                               // 调用 source: "内置通用布局".to_string（to字符串）
        product_id: 0,                                                              // 语句：product_id: 0,
        button_image_url: String::new(),                                            // 函数参数 button_image_url：按键图片网址
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

/// Actions the UI can assign to a button. Codes are stable strings persisted       // Actions UI 可以 assign 到 按钮 编号 是 stable 字符串 已持久化
/// in config.json; the label is what the user sees in the dropdown.                // 在 config.json label 是 what user sees 在 dropdown.
const ACTION_CATALOG: [(&str, &str); 18] = [                                        // 调用 const ACTION_CATALOG: [（const ACTIONCATALOG: [）
    ("default", "默认（原生功能）"),                                                        // 调用 （）
    ("disabled", "禁用此按键"),                                                          // 调用 （）
    ("dpi_cycle_up", "向上循环灵敏度等级"),                                                  // 调用 （）
    ("dpi_cycle_down", "向下循环灵敏度等级"),                                                // 调用 （）
    ("dpi_next", "下一灵敏度档"),                                                         // 调用 （）
    ("dpi_prev", "上一灵敏度档"),                                                         // 调用 （）
    ("key:ctrl+c", "复制 (Ctrl+C)"),                                                  // 调用 （）
    ("key:ctrl+v", "粘贴 (Ctrl+V)"),                                                  // 调用 （）
    ("key:ctrl+x", "剪切 (Ctrl+X)"),                                                  // 调用 （）
    ("key:alt+tab", "切换窗口 (Alt+Tab)"),                                              // 调用 （）
    ("key:win+d", "显示桌面 (Win+D)"),                                                  // 调用 （）
    ("key:win+l", "锁定屏幕 (Win+L)"),                                                  // 调用 （）
    ("media:vol_up", "音量 +"),                                                       // 调用 （）
    ("media:vol_down", "音量 −"),                                                     // 调用 （）
    ("media:mute", "静音切换"),                                                         // 调用 （）
    ("media:play_pause", "播放 / 暂停"),                                                // 调用 （）
    ("click:left", "模拟鼠标左键"),                                                       // 调用 （）
    ("click:right", "模拟鼠标右键"),                                                      // 调用 （）
];                                                                                  // 数组/列表结束

const LED_CATALOG: [(&str, &str, &str); 3] = [                                      // 调用 const LED_CATALOG: [（const LEDCATALOG: [）
    ("connection", "连接状态", "只有当设备连接到接收器时才会点亮并保持白色常亮。"),                             // 调用 （）
    ("battery", "电池状态", "根据当前电量显示：绿色 (100%)、黄色 (66%)、橙色 (33%)、红色 (0%)。"),           // 调用 （）
    ("charging", "仅电池警告", "始终保持熄灭，仅在设备需要充电时闪烁红色。"),                                 // 调用 （）
];                                                                                  // 数组/列表结束

fn normalize_bindings(                                                              // 私有函数 normalize_bindings：normalizebindings
    mut list: Vec<ButtonBindingDto>,                                                // 语句：mut list: Vec<ButtonBindingDto>,
    extra_ids: &[String],                                                           // 函数参数 extra_ids：extraids
) -> Vec<ButtonBindingDto> {                                                        // 参数/表达式列表结束
    for (id, _) in BTN_CATALOG.iter() {                                             // 遍历 BTN_CATALOG.iter()，逐项记为 (id, _)
        if !list.iter().any(|b| b.id == *id) {                                      // 若 !list.iter().any(|b| b.id == *id) 成立
            list.push(ButtonBindingDto { id: id.to_string(), action: "default".to_string() });  // list 追加 ButtonBindingDto { id: 到末尾
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    for id in extra_ids {                                                           // 遍历 extra_ids，逐项记为 id
        if !list.iter().any(|b| b.id == *id) {                                      // 若 !list.iter().any(|b| b.id == *id) 成立
            list.push(ButtonBindingDto { id: id.clone(), action: "default".to_string() });  // list 追加 ButtonBindingDto { id: 到末尾
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    list                                                                            // 语句：list
}                                                                                   // 当前代码块结束

fn action_label(code: &str) -> String {                                             // 私有函数 action_label：actionlabel
    ACTION_CATALOG.iter()                                                           // ACTION_CATALOG 创建借用迭代器
        .find(|(c, _)| *c == code)                                                  // find：查找首个匹配项
        .map(|(_, l)| l.to_string())                                                // map：逐项映射转换
        .unwrap_or_else(|| code.to_string())                                        // unwrap_or_else：失败时按闭包计算兜底值
}                                                                                   // 当前代码块结束

fn stage_button_draft(                                                              // 私有函数 stage_button_draft：档位按键draft
    store_status: ReadSignal<Option<StoreStatusDto>>,                               // 语句：store_status: ReadSignal<Option<StoreStatusDto>>,
    standard: &[ButtonBindingDto],                                                  // 函数参数 standard：standard
    hypershift: &[ButtonBindingDto],                                                // 函数参数 hypershift：hypershift
    led: &str,                                                                      // 函数参数 led：led
) {                                                                                 // 参数/表达式列表结束
    let key = store_status.get().map(|s| s.device_key).unwrap_or_default();         // 声明 key（键）：调用 get（获取）
    if let Ok(body) = serde_json::to_string(&ButtonConfigDto {                      // 若 serde_json::to_string(&ButtonConfigDto 成功，取出 body
        standard: standard.to_vec(),                                                // 调用 standard: standard.to_vec（to向量）
        hypershift: hypershift.to_vec(),                                            // 调用 hypershift: hypershift.to_vec（to向量）
        led_indicator: led.to_string(),                                             // 调用 led_indicator: led.to_string（to字符串）
    }) {                                                                            // 当前代码块结束
        unsaved_set(&key, "buttons", &body);                                        // 调用 unsaved_set（unsaved设置）
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

#[component]                                                                        // 编译器或框架属性
fn CustomPanel(                                                                     // 私有函数 CustomPanel：CustomPanel
    status: ReadSignal<Option<DeviceStatus>>,                                       // 语句：status: ReadSignal<Option<DeviceStatus>>,
    store_status: ReadSignal<Option<StoreStatusDto>>,                               // 语句：store_status: ReadSignal<Option<StoreStatusDto>>,
    set_toast: WriteSignal<Toast>,                                                  // 语句：set_toast: WriteSignal<Toast>,
) -> impl IntoView {                                                                // 参数/表达式列表结束
    let (standard, set_standard) = create_signal::<Vec<ButtonBindingDto>>(Vec::new());  // 调用 let（let）
    let (hypershift, set_hypershift) = create_signal::<Vec<ButtonBindingDto>>(Vec::new());  // 调用 let（let）
    let (led, set_led) = create_signal("battery".to_string());                      // 创建 Leptos 响应式信号 led 与写句柄 set_led，初值 "battery".to_string()
    let (layer, set_layer) = create_signal(0usize);                                 // 创建 Leptos 响应式信号 layer 与写句柄 set_layer，初值 0usize
    let (selected, set_selected) = create_signal("left".to_string());               // 创建 Leptos 响应式信号 selected 与写句柄 set_selected，初值 "left".to_string()
    let (hovered, set_hovered) = create_signal(String::new());                      // 创建 Leptos 响应式信号 hovered 与写句柄 set_hovered，初值 String::new()
    let (dirty, set_dirty) = create_signal(false);                                  // 创建 Leptos 响应式信号 dirty 与写句柄 set_dirty，初值 false
    let (img_meta, set_img_meta) = create_signal::<Option<MouseImageMetaDto>>(None);  // 调用 let（let）
    let (img_state, set_img_state) = create_signal("loading".to_string());          // 创建 Leptos 响应式信号 img_state 与写句柄 set_img_state，初值 "loading".to_string()
    let (img_version, set_img_version) = create_signal(js_sys::Date::now() as u32);  // 初值取页面加载时间戳，避免 WebView2 复用历史图片缓存
    let (layout, set_layout) = create_signal(default_button_layout());              // 创建 Leptos 响应式信号 layout 与写句柄 set_layout，初值 default_button_layout()

    // Download the official product render and the device-specific Synapse 4       // 下载 官方 产品 渲染图 并 device-specific 雷云 4
    // button diagram whenever the device identity changes. Both are cached         // 按钮 diagram 每当 设备 身份 变更 两者 是 已缓存
    // locally by the server.                                                       // locally 通过 服务端
    let device_identity = move || {                                                 // 声明 device_identity（设备identity）：move || {
        status                                                                      // 语句：status
            .get()                                                                  // get：安全读取 下标
            .map(|s| format!("{}:{:04x}", s.product_name, s.product_id))            // map：逐项映射转换
            .unwrap_or_default()                                                    // unwrap_or_default：失败时取类型默认值
    };                                                                              // 当前代码块结束
    create_effect(move |_| {                                                        // 调用 create_effect（createeffect）
        let _device = device_identity();                                            // 声明 _device（设备）：调用 device_identity（设备identity）
        let _ver = img_version.get();                                               // 声明 _ver（ver）：安全读取 下标
        let set_img_meta = set_img_meta;                                            // 声明 set_img_meta（设置图片元数据）：设置图片元数据
        let set_img_state = set_img_state;                                          // 声明 set_img_state（设置图片状态）：设置图片状态
        let set_layout = set_layout;                                                // 声明 set_layout（设置布局）：设置布局
        spawn_local(async move {                                                    // 在 WASM 当前线程启动异步任务
            set_img_state.set("loading".to_string());                               // 调用 set_img_state.set 处理结果
            if let Ok(l) = get_button_layout(false).await {                         // 若 get_button_layout(false).await 成功，取出 l
                set_layout.set(l);                                                  // 调用 set_layout.set 处理结果
            }                                                                       // 当前代码块结束
            match get_mouse_image_meta(false).await {                               // 按 get_mouse_image_meta(false).await 分支匹配
                Ok(meta) => {                                                       // 返回成功结果
                    set_img_meta.set(Some(meta));                                   // 调用 set_img_meta.set 处理结果
                    set_img_state.set("ready".to_string());                         // 调用 set_img_state.set 处理结果
                }                                                                   // 当前代码块结束
                Err(_) => {                                                         // 返回错误结果
                    set_img_meta.set(None);                                         // 调用 set_img_meta.set 处理结果
                    set_img_state.set("fallback".to_string());                      // 调用 set_img_state.set 处理结果
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
        });                                                                         // 当前代码块结束
    });                                                                             // 当前代码块结束

    let redownload = {                                                              // 声明 redownload（redownload）：{
        let set_img_meta = set_img_meta;                                            // 声明 set_img_meta（设置图片元数据）：设置图片元数据
        let set_img_state = set_img_state;                                          // 声明 set_img_state（设置图片状态）：设置图片状态
        let set_img_version = set_img_version;                                      // 声明 set_img_version（设置图片版本）：设置图片版本
        let set_layout = set_layout;                                                // 声明 set_layout（设置布局）：设置布局
        move |_| {                                                                  // 语句：move |_| {
            set_img_state.set("loading".to_string());                               // 调用 set_img_state.set 处理结果
            spawn_local(async move {                                                // 在 WASM 当前线程启动异步任务
                if let Ok(l) = get_button_layout(true).await {                      // 若 get_button_layout(true).await 成功，取出 l
                    set_layout.set(l);                                              // 调用 set_layout.set 处理结果
                }                                                                   // 当前代码块结束
                match get_mouse_image_meta(true).await {                            // 按 get_mouse_image_meta(true).await 分支匹配
                    Ok(meta) => {                                                   // 返回成功结果
                        set_img_meta.set(Some(meta));                               // 调用 set_img_meta.set 处理结果
                        set_img_version.update(|v| *v += 1);                        // 触发响应式信号更新
                        set_img_state.set("ready".to_string());                     // 调用 set_img_state.set 处理结果
                        show_toast(set_toast, "已重新下载鼠标图片与按键布局".to_string(), false);  // 调用 show_toast（showtoast）
                    }                                                               // 当前代码块结束
                    Err(e) => {                                                     // 返回错误结果
                        set_img_meta.set(None);                                     // 调用 set_img_meta.set 处理结果
                        set_img_state.set("fallback".to_string());                  // 调用 set_img_state.set 处理结果
                        show_toast(set_toast, format!("下载失败，使用默认图片：{e}"), true);    // 调用 show_toast（showtoast）
                    }                                                               // 当前代码块结束
                }                                                                   // 当前代码块结束
            });                                                                     // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    let layout_ids = move || {                                                      // 声明 layout_ids（布局ids）：move || {
        layout                                                                      // 语句：layout
            .get()                                                                  // get：安全读取 下标
            .buttons                                                                // 语句：.buttons
            .iter()                                                                 // iter：创建借用迭代器
            .map(|b| b.id.clone())                                                  // map：逐项映射转换
            .collect::<Vec<String>>()                                               // 调用 .collect::<Vec<String>>（collect::<Vec<String>>）
    };                                                                              // 当前代码块结束
    create_effect(move |_| {                                                        // 调用 create_effect（createeffect）
        let ids = layout_ids();                                                     // 声明 ids（ids）：调用 layout_ids（布局ids）
        let set_standard = set_standard;                                            // 声明 set_standard（设置standard）：设置standard
        let set_hypershift = set_hypershift;                                        // 声明 set_hypershift（设置hypershift）：设置hypershift
        let set_led = set_led;                                                      // 声明 set_led（设置led）：设置led
        spawn_local(async move {                                                    // 在 WASM 当前线程启动异步任务
            match get_buttons().await {                                             // 按 get_buttons().await 分支匹配
                Ok(cfg) => {                                                        // 返回成功结果
                    set_standard.set(normalize_bindings(cfg.standard, &ids));       // 调用 set_standard.set 处理结果
                    set_hypershift.set(normalize_bindings(cfg.hypershift, &ids));   // 调用 set_hypershift.set 处理结果
                    let led_code = if LED_CATALOG.iter().any(|(c, _, _)| *c == cfg.led_indicator) {  // 声明 led_code（led代码/编号）：调用 iter（iter）
                        cfg.led_indicator                                           // 语句：cfg.led_indicator
                    } else {                                                        // 否则执行备选分支
                        "battery".to_string()                                       // 字符串字面量条目
                    };                                                              // 当前代码块结束
                    set_led.set(led_code);                                          // 调用 set_led.set 处理结果
                }                                                                   // 当前代码块结束
                Err(e) => show_toast(set_toast, format!("读取按键配置失败：{e}"), true),     // 返回错误结果
            }                                                                       // 当前代码块结束
        });                                                                         // 当前代码块结束
    });                                                                             // 当前代码块结束

    let change_action = {                                                           // 声明 change_action（changeaction）：{
        let set_standard = set_standard;                                            // 声明 set_standard（设置standard）：设置standard
        let set_hypershift = set_hypershift;                                        // 声明 set_hypershift（设置hypershift）：设置hypershift
        move |id: String, action: String| {                                         // 语句：move |id: String, action: String| {
            let is_hs = layer.get() == 1;                                           // 声明 is_hs（ishs）：调用 get（获取）
            if is_hs {                                                              // 若 is_hs 成立
                set_hypershift.update(|v| {                                         // 触发响应式信号更新
                    if let Some(b) = v.iter_mut().find(|b| b.id == id) { b.action = action; }  // 若 v.iter_mut().find(|b| b.id == id) { b.action 为 Some，取出 b
                });                                                                 // 当前代码块结束
            } else {                                                                // 否则执行备选分支
                set_standard.update(|v| {                                           // 触发响应式信号更新
                    if let Some(b) = v.iter_mut().find(|b| b.id == id) { b.action = action; }  // 若 v.iter_mut().find(|b| b.id == id) { b.action 为 Some，取出 b
                });                                                                 // 当前代码块结束
            }                                                                       // 当前代码块结束
            stage_button_draft(store_status, &standard.get(), &hypershift.get(), &led.get());  // 调用 stage_button_draft（档位按键draft）
            set_dirty.set(true);                                                    // 调用 set_dirty.set 处理结果
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    let save = {                                                                    // 声明 save（保存）：{
        let standard = standard;                                                    // 声明 standard（standard）：standard
        let hypershift = hypershift;                                                // 声明 hypershift（hypershift）：hypershift
        let led = led;                                                              // 声明 led（led）：led
        let set_dirty = set_dirty;                                                  // 声明 set_dirty（设置dirty）：设置dirty
        move |_| {                                                                  // 语句：move |_| {
            let body = serde_json::to_string(&ButtonConfigDto {                     // 声明 body（请求体）：调用 serde_json::to_string（serdejson::to字符串）
                standard: standard.get(),                                           // 调用 standard: standard.get（获取）
                hypershift: hypershift.get(),                                       // 调用 hypershift: hypershift.get（获取）
                led_indicator: led.get(),                                           // 调用 led_indicator: led.get（获取）
            }).unwrap();                                                            // 当前代码块结束
            let device_key = store_status.get().map(|s| s.device_key).unwrap_or_default();  // 声明 device_key（设备键）：调用 get（获取）
            spawn_local(async move {                                                // 在 WASM 当前线程启动异步任务
                let res = put_empty("api/buttons", &body).await;                    // 声明 res（结果）：调用 put_empty（putempty）
                if res.is_ok() {                                                    // 若 res.is_ok() 成立
                    unsaved_clear(&device_key, Some("buttons"));                    // 调用 unsaved_clear（unsavedclear）
                }                                                                   // 当前代码块结束
                match res {                                                         // 按 res 分支匹配
                    Ok(_) => {                                                      // 返回成功结果
                        set_dirty.set(false);                                       // 调用 set_dirty.set 处理结果
                        show_toast(set_toast, "按键配置已保存".to_string(), false);        // 调用 show_toast（showtoast）
                    }                                                               // 当前代码块结束
                    Err(e) => show_toast(set_toast, format!("保存失败：{e}"), true),     // 返回错误结果
                }                                                                   // 当前代码块结束
            });                                                                     // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    let bindings = move || if layer.get() == 1 { hypershift.get() } else { standard.get() };  // 声明 bindings（bindings）：调用 get（获取）
    let action_of = move |id: &str| -> String {                                     // 声明 action_of（actionof）：move |id: &str| -> String {
        bindings().iter().find(|b| b.id == id).map(|b| b.action.clone()).unwrap_or_else(|| "default".to_string())  // 调用 bindings（bindings）
    };                                                                              // 当前代码块结束

    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <div class="custom-page">                                                   // div 元素标签开始
            <div class="syn-card">                                                  // div 元素标签开始
                <div class="syn-title">"按键分配" <span class="poll-hint">"Button Mapping"</span></div>  // div 元素标签开始
                <div class="syn-sub">"点击鼠标上的按键或左侧名称进行选中，在下方为其指定功能。"</div>           // div 元素标签开始

                <div class="key-mode-switch">                                       // div 元素标签开始
                    <button class:on=move || layer.get() == 0 on:click=move |_| set_layer.set(0)>"标准"</button>  // button 元素标签开始
                    <button class:on=move || layer.get() == 1 on:click=move |_| set_layer.set(1)>"Hypershift"</button>  // button 元素标签开始
                </div>                                                              // 结束 div 元素标签
                <div class="key-mode-note">                                         // div 元素标签开始
                    {move || if layer.get() == 1 {                                  // 调用 {move || if layer.get（获取）
                        "Hypershift：按住侧键并点击其他按键时触发的第二套功能。"                          // 字符串字面量条目
                    } else {                                                        // 否则执行备选分支
                        "标准：鼠标常规按键的默认功能层。"                                          // 字符串字面量条目
                    }}                                                              // 当前代码块结束
                </div>                                                              // 结束 div 元素标签

                {move || {                                                          // 语句：{move || {
                    let l = layout.get();                                           // 声明 l（l）：安全读取 下标
                    let s = 230.0 / l.cvs_w.max(1.0);                               // 声明 s（s）：取较大值
                    let canvas_left = 72.0;                                         // 声明 canvas_left（canvasleft）：72.0
                    let canvas_top = (280.0 - l.cvs_h * s).max(0.0) / 2.0;          // 声明 canvas_top（canvastop）：调用 （）
                    let canvas_w = l.cvs_w * s;                                     // 声明 canvas_w（canvasw）：l.cvs_w * s
                    let canvas_h = l.cvs_h * s;                                     // 声明 canvas_h（canvash）：l.cvs_h * s
                    let photo_h_px = l.cvs_h * 0.79 * s;                            // 声明 photo_h_px（photohpx）：l.cvs_h * 0.79 * s
                    let photo_w_px = photo_h_px * (164.0 / 326.0);                  // 声明 photo_w_px（photowpx）：调用 photo_h_px *（photohpx *）
                    let photo_left_px = canvas_left + (canvas_w - photo_w_px) / 2.0;  // 声明 photo_left_px（photoleftpx）：调用 canvas_left +（canvasleft +）
                    let photo_top_px = canvas_top + (canvas_h - photo_h_px) / 2.0;  // 声明 photo_top_px（phototoppx）：调用 canvas_top +（canvastop +）
                    let label_right_x = canvas_left + canvas_w + 4.0;               // 声明 label_right_x（labelrightX 轴）：canvas_left + canvas_w + 4.0
                    let label_right_w = (414.0 - label_right_x).max(106.0);         // 声明 label_right_w（labelrightw）：取较大值
                    let diagram_style = format!(                                    // 声明 diagram_style（diagram样式）：格式化生成字符串
                        "--line-active:{};--line-hyper:{}",                         // 字符串字面量条目
                        l.active_color, l.hyper_color                               // 语句：l.active_color, l.hyper_color
                    );                                                              // 参数/表达式列表结束
                    let svg_style = format!(                                        // 声明 svg_style（svg样式）：格式化生成字符串
                        "left:{canvas_left}px;top:{canvas_top}px;width:{canvas_w}px;height:{canvas_h}px"  // 字符串字面量条目
                    );                                                              // 参数/表达式列表结束
                    let viewbox = format!("0 0 {} {}", l.cvs_w, l.cvs_h);           // 声明 viewbox（viewbox）：格式化生成字符串
                    let photo_style = format!(                                      // 声明 photo_style（photo样式）：格式化生成字符串
                        "left:{photo_left_px}px;top:{photo_top_px}px;width:{photo_w_px}px;height:{photo_h_px}px"  // 字符串字面量条目
                    );                                                              // 参数/表达式列表结束
                    let img_ver = img_version.get();                                // 声明 img_ver（图片ver）：安全读取 下标
                    let img_src = if img_meta.get().is_some() {                     // 声明 img_src（图片来源）：调用 get（获取）
                        format!("/api/mouse-image?v={img_ver}")                     // 格式化生成字符串
                    } else {                                                        // 否则执行备选分支
                        format!("/mouse.png?v={img_ver}")                           // 回退图同样带版本号，绕开 WebView2 旧缓存
                    };                                                              // 当前代码块结束
                    view! {                                                         // Leptos 视图宏：声明响应式 DOM 结构
                        <div class="mouse-diagram" class:hyper=move || layer.get() == 1 style=diagram_style>  // div 元素标签开始
                            <div class="dim-corner"></div>                          // div 元素标签开始
                            <div class="mouse-photo" style=photo_style>             // div 元素标签开始
                                <img src=img_src alt="鼠标按键示意图" />                   // img 元素标签开始
                            </div>                                                  // 结束 div 元素标签
                            <svg class="callout-lines" attr:viewBox=viewbox style=svg_style aria-hidden="true">  // svg 元素标签开始
                                {l.buttons.iter().map(|b| {                         // 调用 {l.buttons.iter（iter）
                                    let id = b.id.clone();                          // 声明 id（标识）：创建副本
                                    let id_sel = id.clone();                        // 声明 id_sel（标识sel）：创建副本
                                    let id_lit = id.clone();                        // 声明 id_lit（标识lit）：创建副本
                                    let id_click = id.clone();                      // 声明 id_click（标识click）：创建副本
                                    let id_enter = id.clone();                      // 声明 id_enter（标识enter）：创建副本
                                    let start_x = if b.side == "left" { l.x_left } else { l.x_right };  // 声明 start_x（startX 轴）：if b.side == "left" { l.x_left } else { l.x_right }
                                    let start_y = l.y_start + l.dot_gap * b.row as f64;  // 声明 start_y（startY 轴）：l.y_start + l.dot_gap * b.row as f64
                                    let elbow_x = if b.side == "left" {             // 声明 elbow_x（elbowX 轴）：if b.side == "left" {
                                        l.x_left + l.line_length                    // 语句：l.x_left + l.line_length
                                    } else {                                        // 否则执行备选分支
                                        l.x_right - l.line_length                   // 语句：l.x_right - l.line_length
                                    };                                              // 当前代码块结束
                                    let end_x = b.x + 3.0 * l.dot_radius;           // 声明 end_x（endX 轴）：b.x + 3.0 * l.dot_radius
                                    let end_y = b.y + l.dot_radius;                 // 声明 end_y（endY 轴）：b.y + l.dot_radius
                                    let path = format!(                             // 声明 path（路径）：格式化生成字符串
                                        "M {} {} L {} {} L {} {}",                  // 字符串字面量条目
                                        start_x, start_y, elbow_x, start_y, end_x, end_y  // 语句：start_x, start_y, elbow_x, start_y, end_x, end_y
                                    );                                              // 参数/表达式列表结束
                                    let start_cy = start_y.to_string();             // 声明 start_cy（startcy）：转为 String
                                    let start_cx = start_x.to_string();             // 声明 start_cx（startcx）：转为 String
                                    let end_cx = end_x.to_string();                 // 声明 end_cx（endcx）：转为 String
                                    let end_cy = end_y.to_string();                 // 声明 end_cy（endcy）：转为 String
                                    let dot_r = l.dot_radius.to_string();           // 声明 dot_r（dotr）：转为 String
                                    let sel_r = l.circle_radius.to_string();        // 声明 sel_r（selr）：转为 String
                                    let hit_cx = b.x.to_string();                   // 声明 hit_cx（hitcx）：转为 String
                                    let hit_cy = b.y.to_string();                   // 声明 hit_cy（hitcy）：转为 String
                                    let disabled = !b.enabled;                      // 声明 disabled（disabled）：!b.enabled
                                    view! {                                         // Leptos 视图宏：声明响应式 DOM 结构
                                        <g class="callout-line"                     // g 元素标签开始
                                            class:disabled=disabled                 // 语句：class:disabled=disabled
                                            class:sel=move || selected.get() == id_sel  // 调用 class:sel=move || selected.get（获取）
                                            class:lit=move || hovered.get() == id_lit>  // 调用 class:lit=move || hovered.get（获取）
                                            <path attr:d=path />                    // path 元素标签开始
                                            <circle attr:cx=start_cx attr:cy=start_cy.clone() attr:r=dot_r.clone() />  // circle 元素标签开始
                                            <circle attr:cx=end_cx.clone() attr:cy=end_cy.clone() attr:r=dot_r.clone() />  // circle 元素标签开始
                                            <circle class="sel-ring" attr:cx=end_cx attr:cy=end_cy attr:r=sel_r />  // circle 元素标签开始
                                            <circle class="hotspot-svg" attr:cx=hit_cx attr:cy=hit_cy attr:r="18"  // circle 元素标签开始
                                                on:mouseenter=move |_| set_hovered.set(id_enter.clone())  // 调用 on:mouseenter=move |_| set_hovered.s（设置）
                                                on:mouseleave=move |_| set_hovered.set(String::new())  // 调用 on:mouseleave=move |_| set_hovered.s（设置）
                                                on:click=move |_| set_selected.set(id_click.clone()) />  // 调用 on:click=move |_| set_selected.set（设置）
                                        </g>                                        // 结束 g 元素标签
                                    }                                               // 当前代码块结束
                                }).collect_view()}                                  // 当前代码块结束
                            </svg>                                                  // 结束 svg 元素标签
                            {l.buttons.iter().filter(|b| b.side == "left").map(|b| {  // 调用 {l.buttons.iter（iter）
                                let id = b.id.clone();                              // 声明 id（标识）：创建副本
                                let id_sel = id.clone();                            // 声明 id_sel（标识sel）：创建副本
                                let id_lit = id.clone();                            // 声明 id_lit（标识lit）：创建副本
                                let id_click = id.clone();                          // 声明 id_click（标识click）：创建副本
                                let id_enter = id.clone();                          // 声明 id_enter（标识enter）：创建副本
                                let top = canvas_top + (l.y_start + l.dot_gap * b.row as f64 + 4.0) * s;  // 声明 top（top）：调用 canvas_top +（canvastop +）
                                let style = format!("left:0px;top:{top}px;width:{}px;text-align:right", canvas_left);  // 声明 style（样式）：格式化生成字符串
                                let disabled = !b.enabled;                          // 声明 disabled（disabled）：!b.enabled
                                view! {                                             // Leptos 视图宏：声明响应式 DOM 结构
                                    <button class="callout-label left" class:disabled=disabled  // button 元素标签开始
                                        class:sel=move || selected.get() == id_sel  // 调用 class:sel=move || selected.get（获取）
                                        class:lit=move || hovered.get() == id_lit   // 调用 class:lit=move || hovered.get（获取）
                                        style=style                                 // 将 样式 赋给 style
                                        on:mouseenter=move |_| set_hovered.set(id_enter.clone())  // 调用 on:mouseenter=move |_| set_hovered.s（设置）
                                        on:mouseleave=move |_| set_hovered.set(String::new())  // 调用 on:mouseleave=move |_| set_hovered.s（设置）
                                        on:click=move |_| set_selected.set(id_click.clone())>{b.label.clone()}</button>  // 调用 on:click=move |_| set_selected.set（设置）
                                }                                                   // 当前代码块结束
                            }).collect_view()}                                      // 当前代码块结束
                            {l.buttons.iter().filter(|b| b.side == "right").map(|b| {  // 调用 {l.buttons.iter（iter）
                                let id = b.id.clone();                              // 声明 id（标识）：创建副本
                                let id_sel = id.clone();                            // 声明 id_sel（标识sel）：创建副本
                                let id_lit = id.clone();                            // 声明 id_lit（标识lit）：创建副本
                                let id_click = id.clone();                          // 声明 id_click（标识click）：创建副本
                                let id_enter = id.clone();                          // 声明 id_enter（标识enter）：创建副本
                                let top = canvas_top + (l.y_start + l.dot_gap * b.row as f64 + 4.0) * s;  // 声明 top（top）：调用 canvas_top +（canvastop +）
                                let style = format!("left:{label_right_x}px;top:{top}px;width:{label_right_w}px;text-align:left");  // 声明 style（样式）：格式化生成字符串
                                let disabled = !b.enabled;                          // 声明 disabled（disabled）：!b.enabled
                                view! {                                             // Leptos 视图宏：声明响应式 DOM 结构
                                    <button class="callout-label right" class:disabled=disabled  // button 元素标签开始
                                        class:sel=move || selected.get() == id_sel  // 调用 class:sel=move || selected.get（获取）
                                        class:lit=move || hovered.get() == id_lit   // 调用 class:lit=move || hovered.get（获取）
                                        style=style                                 // 将 样式 赋给 style
                                        on:mouseenter=move |_| set_hovered.set(id_enter.clone())  // 调用 on:mouseenter=move |_| set_hovered.s（设置）
                                        on:mouseleave=move |_| set_hovered.set(String::new())  // 调用 on:mouseleave=move |_| set_hovered.s（设置）
                                        on:click=move |_| set_selected.set(id_click.clone())>{b.label.clone()}</button>  // 调用 on:click=move |_| set_selected.set（设置）
                                }                                                   // 当前代码块结束
                            }).collect_view()}                                      // 当前代码块结束
                        </div>                                                      // 结束 div 元素标签
                    }                                                               // 当前代码块结束
                }}                                                                  // 当前代码块结束
                <div class="mouse-image-info">                                      // div 元素标签开始
                    <span class="mouse-image-label">                                // span 元素标签开始
                        {move || match img_state.get().as_str() {                   // 调用 {move || match img_state.get（获取）
                            "loading" => "正在联网获取对应鼠标图片…".to_string(),               // 字符串字面量条目
                            "ready" => {                                            // 字符串字面量条目
                                let m = img_meta.get();                             // 声明 m（m）：安全读取 下标
                                match m {                                           // 按 m 分支匹配
                                    Some(m) => {                                    // 构造 Some 值
                                        let source = if !m.source.is_empty() {      // 声明 source（来源）：调用 is_empty（isempty）
                                            m.source.clone()                        // 调用 m.source.clone（clone）
                                        } else if m.url.contains("apps.razer.com") {  // 否则若 m.url.contains("apps.razer.com") 成立
                                            "雷云官方图".to_string()                     // 字符串字面量条目
                                        } else {                                    // 否则执行备选分支
                                            "官网产品图".to_string()                     // 字符串字面量条目
                                        };                                          // 当前代码块结束
                                        format!(                                    // 格式化生成字符串
                                            "{} · {} · {}",                         // 字符串字面量条目
                                            m.model,                                // 语句：m.model,
                                            source,                                 // 语句：source,
                                            if m.cached { "本地缓存" } else { "已下载" }   // 若 m.cached { "本地缓存" } else { "已下载" } 成立
                                        )                                           // 参数/表达式列表结束
                                    }                                               // 当前代码块结束
                                    None => "已加载鼠标图片".to_string(),                  // 分支 None 返回 调用 to_string（to字符串）
                                }                                                   // 当前代码块结束
                            }                                                       // 当前代码块结束
                            _ => "使用内置示意图".to_string(),                             // 分支 _ 返回 调用 to_string（to字符串）
                        }}                                                          // 当前代码块结束
                    </span>                                                         // 结束 span 元素标签
                    <button class="mini-btn" on:click=redownload>"重新下载"</button>    // button 元素标签开始
                </div>                                                              // 结束 div 元素标签

                <div class="key-editor">                                            // div 元素标签开始
                    <div class="key-editor-head">                                   // div 元素标签开始
                        <span>"当前按键：" <strong>{move || {                            // span 元素标签开始
                            let id = selected.get();                                // 声明 id（标识）：安全读取 下标
                            layout.get().buttons.iter().find(|b| b.id == id)        // layout 安全读取 ).buttons.iter().find(
                                .map(|b| b.label.clone())                           // map：逐项映射转换
                                .or_else(|| BTN_CATALOG.iter().find(|(i, _)| *i == id).map(|(_, l)| l.to_string()))  // 链式调用 or_else
                                .unwrap_or_else(|| "左键单击".to_string())              // unwrap_or_else：失败时按闭包计算兜底值
                        }}</strong></span>                                          // 当前代码块结束
                        <span class="poll-hint">{move || if layer.get() == 1 { "Hypershift" } else { "标准" }}</span>  // span 元素标签开始
                    </div>                                                          // 结束 div 元素标签
                    <label class="field">"功能"</label>                               // label 元素标签开始
                    <select class="key-select" prop:value=move || action_of(&selected.get())  // select 元素标签开始
                        on:change=move |ev| {                                       // 语句：on:change=move |ev| {
                            let action = event_target_value(&ev);                   // 声明 action（action）：调用 event_target_value（事件target值）
                            change_action(selected.get(), action);                  // 调用 change_action（changeaction）
                        }                                                           // 当前代码块结束
                    >                                                               // 语句：>
                        {ACTION_CATALOG.iter().map(|(code, label)| view! {          // 调用 {ACTION_CATALOG.iter（iter）
                            <option value=*code>{*label}</option>                   // option 元素标签开始
                        }).collect_view()}                                          // 当前代码块结束
                    </select>                                                       // 结束 select 元素标签
                    <div class="key-current">                                       // div 元素标签开始
                        "当前绑定：" <strong>{move || action_label(&action_of(&selected.get()))}</strong>  // 字符串字面量条目
                    </div>                                                          // 结束 div 元素标签
                </div>                                                              // 结束 div 元素标签
            </div>                                                                  // 结束 div 元素标签

            <div class="syn-card">                                                  // div 元素标签开始
                <div class="syn-title">"LED 指示灯" <span class="poll-hint">"Indicator"</span></div>  // div 元素标签开始
                <div class="syn-sub">"选择接收器上的 LED 指示灯所传达的信息："</div>                 // div 元素标签开始
                <div class="led-options">                                           // div 元素标签开始
                    {LED_CATALOG.iter().map(|(code, label, desc)| {                 // 调用 {LED_CATALOG.iter（iter）
                        let code = code.to_string();                                // 声明 code（代码/编号）：转为 String
                        let code_cls = code.clone();                                // 声明 code_cls（代码/编号cls）：创建副本
                        let code_chk = code.clone();                                // 声明 code_chk（代码/编号chk）：创建副本
                        let code_val = code.clone();                                // 声明 code_val（代码/编号值）：创建副本
                        let code_draft = code.clone();                              // 声明 code_draft（代码/编号draft）：创建副本
                        view! {                                                     // Leptos 视图宏：声明响应式 DOM 结构
                            <label class="led-option" class:on=move || led.get() == code_cls>  // label 元素标签开始
                                <input type="radio" name="led-indicator" value=code_val  // input 元素标签开始
                                    prop:checked=move || led.get() == code_chk      // 调用 prop:checked=move || led.get（获取）
                                    on:change=move |_| {                            // 语句：on:change=move |_| {
                                        set_led.set(code.clone());                  // 调用 set_led.set 处理结果
                                        stage_button_draft(store_status, &standard.get(), &hypershift.get(), &code_draft);  // 调用 stage_button_draft（档位按键draft）
                                        set_dirty.set(true);                        // 调用 set_dirty.set 处理结果
                                    } />                                            // 当前代码块结束
                                <span class="led-text">                             // span 元素标签开始
                                    <span class="led-label">{*label}</span>         // span 元素标签开始
                                    <span class="led-desc">{*desc}</span>           // span 元素标签开始
                                </span>                                             // 结束 span 元素标签
                            </label>                                                // 结束 label 元素标签
                        }                                                           // 当前代码块结束
                    }).collect_view()}                                              // 当前代码块结束
                </div>                                                              // 结束 div 元素标签
            </div>                                                                  // 结束 div 元素标签

            <div class="custom-save">                                               // div 元素标签开始
                <button class="btn primary" on:click=save>"保存按键配置"</button>         // button 元素标签开始
                {move || if dirty.get() { view! { <span class="dirty-mark">"有未保存的更改"</span> }.into_view() } else { view! {}.into_view() }}  // 调用 {move || if dirty.get（获取）
            </div>                                                                  // 结束 div 元素标签
            <p class="syn-note">"按键绑定与 LED 偏好保存在本地配置；当前设备固件未开放按键映射写入，功能码先按配置存储。"</p>  // p 元素标签开始
        </div>                                                                      // 结束 div 元素标签
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

// ---------- App shell ----------                                                  // 代码说明注释

#[component]                                                                        // 编译器或框架属性
fn App() -> impl IntoView {                                                         // 私有函数 App：应用
    // Optional deep link: ?tab=1 DPI, 2 polling, 3 lighting, 4 settings, 5 custom keys.  // 可选 deep link ?页签=1 DPI 2 轮询 3 灯效 4 settings 5 custom 按键
    let initial_tab = web_sys::window()                                             // 声明 initial_tab（initialtab）：调用 web_sys::window（websys::window）
        .and_then(|w| w.location().search().ok())                                   // 链式调用 and_then
        .and_then(|q| {                                                             // 调用 .and_then（andthen）
            q.trim_start_matches('?')                                               // 调用 q.trim_start_matches 处理结果
                .split('&')                                                         // split：按 '&' 切分
                .find(|part| part.starts_with("tab="))                              // find：查找首个匹配项
                .and_then(|part| part[4..].parse::<usize>().ok())                   // 链式调用 and_then
        })                                                                          // 当前代码块结束
        .filter(|raw| *raw <= 5)                                                    // filter：按条件过滤
        .unwrap_or(0);                                                              // unwrap_or：失败时退回 0
    let (tab, set_tab) = create_signal(initial_tab);                                // 创建 Leptos 响应式信号 tab 与写句柄 set_tab，初值 initial_tab
    // Sensitivity-level toggle lives above the tab view so switching tabs          // Sensitivity-level 切换 lives above 页签 view 因此 switching tabs
    // never resets the user's single-stage choice back to ON.                      // 从不 resets user的 单档 choice 回 到 在
    let (dpi_levels_on, set_dpi_levels_on) = create_signal(true);                   // 创建 Leptos 响应式信号 dpi_levels_on 与写句柄 set_dpi_levels_on，初值 true
    let dpi_levels_loaded = Rc::new(RefCell::new(String::new()));                   // 声明 dpi_levels_loaded（DPI 灵敏度levelsloaded）：调用 Rc::new（Rc::new）
    let (status, set_status) = create_signal::<Option<DeviceStatus>>(None);         // 调用 let（let）
    let (settings, set_settings) = create_signal::<Option<SettingsDto>>(None);      // 调用 let（let）
    let (store_status, set_store_status) = create_signal::<Option<StoreStatusDto>>(None);  // 调用 let（let）
    let (toast, set_toast) = create_signal::<Toast>(None);                          // 调用 let（let）
    // Incrementing this signal triggers a reload. Copy type => no Rc move issues.  // Incrementing 此 signal triggers 重新加载 复制 type => 无 Rc 移动 issues.
    let (reload_sig, set_reload_sig) = create_signal(0u32);                         // 创建 Leptos 响应式信号 reload_sig 与写句柄 set_reload_sig，初值 0u32

    create_effect(move |_| {                                                        // 调用 create_effect（createeffect）
        let _tick = reload_sig.get(); // track                                      // 声明 _tick（tick）：安全读取 下标
        let set_status = set_status;                                                // 声明 set_status（设置状态）：设置状态
        let set_settings = set_settings;                                            // 声明 set_settings（设置设置）：设置设置
        let set_store_status = set_store_status;                                    // 声明 set_store_status（设置存储状态）：设置存储状态
        spawn_local(async move {                                                    // 在 WASM 当前线程启动异步任务
            if let Ok(s) = get_status().await {                                     // 若 get_status().await 成功，取出 s
                set_status.set(Some(s));                                            // 调用 set_status.set 处理结果
            }                                                                       // 当前代码块结束
            if let Ok(s) = get_settings().await {                                   // 若 get_settings().await 成功，取出 s
                set_settings.set(Some(s));                                          // 调用 set_settings.set 处理结果
            }                                                                       // 当前代码块结束
            // On device attach, initialize UnsavedManager for that device's key.   // 在 设备 attach initialize UnsavedManager 为 该 设备的 键
            if let Ok(st) = get_store_status().await {                              // 若 get_store_status().await 成功，取出 st
                let prev = local_storage()                                          // 声明 prev（prev）：调用 local_storage（本地storage）
                    .and_then(|s| s.get_item(UNSAVED_DEVICE_KEY).ok().flatten())    // 链式调用 and_then
                    .unwrap_or_default();                                           // unwrap_or_default：失败时取类型默认值
                if prev != st.device_key {                                          // 若 prev != st.device_key 成立
                    unsaved_init(&st.device_key);                                   // 调用 unsaved_init（unsaved初始化）
                    unsaved_before_unload();                                        // 调用 unsaved_before_unload（unsavedbeforeunload）
                }                                                                   // 当前代码块结束
                set_store_status.set(Some(st));                                     // 调用 set_store_status.set 处理结果
            }                                                                       // 当前代码块结束
        });                                                                         // 当前代码块结束
    });                                                                             // 当前代码块结束

    // Restore the per-device sensitivity-level choice once the serial is known.    // 恢复 按设备 sensitivity-level choice once 序列号 是 已知
    {                                                                               // 语句：{
        let set_dpi_levels_on = set_dpi_levels_on;                                  // 声明 set_dpi_levels_on（设置DPI 灵敏度levelson）：设置DPI 灵敏度levelson
        let dpi_levels_loaded = dpi_levels_loaded.clone();                          // 声明 dpi_levels_loaded（DPI 灵敏度levelsloaded）：创建副本
        create_effect(move |_| {                                                    // 调用 create_effect（createeffect）
            if let Some(s) = status.get() {                                         // 若 status.get() 为 Some，取出 s
                let serial = s.serial.as_deref().unwrap_or_default();               // 声明 serial（序列号）：失败时取类型默认值
                if !serial.is_empty() && dpi_levels_loaded.borrow().as_str() != serial {  // 若 !serial.is_empty() && dpi_levels_loaded.borrow().as_st 成立
                    *dpi_levels_loaded.borrow_mut() = serial.to_string();           // 调用 *dpi_levels_loaded.borrow_mut（borrowmut）
                    let on = s.dpi_levels_enabled;                                  // 声明 on（on）：s.dpi_levels_enabled
                    set_dpi_levels_on.set(on);                                      // 调用 set_dpi_levels_on.set 处理结果
                    save_dpi_levels_pref(serial, on);                               // 调用 save_dpi_levels_pref（保存DPI 灵敏度levelspref）
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
        });                                                                         // 当前代码块结束
    }                                                                               // 当前代码块结束

    // Lightweight status poll: only updates signals when the snapshot changes,     // Lightweight 状态码 poll 仅 更新 signals 当…时 快照 变更
    // so external DPI / active-stage changes (Synapse or the physical DPI key)     // 因此 外部 DPI / active-stage 变更 (雷云 或 物理 DPI 键)
    // show up without reloading the page or polling disk.                          // 显示 向上 无需 reloading page 或 轮询 disk.
    {                                                                               // 语句：{
        let set_status = set_status;                                                // 声明 set_status（设置状态）：设置状态
        spawn_local(async move {                                                    // 在 WASM 当前线程启动异步任务
            loop {                                                                  // 无限循环，等待内部条件退出
                let _ = JsFuture::from(js_sys::Promise::new(&mut |resolve, _| {     // 声明 _（_）：调用 JsFuture::from（JsFuture::from）
                    let cb = wasm_bindgen::closure::Closure::once_into_js(move || {  // 声明 cb（cb）：调用 wasm_bindgen::closure::Closure::once_into_js（wasmbindgen::closure::Closure::onceintojs）
                        let _ = resolve.call0(&wasm_bindgen::JsValue::NULL);        // 声明 _（_）：调用 call0（call0）
                    });                                                             // 当前代码块结束
                    if let Some(w) = web_sys::window() {                            // 若 web_sys::window() 为 Some，取出 w
                        let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(  // 声明 _（_）：调用 set_timeout_with_callback_and_timeout_and_arguments_0（设置超时withcallbackand超时andarguments0）
                            cb.unchecked_ref(),                                     // 调用 cb.unchecked_ref 处理结果
                            2000,                                                   // 枚举值或表项编号
                        );                                                          // 参数/表达式列表结束
                    }                                                               // 当前代码块结束
                }))                                                                 // 当前代码块结束
                .await;                                                             // 异步等待该 Future 完成
                if let Ok(s) = get_status().await {                                 // 若 get_status().await 成功，取出 s
                    let next = serde_json::to_string(&s).unwrap_or_default();       // 声明 next（next）：失败时取类型默认值
                    let prev = status                                               // 声明 prev（prev）：状态
                        .get()                                                      // get：安全读取 下标
                        .and_then(|p| serde_json::to_string(&p).ok())               // 链式调用 and_then
                        .unwrap_or_default();                                       // unwrap_or_default：失败时取类型默认值
                    if next != prev {                                               // 若 next != prev 成立
                        set_status.set(Some(s));                                    // 调用 set_status.set 处理结果
                    }                                                               // 当前代码块结束
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
        });                                                                         // 当前代码块结束
    }                                                                               // 当前代码块结束

    // The lighting tab (id 3) is only exposed when the connected hardware          // 灯效 页签 (ID 3) 是 仅 exposed 当…时 已连接 硬件
    // actually has LEDs; the other tab ids stay stable when it is hidden.          // actually 具有 LED 灯 其他 页签 ids stay stable 当…时 它 是 隐藏
    let has_lighting = move || status.get().map(|s| s.has_lighting).unwrap_or(true);  // 声明 has_lighting（has灯效）：调用 get（获取）
    let tabs = move || {                                                            // 声明 tabs（tabs）：move || {
        let all = [(0usize, "概述"), (1, "DPI"), (2, "轮询率"), (3, "灯效"), (5, "自定义"), (4, "设置")];  // 声明 all（all）：调用 [（[）
        all.into_iter()                                                             // all 创建所有权迭代器
            .filter(|(id, _)| *id != 3 || has_lighting())                           // filter：按条件过滤
            .collect::<Vec<_>>()                                                    // 调用 .collect::<Vec<_>>（collect::<Vec<>>）
    };                                                                              // 当前代码块结束

    view! {                                                                         // Leptos 视图宏：声明响应式 DOM 结构
        <div class="app">                                                           // div 元素标签开始
            <div class="header">                                                    // div 元素标签开始
                <div class="logo">"R"</div>                                         // div 元素标签开始
                <div>                                                               // div 元素标签开始
                    <h1>"WinRazer 控制台"</h1>                                         // h1 元素标签开始
                    <div class="sub">"游戏感知智能轮询 · 低开销高性能"</div>                      // div 元素标签开始
                </div>                                                              // 结束 div 元素标签
                <div class="spacer"></div>                                          // div 元素标签开始
                <span class="badge"                                                 // span 元素标签开始
                    class:sim=move || status.get().map(|s| s.simulated).unwrap_or(false)  // 调用 class:sim=move || status.get（获取）
                    class:live=move || status.get().map(|s| !s.simulated).unwrap_or(false)  // 调用 class:live=move || status.get（获取）
                >                                                                   // 语句：>
                    {move || match status.get() {                                   // 调用 {move || match status.get（获取）
                        Some(s) if s.simulated => "模拟模式".to_string(),               // 构造 Some 值
                        Some(_) => "设备已连接".to_string(),                             // 构造 Some 值
                        None => "连接中…".to_string(),                                 // 分支 None 返回 调用 to_string（to字符串）
                    }}                                                              // 当前代码块结束
                </span>                                                             // 结束 span 元素标签
            </div>                                                                  // 结束 div 元素标签

            <div class="tabs">                                                      // div 元素标签开始
                {move || tabs().into_iter().map(|(id, label)| {                     // 调用 {move || tabs（{move || tabs）
                    let set_tab = set_tab;                                          // 声明 set_tab（设置tab）：设置tab
                    view! {                                                         // Leptos 视图宏：声明响应式 DOM 结构
                        <button class="tab" class:active=move || tab.get() == id    // button 元素标签开始
                            on:click=move |_| set_tab.set(id)>{label}</button>      // 调用 on:click=move |_| set_tab.set（设置）
                    }                                                               // 当前代码块结束
                }).collect_view()}                                                  // 当前代码块结束
                <div class="tab-battery"><BatteryBadge status=status /></div>       // div 元素标签开始
            </div>                                                                  // 结束 div 元素标签

            <div class="page-wrap">                                                 // div 元素标签开始
                {move || match tab.get() {                                          // 调用 {move || match tab.get（获取）
                    0 => view! { <Dashboard status=status set_toast=set_toast reload=set_reload_sig set_tab=set_tab /> }.into_view(),  // 分支 0 返回 view! { <Dashboard status=status set_toast=set_toast ...
                    1 => view! { <DpiPanel status=status set_toast=set_toast reload=set_reload_sig levels_on=dpi_levels_on set_levels_on=set_dpi_levels_on /> }.into_view(),  // 分支 1 返回 view! { <DpiPanel status=status set_toast=set_toast r...
                    2 => view! { <PollingPanel status=status settings=settings store_status=store_status set_toast=set_toast reload=set_reload_sig /> }.into_view(),  // 分支 2 返回 view! { <PollingPanel status=status settings=settings...
                    3 if has_lighting() => view! { <LightingPanel set_toast=set_toast reload=set_reload_sig /> }.into_view(),  // 调用 3 if has_lighting（3 if has灯效）
                    4 => view! { <SettingsPanel status=status settings=settings store_status=store_status set_toast=set_toast reload=set_reload_sig /> }.into_view(),  // 分支 4 返回 view! { <SettingsPanel status=status settings=setting...
                    5 => view! { <CustomPanel status=status store_status=store_status set_toast=set_toast /> }.into_view(),  // 分支 5 返回 view! { <CustomPanel status=status store_status=store...
                    _ => view! { <Dashboard status=status set_toast=set_toast reload=set_reload_sig set_tab=set_tab /> }.into_view(),  // 分支 _ 返回 view! { <Dashboard status=status set_toast=set_toast ...
                }}                                                                  // 当前代码块结束
            </div>                                                                  // 结束 div 元素标签

            {move || match toast.get() {                                            // 调用 {move || match toast.get（获取）
                Some((msg, is_err)) => view! {                                      // 构造 Some 值
                    <div class="toast" class:err=is_err>{msg}</div>                 // div 元素标签开始
                }.into_view(),                                                      // 当前代码块结束
                None => view! {}.into_view(),                                       // 分支 None 返回 调用 into_view（intoview）
            }}                                                                      // 当前代码块结束
        </div>                                                                      // 结束 div 元素标签
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

fn main() {                                                                         // 私有函数 main：主入口
    console_error_panic_hook::set_once();                                           // 调用 console_error_panic_hook::set_once（console错误panichook::setonce）
    mount_to_body(|| view! { <App /> });                                            // 调用 mount_to_body（mountto请求体）
}                                                                                   // 当前代码块结束
