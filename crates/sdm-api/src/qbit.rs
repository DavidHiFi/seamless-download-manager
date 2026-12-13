//! qBittorrent-style door at `/api/v2/*` for Prowlarr and the *arrs, which only speak that protocol.
//! Blank sign-in is let through because this port listens only on this computer.

use std::fs;
use std::path::PathBuf;

use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::header::{CONTENT_TYPE, SET_COOKIE};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use sdm_core::manager::{AddRequest, DownloadView};
use sdm_engine::SourceKind;
use serde_json::{Map, Value, json};

use crate::AppState;

const API_VERSION: &str = "2.11.3";
const APP_VERSION: &str = "v5.0.0";

pub(crate) fn routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/api/v2/auth/login", post(login))
        .route("/api/v2/auth/logout", post(ok))
        .route("/api/v2/app/version", get(app_version).post(app_version))
        .route("/api/v2/app/webapiVersion", get(api_version).post(api_version))
        .route("/api/v2/app/preferences", get(preferences).post(preferences))
        .route("/api/v2/app/setPreferences", post(ok))
        .route("/api/v2/app/defaultSavePath", get(default_save_path))
        .route("/api/v2/torrents/add", post(add))
        .route("/api/v2/torrents/info", get(info).post(info))
        .route("/api/v2/torrents/categories", get(categories).post(categories))
        .route("/api/v2/torrents/createCategory", post(create_category))
        .route("/api/v2/torrents/editCategory", post(edit_category))
        .route("/api/v2/torrents/setCategory", post(set_category))
        .route("/api/v2/torrents/addTags", post(ok))
        .route("/api/v2/torrents/setForceStart", post(ok))
        .route("/api/v2/torrents/topPrio", post(ok))
        .route("/api/v2/torrents/bottomPrio", post(ok))
        .route("/api/v2/torrents/setShareLimits", post(ok))
        .route("/api/v2/torrents/pause", post(ok))
        .route("/api/v2/torrents/resume", post(ok))
        .route("/api/v2/torrents/stop", post(ok))
        .route("/api/v2/torrents/start", post(ok))
        .route_layer(middleware::from_fn_with_state(state, gate))
}

/// The whole door is closed when the setting is off.
async fn gate(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if !state.manager.settings().qbit_compat_enabled {
        return (StatusCode::NOT_FOUND, "the qBittorrent door is turned off in settings").into_response();
    }
    next.run(req).await
}

fn text(body: &'static str) -> Response {
    ([(CONTENT_TYPE, "text/plain; charset=UTF-8")], body).into_response()
}

async fn ok() -> Response {
    text("Ok.")
}

/// Any name with the manager's API key as the password signs in. A blank name and password
/// also signs in, as only this computer can reach the port.
async fn login(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    let (fields, _) = form(&headers, &body);
    let user = field(&fields, "username").unwrap_or_default();
    let pass = field(&fields, "password").unwrap_or_default();
    let key = state.manager.settings().api_key;
    let good = (user.is_empty() && pass.is_empty()) || (!key.is_empty() && pass == key);
    if !good {
        return text("Fails.");
    }
    let sid = format!("SID={}; HttpOnly; SameSite=Strict; path=/", sdm_core::settings::generate_api_key());
    ([(SET_COOKIE, sid.as_str()), (CONTENT_TYPE, "text/plain; charset=UTF-8")], "Ok.").into_response()
}

async fn app_version() -> Response {
    text(APP_VERSION)
}

async fn api_version() -> Response {
    text(API_VERSION)
}

fn save_path(state: &AppState) -> String {
    state.manager.settings().default_download_folder
}

async fn default_save_path(State(state): State<AppState>) -> Response {
    save_path(&state).into_response()
}

async fn preferences(State(state): State<AppState>) -> Json<Value> {
    let s = state.manager.settings();
    Json(json!({
        "save_path": s.default_download_folder,
        "temp_path_enabled": false,
        "max_ratio_enabled": false,
        "max_ratio": -1,
        "max_ratio_act": 0,
        "max_seeding_time_enabled": false,
        "max_seeding_time": -1,
        "queueing_enabled": false,
        "dht": true,
        "web_ui_port": s.api_port,
        "locale": "en",
    }))
}

async fn categories(State(state): State<AppState>) -> Json<Value> {
    let mut out = Map::new();
    for c in state.manager.categories() {
        out.insert(c.name.clone(), json!({"name": c.name, "savePath": if c.use_folder { c.folder.clone() } else { String::new() }}));
    }
    Json(Value::Object(out))
}

fn ensure_category(state: &AppState, name: &str, save_path: &str) -> bool {
    if state.manager.categories().iter().any(|c| c.name.eq_ignore_ascii_case(name)) {
        return true;
    }
    let cat = sdm_core::Category {
        id: -1,
        name: name.trim().to_string(),
        icon: String::new(),
        folder: save_path.trim().to_string(),
        use_folder: !save_path.trim().is_empty(),
        extensions: Vec::new(),
        url_patterns: Vec::new(),
    };
    state.manager.save_category(cat).is_ok()
}

async fn create_category(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    let (fields, _) = form(&headers, &body);
    let name = field(&fields, "category").unwrap_or_default();
    if name.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, "Fails.").into_response();
    }
    let save_path = field(&fields, "savePath").unwrap_or_default();
    if ensure_category(&state, &name, &save_path) { text("Ok.") } else { (StatusCode::INTERNAL_SERVER_ERROR, "Fails.").into_response() }
}

async fn edit_category(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    let (fields, _) = form(&headers, &body);
    let old_name = field(&fields, "category").unwrap_or_default();
    let new_name = field(&fields, "newCategory").unwrap_or_else(|| old_name.clone());
    let save_path = field(&fields, "savePath").unwrap_or_default();
    if old_name.trim().is_empty() || new_name.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, "Fails.").into_response();
    }
    let existing = state.manager.categories().into_iter().find(|c| c.name.eq_ignore_ascii_case(&old_name));
    match existing {
        Some(mut cat) => {
            cat.name = new_name.trim().to_string();
            if !save_path.trim().is_empty() {
                cat.folder = save_path.trim().to_string();
                cat.use_folder = true;
            }
            match state.manager.save_category(cat) { Ok(_) => text("Ok."), Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "Fails.").into_response() }
        }
        None => if ensure_category(&state, &new_name, &save_path) { text("Ok.") } else { (StatusCode::INTERNAL_SERVER_ERROR, "Fails.").into_response() },
    }
}

async fn set_category(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    let (fields, _) = form(&headers, &body);
    if let Some(name) = field(&fields, "category").filter(|s| !s.trim().is_empty()) {
        let _ = ensure_category(&state, &name, "");
    }
    text("Ok.")
}

/// Saves a sent .torrent file where the manager can open it, and returns its path.
fn keep_torrent_file(state: &AppState, file_name: &str, data: &[u8]) -> std::io::Result<PathBuf> {
    let dir = state.manager.data_dir().join("incoming-torrents");
    fs::create_dir_all(&dir)?;
    let stem: String = file_name
        .trim_end_matches(".torrent")
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')' | '[' | ']') { c } else { '_' })
        .take(150)
        .collect();
    let stem = if stem.trim().is_empty() { "torrent".to_string() } else { stem.trim().to_string() };
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let path = dir.join(format!("{stem}-{stamp}.torrent"));
    fs::write(&path, data)?;
    Ok(path)
}

async fn add(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    let (fields, files) = form(&headers, &body);
    let folder = field(&fields, "savepath").filter(|s| !s.is_empty());
    let paused = matches!(field(&fields, "paused").or_else(|| field(&fields, "stopped")).as_deref(), Some("true"));
    let wanted_category = field(&fields, "category").filter(|s| !s.is_empty());
    let category_id = wanted_category
        .as_ref()
        .and_then(|name| state.manager.categories().into_iter().find(|c| c.name.eq_ignore_ascii_case(name)).map(|c| c.id));

    let mut sources: Vec<String> = Vec::new();
    for urls in fields.iter().filter(|(k, _)| k == "urls").map(|(_, v)| v) {
        sources.extend(urls.split(['\n', '\r']).map(str::trim).filter(|u| !u.is_empty()).map(str::to_string));
    }
    for (name, data) in files.iter().filter(|(k, _, _)| k == "torrents").map(|(_, n, d)| (n, d)) {
        match keep_torrent_file(&state, name, data) {
            Ok(path) => sources.push(path.to_string_lossy().into_owned()),
            Err(e) => {
                tracing::warn!("qBittorrent door could not keep a torrent file: {e}");
                return (StatusCode::INTERNAL_SERVER_ERROR, "Fails.").into_response();
            }
        }
    }
    if sources.is_empty() {
        return (StatusCode::BAD_REQUEST, "Fails.").into_response();
    }
    let mut added = 0;
    for url in sources {
        // Magnets and kept .torrent files are found by the manager itself; plain links stay plain.
        let kind = if url.starts_with("http://") || url.starts_with("https://") { SourceKind::Http } else { SourceKind::Torrent };
        let req = AddRequest { url: url.clone(), kind, folder: folder.clone(), category_id, start: !paused, ..Default::default() };
        match state.manager.add(req) {
            Ok(_) => added += 1,
            Err(e) => tracing::warn!("qBittorrent door could not add a torrent: {e}"),
        }
    }
    if added == 0 { (StatusCode::UNSUPPORTED_MEDIA_TYPE, "Fails.").into_response() } else { text("Ok.") }
}

fn is_torrent(v: &DownloadView) -> bool {
    let u = v.url.to_ascii_lowercase();
    u.starts_with("magnet:?") || u.ends_with(".torrent")
}

fn hash_of(v: &DownloadView) -> String {
    let lower = v.url.to_ascii_lowercase();
    if let Some(at) = lower.find("xt=urn:btih:") {
        let rest = &v.url[at + 12..];
        let h: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if !h.is_empty() {
            return h.to_ascii_lowercase();
        }
    }
    format!("{:040x}", v.id)
}

fn state_of(v: &DownloadView) -> &'static str {
    match v.status.as_str() {
        "downloading" | "retrying" => "downloading",
        "queued" | "added" => "queuedDL",
        "paused" => "pausedDL",
        "completed" => "pausedUP",
        "failed" => "error",
        _ => "unknown",
    }
}

async fn info(State(state): State<AppState>) -> Json<Value> {
    let cats = state.manager.categories();
    let list: Vec<Value> = state
        .manager
        .list()
        .iter()
        .filter(|v| is_torrent(v))
        .map(|v| {
            let size = v.size.unwrap_or(0);
            let progress = if v.status.as_str() == "completed" { 1.0 } else if size > 0 { v.downloaded as f64 / size as f64 } else { 0.0 };
            let category = v.category_id.and_then(|id| cats.iter().find(|c| c.id == id)).map(|c| c.name.clone()).unwrap_or_default();
            json!({
                "hash": hash_of(v),
                "name": v.name,
                "size": size,
                "total_size": size,
                "progress": progress,
                "dlspeed": v.speed,
                "upspeed": 0,
                "eta": v.eta_secs.unwrap_or(8_640_000),
                "state": state_of(v),
                "category": category,
                "tags": "",
                "save_path": v.folder,
                "content_path": format!("{}\\{}", v.folder, v.name),
                "added_on": v.date_added,
                "completion_on": v.date_finished.unwrap_or(-1),
                "ratio": 0,
                "ratio_limit": -2,
                "seeding_time_limit": -2,
                "num_seeds": 0,
                "num_leechs": 0,
                "priority": 0,
                "downloaded": v.downloaded,
                "amount_left": size.saturating_sub(v.downloaded),
            })
        })
        .collect();
    Json(Value::Array(list))
}


fn field(fields: &[(String, String)], name: &str) -> Option<String> {
    fields.iter().find(|(k, _)| k == name).map(|(_, v)| v.trim().to_string())
}

type Fields = Vec<(String, String)>;
type Files = Vec<(String, String, Vec<u8>)>;

/// Reads a urlencoded or multipart form. Unknown shapes give empty lists.
pub(crate) fn form(headers: &HeaderMap, body: &[u8]) -> (Fields, Files) {
    let ct = headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    if ct.to_ascii_lowercase().starts_with("multipart/form-data") {
        let boundary = ct
            .split(';')
            .map(str::trim)
            .find_map(|p| p.strip_prefix("boundary=").or_else(|| p.strip_prefix("BOUNDARY=")))
            .map(|b| b.trim_matches('"').to_string());
        return match boundary {
            Some(b) if !b.is_empty() => multipart(body, &b),
            _ => (Vec::new(), Vec::new()),
        };
    }
    let fields = url::form_urlencoded::parse(body).map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    (fields, Vec::new())
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from >= hay.len() {
        return None;
    }
    hay[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

fn header_param(headers: &str, name: &str) -> Option<String> {
    let lower = headers.to_ascii_lowercase();
    let pat = format!("{name}=\"");
    let mut search = 0;
    while let Some(at) = lower[search..].find(&pat).map(|p| p + search) {
        // `name=` must not be the tail of `filename=`.
        let before = lower[..at].chars().last();
        if before.is_none_or(|c| c == ' ' || c == ';') {
            let start = at + pat.len();
            let end = headers[start..].find('"')? + start;
            return Some(headers[start..end].to_string());
        }
        search = at + pat.len();
    }
    None
}

fn multipart(body: &[u8], boundary: &str) -> (Fields, Files) {
    let delim = format!("--{boundary}");
    let delim = delim.as_bytes();
    let mut fields = Vec::new();
    let mut files = Vec::new();
    let Some(mut pos) = find(body, delim, 0) else { return (fields, files) };
    loop {
        let start = pos + delim.len();
        if body.get(start..start + 2) == Some(b"--") {
            break;
        }
        let part_start = if body.get(start..start + 2) == Some(b"\r\n") { start + 2 } else { start };
        let Some(next) = find(body, delim, part_start) else { break };
        let mut part = &body[part_start..next];
        if part.ends_with(b"\r\n") {
            part = &part[..part.len() - 2];
        }
        if let Some(split) = find(part, b"\r\n\r\n", 0) {
            let head = String::from_utf8_lossy(&part[..split]).into_owned();
            let data = &part[split + 4..];
            if let Some(name) = header_param(&head, "name") {
                match header_param(&head, "filename") {
                    Some(file_name) => files.push((name, file_name, data.to_vec())),
                    None => fields.push((name, String::from_utf8_lossy(data).into_owned())),
                }
            }
        }
        pos = next;
    }
    (fields, files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_multipart_add() {
        let body = b"--XyZ\r\nContent-Disposition: form-data; name=\"category\"\r\n\r\nprowlarr\r\n--XyZ\r\nContent-Disposition: form-data; name=\"torrents\"; filename=\"a b.torrent\"\r\nContent-Type: application/x-bittorrent\r\n\r\nd8:announce\r\n0:e\r\n--XyZ--\r\n";
        let mut h = HeaderMap::new();
        h.insert(CONTENT_TYPE, "multipart/form-data; boundary=XyZ".parse().unwrap());
        let (fields, files) = form(&h, body);
        assert_eq!(fields, vec![("category".to_string(), "prowlarr".to_string())]);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, "torrents");
        assert_eq!(files[0].1, "a b.torrent");
        assert_eq!(files[0].2, b"d8:announce\r\n0:e".to_vec());
    }

    #[test]
    fn reads_a_urlencoded_add() {
        let mut h = HeaderMap::new();
        h.insert(CONTENT_TYPE, "application/x-www-form-urlencoded".parse().unwrap());
        let (fields, files) = form(&h, b"urls=magnet%3A%3Fxt%3Durn%3Abtih%3AABC&paused=false");
        assert_eq!(field(&fields, "urls").as_deref(), Some("magnet:?xt=urn:btih:ABC"));
        assert!(files.is_empty());
    }
}
