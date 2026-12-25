// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// In-memory static file server backed by assets embedded at compile time. // 由编译期内嵌资源驱动的内存静态文件服务

use axum::body::Body;                                             // 引入响应体类型
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri}; // 引入 HTTP 头、状态码与 URI 类型
use axum::response::{IntoResponse, Response};                    // 引入响应构造 trait
use flate2::read::GzDecoder;                                      // 引入 gzip 解压器
use std::io::Read;                                                // 引入 Read trait

include!(concat!(env!("OUT_DIR"), "/embedded_assets.rs"));       // 编译期包含 build.rs 生成的 ASSETS 静态表

fn accepts_gzip(headers: &HeaderMap) -> bool {                    // 判断客户端是否接受 gzip 编码
    headers                                                       // 请求头集合
        .get(header::ACCEPT_ENCODING)                             // 读取 Accept-Encoding
        .and_then(|v| v.to_str().ok())                            // 转为 UTF-8 字符串，失败返回 None
        .is_some_and(|s| s.to_ascii_lowercase().contains("gzip")) // 忽略大小写检查是否含 gzip
}                                                                 // accepts_gzip 结束

pub async fn serve_asset(uri: Uri, headers: HeaderMap) -> Response { // Axum fallback 处理器：提供内嵌静态资源
    let path = uri.path();                                        // 取得请求路径
    let lookup = if path == "/" || path.is_empty() {              // 根路径映射到首页
        "/index.html"                                             // SPA 入口
    } else {                                                      // 其他路径
        path                                                      // 原样查找
    };                                                            // 路径归一化结束
    let asset = ASSETS.iter().find(|a| a.path == lookup).or_else(|| { // 精确查找资源
        if std::path::Path::new(lookup).extension().is_none() {   // 无扩展名视为前端路由（SPA 回退）
            ASSETS.iter().find(|a| a.path == "/index.html")       // 返回首页由前端路由处理
        } else {                                                  // 带扩展名说明是明确的文件请求
            None                                                  // 不回退，直接 404
        }                                                         // 扩展名判断结束
    });                                                           // 查找结束
    let Some(asset) = asset else {                                // 未找到资源
        return (StatusCode::NOT_FOUND, "Not Found").into_response(); // 返回 404
    };                                                            // 存在性判断结束

    let (body, gzip_encoding) = if asset.gzipped && accepts_gzip(&headers) { // 已压缩且客户端支持 gzip
        (Body::from(asset.bytes), true)                           // 直接返回压缩字节，零拷贝
    } else if asset.gzipped {                                     // 已压缩但客户端不支持 gzip
        let mut plain = Vec::with_capacity(asset.bytes.len() * 3); // 预留解压后缓冲区
        if GzDecoder::new(asset.bytes).read_to_end(&mut plain).is_err() { // 解压
            return (StatusCode::INTERNAL_SERVER_ERROR, "Asset decode error").into_response(); // 解压失败返回 500
        }                                                         // 解压结束
        (Body::from(plain), false)                                // 返回明文，不标记 gzip
    } else {                                                      // 原本未压缩的资源
        (Body::from(asset.bytes), false)                          // 直接返回
    };                                                            // 响应体决策结束

    let mut resp = Response::new(body);                           // 构造响应
    resp.headers_mut().insert(                                    // 设置 Content-Type
        header::CONTENT_TYPE,                                     // 头名
        HeaderValue::from_static(asset.mime),                     // 静态 MIME 值
    );                                                            // 插入结束
    if gzip_encoding {                                            // 返回的是 gzip 数据
        resp.headers_mut()                                        // 设置响应头
            .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip")); // 声明 gzip 编码
    }                                                             // 编码头判断结束
    let cache = if asset.path == "/index.html" || asset.path == "/mouse.png" { // 首页与无哈希回退图每次校验
        "no-cache"                                                // 避免旧版图片长期滞留 WebView2 缓存
    } else {                                                      // 带内容哈希的静态资源可长期缓存
        "public, max-age=86400, immutable"                        // 缓存一天且不可变
    };                                                            // 缓存策略确定
    resp.headers_mut()                                            // 设置 Cache-Control
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache)); // 插入策略
    resp                                                          // 返回响应
}                                                                 // serve_asset 结束
