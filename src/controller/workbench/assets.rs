use super::*;
pub(super) fn is_route_uuid(segment: &str) -> bool {
    Uuid::parse_str(segment).is_ok_and(|u| u.hyphenated().to_string() == segment)
}
pub(super) fn spa_asset_name(relative: &str) -> Option<&str> {
    if relative.starts_with("_app/") {
        return Some(relative);
    }
    let clean = relative.trim_end_matches('/');
    match clean {
        "" | "inbox" | "requirements" | "projects" | "connections" | "settings" => {
            Some("index.html")
        }
        "connect" => Some("connect.html"),
        _ => {
            let parts: Vec<&str> = clean.split('/').collect();
            match parts.as_slice() {
                ["requirements", req] if is_route_uuid(req) => Some("index.html"),
                ["requirements", project, req] if is_route_uuid(project) && is_route_uuid(req) => {
                    Some("index.html")
                }
                ["projects", project] if is_route_uuid(project) => Some("index.html"),
                ["projects", project, tab]
                    if is_route_uuid(project)
                        && matches!(*tab, "overview" | "members" | "policy" | "history") =>
                {
                    Some("index.html")
                }
                ["connections", agent] if is_route_uuid(agent) => Some("index.html"),
                _ => None,
            }
        }
    }
}
pub(super) async fn asset(State(d): State<Desk>, uri: Uri, h: HeaderMap) -> Response {
    if super::super::external_lane(&h, &d.http) != Ok(true) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let raw = uri.path();
    let relative = raw.trim_start_matches('/');
    if !raw.is_ascii()
        || raw.contains('%')
        || raw.contains('\\')
        || raw.contains("//")
        || relative.split('/').any(|p| p == ".." || p.starts_with('.'))
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(name) = spa_asset_name(relative) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let src = d.assets.join(name);
    let Ok(real) = tokio::fs::canonicalize(&src).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if real != src || !real.starts_with(d.assets.as_ref()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(m) = tokio::fs::metadata(&real).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !m.is_file() || m.len() > 4 * 1024 * 1024 {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mime = match Path::new(name).extension().and_then(|e| e.to_str()) {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("html") => "text/html; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("woff2") => "font/woff2",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let Ok(body) = tokio::fs::read(real).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let cache = if name.starts_with("_app/immutable/") {
        "public,max-age=31536000,immutable"
    } else {
        "no-cache"
    };
    (
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, cache),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        body,
    )
        .into_response()
}
