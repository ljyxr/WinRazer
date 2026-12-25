// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Embeds the trunk-built Leptos UI directly into the server executable so the // 将 trunk 构建出的 Leptos UI 直接嵌入服务端 EXE
// app ships as a single self-contained .exe. Text/wasm/svg assets are gzip    // 实现单文件自包含分发；文本/wasm/svg 在编译期 gzip 压缩
// compressed at build time; already-compressed images are embedded verbatim.  // 已压缩的图片直接原样嵌入

use flate2::write::GzEncoder;                                     // 引入 gzip 编码器
use flate2::Compression;                                          // 引入压缩级别枚举
use std::fs;                                                      // 引入文件系统操作
use std::io::Write;                                               // 引入 Write trait
use std::path::{Path, PathBuf};                                   // 引入路径类型

fn mime_for(path: &Path) -> &'static str {                        // 按文件扩展名推断 HTTP MIME 类型
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") { // 取扩展名字符串，缺失视为空串
        "html" => "text/html; charset=utf-8",                     // HTML 页面
        "css" => "text/css; charset=utf-8",                       // 样式表
        "js" | "mjs" => "text/javascript; charset=utf-8",         // JS 模块
        "wasm" => "application/wasm",                             // WebAssembly 二进制
        "svg" => "image/svg+xml",                                 // SVG 矢量图
        "png" => "image/png",                                     // PNG 图片
        "jpg" | "jpeg" => "image/jpeg",                           // JPEG 图片
        "ico" => "image/x-icon",                                  // 图标文件
        "json" => "application/json",                             // JSON 数据
        _ => "application/octet-stream",                          // 未知类型按二进制流
    }                                                             // match 结束
}                                                                 // mime_for 结束

fn gzip(data: &[u8]) -> Option<Vec<u8>> {                         // 仅当压缩收益明显时才返回压缩结果
    if data.len() < 256 {                                         // 小文件不值得压缩
        return None;                                              // 直接返回 None
    }                                                             // 长度判断结束
    let mut enc = GzEncoder::new(Vec::new(), Compression::best()); // 使用最高压缩比
    enc.write_all(data).ok()?;                                    // 写入原始数据，失败返回 None
    let compressed = enc.finish().ok()?;                          // 完成压缩并取出结果
    if compressed.len() + 32 < data.len() {                       // 至少省下 32 字节才采用
        Some(compressed)                                          // 返回压缩数据
    } else {                                                      // 压缩收益不足
        None                                                      // 保留原始字节
    }                                                             // 收益判断结束
}                                                                 // gzip 结束

fn main() {                                                       // build.rs 入口，在 cargo 编译前执行
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR")); // 取得 crate 根目录
    let dist = manifest.join("..").join("ui").join("dist");       // 定位 ui/dist 构建产物目录
    println!("cargo:rerun-if-changed={}", dist.display());        // 声明监听目录变化，触发重新构建

    let mut files: Vec<PathBuf> = Vec::new();                     // 收集所有待嵌入文件
    if dist.is_dir() {                                            // 目录存在
        collect(&dist, &mut files);                               // 递归收集
    }                                                             // 目录判断结束
    files.sort();                                                 // 排序保证生成代码稳定可复现

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")); // 取得 cargo 输出目录
    let asset_dir = out.join("embedded");                         // 压缩资源临时目录
    let _ = fs::create_dir_all(&asset_dir);                       // 确保目录存在，忽略错误

    let mut entries = Vec::new();                                 // 生成 Rust 代码条目列表
    for file in files {                                           // 逐个文件处理
        println!("cargo:rerun-if-changed={}", file.display());    // 声明监听单文件变化
        let rel = file.strip_prefix(&dist).expect("child of dist"); // 取得相对 dist 的路径
        let rel_str = rel.to_string_lossy().replace('\\', "/");   // 统一使用 URL 正斜杠
        let mime = mime_for(rel);                                 // 推断 MIME
        let raw = match fs::read(&file) {                         // 读取文件原始字节
            Ok(b) => b,                                           // 成功
            Err(_) => continue,                                   // 读取失败跳过
        };                                                        // 读取结束
        let compressed = gzip(&raw);                              // 尝试 gzip 压缩

        let (gzipped, data) = match compressed {                  // 决定最终嵌入的字节来源
            Some(gz) => {                                         // 采用压缩版本
                let name = rel_str.replace(['/', '.', '-'], "_"); // 生成合法文件名
                let out_file = asset_dir.join(format!("{name}.gz")); // 写入 OUT_DIR/embedded
                if fs::write(&out_file, &gz).is_err() {           // 写入失败
                    continue;                                     // 跳过该资源
                }                                                 // 写入成功
                (true, out_file)                                  // 标记为 gzip 且指向压缩文件
            }                                                     // 压缩分支结束
            None => (false, file.clone()),                        // 未压缩，直接用原文件
        };                                                        // 决策结束

        // Absolute path in include_bytes! avoids depending on cargo's cwd. // 使用绝对路径避免依赖 cargo 工作目录
        let bytes_path = data.to_string_lossy().replace('\\', "/"); // 统一正斜杠
        entries.push(format!(                                     // 生成一条 EmbeddedAsset 字面量
            "    EmbeddedAsset {{ path: \"/{rel_str}\", mime: \"{mime}\", gzipped: {gzipped}, bytes: include_bytes!(\"{bytes_path}\") }}," // 代码模板
        ));                                                       // 追加结束
    }                                                             // 文件循环结束

    // 生成完整的静态资源表源码：包含 EmbeddedAsset 结构与 ASSETS 静态数组
    let generated = format!(                                      // 字符串模板保持纯 Rust 代码，避免把注释写进生成文件
        "// Generated by build.rs - do not edit.\n\
         pub struct EmbeddedAsset {{\n\
         \x20   pub path: &'static str,\n\
         \x20   pub mime: &'static str,\n\
         \x20   pub gzipped: bool,\n\
         \x20   pub bytes: &'static [u8],\n\
         }}\n\
         pub static ASSETS: &[EmbeddedAsset] = &[\n{}\n];\n",
        entries.join("\n")                                        // 填入所有条目
    );                                                            // 格式化结束
    fs::write(out.join("embedded_assets.rs"), generated).expect("write embedded_assets.rs"); // 写出生成文件

    // Give the single-file desktop exe the official Razer Synapse icon and    // 为单文件桌面 EXE 写入雷云官方图标
    // proper Windows file properties (visible in Explorer / taskbar / shortcut). // 及资源管理器/任务栏可见的文件属性
    println!("cargo:rerun-if-changed=src/assets/synapse_app.ico"); // 图标变化时触发重编
    let mut res = winres::WindowsResource::new();                 // 创建 Windows 资源编译器
    res.set_icon("src/assets/synapse_app.ico");                   // 设置应用图标（雷云 ICO）
    res.set("ProductName", "WinRazer");                           // 产品名称
    res.set("FileDescription", "WinRazer - Razer Synapse 4 compatible desktop console"); // 文件描述
    res.set("CompanyName", "WinRazer");                           // 公司名称
    res.set("LegalCopyright", "GPL-2.0-or-later");                // 版权/许可证
    if let Err(e) = res.compile() {                               // 编译资源到 EXE，失败仅警告不阻断构建
        println!("cargo:warning=Windows resource compile failed: {e}"); // 输出构建警告
    }                                                             // 编译结果判断结束
    // GNU ld 不会从静态库 libresource.a 中拉入没有符号引用的 resource.o，      // 说明为何必须直接链接目标文件
    // 因此显式把 resource.o 作为链接输入，确保图标与版本信息真正写入 EXE。      // 让图标/版本资源在资源管理器与任务栏可见
    let rc_obj = out.join("resource.o");                          // winres 在 OUT_DIR 生成的 COFF 资源目标文件
    if rc_obj.is_file() {                                         // 仅 GNU 工具链会生成该文件
        println!("cargo:rustc-link-arg={}", rc_obj.display());    // 无条件直接链接，绕过静态库符号解析
        println!("cargo:rerun-if-changed={}", rc_obj.display());  // 资源目标变化时触发重新链接
    }                                                             // 文件存在判断结束
}                                                                 // main 结束

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {                  // 递归收集目录下所有文件
    if let Ok(rd) = fs::read_dir(dir) {                           // 尝试读取目录
        for entry in rd.flatten() {                               // 忽略单个读取失败的条目
            let path = entry.path();                              // 取得条目路径
            if path.is_dir() {                                    // 子目录
                collect(&path, out);                              // 递归处理
            } else if path.is_file() {                            // 普通文件
                out.push(path);                                   // 加入结果
            }                                                     // 类型判断结束
        }                                                         // 循环结束
    }                                                             // 目录读取结束
}                                                                 // collect 结束
