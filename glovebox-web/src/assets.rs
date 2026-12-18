//! The files the pages load: the two typefaces they are set in and the site's
//! icon, compiled into the binary so the server needs no files beside it.

use axum::{
    extract::Path,
    http::{
        HeaderMap, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH},
    },
    response::{IntoResponse, Response},
};

// One bundled file: the name its address ends with, its media type, its
// bytes, and a validator that is a hash of the bytes, worked out when the
// binary is built, so it changes exactly when the file does.
struct Asset {
    name: &'static str,
    media_type: &'static str,
    bytes: &'static [u8],
    hash: u64,
}

const fn bundled(name: &'static str, media_type: &'static str, bytes: &'static [u8]) -> Asset {
    Asset {
        name,
        media_type,
        bytes,
        hash: fnv(bytes),
    }
}

const WOFF2: &str = "font/woff2";

const ASSETS: [Asset; 5] = [
    bundled(
        "barlow-400.woff2",
        WOFF2,
        include_bytes!("../assets/Barlow-Regular.woff2"),
    ),
    bundled(
        "barlow-600.woff2",
        WOFF2,
        include_bytes!("../assets/Barlow-SemiBold.woff2"),
    ),
    bundled(
        "jetbrains-mono-400.woff2",
        WOFF2,
        include_bytes!("../assets/JetBrainsMono-Regular.woff2"),
    ),
    bundled(
        "jetbrains-mono-600.woff2",
        WOFF2,
        include_bytes!("../assets/JetBrainsMono-SemiBold.woff2"),
    ),
    bundled(
        "favicon.svg",
        "image/svg+xml",
        include_bytes!("../assets/favicon.svg"),
    ),
];

// The FNV-1a hash of `bytes`.
const fn fnv(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    hash
}

/// Serves the bundled file named `name`, or `304 Not Modified` when the
/// request names its current `ETag`. A name no bundled file has is `404`.
pub async fn file(Path(name): Path<String>, request: HeaderMap) -> Response {
    let Some(asset) = ASSETS.iter().find(|a| a.name == name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let etag = format!("\"{:016x}\"", asset.hash);
    // `If-None-Match` compares weakly, so a tag a cache marked `W/` matches.
    let unchanged = request
        .get(IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .map(str::trim)
                .any(|t| t == "*" || t.strip_prefix("W/").unwrap_or(t) == etag)
        });
    let headers = [
        (CONTENT_TYPE, asset.media_type),
        (CACHE_CONTROL, "public, max-age=604800"),
        (ETAG, etag.as_str()),
    ];
    if unchanged {
        (StatusCode::NOT_MODIFIED, headers).into_response()
    } else {
        (headers, asset.bytes).into_response()
    }
}
