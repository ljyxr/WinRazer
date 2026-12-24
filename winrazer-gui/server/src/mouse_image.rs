// SPDX-License-Identifier: GPL-2.0-or-later
// Resolve and download the official device image for the identified mouse.
//
// Razer Synapse 4 does not use the storefront product render for its Custom /
// Dashboard view. Instead it resolves a Synapse productId + editionId from the
// detected hardware, reads the product plugin manifest from
//   https://apps.razer.com/synapse/products/{productId}/ui/manifest.json
// and loads the transparent top-down dashboard image provided by that plugin:
//   .../ui/{productId}_{editionId}/PluginImages/{productId}_{editionId}_{layoutId}_dashboard3x.png
// (with a 1x/3x .png srcSet, or .avif on newer builds). Those images share a
// fixed 750x420 canvas and a transparent background, so cropping to the alpha
// subject keeps the button hotspots aligned across models.
//
// The USB HID product name is not reliable for special editions: this machine's
// 0x00C1 mouse reports "Razer DeathAdder V3 Pro" while Synapse identifies its
// actual serial number as productId 192 / editionId 129 (Viper V3 Pro Gengar
// Edition). Therefore the highest-priority lookup uses the HID serial number to
// read the productId/editionId/layoutId that Synapse has already synced locally,
// then downloads that exact edition's dashboard image. Model-name matching
// (using the productId -> model table from Synapse's capability manifest) and
// the Phoenix storefront catalog remain as fallbacks.
// Results are cached under %LOCALAPPDATA%\WinRazer\mouse-images; offline runs
// reuse the cached file and the UI falls back to its bundled mouse.png.

use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;

const API_BASE: &str = "https://api-p1.phoenix.razer.com/rest/v2/razerUs/products";
const SYNAPSE_BASE: &str = "https://apps.razer.com/synapse/products";

/// Synapse 4 productId -> device name table (MOUSE category), taken from the
/// client's device capability manifest. Synapse's productId is a Razer internal
/// device-type ID and is NOT the same as the USB HID PID (e.g. a 0x00C1
/// DeathAdder V3 Pro maps to productId 182 / 194).
const SYNAPSE_MICE: &[(u32, &str)] = &[
    (70, "Razer Mamba Tournament Edition"),
    (80, "Razer Naga Hex V2"),
    (83, "Razer Naga Chroma"),
    (89, "Razer Lancehead"),
    (92, "Razer DeathAdder Elite"),
    (96, "Razer Lancehead Tournament Edition"),
    (98, "Razer Atheris BLE"),
    (99, "Razer Jugan"),
    (100, "Razer Basilisk"),
    (101, "Razer Piper Low Cost"),
    (103, "Razer Naga Trinity"),
    (106, "Razer DVA Abyssus Elite"),
    (107, "Razer Abyssus Elite"),
    (108, "Razer Chloe Refresh"),
    (110, "Razer DA6400"),
    (112, "Razer Lancehead V2 Dock"),
    (113, "Razer DA6400 White"),
    (115, "Razer Mamba Wireless"),
    (116, "Razer Abyssus Lite"),
    (117, "Razer Turret Mouse Xbox One Edition"),
    (120, "Razer Lancehead Esports"),
    (122, "Razer AvaT1 Mouse"),
    (124, "Razer Lily Wireless Wired"),
    (128, "Razer Pro Click"),
    (131, "Razer Alice 2.4G"),
    (132, "Razer Lily Refresh"),
    (133, "Razer Piper Refresh T2"),
    (134, "Razer Basilisk Ultimate"),
    (138, "Razer Daisy T3"),
    (140, "Razer Lily Mini"),
    (141, "Razer Naga LH"),
    (143, "Razer AriaT1 Wired"),
    (145, "Razer Avalon8K"),
    (147, "Razer Naga Classic Edition"),
    (148, "Razer Orochi V2"),
    (150, "Razer Aria T3"),
    (152, "Razer Mara"),
    (153, "Razer Basilisk V3"),
    (154, "Razer Pro Click Mini"),
    (156, "Razer Deathadder V2 X Hyperspeed"),
    (158, "Razer Viper Mini Signature edition"),
    (161, "Razer Lily Lite"),
    (163, "Razer Cobra"),
    (165, "Razer Ava T1 Refresh"),
    (167, "Razer Naga V2 Pro"),
    (170, "RAZER BASILISK V3 PRO"),
    (175, "Razer Cobra Pro"),
    (178, "Razer Deathadder V3"),
    (180, "Razer Naga V2 Hyperspeed"),
    (182, "Razer Deathadder V3 Pro"),
    (184, "Razer Viper V3 Hyperspeed"),
    (185, "Razer Basilisk V3 X Hyperspeed"),
    (190, "litat1 refresh"),
    (192, "Razer Viper V3 Pro"),
    (194, "Razer Deathadder V3 Pro"),
    (196, "Razer Basilisk V3 X Hyperspeed Razer Deathadder V3 Hyperspeed"),
    (199, "Razer Pro Click V2 Vertical Edition"),
    (203, "Razer Basilisk V3 35K"),
    (204, "Razer Basilisk V3 Pro 35K"),
    (208, "Razer Pro Click V2"),
    (211, "Razer Basilisk Mobile"),
    (214, "Razer Basilisk V3 Pro 35K"),
    (218, "Razer Cobra HyperSpeed"),
    (221, "Razer Boomslang 20th Anniversary Edition"),
    (222, "Razer Viper V3 Pro SE"),
    (224, "Razer Orochi V2"),
    (229, "Razer Viper V4 Pro"),
];

#[derive(Deserialize)]
struct SynapseManifest {
    #[serde(rename = "deviceName")]
    device_name: Option<String>,
    #[serde(default)]
    product_translations: serde_json::Map<String, serde_json::Value>,
    #[serde(default, rename = "editionId")]
    edition_ids: Vec<u32>,
}

/// Exact device identity Synapse resolved for a connected serial number.
/// `edition_id` distinguishes colorways and limited editions (e.g. 129 =
/// Pokémon Gengar Edition), which HID's product string never exposes.
#[derive(Clone, Debug)]
pub struct DeviceIdentity {
    pub product_id: u32,
    pub edition_id: u32,
    pub layout_id: u32,
    pub edition_name: Option<String>,
    pub device_name: Option<String>,
}

#[derive(Clone, Debug)]
pub struct MouseImageResult {
    pub bytes: Vec<u8>,
    pub mime: String,
    pub model: String,
    pub url: String,
    pub cached: bool,
    pub query: String,
    pub source: &'static str,
}

#[derive(Deserialize)]
struct SearchResponse {
    products: Vec<SearchProduct>,
}

#[derive(Deserialize)]
struct SearchProduct {
    code: String,
    name: String,
    url: String,
}

#[derive(Deserialize)]
struct ProductDetail {
    name: Option<String>,
    #[serde(default)]
    images: Vec<ProductImage>,
    #[serde(default)]
    variant_options: Vec<VariantOption>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VariantOption {
    #[serde(default)]
    images: Vec<ProductImage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProductImage {
    image_type: Option<String>,
    format: Option<String>,
    url: String,
}

/// Normalize the HID product name into a catalog search term.
pub(crate) fn canonical_query(pid: u16, product_name: &str) -> String {
    let lower = product_name.to_ascii_lowercase();
    // 0x00AF is shared by the Cobra Pro (wireless) and Basilisk V3 Pro;
    // disambiguate using the name the device reported.
    if pid == 0x00AF && lower.contains("basilisk") {
        return "Razer Basilisk V3 Pro".to_string();
    }
    let mut s = product_name
        .replace("[SIMULATED]", "")
        .replace("(wired)", "")
        .replace("(wireless)", "")
        .replace("(dongle)", "")
        .replace("（有线）", "")
        .replace("（无线）", "")
        .replace("（接收器）", "");
    // Drop any remaining parenthetical suffix.
    if let Some(pos) = s.find('(') {
        s.truncate(pos);
    }
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() {
        "Razer Mouse".to_string()
    } else {
        s
    }
}

/// Known base product codes used as a fallback when catalog search returns
/// nothing useful (e.g. the storefront temporarily hides a model).
fn curated_product_code(pid: u16, query: &str) -> Option<&'static str> {
    let q = query.to_ascii_lowercase();
    match pid {
        0x00C1 if q.contains("deathadder") => Some("DeathAdder-V3-Pro-Base"),
        0x00DA | 0x00DB if q.contains("cobra") => Some("Cobra-HyperSpeed-Base"),
        0x00A3 if q.contains("cobra") => Some("Cobra-Base"),
        0x00AF if q.contains("cobra") => Some("Cobra-Pro-Base"),
        0x00AF if q.contains("basilisk") => Some("Basilisk-V3-Pro-Base"),
        0x00A0 => Some("Basilisk-V3-Base"),
        0x00B6 => Some("Viper-V3-Pro-Base"),
        0x00F5 => Some("Viper-V4-Pro-Base"),
        0x00FA => Some("DeathAdder-V4-Pro-Base"),
        0x00A9 => Some("Naga-V2-Pro-Base"),
        0x00B0 => Some("Cobra-Pro-Base"),
        _ => None,
    }
}

fn cache_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("WinRazer").join("mouse-images"))
        .unwrap_or_else(|| std::env::temp_dir().join("winrazer-mouse-images"))
}

fn cache_key(pid: u16, query: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in query.to_ascii_lowercase().bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("v2_{:04x}_{:016x}", pid, hash)
}

fn ext_for_mime(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/jpeg" => "jpg",
        _ => "bin",
    }
}

fn detect_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else {
        "application/octet-stream"
    }
}

/// Run curl.exe with a short timeout. Windows 11 ships curl.exe with Schannel
/// TLS and system-proxy support, so no extra TLS dependency is needed.
pub(crate) fn curl_bytes(url: &str) -> Result<Vec<u8>, String> {
    let tmp = std::env::temp_dir().join(format!(
        "winrazer-dl-{}-{}.bin",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let out = Command::new("curl.exe")
        .args([
            "-fsSL",
            "--connect-timeout",
            "8",
            "--max-time",
            "25",
            "-o",
        ])
        .arg(&tmp)
        .arg(url)
        .output()
        .map_err(|e| format!("无法启动网络下载: {e}"))?;
    let bytes = std::fs::read(&tmp).unwrap_or_default();
    let _ = std::fs::remove_file(&tmp);
    if !out.status.success() {
        return Err(format!("下载失败 (HTTP/curl {})", out.status));
    }
    if bytes.len() < 256 {
        return Err("下载内容过小".to_string());
    }
    Ok(bytes)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(hex) = std::str::from_utf8(&b[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Phoenix wraps the original CDN URL as
/// https://assets3.razerzone.com/<sig>/500x500/https%3A%2F%2F...png .
/// Unwrap it to get the original transparent PNG.
fn unwrap_image_url(url: &str) -> String {
    if let Some((_, tail)) = url.rsplit_once('/') {
        if tail.contains("%3A%2F%2F") || tail.starts_with("https") {
            let decoded = percent_decode(tail);
            if decoded.starts_with("http://") || decoded.starts_with("https://") {
                return decoded;
            }
        }
    }
    url.to_string()
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut skip = false;
    for c in s.chars() {
        match c {
            '<' => skip = true,
            '>' => skip = false,
            _ if !skip => out.push(c),
            _ => {}
        }
    }
    out
}

fn tokens(s: &str) -> Vec<String> {
    s.to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

fn score_product(query: &str, name: &str, url: &str, code: &str) -> i32 {
    if !url.starts_with("/gaming-mice/") {
        return -1000;
    }
    let name_l = name.to_ascii_lowercase();
    if code.starts_with("RZHB-")
        || name_l.contains("bundle")
        || name_l.contains("dock")
        || name_l.contains("accessory")
    {
        return -1000;
    }
    let q = tokens(query);
    let n = tokens(name);
    let mut score = 0;
    for t in &q {
        if t == "razer" {
            continue;
        }
        if n.iter().any(|x| x == t) {
            score += 10;
        } else if n.iter().any(|x| x.starts_with(t)) {
            score += 4;
        } else {
            score -= 3;
        }
    }
    // Penalize significant tokens in the product name that are absent from the
    // identified model, so "Basilisk V3" does not match "Basilisk V3 Pro 35K"
    // and "Cobra HyperSpeed" does not match a special edition.
    let neutral = ["razer", "black", "white", "classic", "base", "smooth", "touch",
                   "edition", "hz", "8000", "1000", "4000", "us", "r3u1", "r3wl", "mouse"];
    for t in &n {
        if neutral.contains(&t.as_str()) || q.contains(t) {
            continue;
        }
        if t.contains("edition") || matches!(t.as_str(), "se" | "xbox" | "faker" | "phantom") {
            return -1000;
        }
        score -= 4;
    }
    // Prefer standard black / classic base variants (mouse-only renders are
    // more common there).
    if name_l.contains("black") || name_l.contains("classic") {
        score += 2;
    }
    score
}

fn pick_image(detail: &ProductDetail) -> Option<String> {
    let mut best: Option<(i32, String)> = None;
    let all_images = detail.images.iter().chain(
        detail
            .variant_options
            .iter()
            .flat_map(|v| v.images.iter()),
    );
    for img in all_images {
        let fmt = img.format.as_deref().unwrap_or("");
        let rank = match (img.image_type.as_deref().unwrap_or(""), fmt) {
            ("PRIMARY", "product") => 4,
            ("PRIMARY", "zoomMobile") => 3,
            ("PRIMARY", "thumbnail") => 2,
            ("PRIMARY", _) => 1,
            _ => 0,
        };
        if rank == 0 {
            continue;
        }
        let candidate = unwrap_image_url(&img.url);
        let bonus = if candidate.contains("phoenix.razer.com") { 1 } else { 0 };
        let total = rank * 10 + bonus;
        if best.as_ref().map(|(s, _)| total > *s).unwrap_or(true) {
            best = Some((total, candidate));
        }
    }
    best.map(|(_, u)| u)
}

/// Crop a transparent PNG down to its dominant non-transparent subject.
/// Product renders sometimes include a cable and dongle beside the mouse;
/// selecting the contiguous column/row band with the largest alpha mass keeps
/// the mouse itself and drops the accessories.
fn crop_png_alpha(bytes: &[u8]) -> Option<Vec<u8>> {
    use png::{ColorType, Decoder, Encoder};

    let decoder = Decoder::new(Cursor::new(bytes));
    let mut reader = decoder.read_info().ok()?;
    let mut raw = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut raw).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    if w < 64 || h < 64 || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let bpp = match info.color_type {
        ColorType::Rgba => 4,
        ColorType::Rgb => 3,
        ColorType::GrayscaleAlpha => 2,
        ColorType::Grayscale => 1,
        _ => return None,
    };
    let stride = w * bpp;
    if raw.len() < stride * h {
        return None;
    }

    // Normalize to RGBA8 (handles PNG row filters via the png crate).
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let src = y * stride + x * bpp;
            let dst = (y * w + x) * 4;
            match bpp {
                4 => rgba[dst..dst + 4].copy_from_slice(&raw[src..src + 4]),
                3 => {
                    rgba[dst..dst + 3].copy_from_slice(&raw[src..src + 3]);
                    rgba[dst + 3] = 255;
                }
                2 => {
                    rgba[dst] = raw[src];
                    rgba[dst + 1] = raw[src];
                    rgba[dst + 2] = raw[src];
                    rgba[dst + 3] = raw[src + 1];
                }
                _ => {
                    let v = raw[src];
                    rgba[dst] = v;
                    rgba[dst + 1] = v;
                    rgba[dst + 2] = v;
                    rgba[dst + 3] = 255;
                }
            }
        }
    }

    let dominant_band = |counts: &[usize], min_count: usize| -> Option<(usize, usize)> {
        let mut best: Option<(usize, usize, usize)> = None;
        let mut start: Option<usize> = None;
        for (i, &c) in counts.iter().chain(std::iter::once(&0)).enumerate() {
            if c > min_count {
                if start.is_none() {
                    start = Some(i);
                }
            } else if let Some(s) = start.take() {
                let mass: usize = counts[s..i.min(counts.len())].iter().sum();
                if best.as_ref().map(|(_, _, m)| mass > *m).unwrap_or(true) {
                    best = Some((s, i, mass));
                }
            }
        }
        best.map(|(s, e, _)| (s, e))
    };

    let mut col_counts = vec![0usize; w];
    for y in 0..h {
        for x in 0..w {
            if rgba[(y * w + x) * 4 + 3] >= 24 {
                col_counts[x] += 1;
            }
        }
    }
    let (x0, x1) = dominant_band(&col_counts, (h as f32 * 0.02).max(2.0) as usize)?;
    let mut row_counts = vec![0usize; h];
    for y in 0..h {
        for x in x0..x1 {
            if rgba[(y * w + x) * 4 + 3] >= 24 {
                row_counts[y] += 1;
            }
        }
    }
    let (y0, y1) = dominant_band(&row_counts, ((x1 - x0) as f32 * 0.02).max(2.0) as usize)?;
    let pad_x = ((x1 - x0) as f32 * 0.02) as usize;
    let pad_y = ((y1 - y0) as f32 * 0.02) as usize;
    let cx0 = x0.saturating_sub(pad_x);
    let cy0 = y0.saturating_sub(pad_y);
    let cx1 = (x1 + pad_x).min(w);
    let cy1 = (y1 + pad_y).min(h);
    let cw = cx1 - cx0;
    let ch = cy1 - cy0;
    if cw < 32 || ch < 32 || cw >= w && ch >= h {
        return None;
    }

    let mut cropped = Vec::with_capacity(cw * ch * 4);
    for y in cy0..cy1 {
        let start = (y * w + cx0) * 4;
        cropped.extend_from_slice(&rgba[start..start + cw * 4]);
    }
    let mut out = Vec::new();
    {
        let mut enc = Encoder::new(&mut out, cw as u32, ch as u32);
        enc.set_color(ColorType::Rgba);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(&cropped).ok()?;
        writer.finish().ok()?;
    }
    Some(out)
}

#[derive(Deserialize, Serialize)]
struct Meta {
    model: String,
    url: String,
    mime: String,
    query: String,
    #[serde(default)]
    source: String,
}

fn load_cached(dir: &Path, key: &str) -> Option<MouseImageResult> {
    let meta_path = dir.join(format!("{key}.meta"));
    let meta_text = std::fs::read_to_string(&meta_path).ok()?;
    let meta: Meta = serde_json::from_str(&meta_text).ok()?;
    let img_path = dir.join(format!("{}.{}", key, ext_for_mime(&meta.mime)));
    let bytes = std::fs::read(&img_path).ok()?;
    if bytes.len() < 256 {
        return None;
    }
    let source: &'static str = match meta.source.as_str() {
        "雷云设备同步" => "雷云设备同步",
        "官网产品图" => "官网产品图",
        _ => "雷云官方图",
    };
    Some(MouseImageResult {
        bytes,
        mime: meta.mime,
        model: meta.model,
        url: meta.url,
        cached: true,
        query: meta.query,
        source,
    })
}

fn save_cached(dir: &Path, key: &str, res: &MouseImageResult) {
    let _ = std::fs::create_dir_all(dir);
    let ext = ext_for_mime(&res.mime);
    let img_path = dir.join(format!("{key}.{ext}"));
    let meta_path = dir.join(format!("{key}.meta"));
    if std::fs::write(&img_path, &res.bytes).is_ok() {
        let meta = Meta {
            model: res.model.clone(),
            url: res.url.clone(),
            mime: res.mime.clone(),
            query: res.query.clone(),
            source: res.source.to_string(),
        };
        if let Ok(json) = serde_json::to_string(&meta) {
            let _ = std::fs::write(&meta_path, json);
        }
    }
}

fn json_string_field(text: &str, field: &str) -> Option<String> {
    let key = format!("\"{field}\":");
    let start = text.find(&key)? + key.len();
    let rest = text[start..].trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut chars = rest[1..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            }
            _ => out.push(c),
        }
        if out.len() > 256 {
            return None;
        }
    }
    None
}

fn json_number_field(text: &str, field: &str) -> Option<u32> {
    let key = format!("\"{field}\":");
    let start = text.find(&key)? + key.len();
    let digits: String = text[start..]
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse().ok()
    }
}

/// Extract a localized name from `"editionName":{"zh-cn":"...","en":"..."}`.
fn json_localized_field(text: &str, field: &str) -> Option<String> {
    let key = format!("\"{field}\":{{");
    let start = text.find(&key)? + key.len();
    let end = text[start..].find('}')? + start;
    let obj = &text[start..end];
    for lang in ["zh-cn", "en", "zh-tw", "ja"] {
        if let Some(v) = json_string_field(obj, lang) {
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// Read the productId/editionId/layoutId Synapse 4 synced for this mouse's HID
/// serial number. Synapse writes these fields into its local logs whenever the
/// device is connected (`background-manager.log`, `profiles.log`, etc.), so no
/// Synapse API or account login is required.
pub(crate) fn synapse_identity_from_logs(serial: &str) -> Option<DeviceIdentity> {
    if serial.len() < 6 {
        return None;
    }
    let local = std::env::var_os("LOCALAPPDATA")?;
    let logs = PathBuf::from(local)
        .join("Razer")
        .join("RazerAppEngine")
        .join("User Data")
        .join("Logs");
    let mut files: Vec<_> = std::fs::read_dir(&logs)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension()
                .and_then(|s| s.to_str())
                .map(|s| !s.eq_ignore_ascii_case("log"))
                .unwrap_or(true)
            {
                return None;
            }
            let meta = e.metadata().ok()?;
            if meta.len() > 64 * 1024 * 1024 {
                return None;
            }
            Some((meta.modified().ok()?, p))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));

    for (_, path) in files.iter().take(40) {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        // Synapse frequently serializes JSON inside JSON strings (\"key\":val).
        let text = String::from_utf8_lossy(&bytes).replace("\\\"", "\"");
        let mut from = 0;
        while let Some(rel) = text[from..].find(serial) {
            let pos = from + rel;
            let start = pos.saturating_sub(120);
            let end = (pos + 1600).min(text.len());
            let win = &text[start..end];
            if let (Some(product_id), Some(edition_id)) = (
                json_number_field(win, "productId"),
                json_number_field(win, "editionId"),
            ) {
                let layout_id = json_number_field(win, "layoutId").unwrap_or(0);
                if (1..=10_000).contains(&product_id)
                    && edition_id <= 10_000
                    && layout_id <= 100
                {
                    return Some(DeviceIdentity {
                        product_id,
                        edition_id,
                        layout_id,
                        edition_name: json_localized_field(win, "editionName")
                            .or_else(|| json_string_field(win, "editionName")),
                        device_name: json_localized_field(win, "name"),
                    });
                }
            }
            from = pos + serial.len();
        }
    }
    None
}

/// Find the Synapse 4 productId whose name best matches the identified mouse.
pub(crate) fn synapse_route(query: &str) -> Option<(u32, String)> {
    SYNAPSE_MICE
        .iter()
        .map(|(id, name)| (*id, *name, score_product(query, name, "/gaming-mice/", "")))
        .filter(|(_, _, score)| *score > 0)
        .max_by_key(|(_, _, score)| *score)
        .map(|(id, name, _)| (id, name.to_string()))
}

/// Download the exact Synapse dashboard image for a serial-synced identity.
fn try_synapse_exact(id: &DeviceIdentity) -> Option<MouseImageResult> {
    let folder = format!("{}_{}", id.product_id, id.edition_id);
    let file = format!("{}_{}", folder, id.layout_id);
    let mut candidates = Vec::new();
    for kind in ["ui", "mw"] {
        for name in [
            format!("{file}_dashboard3x.png"),
            format!("{file}dashboard3x.png"),
            format!("{file}_dashboard1x.png"),
        ] {
            candidates.push(format!(
                "{SYNAPSE_BASE}/{}/{kind}/{folder}/PluginImages/{name}",
                id.product_id
            ));
        }
    }
    let model = id
        .edition_name
        .clone()
        .or_else(|| id.device_name.clone())
        .unwrap_or_else(|| format!("Synapse {}", id.product_id));
    for url in candidates {
        let Ok(mut bytes) = curl_bytes(&url) else {
            continue;
        };
        let mime = detect_mime(&bytes);
        if mime != "image/png" {
            continue;
        }
        if let Some(cropped) = crop_png_alpha(&bytes) {
            bytes = cropped;
        }
        return Some(MouseImageResult {
            bytes,
            mime: mime.to_string(),
            model: model.clone(),
            url,
            cached: false,
            query: "雷云设备同步".to_string(),
            source: "雷云设备同步",
        });
    }
    None
}

/// Reproduce Synapse 4's dashboard image lookup:
/// manifest -> editionId -> PluginImages/{id}_{edition}_{layout}_dashboard3x.png.
fn try_synapse_image(query: &str) -> Option<MouseImageResult> {
    let (product_id, catalog_name) = synapse_route(query)?;

    let mut manifest: Option<SynapseManifest> = None;
    for kind in ["ui", "mw"] {
        let url = format!("{SYNAPSE_BASE}/{product_id}/{kind}/manifest.json");
        if let Ok(bytes) = curl_bytes(&url) {
            if let Ok(m) = serde_json::from_slice::<SynapseManifest>(&bytes) {
                if !m.product_translations.is_empty() || !m.edition_ids.is_empty() {
                    manifest = Some(m);
                    break;
                }
            }
        }
    }
    let manifest = manifest?;

    let mut editions: Vec<u32> = manifest
        .product_translations
        .keys()
        .filter_map(|k| k.rsplit_once('_').and_then(|(_, e)| e.parse::<u32>().ok()))
        .collect();
    if editions.is_empty() {
        editions = manifest.edition_ids.clone();
    }
    if editions.is_empty() {
        editions.push(0);
    }
    editions.sort_unstable();
    editions.dedup();
    // Edition 0 is the standard black model, 128 the white model.
    let prefer_white = query.to_ascii_lowercase().contains("white");
    let primary = if prefer_white { 128 } else { 0 };
    editions.sort_by_key(|e| (*e != primary, *e));

    let model = manifest
        .device_name
        .unwrap_or(catalog_name)
        .replace(" Hyperpolling Technology", "");
    for edition in editions.into_iter().take(6) {
        let folder = format!("{product_id}_{edition}");
        let url = format!(
            "{SYNAPSE_BASE}/{product_id}/ui/{folder}/PluginImages/{folder}_0_dashboard3x.png"
        );
        let Ok(mut bytes) = curl_bytes(&url) else {
            continue;
        };
        let mime = detect_mime(&bytes);
        if mime != "image/png" {
            continue;
        }
        if let Some(cropped) = crop_png_alpha(&bytes) {
            bytes = cropped;
        }
        return Some(MouseImageResult {
            bytes,
            mime: mime.to_string(),
            model,
            url,
            cached: false,
            query: query.to_string(),
            source: "雷云官方图",
        });
    }
    None
}

/// Resolve the official image for the identified device, downloading it if
/// needed. Runs blocking network + filesystem work on the caller's thread;
/// callers should invoke this through `spawn_blocking`.
pub fn resolve(
    pid: u16,
    product_name: &str,
    serial: Option<&str>,
    refresh: bool,
) -> Result<MouseImageResult, String> {
    let query = canonical_query(pid, product_name);
    let dir = cache_dir();
    let identity = serial.and_then(synapse_identity_from_logs);
    let key = match &identity {
        Some(id) => format!(
            "v3_synapse_{}_{}_{}",
            id.product_id, id.edition_id, id.layout_id
        ),
        None => cache_key(pid, &query),
    };
    if !refresh {
        if let Some(cached) = load_cached(&dir, &key) {
            return Ok(cached);
        }
    }

    // 1. Synapse already synced the exact productId/editionId for this serial:
    //    download that edition's dashboard render directly (no name guessing).
    if let Some(id) = &identity {
        if let Some(res) = try_synapse_exact(id) {
            save_cached(&dir, &key, &res);
            return Ok(res);
        }
    }

    // 2. Prefer the exact transparent top-down dashboard render used by
    //    Synapse 4 itself (same canvas and hotspot proportions across models).
    if let Some(res) = try_synapse_image(&query) {
        save_cached(&dir, &key, &res);
        return Ok(res);
    }

    // 2. Fall back to the Phoenix storefront catalog for newer/unlisted models.
    let search_url = format!(
        "{}/search?fields=DEFAULT&query={}",
        API_BASE,
        url_encode(&query)
    );
    let search_json = curl_bytes(&search_url)?;
    let search: SearchResponse = serde_json::from_slice(&search_json)
        .map_err(|e| format!("解析产品目录失败: {e}"))?;
    let mut ranked: Vec<(i32, String)> = search
        .products
        .iter()
        .map(|p| {
            let clean = strip_tags(&p.name);
            let s = score_product(&query, &clean, &p.url, &p.code);
            (s, p.code.clone())
        })
        .filter(|(s, _)| *s > 0)
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    let mut sku = ranked.first().map(|(_, c)| c.clone());

    // 3. Try a curated base product code if the search yielded nothing.
    if sku.is_none() {
        if let Some(code) = curated_product_code(pid, &query) {
            let detail = curl_bytes(&format!("{}/{code}?fields=FULL", API_BASE))?;
            let d: ProductDetail = serde_json::from_slice(&detail).unwrap_or(ProductDetail {
                name: None,
                images: Vec::new(),
                variant_options: Vec::new(),
            });
            if pick_image(&d).is_some() {
                sku = Some(code.to_string());
            }
        }
    }
    let sku = sku.ok_or_else(|| format!("未找到与 {query} 匹配的官方产品图"))?;

    // 4. Fetch the SKU details and choose the primary product render.
    let detail_bytes = curl_bytes(&format!("{}/{}?fields=FULL", API_BASE, sku))?;
    let detail: ProductDetail = serde_json::from_slice(&detail_bytes)
        .map_err(|e| format!("解析产品图片信息失败: {e}"))?;
    let image_url = pick_image(&detail)
        .ok_or_else(|| "官方产品没有可用图片".to_string())?;

    // 5. Download the image and crop to the mouse body when possible.
    let mut bytes = curl_bytes(&image_url)?;
    let mime = detect_mime(&bytes);
    if mime == "image/png" {
        if let Some(cropped) = crop_png_alpha(&bytes) {
            bytes = cropped;
        }
    }
    let model = detail
        .name
        .or_else(|| search.products.iter().find(|p| p.code == sku).map(|p| strip_tags(&p.name)))
        .unwrap_or_else(|| query.clone());

    let res = MouseImageResult {
        bytes,
        mime: mime.to_string(),
        model,
        url: image_url,
        cached: false,
        query,
        source: "官网产品图",
    };
    save_cached(&dir, &key, &res);
    Ok(res)
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
