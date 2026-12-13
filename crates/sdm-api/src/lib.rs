use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::body::Bytes;
use axum::extract::{Path, Query, Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use sdm_core::manager::{AddRequest, Manager, ManagerEvent};
use sdm_core::torrent::{TorrentCategory, TorrentResult};
use sdm_engine::SourceKind;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

mod qbit;

const API_KEY_HEADER: &str = "x-api-key";

#[derive(Clone)]
struct AppState {
    manager: Arc<Manager>,
}

struct ApiError(StatusCode, String);

impl ApiError {
    fn bad(message: impl Into<String>) -> ApiError {
        ApiError(StatusCode::BAD_REQUEST, message.into())
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> ApiError {
        ApiError(StatusCode::BAD_REQUEST, e.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"ok": false, "error": self.1}))).into_response()
    }
}

type ApiResult = Result<Json<Value>, ApiError>;

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = (a.len() ^ b.len()) as u32;
    let len = a.len().max(b.len());
    for i in 0..len {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= (x ^ y) as u32;
    }
    diff == 0
}

async fn require_key(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let expected = state.manager.settings().api_key;
    let given = req.headers().get(API_KEY_HEADER).and_then(|v| v.to_str().ok()).unwrap_or("");
    if expected.is_empty() || !constant_time_eq(given.as_bytes(), expected.as_bytes()) {
        return ApiError(StatusCode::UNAUTHORIZED, "missing or wrong api key".into()).into_response();
    }
    next.run(req).await
}

fn parse_body(body: &Bytes) -> Result<Value, ApiError> {
    serde_json::from_slice(body).map_err(|_| ApiError::bad("the request body is not valid JSON"))
}

fn str_field(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

fn parse_headers(v: Option<&Value>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    match v {
        Some(Value::Object(map)) => {
            for (k, val) in map {
                if let Some(s) = val.as_str() {
                    out.push((k.clone(), s.to_string()));
                }
            }
        }
        Some(Value::Array(list)) => {
            for entry in list {
                match entry {
                    Value::Array(pair) if pair.len() == 2 => {
                        if let (Some(k), Some(val)) = (pair[0].as_str(), pair[1].as_str()) {
                            out.push((k.to_string(), val.to_string()));
                        }
                    }
                    Value::Object(_) => {
                        let k = entry.get("name").or_else(|| entry.get("key")).and_then(Value::as_str);
                        let val = entry.get("value").and_then(Value::as_str);
                        if let (Some(k), Some(val)) = (k, val) {
                            out.push((k.to_string(), val.to_string()));
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    out.retain(|(k, _)| !k.trim().is_empty());
    out
}

fn kind_of(v: &Value) -> SourceKind {
    match v.get("type").and_then(Value::as_str).map(str::to_ascii_lowercase).as_deref() {
        Some("hls") => SourceKind::Hls,
        Some("torrent") => SourceKind::Torrent,
        Some("video") => SourceKind::Video,
        _ => {
            // A magnet link is a torrent even when nobody said so.
            if str_field(v, "link").or_else(|| str_field(v, "url")).is_some_and(|u| u.trim_start().starts_with("magnet:?")) {
                SourceKind::Torrent
            } else {
                SourceKind::Http
            }
        }
    }
}

fn request_from_source(source: &Value) -> Result<AddRequest, ApiError> {
    let url = str_field(source, "link").or_else(|| str_field(source, "url")).ok_or_else(|| ApiError::bad("an item needs a link"))?;
    let mirrors = source
        .get("mirrors")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let checksum = str_field(source, "checksum");
    Ok(AddRequest {
        url,
        kind: kind_of(source),
        headers: parse_headers(source.get("headers")),
        referrer: str_field(source, "downloadPage"),
        suggested_name: str_field(source, "suggestedName"),
        mirrors,
        checksum,
        video_format: str_field(source, "videoFormat"),
        audio_only: source.get("audioOnly").and_then(Value::as_bool).unwrap_or(false),
        ..Default::default()
    })
}

async fn ping() -> Json<Value> {
    Json(json!({"ok": true, "app": "sdm", "version": env!("CARGO_PKG_VERSION")}))
}

async fn add(State(state): State<AppState>, body: Bytes) -> ApiResult {
    let value = parse_body(&body)?;
    let (items, options) = match &value {
        Value::Array(list) => (list.clone(), Value::Null),
        Value::Object(_) => match value.get("items") {
            Some(Value::Array(list)) => (list.clone(), value.get("options").cloned().unwrap_or(Value::Null)),
            _ => return Err(ApiError::bad("expected an items list")),
        },
        _ => return Err(ApiError::bad("expected an items list")),
    };
    if items.is_empty() {
        return Err(ApiError::bad("the items list is empty"));
    }
    let flag = |name: &str| options.get(name).and_then(Value::as_bool);
    let silent_add = flag("silentAdd").unwrap_or(false);
    let silent_start = flag("silentStart").unwrap_or(false);

    let mut requests = Vec::new();
    for item in &items {
        requests.push(request_from_source(item)?);
    }

    let mut ids = Vec::new();
    for mut req in requests {
        if silent_add {
            req.start = silent_start;
            ids.push(state.manager.add(req)?);
        } else {
            state.manager.request_add(req);
        }
    }
    Ok(Json(json!({"ok": true, "ids": ids})))
}

async fn queues(State(state): State<AppState>) -> Json<Value> {
    let list: Vec<Value> = state.manager.queues().iter().map(|q| json!({"id": q.id, "name": q.name})).collect();
    Json(Value::Array(list))
}

async fn start_headless(State(state): State<AppState>, body: Bytes) -> ApiResult {
    let value = parse_body(&body)?;
    let source = value.get("downloadSource").ok_or_else(|| ApiError::bad("downloadSource is missing"))?;
    let mut req = request_from_source(source)?;
    req.folder = str_field(&value, "folder");
    req.name = str_field(&value, "name");
    req.queue_id = value.get("queueId").and_then(Value::as_i64);
    req.category_id = value.get("categoryId").and_then(Value::as_i64);
    req.start = value.get("startDownload").and_then(Value::as_bool).unwrap_or(false);
    req.start_queue = value.get("startQueue").and_then(Value::as_bool).unwrap_or(false);
    if let Some(user) = str_field(&value, "username") {
        req.basic_auth = Some((user, value.get("password").and_then(Value::as_str).unwrap_or("").to_string()));
    }
    req.speed_limit = value.get("speedLimit").and_then(Value::as_u64).unwrap_or(0);
    req.threads = value.get("threads").and_then(Value::as_u64).map(|n| n as u32);
    let id = state.manager.add(req)?;
    Ok(Json(json!({"ok": true, "id": id})))
}

fn view_json(v: &sdm_core::manager::DownloadView) -> Value {
    let progress = match v.size {
        Some(size) if size > 0 => (v.downloaded as f64 / size as f64).clamp(0.0, 1.0),
        _ => 0.0,
    };
    json!({
        "id": v.id,
        "name": v.name,
        "folder": v.folder,
        "url": v.url,
        "size": v.size,
        "downloaded": v.downloaded,
        "progress": progress,
        "status": v.status.as_str(),
        "error": v.error,
        "speed": v.speed,
        "etaSecs": v.eta_secs,
        "dateAdded": v.date_added,
        "dateFinished": v.date_finished,
        "queueId": v.queue_id,
        "categoryId": v.category_id,
        "connections": v.connections,
    })
}

async fn list_downloads(State(state): State<AppState>) -> Json<Value> {
    Json(Value::Array(state.manager.list().iter().map(view_json).collect()))
}

fn existing(state: &AppState, id: i64) -> Result<(), ApiError> {
    state.manager.get(id).map(|_| ()).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such download".into()))
}

async fn pause(State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult {
    existing(&state, id)?;
    state.manager.pause(id);
    Ok(Json(json!({"ok": true})))
}

async fn resume(State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult {
    existing(&state, id)?;
    state.manager.resume(id);
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct SpeedLimitBody {
    /// Bytes per second; 0 lifts the limit.
    rate: u64,
}

async fn speed_limit(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<SpeedLimitBody>) -> ApiResult {
    existing(&state, id)?;
    state.manager.set_speed_limit(id, body.rate);
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct RefreshLinkBody {
    /// A fresh link for the same file.
    link: String,
}

async fn refresh_link(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<RefreshLinkBody>) -> ApiResult {
    existing(&state, id)?;
    if !state.manager.refresh_link(id, &body.link) {
        return Err(ApiError::bad("that download is not waiting for a fresh link"));
    }
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct TorrentSearchBody {
    /// What to look for.
    query: String,
    /// Keep results to one kind; leave out for everything.
    category: Option<TorrentCategory>,
    /// How many results to show, at most.
    limit: Option<usize>,
}

fn torrent_json(r: &TorrentResult) -> Value {
    json!({
        "name": r.name,
        "magnet": r.magnet,
        "size": r.size,
        "seeders": r.seeders,
        "leechers": r.leechers,
        "category": r.category,
        "site": r.site,
    })
}

async fn torrent_search(Json(body): Json<TorrentSearchBody>) -> ApiResult {
    // Keep long lookups off the request task's stack; the manager's runtime serves them.
    let limit = body.limit.unwrap_or(30).min(100);
    let results = sdm_core::torrent::search(&body.query, body.category, limit).await?;
    Ok(Json(json!({
        "ok": true,
        "results": results.iter().map(torrent_json).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
struct FetchDiscoverBody {
    /// A Hugging Face or GitHub release link.
    url: String,
}

async fn fetch_discover(Json(body): Json<FetchDiscoverBody>) -> ApiResult {
    let (source, files) = sdm_core::fetch::discover(&body.url).await?;
    Ok(Json(json!({
        "ok": true,
        "source": source,
        "files": files,
    })))
}

#[derive(Deserialize)]
struct RemoveQuery {
    file: Option<String>,
}

async fn remove(State(state): State<AppState>, Path(id): Path<i64>, Query(q): Query<RemoveQuery>) -> ApiResult {
    existing(&state, id)?;
    let delete_file = matches!(q.file.as_deref(), Some("1" | "true" | "yes"));
    state.manager.remove(id, delete_file)?;
    Ok(Json(json!({"ok": true})))
}

async fn handoff(State(state): State<AppState>, body: Bytes) -> ApiResult {
    let value = parse_body(&body)?;
    let path = str_field(&value, "path").ok_or_else(|| ApiError::bad("path is missing"))?;
    let id = state.manager.adopt_file(&PathBuf::from(path), str_field(&value, "url"), str_field(&value, "referrer"))?;
    Ok(Json(json!({"ok": true, "id": id})))
}

async fn categories(State(state): State<AppState>) -> Json<Value> {
    let list: Vec<Value> = state.manager.categories().iter().map(|c| json!({"id": c.id, "name": c.name})).collect();
    Json(Value::Array(list))
}

async fn exit(State(state): State<AppState>) -> Json<Value> {
    state.manager.request_exit();
    Json(json!({"ok": true}))
}

async fn show(State(state): State<AppState>) -> Json<Value> {
    state.manager.request_show();
    Json(json!({"ok": true}))
}

async fn not_found() -> ApiError {
    ApiError(StatusCode::NOT_FOUND, "no such route".into())
}

// ---------- aria2-style RPC ----------
// JSON-RPC 2.0 at /rpc so agent tools written for aria2 can drive this manager.
// The secret rides as the first parameter, `token:<api key>`.

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn aria2_status(v: &sdm_core::manager::DownloadView) -> &'static str {
    match v.status.as_str() {
        "downloading" | "retrying" => "active",
        "paused" => "paused",
        "queued" | "added" => "waiting",
        "completed" => "complete",
        "failed" => "error",
        _ => "removed",
    }
}

fn aria2_file(v: &sdm_core::manager::DownloadView) -> Value {
    json!({
        "path": format!("{}\\{}", v.folder, v.name),
        "length": v.size.unwrap_or(0),
        "completedLength": v.downloaded,
        "selected": true,
    })
}

fn aria2_status_json(v: &sdm_core::manager::DownloadView) -> Value {
    json!({
        "gid": v.id.to_string(),
        "status": aria2_status(v),
        "totalLength": v.size.unwrap_or(0),
        "completedLength": v.downloaded,
        "downloadSpeed": v.speed,
        "uploadSpeed": 0,
        "connections": v.connections,
        "numPieces": 0,
        "pieceLength": 0,
        "errorMessage": v.error,
        "files": [aria2_file(v)],
    })
}

async fn rpc(State(state): State<AppState>, body: Bytes) -> Response {
    let value = match parse_body(&body) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(e.1)).into_response(),
    };
    let id = value.get("id").cloned().unwrap_or(Value::Null);
    let method = value.get("method").and_then(Value::as_str).unwrap_or_default().to_string();
    let params = value.get("params").and_then(Value::as_array).cloned().unwrap_or_default();
    // aria2 puts the secret first: token:<key>. The key lives in the manager's settings.
    let secret_ok = match params.first().and_then(Value::as_str).and_then(|s| s.strip_prefix("token:")) {
        Some(given) => given == state.manager.settings().api_key,
        None => state.manager.settings().api_key.is_empty(),
    };
    if !secret_ok {
        let body = rpc_error(id, 1, "Unauthorized");
        return (StatusCode::UNAUTHORIZED, Json(body)).into_response();
    }
    let rest = if params.is_empty() { &params[..] } else { &params[1..] };
    let mut rest = rest.to_vec();
    // The last array parameter can be an options object; methods below pull from it.
    let options = rest.last().and_then(Value::as_object).cloned();
    if options.is_some() {
        rest.pop();
    }
    let result: Result<Value, (i64, String)> = match method.as_str() {
        "aria2.getVersion" => Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "enabledFeatures": ["BitTorrent", "Video", "Mirrors", "HLS"],
        })),
        "aria2.addUri" => {
            let uris: Vec<&str> = rest.iter().filter_map(Value::as_array).flatten().filter_map(Value::as_str).collect();
            let Some(url) = uris.first().copied() else {
                return Json(rpc_error(id, 1, "addUri needs a link")).into_response();
            };
            let kind = if url.trim_start().starts_with("magnet:?") { SourceKind::Torrent } else { SourceKind::Http };
            let mut headers = Vec::new();
            let mut req = sdm_core::manager::AddRequest {
                url: url.to_string(),
                kind,
                start: true,
                ..Default::default()
            };
            if let Some(opts) = &options {
                if let Some(dir) = opts.get("dir").and_then(Value::as_str) {
                    req.folder = Some(dir.to_string());
                }
                if let Some(out) = opts.get("out").and_then(Value::as_str) {
                    req.name = Some(out.to_string());
                }
                if let Some(lines) = opts.get("header").and_then(Value::as_array) {
                    for line in lines.iter().filter_map(Value::as_str) {
                        if let Some((k, v)) = line.split_once(':') {
                            headers.push((k.trim().to_string(), v.trim().to_string()));
                        }
                    }
                }
                if let Some(referer) = opts.get("referer").and_then(Value::as_str) {
                    req.referrer = Some(referer.to_string());
                }
                if let Some(ua) = opts.get("user-agent").and_then(Value::as_str) {
                    req.user_agent = Some(ua.to_string());
                }
                if let Some(n) = opts.get("max-connection-per-server").and_then(Value::as_u64) {
                    req.threads = Some(n as u32);
                }
                if let Some(n) = opts.get("max-overall-download-limit").and_then(Value::as_str).and_then(|s| s.parse::<u64>().ok()) {
                    req.speed_limit = n;
                }
            }
            req.headers = headers;
            match state.manager.add(req) {
                Ok(id) => Ok(json!(id.to_string())),
                Err(e) => Err((1, e.to_string())),
            }
        }
        "aria2.tellStatus" | "aria2.tellActive" | "aria2.tellWaiting" | "aria2.tellStopped" => {
            let views = state.manager.list();
            if method == "aria2.tellStatus" {
                let Some(gid) = rest.first().and_then(Value::as_str).and_then(|s| s.parse::<i64>().ok()) else {
                    return Json(rpc_error(id, 1, "tellStatus needs a gid")).into_response();
                };
                match views.iter().find(|v| v.id == gid) {
                    Some(v) => Ok(aria2_status_json(v)),
                    None => Err((1, "no such download".to_string())),
                }
            } else {
                let wanted: Vec<Value> = views
                    .iter()
                    .filter(|v| match method.as_str() {
                        "aria2.tellActive" => matches!(aria2_status(v), "active"),
                        "aria2.tellWaiting" => matches!(aria2_status(v), "waiting"),
                        _ => matches!(aria2_status(v), "complete" | "error" | "removed" | "paused"),
                    })
                    .map(aria2_status_json)
                    .collect();
                Ok(Value::Array(wanted))
            }
        }
        "aria2.pause" | "aria2.unpause" | "aria2.remove" => {
            let Some(gid) = rest.first().and_then(Value::as_str).and_then(|s| s.parse::<i64>().ok()) else {
                return Json(rpc_error(id, 1, "that needs a gid")).into_response();
            };
            // pause and resume are fire and forget; remove reports.
            if method != "aria2.remove" {
                if method == "aria2.pause" {
                    state.manager.pause(gid);
                } else {
                    state.manager.resume(gid);
                }
                Ok(json!(gid.to_string()))
            } else {
                match state.manager.remove(gid, false) {
                    Ok(()) => Ok(json!(gid.to_string())),
                    Err(e) => Err((1, e.to_string())),
                }
            }
        }
        "aria2.pauseAll" | "aria2.unpauseAll" => {
            for v in state.manager.list() {
                if method == "aria2.pauseAll" {
                    if aria2_status(&v) == "active" {
                        let _ = state.manager.pause(v.id);
                    }
                } else if aria2_status(&v) == "paused" {
                    let _ = state.manager.resume(v.id);
                }
            }
            Ok(json!("ok"))
        }
        _ => Err((32601, format!("Method not found: {method}"))),
    };
    let body = match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err((code, message)) => rpc_error(id, code, &message),
    };
    Json(body).into_response()
}

fn router(manager: Arc<Manager>) -> Router {
    let state = AppState { manager };
    let protected = Router::new()
        .route("/add", post(add))
        .route("/queues", get(queues))
        .route("/start-headless-download", post(start_headless))
        .route("/v1/downloads", get(list_downloads))
        .route("/v1/downloads/{id}/pause", post(pause))
        .route("/v1/downloads/{id}/resume", post(resume))
        .route("/v1/downloads/{id}/speed-limit", post(speed_limit))
        .route("/v1/downloads/{id}/refresh-link", post(refresh_link))
        .route("/v1/torrents/search", post(torrent_search))
        .route("/v1/fetch/discover", post(fetch_discover))
        .route("/v1/downloads/{id}", axum::routing::delete(remove))
        .route("/v1/handoff", post(handoff))
        .route("/v1/show", post(show))
        .route("/v1/categories", get(categories))
        .route("/v1/exit", post(exit))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_key));
    Router::new().route("/ping", post(ping)).route("/rpc", post(rpc)).merge(qbit::routes(state.clone())).merge(protected).fallback(not_found).with_state(state)
}

struct Server {
    port: u16,
    stop: oneshot::Sender<()>,
    join: JoinHandle<()>,
}

async fn bind(manager: &Arc<Manager>, port: u16) -> Result<Server> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = TcpListener::bind(addr).await.with_context(|| format!("could not listen on port {port}"))?;
    let port = listener.local_addr()?.port();
    let (stop, stopped) = oneshot::channel::<()>();
    let app = router(manager.clone());
    let join = tokio::spawn(async move {
        let result = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = stopped.await;
            })
            .await;
        if let Err(e) = result {
            tracing::warn!("api server stopped: {e}");
        }
    });
    Ok(Server { port, stop, join })
}

pub struct ApiHandle {
    port: Arc<std::sync::atomic::AtomicU16>,
    stop: Option<oneshot::Sender<()>>,
    supervisor: JoinHandle<()>,
}

impl ApiHandle {
    pub fn port(&self) -> u16 {
        self.port.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Stops listening. Requests already running finish first.
    pub async fn stop(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let _ = self.supervisor.await;
    }
}

/// Listens on `127.0.0.1:<api_port>` from the manager's settings. A changed port is picked up
/// live, and the key is read on every request. Port 0 picks any free port.
pub async fn serve(manager: Arc<Manager>) -> Result<ApiHandle> {
    let first = bind(&manager, manager.settings().api_port).await?;
    let port = Arc::new(std::sync::atomic::AtomicU16::new(first.port));
    let mut events = manager.subscribe();
    let (stop, mut stopped) = oneshot::channel::<()>();
    let shared = port.clone();
    let supervisor_manager = manager.clone();
    let supervisor = tokio::spawn(async move {
        let mut current = first;
        loop {
            tokio::select! {
                _ = &mut stopped => break,
                event = events.recv() => {
                    match event {
                        Ok(ManagerEvent::SettingsChanged) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            let wanted = supervisor_manager.settings().api_port;
                            if wanted != 0 && wanted != current.port {
                                match bind(&supervisor_manager, wanted).await {
                                    Ok(next) => {
                                        let old = std::mem::replace(&mut current, next);
                                        shared.store(current.port, std::sync::atomic::Ordering::SeqCst);
                                        let _ = old.stop.send(());
                                        let _ = old.join.await;
                                    }
                                    Err(e) => tracing::warn!("could not move the api to port {wanted}: {e}"),
                                }
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            let _ = (&mut stopped).await;
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }
        let _ = current.stop.send(());
        let _ = current.join.await;
    });
    Ok(ApiHandle { port, stop: Some(stop), supervisor })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    async fn raw(port: u16, method: &str, path: &str, ctype: &str, body: &str) -> (u16, String, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut got = Vec::new();
        stream.read_to_end(&mut got).await.unwrap();
        let text = String::from_utf8_lossy(&got).into_owned();
        let status: u16 = text.split_whitespace().nth(1).unwrap().parse().unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        (status, head.to_string(), body.to_string())
    }

    #[tokio::test]
    async fn qbittorrent_door_takes_a_magnet() {
        let (_d, manager, handle, _key) = start().await;
        let port = handle.port();
        let form = "application/x-www-form-urlencoded";
        let (status, head, body) = raw(port, "POST", "/api/v2/auth/login", form, "username=&password=").await;
        assert_eq!(status, 200);
        assert_eq!(body, "Ok.");
        assert!(head.to_ascii_lowercase().contains("set-cookie: sid="));
        let (_, _, body) = raw(port, "POST", "/api/v2/auth/login", form, "username=admin&password=wrong").await;
        assert_eq!(body, "Fails.");
        let (status, _, body) = raw(port, "GET", "/api/v2/app/webapiVersion", form, "").await;
        assert_eq!(status, 200);
        assert_eq!(body, "2.11.3");
        let magnet = "magnet%3A%3Fxt%3Durn%3Abtih%3A0123456789ABCDEF0123456789ABCDEF01234567%26dn%3DTest%2BShow";
        let (status, _, body) = raw(port, "POST", "/api/v2/torrents/add", form, &format!("urls={magnet}&paused=true")).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body, "Ok.");
        let (status, _, body) = raw(port, "GET", "/api/v2/torrents/info", form, "").await;
        assert_eq!(status, 200);
        let list: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(list[0]["hash"], "0123456789abcdef0123456789abcdef01234567");
        let mut settings = manager.settings();
        settings.qbit_compat_enabled = false;
        manager.update_settings(settings).unwrap();
        let (status, _, _) = raw(port, "GET", "/api/v2/app/webapiVersion", form, "").await;
        assert_eq!(status, 404);
        handle.stop().await;
    }

    async fn start() -> (tempfile::TempDir, Arc<Manager>, ApiHandle, String) {
        let dir = tempfile::tempdir().unwrap();
        let manager = Manager::open(dir.path().to_path_buf()).unwrap();
        let mut settings = manager.settings();
        settings.api_port = 0;
        manager.update_settings(settings).unwrap();
        let handle = serve(manager.clone()).await.unwrap();
        let key = manager.settings().api_key;
        (dir, manager, handle, key)
    }

    async fn call(port: u16, method: &str, path: &str, key: Option<&str>, body: Option<&str>) -> (u16, Value) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let body = body.unwrap_or("");
        let key_line = key.map(|k| format!("X-Api-Key: {k}\r\n")).unwrap_or_default();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{key_line}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await.unwrap();
        let text = String::from_utf8_lossy(&raw).into_owned();
        let status: u16 = text.split_whitespace().nth(1).unwrap().parse().unwrap();
        let body = text.split("\r\n\r\n").nth(1).unwrap_or("");
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn ping_needs_no_key() {
        let (_d, _m, handle, _key) = start().await;
        let (status, body) = call(handle.port(), "POST", "/ping", None, Some("{}")).await;
        assert_eq!(status, 200);
        assert_eq!(body["ok"], true);
        assert_eq!(body["app"], "sdm");
        handle.stop().await;
    }

    #[tokio::test]
    async fn other_routes_refuse_without_the_key() {
        let (_d, _m, handle, key) = start().await;
        let port = handle.port();
        let (status, body) = call(port, "GET", "/queues", None, None).await;
        assert_eq!(status, 401);
        assert_eq!(body["ok"], false);
        let (status, _) = call(port, "GET", "/queues", Some("wrong"), None).await;
        assert_eq!(status, 401);
        let (status, _) = call(port, "GET", "/v1/downloads", Some(&key), None).await;
        assert_eq!(status, 200);
        handle.stop().await;
    }

    #[tokio::test]
    async fn silent_add_creates_an_item() {
        let (_d, manager, handle, key) = start().await;
        let port = handle.port();
        let body = r#"{"items":[{"type":"http","link":"https://example.com/a.zip","headers":{"Cookie":"x=1"},"downloadPage":"https://example.com/","suggestedName":"a.zip"}],"options":{"silentAdd":true,"silentStart":false}}"#;
        let (status, reply) = call(port, "POST", "/add", Some(&key), Some(body)).await;
        assert_eq!(status, 200);
        let id = reply["ids"][0].as_i64().unwrap();
        let view = manager.get(id).unwrap();
        assert_eq!(view.name, "a.zip");
        let (_, list) = call(port, "GET", "/v1/downloads", Some(&key), None).await;
        assert_eq!(list[0]["status"], "added");
        handle.stop().await;
    }

    #[tokio::test]
    async fn loud_add_asks_the_window() {
        let (_d, manager, handle, key) = start().await;
        let mut rx = manager.subscribe();
        let body = r#"[{"type":"http","link":"https://example.com/b.zip"}]"#;
        let (status, reply) = call(handle.port(), "POST", "/add", Some(&key), Some(body)).await;
        assert_eq!(status, 200);
        assert_eq!(reply["ids"], json!([]));
        assert!(manager.list().is_empty());
        assert!(matches!(rx.try_recv(), Ok(ManagerEvent::AddRequested(r)) if r.url == "https://example.com/b.zip"));
        handle.stop().await;
    }

    #[tokio::test]
    async fn queues_list_and_bad_input() {
        let (_d, _m, handle, key) = start().await;
        let port = handle.port();
        let (status, body) = call(port, "GET", "/queues", Some(&key), None).await;
        assert_eq!(status, 200);
        assert_eq!(body, json!([{"id": 0, "name": "Main"}]));
        let (status, body) = call(port, "POST", "/add", Some(&key), Some("not json")).await;
        assert_eq!(status, 400);
        assert_eq!(body["ok"], false);
        let (status, _) = call(port, "POST", "/v1/downloads/99/pause", Some(&key), None).await;
        assert_eq!(status, 404);
        handle.stop().await;
    }

    #[tokio::test]
    async fn handoff_adopts_a_file() {
        let (dir, manager, handle, key) = start().await;
        let file = dir.path().join("done.bin");
        std::fs::write(&file, b"abc").unwrap();
        let body = json!({"path": file.to_string_lossy(), "url": "https://example.com/done.bin"}).to_string();
        let (status, reply) = call(handle.port(), "POST", "/v1/handoff", Some(&key), Some(&body)).await;
        assert_eq!(status, 200);
        let id = reply["id"].as_i64().unwrap();
        assert_eq!(manager.get(id).unwrap().downloaded, 3);
        let (status, _) = call(handle.port(), "DELETE", &format!("/v1/downloads/{id}"), Some(&key), None).await;
        assert_eq!(status, 200);
        assert!(manager.get(id).is_none());
        assert!(file.exists());
        handle.stop().await;
    }

    #[tokio::test]
    async fn exit_and_headless_sign_in() {
        let (_d, manager, handle, key) = start().await;
        let port = handle.port();
        let mut settings = manager.settings();
        settings.per_host = vec![sdm_core::PerHostRule {
            host: "*.example.com".into(),
            user_agent: "Site agent".into(),
            threads: 2,
            speed_limit: 1000,
            ..Default::default()
        }];
        manager.update_settings(settings).unwrap();
        let mut rx = manager.subscribe();
        let body = json!({
            "downloadSource": {"link": "https://files.example.com/c.zip"},
            "username": "me", "password": "pw", "startDownload": false
        })
        .to_string();
        let (status, reply) = call(port, "POST", "/start-headless-download", Some(&key), Some(&body)).await;
        assert_eq!(status, 200);
        let id = reply["id"].as_i64().unwrap();
        let item = manager.item(id).unwrap();
        assert_eq!(item.basic_auth, Some(("me".into(), "pw".into())));
        assert_eq!(item.user_agent.as_deref(), Some("Site agent"));
        assert_eq!(item.threads, Some(2));
        assert_eq!(item.speed_limit, 1000);
        let (status, _) = call(port, "POST", "/v1/exit", Some(&key), Some("{}")).await;
        assert_eq!(status, 200);
        let mut saw_exit = false;
        while let Ok(event) = rx.try_recv() {
            saw_exit |= matches!(event, ManagerEvent::ExitRequested);
        }
        assert!(saw_exit);
        let (status, cats) = call(port, "GET", "/v1/categories", Some(&key), None).await;
        assert_eq!(status, 200);
        assert!(cats.as_array().is_some_and(|c| !c.is_empty()));
        handle.stop().await;
    }

    #[test]
    fn constant_time_compare() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
    }

    async fn rpc_call(port: u16, method: &str, params: Value) -> (u16, Value) {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string();
        call(port, "POST", "/rpc", None, Some(&body)).await
    }

    #[tokio::test]
    async fn rpc_answers_aria2_methods() {
        let (_d, _m, handle, key) = start().await;
        let port = handle.port();
        let token = json!(format!("token:{key}"));
        // The wrong secret is refused.
        let (status, body) = rpc_call(port, "aria2.getVersion", json!(["token:wrong"])).await;
        assert_eq!(status, 401);
        assert_eq!(body["error"]["code"], 1);
        // getVersion answers with the app version.
        let (_, body) = rpc_call(port, "aria2.getVersion", json!([token])).await;
        assert_eq!(body["result"]["version"], env!("CARGO_PKG_VERSION"));
        // addUri takes a link and options, and answers a gid.
        let (_, body) = rpc_call(port, "aria2.addUri", json!([token, ["http://example.com/a.zip"], {"out": "a.zip", "dir": "D:\\Tmp"}])).await;
        let gid = body["result"].as_str().unwrap().to_string();
        // tellStatus knows the new download.
        let (_, body) = rpc_call(port, "aria2.tellStatus", json!([token, gid])).await;
        assert_eq!(body["result"]["gid"], gid.as_str());
        assert_eq!(body["result"]["files"][0]["path"], r"D:\Tmp\a.zip");
        // pause and unpause round trip without error.
        let (_, body) = rpc_call(port, "aria2.pause", json!([token, gid])).await;
        assert_eq!(body["result"], gid.as_str());
        let (_, body) = rpc_call(port, "aria2.unpause", json!([token, gid])).await;
        assert_eq!(body["result"], gid.as_str());
        handle.stop().await;
    }
}
