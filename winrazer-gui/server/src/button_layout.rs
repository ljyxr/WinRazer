// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Resolve the exact Synapse 4 button diagram (button list, hotspot coordinates, // 为已连接鼠标解析精确的雷云 4 按键示意图
// callout sides and canvas constants) for the connected mouse.    // 包含按键表、热点坐标、标注侧与画布常量
//
// Razer ships one React plugin per Synapse productId at            // 雷云按 productId 在以下地址发布独立 React 插件
//   https://apps.razer.com/synapse/products/{productId}/ui/       // 插件入口 URL
// whose main.<hash>.js contains both the device-specific buttonList and the   // main.<hash>.js 内含型号专属 buttonList 与
// `drawLines()` hotspot coordinates used by Synapse 4's Custom Keys view.     // 自定义按键页使用的 drawLines() 热点坐标
// Parsing that bundle gives us the same button count, order and geometry as    // 解析该包即可获得与雷云 4 完全一致的按钮数、顺序和几何
// Synapse 4 for every mouse model, instead of hard-coding one mouse shape.     // 无需为每种鼠标硬编码外形
//
// Results are cached under %LOCALAPPDATA%\WinRazer\button-layouts\{productId}.json; // 结果缓存于 %LOCALAPPDATA%\WinRazer\button-layouts
// a bundled 8-button layout is used when the device is offline or unknown.    // 离线或未知型号时回退到内置 8 键布局

use std::path::PathBuf;                                           // 引入路径类型
use winrazer_api_types::{ButtonLayoutDto, ButtonLayoutItemDto};  // 引入按键布局 DTO

use crate::mouse_image;                                           // 复用网络请求与雷云身份识别函数

const SYNAPSE_BASE: &str = "https://apps.razer.com/synapse/products"; // 雷云官方插件根地址

fn cache_dir() -> PathBuf {                                       // 计算按键布局缓存目录
    std::env::var_os("LOCALAPPDATA")                              // 优先 %LOCALAPPDATA%
        .map(|p| PathBuf::from(p).join("WinRazer").join("button-layouts")) // 拼接 WinRazer\button-layouts
        .unwrap_or_else(|| std::env::temp_dir().join("winrazer-button-layouts")) // 回退系统临时目录
}                                                                 // cache_dir 结束

/// Stable local button id and Chinese label for a Synapse `buttonKey`. // 将雷云 buttonKey 映射为本地稳定 ID 与中文标签
fn button_meta(key: &str) -> (String, String) {                   // 返回 (本地 ID, 中文标签)
    let mapped = match key {                                      // 按雷云键名分支
        "LeftClick" => ("left", "左键单击"),                      // 左键
        "RightClick" => ("right", "右键单击"),                    // 右键
        "ScrollClick" => ("scroll_click", "滚轮单击"),            // 中键
        "ScrollUp" => ("scroll_up", "向上滚动"),                  // 滚轮上
        "ScrollDown" => ("scroll_down", "向下滚动"),              // 滚轮下
        "MouseButton4" => ("button4", "鼠标按键 4"),              // 侧键 4
        "MouseButton5" => ("button5", "鼠标按键 5"),              // 侧键 5
        "CycleUpSensitivityStages" => ("dpi", "向上循环灵敏度等级"), // DPI 升档
        "CycleDownSensitivityStages" => ("dpi_down", "向下循环灵敏度等级"), // DPI 降档
        "CycleUpProfile" => ("cycle_up_profile", "向上循环配置"), // 配置升档
        "CycleDownProfile" => ("cycle_down_profile", "向下循环配置"), // 配置降档
        "RazerAI" => ("razer_ai", "Razer AI"),                    // AI 键
        "RazerHyperShift" => ("hypershift", "Razer Hypershift"),  // Hypershift 键
        "DialUp" => ("dial_up", "拨轮向上"),                      // 拨轮上
        "DialDown" => ("dial_down", "拨轮向下"),                  // 拨轮下
        "DialClick" => ("dial_click", "拨轮单击"),                // 拨轮按下
        "WheelLeft" => ("wheel_left", "向左滚动"),                // 横向滚轮左
        "WheelRight" => ("wheel_right", "向右滚动"),              // 横向滚轮右
        _ => return (key.to_string(), key.to_string()),           // 未知键原样返回
    };                                                            // 映射结束
    (mapped.0.to_string(), mapped.1.to_string())                  // 转为拥有所有权的 String
}                                                                 // button_meta 结束

fn field_str(block: &str, key: &str) -> Option<String> {          // 从压缩 JS 对象片段中提取字符串字段
    let needle = format!("{key}:");                               // 构造 "key:" 查找串
    let pos = block.find(&needle)? + needle.len();                // 定位冒号后位置
    let rest = block[pos..].trim_start();                         // 跳过空白
    if !rest.starts_with('"') {                                   // 字段值不是字符串
        return None;                                              // 返回 None
    }                                                             // 引号判断结束
    let end = rest[1..].find('"')? + 1;                           // 查找结束引号位置
    Some(rest[1..end].to_string())                                // 返回引号内文本
}                                                                 // field_str 结束

fn field_num(block: &str, key: &str) -> Option<f64> {             // 从压缩 JS 对象片段中提取数值字段
    let needle = format!("{key}:");                               // 构造查找串
    let pos = block.find(&needle)? + needle.len();                // 定位冒号后
    let digits: String = block[pos..]                             // 取后续内容
        .trim_start()                                             // 去前导空白
        .chars()                                                  // 逐字符
        .take_while(|c| c.is_ascii_digit() || *c == '.')          // 仅保留数字与小数点
        .collect();                                               // 收集
    digits.parse().ok()                                           // 解析为 f64，失败返回 None
}                                                                 // field_num 结束

fn field_bool_bang(block: &str, key: &str) -> Option<bool> {      // 解析压缩 JS 的布尔字面量（!0/!1/true/false）
    let needle = format!("{key}:");                               // 构造查找串
    let pos = block.find(&needle)? + needle.len();                // 定位冒号后
    let rest = block[pos..].trim_start();                         // 去前导空白
    if rest.starts_with("!0") {                                   // Terser 压缩的 true
        return Some(true);                                        // 返回 true
    }                                                             // !0 判断结束
    if rest.starts_with("!1") {                                   // Terser 压缩的 false
        return Some(false);                                       // 返回 false
    }                                                             // !1 判断结束
    if rest.starts_with("true") {                                 // 未压缩 true
        return Some(true);                                        // 返回 true
    }                                                             // true 判断结束
    if rest.starts_with("false") {                                // 未压缩 false
        return Some(false);                                       // 返回 false
    }                                                             // false 判断结束
    None                                                          // 无法识别
}                                                                 // field_bool_bang 结束

/// Parse the `h5` canvas constants block (`cvsH`, `cvsW`, `dotRadius`, ...). // 解析插件 h5 画布常量块
fn parse_constants(js: &str) -> Option<(f64, f64, f64, f64, f64, f64, f64, f64, f64, String, String, String)> { // 返回 9 个数值 + 3 个颜色
    let anchor = js.find("cvsH:")?;                               // 定位 cvsH 字段
    let start = js[..anchor].rfind('{')?;                         // 向前找所在对象起始花括号
    let end = js[anchor..].find('}')? + anchor;                   // 向后找对象结束花括号
    let block = &js[start..end];                                  // 截取常量对象片段
    Some((                                                        // 逐字段提取，缺失使用默认值
        field_num(block, "cvsW")?,                                // 画布宽
        field_num(block, "cvsH")?,                                // 画布高
        field_num(block, "dotRadius").unwrap_or(2.5),             // 热点圆点半径
        field_num(block, "circleRadius").unwrap_or(5.5),          // 端点圆圈半径
        field_num(block, "xLeft").unwrap_or(3.0),                 // 左侧连线基准 X
        field_num(block, "xRight").unwrap_or(307.0),              // 右侧连线基准 X
        field_num(block, "yStart").unwrap_or(16.0),               // 连线起始 Y
        field_num(block, "lineLength").unwrap_or(53.0),           // 连线长度
        field_num(block, "dotGap").unwrap_or(50.0),               // 圆点间距
        field_str(block, "dotColor").unwrap_or_else(|| "#5d5d5d".to_string()), // 普通圆点颜色
        field_str(block, "activeColor").unwrap_or_else(|| "#44d62c".to_string()), // 激活颜色（雷蛇绿）
        field_str(block, "hyperColor").unwrap_or_else(|| "#fd8611".to_string()), // Hypershift 颜色（橙）
    ))                                                            // 返回常量元组
}                                                                 // parse_constants 结束

/// Parse `this.drawLine(idx, this.props.buttonList[idx], x, y, !0|!1)` calls. // 解析 drawLines 内的逐按键画线调用
fn parse_draw_calls(block: &str) -> Vec<(usize, Option<f64>, Option<f64>, bool)> { // 返回 (按钮下标, x, y, 是否左侧)
    let mut out = Vec::new();                                     // 收集解析结果
    let mut rest = block;                                         // 剩余待扫描文本
    while let Some(pos) = rest.find("this.drawLine(") {           // 查找下一次调用
        rest = &rest[pos + "this.drawLine(".len()..];             // 跳过调用前缀
        let Some(end) = rest.find(')') else { break };            // 查找参数结束括号
        let parts: Vec<&str> = rest[..end].split(',').collect();   // 按逗号切分参数
        if parts.len() >= 5 {                                     // 至少需要 5 个参数
            if let Ok(idx) = parts[0].trim().parse::<usize>() {   // 第 1 参数为按钮下标
                let x = parts[2].trim().parse::<f64>().ok();      // 第 3 参数为 X 坐标（可能是变量，解析失败为 None）
                let y = parts[3].trim().parse::<f64>().ok();      // 第 4 参数为 Y 坐标
                let is_left = matches!(parts[4].trim(), "!0" | "true"); // 第 5 参数为是否左侧
                out.push((idx, x, y, is_left));                   // 收集
            }                                                     // 下标解析结束
        }                                                         // 参数数量判断结束
        rest = &rest[end + 1..];                                  // 继续向后扫描
    }                                                             // 扫描循环结束
    out                                                           // 返回调用列表
}                                                                 // parse_draw_calls 结束

/// Parse the plugin's `buttonList` for the TOP VIEW group.        // 解析插件 TOP VIEW 分组的 buttonList
fn parse_button_list(js: &str) -> Vec<(String, String, bool)> {   // 返回 (buttonKey, buttonPos, isEnabled)
    let Some(list_at) = js.find("groupName:\"TOP VIEW\",buttonList:[") else { // 定位 TOP VIEW 列表起始
        return Vec::new();                                        // 未找到返回空表
    };                                                            // 定位结束
    let mut rest = &js[list_at + "groupName:\"TOP VIEW\",buttonList:[".len()..]; // 跳过头部
    let mut out = Vec::new();                                     // 收集按钮项
    while let Some(pos) = rest.find("{buttonKey:\"") {            // 查找对象起始
        rest = &rest[pos + 1..];                                  // 保留开头 '{' 以便字段提取
        let Some(obj_end) = rest.find('}') else { break };        // 查找对象结束
        let obj = &rest[..obj_end];                               // 截取单个按钮对象
        if let Some(key) = field_str(obj, "buttonKey") {          // 提取 buttonKey
            let side = field_str(obj, "buttonPos").unwrap_or_else(|| "left".to_string()); // 提取标注侧，默认 left
            let enabled = field_bool_bang(obj, "isEnabled").unwrap_or(true); // 提取启用状态，默认 true
            out.push((key, side, enabled));                       // 收集
        }                                                         // key 判断结束
        rest = &rest[obj_end + 1..];                              // 继续扫描
        if out.len() > 40 {                                       // 防御性上限，避免异常 JS 死循环
            break;                                                // 提前退出
        }                                                         // 上限判断结束
    }                                                             // 扫描循环结束
    out                                                           // 返回按钮列表
}                                                                 // parse_button_list 结束

fn parse_cycle_xy(js: &str) -> (f64, f64) {                       // 从插件 state 中提取 DPI 循环热点坐标
    if let Some(at) = js.find("this.state={") {                   // 定位 state 对象
        let tail = &js[at..(at + 1400).min(js.len())];            // 取后续 1400 字节片段
        if let (Some(x), Some(y)) = (field_num(tail, "Xcycle"), field_num(tail, "Ycycle")) { // 提取 Xcycle/Ycycle
            return (x, y);                                        // 返回坐标
        }                                                         // 字段判断结束
    }                                                             // state 判断结束
    (207.0, 166.0)                                                // 回退到常见默认值
}                                                                 // parse_cycle_xy 结束

fn find_media_path(code: &str) -> Option<String> {                // 从 webpack 模块代码中提取 static/media/ 路径
    let at = code.find("static/media/")?;                         // 定位媒体路径前缀
    let rest = &code[at..];                                       // 取后续文本
    let end = rest.find('"').unwrap_or(rest.len());               // 找到字符串结束引号
    Some(rest[..end].to_string())                                 // 返回相对路径
}                                                                 // find_media_path 结束

fn find_module_media(js: &str, module_id: u32) -> Option<String> { // 按 webpack 模块 ID 查找内联媒体路径
    let needle = format!("{}:", module_id);                       // 构造模块 ID 前缀
    let mut search = 0;                                           // 搜索起点
    while let Some(rel) = js[search..].find(&needle) {            // 查找下一次出现
        let at = search + rel;                                    // 绝对偏移
        let boundary = at == 0 || !js[..at].ends_with(|c: char| c.is_ascii_digit()); // 确保不是更长数字的后缀
        let after = &js[at..(at + 280).min(js.len())];            // 取模块定义片段
        if boundary && after.starts_with(&needle) && !after[needle.len()..].starts_with(|c: char| c.is_ascii_digit()) { // 精确匹配模块 ID
            if let Some(media) = find_media_path(after) {         // 提取媒体路径
                return Some(media);                               // 返回
            }                                                     // 媒体判断结束
        }                                                         // 匹配判断结束
        search = at + needle.len();                               // 推进搜索起点
    }                                                             // 循环结束
    None                                                          // 未找到
}                                                                 // find_module_media 结束

fn find_chunk_hash(js: &str, module_id: u32) -> Option<String> {  // 从 .u= 分包表中查找模块对应的 chunk 哈希
    let needle = format!("{}:\"", module_id);                     // 构造 "ID:\"" 查找串
    let mut search = 0;                                           // 搜索起点
    while let Some(rel) = js[search..].find(&needle) {            // 循环查找
        let at = search + rel;                                    // 绝对偏移
        let boundary = at == 0 || !js[..at].ends_with(|c: char| c.is_ascii_digit()); // 数字边界校验
        let after = &js[at + needle.len()..];                     // 引号内的哈希值起点
        let hash: String = after.chars().take_while(|c| c.is_ascii_hexdigit()).collect(); // 收集十六进制字符
        if boundary && hash.len() >= 6 {                          // 合法哈希至少 6 位
            return Some(hash);                                    // 返回哈希
        }                                                         // 哈希判断结束
        search = at + needle.len();                               // 推进搜索
    }                                                             // 循环结束
    None                                                          // 未找到
}                                                                 // find_chunk_hash 结束

/// Resolve the official `prd-3x` top-down render used by Synapse 4's Custom // 解析雷云 4 自定义按键页使用的官方 prd-3x 俯视产品图
/// Keys view. Webpack maps `./{product}_{edition}/img_prods/prd-3x.png` either // Webpack 将路径映射到数字模块 ID
/// directly to a numeric module id (newer builds) or to an async chunk tuple   // 新版直接映射，旧版映射到异步分包元组
/// `[moduleId,1,moduleId]` whose hash lives in the `.u=` chunk table (older    // 其哈希存于 .u= 分包表
/// builds such as Cobra HyperSpeed). Both cases resolve to                     // 两种情况最终都指向
/// `static/media/prd-3x.<hash>.avif`.                              // static/media/prd-3x.<hash>.avif
fn parse_prd_image(js: &str, product_id: u32, edition_id: Option<u32>) -> Option<String> { // 返回完整图片 URL
    let mut candidates: Vec<(u32, u32, u32)> = Vec::new();        // 收集 (product, edition, moduleId) 候选
    let needle = "img_prods/prd-3x.png\":";                       // 查找映射键
    let mut pos = 0;                                              // 搜索起点
    while let Some(rel) = js[pos..].find(needle) {                // 逐处查找
        let at = pos + rel;                                       // 绝对偏移
        let prefix_start = js[..at].rfind("./").unwrap_or(0);     // 向前找 ./ 起点
        let prefix = &js[prefix_start..at];                       // 截取 "./{product}_{edition}/..." 前缀
        let parsed: Vec<u32> = prefix                             // 解析 product 与 edition 数字
            .trim_start_matches("./")                             // 去掉 ./
            .split('_')                                           // 按下划线切分
            .filter_map(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()) // 取前导数字并解析
            .collect();                                           // 收集
        if parsed.len() == 2 {                                    // 成功解析出两个数字
            let rest = &js[at + needle.len()..];                  // 映射值起点
            let digits: String = rest                             // 提取模块 ID 数字
                .trim_start_matches('[')                          // 跳过数组左括号
                .chars()                                          // 逐字符
                .take_while(|c| c.is_ascii_digit())               // 仅保留数字
                .collect();                                       // 收集
            if let Ok(module_id) = digits.parse::<u32>() {        // 解析成功
                candidates.push((parsed[0], parsed[1], module_id)); // 加入候选
            }                                                     // 解析判断结束
        }                                                         // 前缀判断结束
        pos = at + needle.len();                                  // 推进搜索
    }                                                             // 扫描循环结束
    if candidates.is_empty() {                                    // 无候选
        return None;                                              // 返回 None
    }                                                             // 空判断结束
    let chosen = edition_id                                       // 按优先级选择最佳匹配
        .and_then(|ed| candidates.iter().find(|(p, e, _)| *p == product_id && *e == ed)) // 精确匹配 product+edition
        .or_else(|| candidates.iter().find(|(p, e, _)| *p == product_id && *e == 0))     // 回退 edition 0
        .or_else(|| candidates.iter().find(|(p, _, _)| *p == product_id))                // 回退同 product
        .or_else(|| candidates.first());                          // 最后回退首个候选
    let module_id = chosen?.2;                                    // 取出模块 ID
    if let Some(media) = find_module_media(js, module_id) {       // 新版：主包内联媒体路径
        return Some(format!("{SYNAPSE_BASE}/{product_id}/ui/{media}")); // 拼接完整 URL
    }                                                             // 内联判断结束
    let hash = find_chunk_hash(js, module_id)?;                   // 旧版：查分包哈希
    let chunk_url = format!(                                      // 拼接异步分包 URL
        "{SYNAPSE_BASE}/{product_id}/ui/static/js/{module_id}.{hash}.chunk.js" // 分包路径模板
    );                                                            // 格式化结束
    let chunk = String::from_utf8_lossy(&mouse_image::curl_bytes(&chunk_url).ok()?).into_owned(); // 下载并解码分包
    let media = find_media_path(&chunk)?;                         // 从分包中提取媒体路径
    Some(format!("{SYNAPSE_BASE}/{product_id}/ui/{media}"))       // 返回完整图片 URL
}                                                                 // parse_prd_image 结束

/// Parse a Synapse product plugin bundle into our transport DTO.  // 将雷云插件 JS 解析为传输 DTO
fn parse_plugin_js(js: &str, product_id: u32, edition_id: Option<u32>) -> Option<ButtonLayoutDto> { // 失败返回 None
    let buttons = parse_button_list(js);                          // 解析 TOP VIEW 按键表
    if buttons.is_empty() {                                       // 无按键表
        return None;                                              // 返回 None
    }                                                             // 空表判断结束
    let draw_at = js.find("this.drawLines=()=>{")?;               // 定位 drawLines 函数体
    let draw_end = js[draw_at..]                                  // 在后续文本中
        .find("this.drawLine=")                                   // 查找 drawLine 方法定义（drawLines 结束处）
        .map(|p| draw_at + p)                                     // 转为绝对偏移
        .unwrap_or_else(|| (draw_at + 4000).min(js.len()));       // 找不到时截取最多 4000 字节
    let calls = parse_draw_calls(&js[draw_at..draw_end]);         // 解析所有画线调用
    if calls.is_empty() {                                         // 无画线调用
        return None;                                              // 返回 None
    }                                                             // 空调用判断结束
    let (                                                         // 解构画布常量，缺失使用默认值
        cvs_w, cvs_h, dot_radius, circle_radius, x_left, x_right, // 尺寸与几何参数
        y_start, line_length, dot_gap, dot_color, active_color, hyper_color, // 其余几何与颜色
    ) = parse_constants(js).unwrap_or((                           // 解析失败使用内置默认值
        310.0, 340.0, 2.5, 5.5, 3.0, 307.0, 16.0, 53.0, 50.0,    // 数值默认值
        "#5d5d5d".to_string(),                                    // 普通圆点色
        "#44d62c".to_string(),                                    // 激活色
        "#fd8611".to_string(),                                    // Hypershift 色
    ));                                                           // 默认值结束
    let (cycle_x, cycle_y) = parse_cycle_xy(js);                  // 解析 DPI 循环热点兜底坐标
    let mut left_rows = 0usize;                                   // 左侧标注行计数器
    let mut right_rows = 0usize;                                  // 右侧标注行计数器
    let mut items = Vec::new();                                   // 收集热点项
    for (idx, x, y, is_left) in calls {                           // 逐条画线调用
        let Some((key, _declared_side, enabled)) = buttons.get(idx) else { // 查对应按钮定义
            continue;                                             // 越界则跳过
        };                                                        // 查找结束
        let side = if is_left { "left" } else { "right" };        // 按调用参数决定标注侧
        let row = if is_left {                                    // 左侧行号
            let r = left_rows;                                    // 取当前计数
            left_rows += 1;                                       // 自增
            r                                                     // 返回行号
        } else {                                                  // 右侧行号
            let r = right_rows;                                   // 取当前计数
            right_rows += 1;                                      // 自增
            r                                                     // 返回行号
        };                                                        // 行号确定
        let (id, label) = button_meta(key);                       // 映射本地 ID 与中文标签
        items.push(ButtonLayoutItemDto {                          // 构造热点项
            id,                                                   // 本地按键 ID
            key: key.clone(),                                     // 雷云原始键名
            label,                                                // 中文标签
            side: side.to_string(),                               // 标注侧
            row,                                                  // 行号
            x: x.unwrap_or(cycle_x),                              // X 坐标，缺失用循环热点
            y: y.unwrap_or(cycle_y),                              // Y 坐标，缺失用循环热点
            enabled: *enabled,                                    // 是否启用
        });                                                       // 插入结束
    }                                                             // 调用循环结束
    if items.is_empty() {                                         // 最终无有效热点
        return None;                                              // 返回 None
    }                                                             // 空判断结束
    Some(ButtonLayoutDto {                                        // 构造完整布局 DTO
        cvs_w, cvs_h, dot_radius, circle_radius,                  // 画布与圆点参数
        x_left, x_right, y_start, line_length, dot_gap,           // 连线几何参数
        dot_color, active_color, hyper_color,                     // 颜色
        buttons: items,                                           // 热点列表
        source: "雷云官方按键布局".to_string(),                    // 数据来源标记
        product_id,                                               // 雷云 productId
        button_image_url: parse_prd_image(js, product_id, edition_id).unwrap_or_default(), // 官方俯视产品图 URL
    })                                                            // 返回 Some
}                                                                 // parse_plugin_js 结束

/// Bundled 8-button layout (Viper V3 Pro / DeathAdder V3 Pro family) used when // 无法访问雷云插件时使用的内置 8 键通用布局
/// the Synapse plugin cannot be reached.
pub fn fallback_layout(product_id: u32) -> ButtonLayoutDto {      // 返回内置布局
    let raw = [                                                   // (buttonKey, 侧, x, y, enabled) 固定热点表
        ("LeftClick", "left", 114.0, 58.0, false),                // 左键（不可重映射）
        ("RightClick", "right", 181.0, 58.0, true),               // 右键
        ("ScrollClick", "left", 147.0, 88.0, true),               // 中键
        ("ScrollUp", "right", 148.0, 75.0, true),                 // 滚轮上
        ("ScrollDown", "right", 148.0, 105.0, true),              // 滚轮下
        ("MouseButton5", "left", 88.0, 145.0, true),              // 侧键 5
        ("MouseButton4", "left", 88.0, 175.0, true),              // 侧键 4
        ("CycleUpSensitivityStages", "right", 207.0, 166.0, true), // DPI 升档
    ];                                                            // 热点表结束
    let mut left_rows = 0usize;                                   // 左侧行计数
    let mut right_rows = 0usize;                                  // 右侧行计数
    let buttons = raw                                             // 遍历热点表
        .iter()                                                   // 引用迭代
        .map(|(key, side, x, y, enabled)| {                       // 生成 DTO 项
            let row = if *side == "left" {                        // 左侧
                let r = left_rows;                                // 当前行
                left_rows += 1;                                   // 自增
                r                                                 // 返回
            } else {                                              // 右侧
                let r = right_rows;                               // 当前行
                right_rows += 1;                                  // 自增
                r                                                 // 返回
            };                                                    // 行号结束
            let (id, label) = button_meta(key);                   // 映射 ID 与标签
            ButtonLayoutItemDto {                                 // 构造热点
                id,                                               // 本地 ID
                key: key.to_string(),                             // 雷云键名
                label,                                            // 中文标签
                side: side.to_string(),                           // 侧
                row,                                              // 行
                x: *x,                                            // X
                y: *y,                                            // Y
                enabled: *enabled,                                // 启用
            }                                                     // 构造结束
        })                                                        // 映射结束
        .collect();                                               // 收集为 Vec
    ButtonLayoutDto {                                             // 构造布局 DTO
        cvs_w: 310.0, cvs_h: 340.0,                               // 画布尺寸
        dot_radius: 2.5, circle_radius: 5.5,                      // 圆点/圆圈半径
        x_left: 3.0, x_right: 307.0,                              // 左右基准 X
        y_start: 16.0, line_length: 53.0, dot_gap: 50.0,          // 连线几何
        dot_color: "#5d5d5d".to_string(),                         // 普通色
        active_color: "#44d62c".to_string(),                      // 激活色
        hyper_color: "#fd8611".to_string(),                       // Hypershift 色
        buttons,                                                  // 热点列表
        source: "内置通用布局".to_string(),                        // 来源标记
        product_id,                                               // 产品 ID
        button_image_url: String::new(),                          // 无官方产品图
    }                                                             // 返回布局
}                                                                 // fallback_layout 结束

fn load_cached(product_id: u32) -> Option<ButtonLayoutDto> {      // 从本地缓存读取布局
    let path = cache_dir().join(format!("{product_id}.json"));    // 缓存文件路径
    let text = std::fs::read_to_string(path).ok()?;               // 读取文本
    let mut dto: ButtonLayoutDto = serde_json::from_str(&text).ok()?; // 反序列化
    if dto.buttons.is_empty() || dto.button_image_url.is_empty() { // 缓存不完整（缺热点或缺图片 URL）
        return None;                                              // 视为缓存失效
    }                                                             // 完整性判断结束
    dto.source = "雷云官方按键布局（缓存）".to_string();            // 标注来源为缓存
    dto.product_id = product_id;                                  // 校正 product_id
    Some(dto)                                                     // 返回缓存布局
}                                                                 // load_cached 结束

fn save_cached(product_id: u32, dto: &ButtonLayoutDto) {          // 将解析出的布局写入缓存
    let dir = cache_dir();                                        // 缓存目录
    let _ = std::fs::create_dir_all(&dir);                        // 确保目录存在
    if let Ok(json) = serde_json::to_string(dto) {                // 序列化为紧凑 JSON
        let _ = std::fs::write(dir.join(format!("{product_id}.json")), json); // 写入，忽略失败
    }                                                             // 序列化判断结束
}                                                                 // save_cached 结束

fn download_plugin_js(product_id: u32) -> Option<String> {        // 下载并拼接雷云插件主 JS
    let index_url = format!("{SYNAPSE_BASE}/{product_id}/ui/");   // 插件目录 URL
    let index = String::from_utf8_lossy(&mouse_image::curl_bytes(&index_url).ok()?).into_owned(); // 下载入口 HTML
    let js_at = index.find("static/js/main.")?;                   // 定位 main.<hash>.js 路径
    let name_end = index[js_at..].find('"').map(|p| js_at + p).unwrap_or(index.len()); // 找路径结束引号
    let js_path = &index[js_at..name_end];                        // 截取 JS 相对路径
    let js_url = format!("{index_url}{js_path}");                 // 拼完整 URL
    Some(String::from_utf8_lossy(&mouse_image::curl_bytes(&js_url).ok()?).into_owned()) // 下载并返回文本
}                                                                 // download_plugin_js 结束

fn download_plugin_layout(product_id: u32, edition_id: Option<u32>) -> Option<ButtonLayoutDto> { // 下载并解析布局
    let js = download_plugin_js(product_id)?;                     // 下载插件主 JS
    let mut dto = parse_plugin_js(&js, product_id, edition_id)?;  // 解析热点与参数
    dto.product_id = product_id;                                  // 写入 product_id
    save_cached(product_id, &dto);                                // 缓存结果
    Some(dto)                                                     // 返回布局
}                                                                 // download_plugin_layout 结束

fn identity_for(pid: u16, product_name: &str, serial: Option<&str>) -> (Option<u32>, Option<u32>) { // 解析雷云 productId 与 editionId
    let identity = serial.and_then(mouse_image::synapse_identity_from_logs) // 优先从雷云日志按序列号查精确身份
        .or_else(|| mouse_image::synced_identity_from_cache(pid, product_name)); // 日志缺失时从已同步缓存恢复联名版身份
    let product_id = identity.as_ref().map(|id| id.product_id).or_else(|| { // 日志缺失则查路由表
        let query = mouse_image::canonical_query(pid, product_name); // 归一化型号查询串
        mouse_image::synapse_route(&query).map(|(id, _)| id)      // 查型号到 productId 映射
    });                                                           // product_id 确定
    (product_id, identity.map(|id| id.edition_id))                // 返回 (productId, editionId)
}                                                                 // identity_for 结束

/// Resolve the exact Synapse 4 button layout for the detected device. // 为检测到的设备解析精确的雷云 4 按键布局
/// Runs blocking network/filesystem work; call through `spawn_blocking`. // 含阻塞网络/文件操作，需由 spawn_blocking 调用
pub fn resolve(pid: u16, product_name: &str, serial: Option<&str>, refresh: bool) -> ButtonLayoutDto { // 返回布局
    let (product_id, edition_id) = identity_for(pid, product_name, serial); // 解析雷云身份
    let Some(product_id) = product_id else {                      // 无法识别型号
        return fallback_layout(0);                                // 返回内置布局（productId=0）
    };                                                            // 身份判断结束
    if !refresh {                                                 // 非强制刷新时先查缓存
        if let Some(cached) = load_cached(product_id) {           // 命中缓存
            return cached;                                        // 直接返回
        }                                                         // 缓存判断结束
    }                                                             // 刷新判断结束
    match download_plugin_layout(product_id, edition_id) {        // 在线解析
        Some(dto) => dto,                                         // 成功返回官方布局
        None => fallback_layout(product_id),                      // 失败回退内置布局
    }                                                             // match 结束
}                                                                 // resolve 结束

/// Download and cache the official `prd-3x` product render used by Synapse 4's // 下载并缓存自定义按键页使用的官方 prd-3x 俯视产品图
/// Custom Keys view. Cached separately from the dashboard image because the    // 与概述页图片分开缓存，因为按键画布有固定的
/// button canvas has a fixed 300x340 display box and its own edition-specific  // 300x340 显示框且资源按 edition 区分
/// Webpack asset.
pub fn resolve_button_image(                                      // 返回 (图片字节, MIME 类型)
    pid: u16,                                                     // USB PID
    product_name: &str,                                           // 产品名称
    serial: Option<&str>,                                         // HID 序列号
    refresh: bool,                                                // 是否跳过缓存强制刷新
) -> Option<(Vec<u8>, String)> {                                   // 失败返回 None
    let (product_id, edition_id) = identity_for(pid, product_name, serial); // 解析雷云身份
    let product_id = product_id?;                                 // 无身份直接返回 None
    let key = format!("prd_{product_id}_{}", edition_id.unwrap_or(0)); // 构造缓存键
    let dir = cache_dir();                                        // 缓存目录
    let bin = dir.join(format!("{key}.bin"));                     // 图片二进制缓存路径
    let mime_path = dir.join(format!("{key}.mime"));              // MIME 文本缓存路径
    if !refresh {                                                 // 非强制刷新
        if let (Ok(bytes), Ok(mime)) = (std::fs::read(&bin), std::fs::read_to_string(&mime_path)) { // 读缓存
            if bytes.len() > 256 && !mime.is_empty() {            // 校验缓存有效
                return Some((bytes, mime));                       // 命中直接返回
            }                                                     // 有效性判断结束
        }                                                         // 读取判断结束
    }                                                             // 刷新判断结束
    let url = load_cached(product_id)                             // 先查布局缓存中的图片 URL
        .map(|d| d.button_image_url)                              // 取出 URL
        .filter(|u| !u.is_empty())                                // 过滤空串
        .or_else(|| download_plugin_layout(product_id, edition_id).map(|d| d.button_image_url)) // 回退在线解析布局
        .filter(|u| !u.is_empty())?;                              // 仍为空则返回 None
    let bytes = mouse_image::curl_bytes(&url).ok()?;              // 下载图片字节
    let mime = if url.ends_with(".avif") {                        // 按扩展名推断 MIME
        "image/avif"                                              // AVIF
    } else if url.ends_with(".webp") {                            // WebP
        "image/webp"                                              // WebP
    } else if url.ends_with(".png") {                             // PNG
        "image/png"                                               // PNG
    } else {                                                      // 其他
        "application/octet-stream"                                // 二进制流
    }                                                             // 推断结束
    .to_string();                                                 // 转为 String
    let _ = std::fs::create_dir_all(&dir);                        // 确保缓存目录存在
    if std::fs::write(&bin, &bytes).is_ok() {                     // 写入图片二进制
        let _ = std::fs::write(&mime_path, &mime);                // 同步写入 MIME
    }                                                             // 写入判断结束
    Some((bytes, mime))                                           // 返回结果
}                                                                 // resolve_button_image 结束

#[cfg(test)]                                                      // 仅在测试编译时启用
mod tests {                                                       // 按键布局解析单元测试
    use super::*;                                                 // 导入上层定义

    #[test]                                                       // 测试：内置布局含 8 键且左右各 4
    fn fallback_has_eight_buttons_and_distinct_sides() {          // 验证兜底布局结构
        let layout = fallback_layout(192);                        // 获取内置布局
        assert_eq!(layout.buttons.len(), 8);                      // 断言 8 个按键
        assert_eq!(layout.buttons.iter().filter(|b| b.side == "left").count(), 4); // 左侧 4 个
        assert_eq!(layout.buttons.iter().filter(|b| b.side == "right").count(), 4); // 右侧 4 个
        assert_eq!(layout.buttons[0].id, "left");                 // 首键为左键
        assert_eq!(layout.buttons[7].id, "dpi");                  // 末键为 DPI 键
    }                                                             // 用例结束

    #[test]                                                       // 测试：解析官方 drawLines 与 buttonList
    fn parses_official_draw_calls_and_button_list() {
        // 构造仿真的压缩插件 JS 片段（原始字符串内不可插入行尾注释）
        let js = r##"groupName:"TOP VIEW",buttonList:[{buttonKey:"LeftClick",defaultValue:"LEFT_CLICK",isEnabled:!1,buttonPos:"left"},{buttonKey:"RightClick",defaultValue:"RIGHT_CLICK",isEnabled:!0,buttonPos:"right"},{buttonKey:"ScrollClick",defaultValue:"SCROLL_CLICK",isEnabled:!0,buttonPos:"left"}]
        const t={cvsH:340,cvsW:310,dotRadius:2.5,circleRadius:5.5,xLeft:3,xRight:307,yStart:16,lineLength:53,dotColor:"#5d5d5d",activeColor:"#44d62c",hyperColor:"#fd8611",dotGap:50,xCenter:155.5}
        this.drawLines=()=>{this.ctx.clearRect(0,0,XT.h5.cvsW,XT.h5.cvsH),this.drawLine(0,this.props.buttonList[0],114,58,!0),this.drawLine(1,this.props.buttonList[1],181,58,!1),this.drawLine(2,this.props.buttonList[2],this.state.Xcycle,this.state.Ycycle,!1),this.drawLine=},this.state={Xcycle:207,Ycycle:166}"##;
        let dto = parse_plugin_js(js, 192, Some(129)).unwrap();   // 解析该片段
        assert_eq!(dto.buttons.len(), 3);                         // 断言 3 个热点
        assert_eq!(dto.buttons[0].label, "左键单击");              // 断言中文标签
        assert!(!dto.buttons[0].enabled);                         // 断言 isEnabled:!1 解析为 false
        assert_eq!(dto.buttons[2].x, 207.0);                      // 断言变量坐标回退到 Xcycle
        assert_eq!(dto.buttons[2].y, 166.0);                      // 断言变量坐标回退到 Ycycle
        assert_eq!(dto.circle_radius, 5.5);                       // 断言画布常量
    }                                                             // 用例结束

    #[test]                                                       // 测试：按 edition 解析官方 prd-3x 图片
    fn parses_official_prd_image_for_edition() {
        // 构造仿真的 webpack 映射片段（原始字符串内不可插入行尾注释）
        let js = r##"98338:(e,E,a)=>{var _={"./192_0/img_prods/prd-3x.png":31779,"./192_129/img_prods/prd-3x.png":68649};e.exports=_},68649:(e,E,a)=>{"use strict";e.exports=a.p+"static/media/prd-3x.daf7da1f.avif"}"##;
        let url = parse_prd_image(js, 192, Some(129)).unwrap();   // 指定 edition 129
        assert_eq!(                                               // 断言图片 URL
            url,                                                  // 实际结果
            "https://apps.razer.com/synapse/products/192/ui/static/media/prd-3x.daf7da1f.avif" // 期望 URL
        );                                                        // 断言结束
        assert_eq!(parse_prd_image(js, 192, None), None);          // 不指定 edition 时精确匹配失败
    }                                                             // 用例结束

    #[test]                                                       // 测试：异步分包哈希与媒体路径提取
    fn parses_async_chunk_hash_and_media() {
        // 构造仿真的分包表片段（原始字符串内不可插入行尾注释）
        let js = r##"4152:"0880c50b",4403:"2520a66c""##;
        assert_eq!(find_chunk_hash(js, 4152).as_deref(), Some("0880c50b")); // 断言哈希提取
        // 构造仿真的分包模块片段（原始字符串内不可插入行尾注释）
        let chunk = r##"4152:(e,d,n)=>{e.exports=n.p+"static/media/prd-3x.15b6d5ad.avif"}"##;
        assert_eq!(find_media_path(chunk).as_deref(), Some("static/media/prd-3x.15b6d5ad.avif")); // 断言媒体路径
    }                                                             // 用例结束
}                                                                 // 测试模块结束
