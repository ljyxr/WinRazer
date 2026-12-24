// SPDX-License-Identifier: GPL-2.0-or-later
// In-memory static file server backed by assets embedded at compile time.

use axum::body::Body;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use flate2::read::GzDecoder;
use std::io::Read;

include!(concat!(env!("OUT_DIR"), "/embedded_assets.rs"));

fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| s.to_ascii_lowercase().contains("gzip"))
}

pub async fn serve_asset(uri: Uri, headers: HeaderMap) -> Response {
    let path = uri.path();
    let lookup = if path == "/" || path.is_empty() {
        "/index.html"
    } else {
        path
    };
    let asset = ASSETS.iter().find(|a| a.path == lookup).or_else(|| {
        if std::path::Path::new(lookup).extension().is_none() {
            ASSETS.iter().find(|a| a.path == "/index.html")
        } else {
            None
        }
    });
    let Some(asset) = asset else {
        return (StatusCode::NOT_FOUND, "Not Found").into_response();
    };

    let (body, gzip_encoding) = if asset.gzipped && accepts_gzip(&headers) {
        (Body::from(asset.bytes), true)
    } else if asset.gzipped {
        let mut plain = Vec::with_capacity(asset.bytes.len() * 3);
        if GzDecoder::new(asset.bytes).read_to_end(&mut plain).is_err() {
            return (StatusCode::INTERNAL_SERVER_ERROR, "Asset decode error").into_response();
        }
        (Body::from(plain), false)
    } else {
        (Body::from(asset.bytes), false)
    };

    let mut resp = Response::new(body);
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(asset.mime),
    );
    if gzip_encoding {
        resp.headers_mut()
            .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    let cache = if asset.path == "/index.html" {
        "no-cache"
    } else {
        "public, max-age=86400, immutable"
    };
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    resp
}
