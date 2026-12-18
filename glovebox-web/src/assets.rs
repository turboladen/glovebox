//! The two typefaces the pages are set in, compiled into the binary so the server
//! needs no files beside it.

use axum::{
    extract::Path,
    http::{
        HeaderMap, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH},
    },
    response::{IntoResponse, Response},
};

// One bundled font file: the name its address ends with, its bytes, and a
// validator that is a hash of the bytes, worked out when the binary is built,
// so it changes exactly when the file does.
struct Font {
    name: &'static str,
    bytes: &'static [u8],
    hash: u64,
}

const fn bundled(name: &'static str, bytes: &'static [u8]) -> Font {
    Font {
        name,
        bytes,
        hash: fnv(bytes),
    }
}

const FONTS: [Font; 4] = [
    bundled(
        "barlow-400.woff2",
        include_bytes!("../assets/Barlow-Regular.woff2"),
    ),
    bundled(
        "barlow-600.woff2",
        include_bytes!("../assets/Barlow-SemiBold.woff2"),
    ),
    bundled(
        "jetbrains-mono-400.woff2",
        include_bytes!("../assets/JetBrainsMono-Regular.woff2"),
    ),
    bundled(
        "jetbrains-mono-600.woff2",
        include_bytes!("../assets/JetBrainsMono-SemiBold.woff2"),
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

/// Serves the bundled font file named `name`, or `304 Not Modified` when the
/// request names its current `ETag`. A name no bundled file has is `404`.
pub async fn font(Path(name): Path<String>, request: HeaderMap) -> Response {
    let Some(font) = FONTS.iter().find(|f| f.name == name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let etag = format!("\"{:016x}\"", font.hash);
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
        (CONTENT_TYPE, "font/woff2"),
        (CACHE_CONTROL, "public, max-age=604800"),
        (ETAG, etag.as_str()),
    ];
    if unchanged {
        (StatusCode::NOT_MODIFIED, headers).into_response()
    } else {
        (headers, font.bytes).into_response()
    }
}
