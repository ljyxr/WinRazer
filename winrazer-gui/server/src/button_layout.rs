// SPDX-License-Identifier: GPL-2.0-or-later
// Resolve the exact Synapse 4 button diagram (button list, hotspot coordinates,
// callout sides and canvas constants) for the connected mouse.
//
// Razer ships one React plugin per Synapse productId at
//   https://apps.razer.com/synapse/products/{productId}/ui/
// whose main.<hash>.js contains both the device-specific buttonList and the
// `drawLines()` hotspot coordinates used by Synapse 4's Custom Keys view.
// Parsing that bundle gives us the same button count, order and geometry as
// Synapse 4 for every mouse model, instead of hard-coding one mouse shape.
//
// Results are cached under %LOCALAPPDATA%\WinRazer\button-layouts\{productId}.json;
// a bundled 8-button layout is used when the device is offline or unknown.

use std::path::PathBuf;
use winrazer_api_types::{ButtonLayoutDto, ButtonLayoutItemDto};

use crate::mouse_image;

const SYNAPSE_BASE: &str = "https://apps.razer.com/synapse/products";

fn cache_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("WinRazer").join("button-layouts"))
        .unwrap_or_else(|| std::env::temp_dir().join("winrazer-button-layouts"))
}

/// Stable local button id and Chinese label for a Synapse `buttonKey`.
fn button_meta(key: &str) -> (String, String) {
    let mapped = match key {
        "LeftClick" => ("left", "左键单击"),
        "RightClick" => ("right", "右键单击"),
        "ScrollClick" => ("scroll_click", "滚轮单击"),
        "ScrollUp" => ("scroll_up", "向上滚动"),
        "ScrollDown" => ("scroll_down", "向下滚动"),
        "MouseButton4" => ("button4", "鼠标按键 4"),
        "MouseButton5" => ("button5", "鼠标按键 5"),
        "CycleUpSensitivityStages" => ("dpi", "向上循环灵敏度等级"),
        "CycleDownSensitivityStages" => ("dpi_down", "向下循环灵敏度等级"),
        "CycleUpProfile" => ("cycle_up_profile", "向上循环配置"),
        "CycleDownProfile" => ("cycle_down_profile", "向下循环配置"),
        "RazerAI" => ("razer_ai", "Razer AI"),
        "RazerHyperShift" => ("hypershift", "Razer Hypershift"),
        "DialUp" => ("dial_up", "拨轮向上"),
        "DialDown" => ("dial_down", "拨轮向下"),
        "DialClick" => ("dial_click", "拨轮单击"),
        "WheelLeft" => ("wheel_left", "向左滚动"),
        "WheelRight" => ("wheel_right", "向右滚动"),
        _ => return (key.to_string(), key.to_string()),
    };
    (mapped.0.to_string(), mapped.1.to_string())
}

fn field_str(block: &str, key: &str) -> Option<String> {
    let needle = format!("{key}:");
    let pos = block.find(&needle)? + needle.len();
    let rest = block[pos..].trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    let end = rest[1..].find('"')? + 1;
    Some(rest[1..end].to_string())
}

fn field_num(block: &str, key: &str) -> Option<f64> {
    let needle = format!("{key}:");
    let pos = block.find(&needle)? + needle.len();
    let digits: String = block[pos..]
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    digits.parse().ok()
}

fn field_bool_bang(block: &str, key: &str) -> Option<bool> {
    let needle = format!("{key}:");
    let pos = block.find(&needle)? + needle.len();
    let rest = block[pos..].trim_start();
    if rest.starts_with("!0") {
        return Some(true);
    }
    if rest.starts_with("!1") {
        return Some(false);
    }
    if rest.starts_with("true") {
        return Some(true);
    }
    if rest.starts_with("false") {
        return Some(false);
    }
    None
}

/// Parse the `h5` canvas constants block (`cvsH`, `cvsW`, `dotRadius`, ...).
fn parse_constants(js: &str) -> Option<(f64, f64, f64, f64, f64, f64, f64, f64, f64, String, String, String)> {
    let anchor = js.find("cvsH:")?;
    let start = js[..anchor].rfind('{')?;
    let end = js[anchor..].find('}')? + anchor;
    let block = &js[start..end];
    Some((
        field_num(block, "cvsW")?,
        field_num(block, "cvsH")?,
        field_num(block, "dotRadius").unwrap_or(2.5),
        field_num(block, "circleRadius").unwrap_or(5.5),
        field_num(block, "xLeft").unwrap_or(3.0),
        field_num(block, "xRight").unwrap_or(307.0),
        field_num(block, "yStart").unwrap_or(16.0),
        field_num(block, "lineLength").unwrap_or(53.0),
        field_num(block, "dotGap").unwrap_or(50.0),
        field_str(block, "dotColor").unwrap_or_else(|| "#5d5d5d".to_string()),
        field_str(block, "activeColor").unwrap_or_else(|| "#44d62c".to_string()),
        field_str(block, "hyperColor").unwrap_or_else(|| "#fd8611".to_string()),
    ))
}

/// Parse `this.drawLine(idx, this.props.buttonList[idx], x, y, !0|!1)` calls.
fn parse_draw_calls(block: &str) -> Vec<(usize, Option<f64>, Option<f64>, bool)> {
    let mut out = Vec::new();
    let mut rest = block;
    while let Some(pos) = rest.find("this.drawLine(") {
        rest = &rest[pos + "this.drawLine(".len()..];
        let Some(end) = rest.find(')') else { break };
        let parts: Vec<&str> = rest[..end].split(',').collect();
        if parts.len() >= 5 {
            if let Ok(idx) = parts[0].trim().parse::<usize>() {
                let x = parts[2].trim().parse::<f64>().ok();
                let y = parts[3].trim().parse::<f64>().ok();
                let is_left = matches!(parts[4].trim(), "!0" | "true");
                out.push((idx, x, y, is_left));
            }
        }
        rest = &rest[end + 1..];
    }
    out
}

/// Parse the plugin's `buttonList` for the TOP VIEW group.
fn parse_button_list(js: &str) -> Vec<(String, String, bool)> {
    let Some(list_at) = js.find("groupName:\"TOP VIEW\",buttonList:[") else {
        return Vec::new();
    };
    let mut rest = &js[list_at + "groupName:\"TOP VIEW\",buttonList:[".len()..];
    let mut out = Vec::new();
    while let Some(pos) = rest.find("{buttonKey:\"") {
        rest = &rest[pos + 1..];
        let Some(obj_end) = rest.find('}') else { break };
        let obj = &rest[..obj_end];
        if let Some(key) = field_str(obj, "buttonKey") {
            let side = field_str(obj, "buttonPos").unwrap_or_else(|| "left".to_string());
            let enabled = field_bool_bang(obj, "isEnabled").unwrap_or(true);
            out.push((key, side, enabled));
        }
        rest = &rest[obj_end + 1..];
        if out.len() > 40 {
            break;
        }
    }
    out
}

fn parse_cycle_xy(js: &str) -> (f64, f64) {
    if let Some(at) = js.find("this.state={") {
        let tail = &js[at..(at + 1400).min(js.len())];
        if let (Some(x), Some(y)) = (field_num(tail, "Xcycle"), field_num(tail, "Ycycle")) {
            return (x, y);
        }
    }
    (207.0, 166.0)
}

fn find_media_path(code: &str) -> Option<String> {
    let at = code.find("static/media/")?;
    let rest = &code[at..];
    let end = rest.find('"').unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

fn find_module_media(js: &str, module_id: u32) -> Option<String> {
    let needle = format!("{}:", module_id);
    let mut search = 0;
    while let Some(rel) = js[search..].find(&needle) {
        let at = search + rel;
        let boundary = at == 0 || !js[..at].ends_with(|c: char| c.is_ascii_digit());
        let after = &js[at..(at + 280).min(js.len())];
        if boundary && after.starts_with(&needle) && !after[needle.len()..].starts_with(|c: char| c.is_ascii_digit()) {
            if let Some(media) = find_media_path(after) {
                return Some(media);
            }
        }
        search = at + needle.len();
    }
    None
}

fn find_chunk_hash(js: &str, module_id: u32) -> Option<String> {
    let needle = format!("{}:\"", module_id);
    let mut search = 0;
    while let Some(rel) = js[search..].find(&needle) {
        let at = search + rel;
        let boundary = at == 0 || !js[..at].ends_with(|c: char| c.is_ascii_digit());
        let after = &js[at + needle.len()..];
        let hash: String = after.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        if boundary && hash.len() >= 6 {
            return Some(hash);
        }
        search = at + needle.len();
    }
    None
}

/// Resolve the official `prd-3x` top-down render used by Synapse 4's Custom
/// Keys view. Webpack maps `./{product}_{edition}/img_prods/prd-3x.png` either
/// directly to a numeric module id (newer builds) or to an async chunk tuple
/// `[moduleId,1,moduleId]` whose hash lives in the `.u=` chunk table (older
/// builds such as Cobra HyperSpeed). Both cases resolve to
/// `static/media/prd-3x.<hash>.avif`.
fn parse_prd_image(js: &str, product_id: u32, edition_id: Option<u32>) -> Option<String> {
    let mut candidates: Vec<(u32, u32, u32)> = Vec::new();
    let needle = "img_prods/prd-3x.png\":";
    let mut pos = 0;
    while let Some(rel) = js[pos..].find(needle) {
        let at = pos + rel;
        let prefix_start = js[..at].rfind("./").unwrap_or(0);
        let prefix = &js[prefix_start..at];
        let parsed: Vec<u32> = prefix
            .trim_start_matches("./")
            .split('_')
            .filter_map(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok())
            .collect();
        if parsed.len() == 2 {
            let rest = &js[at + needle.len()..];
            let digits: String = rest
                .trim_start_matches('[')
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(module_id) = digits.parse::<u32>() {
                candidates.push((parsed[0], parsed[1], module_id));
            }
        }
        pos = at + needle.len();
    }
    if candidates.is_empty() {
        return None;
    }
    let chosen = edition_id
        .and_then(|ed| candidates.iter().find(|(p, e, _)| *p == product_id && *e == ed))
        .or_else(|| candidates.iter().find(|(p, e, _)| *p == product_id && *e == 0))
        .or_else(|| candidates.iter().find(|(p, _, _)| *p == product_id))
        .or_else(|| candidates.first());
    let module_id = chosen?.2;
    if let Some(media) = find_module_media(js, module_id) {
        return Some(format!("{SYNAPSE_BASE}/{product_id}/ui/{media}"));
    }
    let hash = find_chunk_hash(js, module_id)?;
    let chunk_url = format!(
        "{SYNAPSE_BASE}/{product_id}/ui/static/js/{module_id}.{hash}.chunk.js"
    );
    let chunk = String::from_utf8_lossy(&mouse_image::curl_bytes(&chunk_url).ok()?).into_owned();
    let media = find_media_path(&chunk)?;
    Some(format!("{SYNAPSE_BASE}/{product_id}/ui/{media}"))
}

/// Parse a Synapse product plugin bundle into our transport DTO.
fn parse_plugin_js(js: &str, product_id: u32, edition_id: Option<u32>) -> Option<ButtonLayoutDto> {
    let buttons = parse_button_list(js);
    if buttons.is_empty() {
        return None;
    }
    let draw_at = js.find("this.drawLines=()=>{")?;
    let draw_end = js[draw_at..]
        .find("this.drawLine=")
        .map(|p| draw_at + p)
        .unwrap_or_else(|| (draw_at + 4000).min(js.len()));
    let calls = parse_draw_calls(&js[draw_at..draw_end]);
    if calls.is_empty() {
        return None;
    }
    let (
        cvs_w,
        cvs_h,
        dot_radius,
        circle_radius,
        x_left,
        x_right,
        y_start,
        line_length,
        dot_gap,
        dot_color,
        active_color,
        hyper_color,
    ) = parse_constants(js).unwrap_or((
        310.0, 340.0, 2.5, 5.5, 3.0, 307.0, 16.0, 53.0, 50.0,
        "#5d5d5d".to_string(),
        "#44d62c".to_string(),
        "#fd8611".to_string(),
    ));
    let (cycle_x, cycle_y) = parse_cycle_xy(js);
    let mut left_rows = 0usize;
    let mut right_rows = 0usize;
    let mut items = Vec::new();
    for (idx, x, y, is_left) in calls {
        let Some((key, _declared_side, enabled)) = buttons.get(idx) else {
            continue;
        };
        let side = if is_left { "left" } else { "right" };
        let row = if is_left {
            let r = left_rows;
            left_rows += 1;
            r
        } else {
            let r = right_rows;
            right_rows += 1;
            r
        };
        let (id, label) = button_meta(key);
        items.push(ButtonLayoutItemDto {
            id,
            key: key.clone(),
            label,
            side: side.to_string(),
            row,
            x: x.unwrap_or(cycle_x),
            y: y.unwrap_or(cycle_y),
            enabled: *enabled,
        });
    }
    if items.is_empty() {
        return None;
    }
    Some(ButtonLayoutDto {
        cvs_w,
        cvs_h,
        dot_radius,
        circle_radius,
        x_left,
        x_right,
        y_start,
        line_length,
        dot_gap,
        dot_color,
        active_color,
        hyper_color,
        buttons: items,
        source: "雷云官方按键布局".to_string(),
        product_id,
        button_image_url: parse_prd_image(js, product_id, edition_id).unwrap_or_default(),
    })
}

/// Bundled 8-button layout (Viper V3 Pro / DeathAdder V3 Pro family) used when
/// the Synapse plugin cannot be reached.
pub fn fallback_layout(product_id: u32) -> ButtonLayoutDto {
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
            let (id, label) = button_meta(key);
            ButtonLayoutItemDto {
                id,
                key: key.to_string(),
                label,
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
        dot_color: "#5d5d5d".to_string(),
        active_color: "#44d62c".to_string(),
        hyper_color: "#fd8611".to_string(),
        buttons,
        source: "内置通用布局".to_string(),
        product_id,
        button_image_url: String::new(),
    }
}

fn load_cached(product_id: u32) -> Option<ButtonLayoutDto> {
    let path = cache_dir().join(format!("{product_id}.json"));
    let text = std::fs::read_to_string(path).ok()?;
    let mut dto: ButtonLayoutDto = serde_json::from_str(&text).ok()?;
    if dto.buttons.is_empty() || dto.button_image_url.is_empty() {
        return None;
    }
    dto.source = "雷云官方按键布局（缓存）".to_string();
    dto.product_id = product_id;
    Some(dto)
}

fn save_cached(product_id: u32, dto: &ButtonLayoutDto) {
    let dir = cache_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(json) = serde_json::to_string(dto) {
        let _ = std::fs::write(dir.join(format!("{product_id}.json")), json);
    }
}

fn download_plugin_js(product_id: u32) -> Option<String> {
    let index_url = format!("{SYNAPSE_BASE}/{product_id}/ui/");
    let index = String::from_utf8_lossy(&mouse_image::curl_bytes(&index_url).ok()?).into_owned();
    let js_at = index.find("static/js/main.")?;
    let name_end = index[js_at..].find('"').map(|p| js_at + p).unwrap_or(index.len());
    let js_path = &index[js_at..name_end];
    let js_url = format!("{index_url}{js_path}");
    Some(String::from_utf8_lossy(&mouse_image::curl_bytes(&js_url).ok()?).into_owned())
}

fn download_plugin_layout(product_id: u32, edition_id: Option<u32>) -> Option<ButtonLayoutDto> {
    let js = download_plugin_js(product_id)?;
    let mut dto = parse_plugin_js(&js, product_id, edition_id)?;
    dto.product_id = product_id;
    save_cached(product_id, &dto);
    Some(dto)
}

fn identity_for(pid: u16, product_name: &str, serial: Option<&str>) -> (Option<u32>, Option<u32>) {
    let identity = serial.and_then(mouse_image::synapse_identity_from_logs);
    let product_id = identity.as_ref().map(|id| id.product_id).or_else(|| {
        let query = mouse_image::canonical_query(pid, product_name);
        mouse_image::synapse_route(&query).map(|(id, _)| id)
    });
    (product_id, identity.map(|id| id.edition_id))
}

/// Resolve the exact Synapse 4 button layout for the detected device.
/// Runs blocking network/filesystem work; call through `spawn_blocking`.
pub fn resolve(pid: u16, product_name: &str, serial: Option<&str>, refresh: bool) -> ButtonLayoutDto {
    let (product_id, edition_id) = identity_for(pid, product_name, serial);
    let Some(product_id) = product_id else {
        return fallback_layout(0);
    };
    if !refresh {
        if let Some(cached) = load_cached(product_id) {
            return cached;
        }
    }
    match download_plugin_layout(product_id, edition_id) {
        Some(dto) => dto,
        None => fallback_layout(product_id),
    }
}

/// Download and cache the official `prd-3x` product render used by Synapse 4's
/// Custom Keys view. Cached separately from the dashboard image because the
/// button canvas has a fixed 300x340 display box and its own edition-specific
/// Webpack asset.
pub fn resolve_button_image(
    pid: u16,
    product_name: &str,
    serial: Option<&str>,
    refresh: bool,
) -> Option<(Vec<u8>, String)> {
    let (product_id, edition_id) = identity_for(pid, product_name, serial);
    let product_id = product_id?;
    let key = format!("prd_{product_id}_{}", edition_id.unwrap_or(0));
    let dir = cache_dir();
    let bin = dir.join(format!("{key}.bin"));
    let mime_path = dir.join(format!("{key}.mime"));
    if !refresh {
        if let (Ok(bytes), Ok(mime)) = (std::fs::read(&bin), std::fs::read_to_string(&mime_path)) {
            if bytes.len() > 256 && !mime.is_empty() {
                return Some((bytes, mime));
            }
        }
    }
    let url = load_cached(product_id)
        .map(|d| d.button_image_url)
        .filter(|u| !u.is_empty())
        .or_else(|| download_plugin_layout(product_id, edition_id).map(|d| d.button_image_url))
        .filter(|u| !u.is_empty())?;
    let bytes = mouse_image::curl_bytes(&url).ok()?;
    let mime = if url.ends_with(".avif") {
        "image/avif"
    } else if url.ends_with(".webp") {
        "image/webp"
    } else if url.ends_with(".png") {
        "image/png"
    } else {
        "application/octet-stream"
    }
    .to_string();
    let _ = std::fs::create_dir_all(&dir);
    if std::fs::write(&bin, &bytes).is_ok() {
        let _ = std::fs::write(&mime_path, &mime);
    }
    Some((bytes, mime))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_has_eight_buttons_and_distinct_sides() {
        let layout = fallback_layout(192);
        assert_eq!(layout.buttons.len(), 8);
        assert_eq!(layout.buttons.iter().filter(|b| b.side == "left").count(), 4);
        assert_eq!(layout.buttons.iter().filter(|b| b.side == "right").count(), 4);
        assert_eq!(layout.buttons[0].id, "left");
        assert_eq!(layout.buttons[7].id, "dpi");
    }

    #[test]
    fn parses_official_draw_calls_and_button_list() {
        let js = r##"groupName:"TOP VIEW",buttonList:[{buttonKey:"LeftClick",defaultValue:"LEFT_CLICK",isEnabled:!1,buttonPos:"left"},{buttonKey:"RightClick",defaultValue:"RIGHT_CLICK",isEnabled:!0,buttonPos:"right"},{buttonKey:"ScrollClick",defaultValue:"SCROLL_CLICK",isEnabled:!0,buttonPos:"left"}]
        const t={cvsH:340,cvsW:310,dotRadius:2.5,circleRadius:5.5,xLeft:3,xRight:307,yStart:16,lineLength:53,dotColor:"#5d5d5d",activeColor:"#44d62c",hyperColor:"#fd8611",dotGap:50,xCenter:155.5}
        this.drawLines=()=>{this.ctx.clearRect(0,0,XT.h5.cvsW,XT.h5.cvsH),this.drawLine(0,this.props.buttonList[0],114,58,!0),this.drawLine(1,this.props.buttonList[1],181,58,!1),this.drawLine(2,this.props.buttonList[2],this.state.Xcycle,this.state.Ycycle,!1),this.drawLine=},this.state={Xcycle:207,Ycycle:166}"##;
        let dto = parse_plugin_js(js, 192, Some(129)).unwrap();
        assert_eq!(dto.buttons.len(), 3);
        assert_eq!(dto.buttons[0].label, "左键单击");
        assert!(!dto.buttons[0].enabled);
        assert_eq!(dto.buttons[2].x, 207.0);
        assert_eq!(dto.buttons[2].y, 166.0);
        assert_eq!(dto.circle_radius, 5.5);
    }

    #[test]
    fn parses_official_prd_image_for_edition() {
        let js = r##"98338:(e,E,a)=>{var _={"./192_0/img_prods/prd-3x.png":31779,"./192_129/img_prods/prd-3x.png":68649};e.exports=_},68649:(e,E,a)=>{"use strict";e.exports=a.p+"static/media/prd-3x.daf7da1f.avif"}"##;
        let url = parse_prd_image(js, 192, Some(129)).unwrap();
        assert_eq!(
            url,
            "https://apps.razer.com/synapse/products/192/ui/static/media/prd-3x.daf7da1f.avif"
        );
        assert_eq!(parse_prd_image(js, 192, None), None);
    }

    #[test]
    fn parses_async_chunk_hash_and_media() {
        let js = r##"4152:"0880c50b",4403:"2520a66c""##;
        assert_eq!(find_chunk_hash(js, 4152).as_deref(), Some("0880c50b"));
        let chunk = r##"4152:(e,d,n)=>{e.exports=n.p+"static/media/prd-3x.15b6d5ad.avif"}"##;
        assert_eq!(find_media_path(chunk).as_deref(), Some("static/media/prd-3x.15b6d5ad.avif"));
    }
}
