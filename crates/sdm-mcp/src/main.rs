//! Model Context Protocol server for the Seamless Download Manager.
//!
//! Speaks newline-delimited JSON-RPC 2.0 on stdio, as MCP stdio servers do. Tools map onto
//! the app's local API, so an agent harness can add, watch and steer downloads. The app must
//! be running (or startable with `sdm --show`); this binary never opens a window.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("SeamlessDownloadManager")
}

struct Api {
    base: String,
    key: String,
    client: reqwest::Client,
}

impl Api {
    fn from_dir(dir: &std::path::Path) -> Result<Api, String> {
        let settings = sdm_core::Settings::load(&dir.join("settings.json")).map_err(|e| format!("could not read the settings: {e}"))?;
        if !settings.api_enabled {
            return Err("the browser link is off in the app's settings, so the tools cannot reach it".into());
        }
        Ok(Api {
            base: format!("http://127.0.0.1:{}", settings.api_port),
            key: settings.api_key,
            client: reqwest::Client::builder().timeout(Duration::from_secs(20)).build().map_err(|e| e.to_string())?,
        })
    }

    async fn call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value, String> {
        let mut req = self.client.request(method, format!("{}{}", self.base, path)).header("X-Api-Key", &self.key);
        if let Some(body) = body {
            req = req.json(&body);
        }
        let resp = req.send().await.map_err(|e| format!("could not reach the app: {e}"))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if !status.is_success() {
            let why = value.get("error").and_then(Value::as_str).map(str::to_string).unwrap_or(text);
            return Err(format!("the app said no: {why}"));
        }
        Ok(value)
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
        },
    })
}

fn tools() -> Vec<Value> {
    vec![
        tool(
            "sdm_add",
            "Add a download. Plain links download directly; a magnet link is a torrent; a video page (YouTube and friends) is grabbed as a video.",
            json!({
                "url": {"type": "string", "description": "The link, or a magnet: link."},
                "type": {"type": "string", "enum": ["http", "video", "torrent", "hls"], "description": "Leave out to detect from the link."},
                "quality": {"type": "string", "enum": ["best", "1080", "720", "480", "audio"], "description": "Video pages only. audio keeps only the sound, as MP3."},
                "folder": {"type": "string", "description": "Where to save it."},
                "name": {"type": "string", "description": "File name to save as."},
                "mirrors": {"type": "array", "items": {"type": "string"}, "description": "Other links serving the same file."},
                "start": {"type": "boolean", "description": "Start downloading at once. Default true."}
            }),
            &["url"],
        ),
        tool(
            "sdm_list",
            "List every download with its number, state, progress and speed.",
            json!({}),
            &[],
        ),
        tool(
            "sdm_status",
            "One download in full: progress, speed, links, folder, any problem.",
            json!({"id": {"type": "integer", "description": "The download's number from sdm_list."}}),
            &["id"],
        ),
        tool("sdm_pause", "Pause a download.", json!({"id": {"type": "integer"}}), &["id"]),
        tool("sdm_resume", "Resume a paused download.", json!({"id": {"type": "integer"}}), &["id"]),
        tool(
            "sdm_remove",
            "Take a download off the list. The finished file stays on disk unless delete_file is true.",
            json!({"id": {"type": "integer"}, "delete_file": {"type": "boolean"}}),
            &["id"],
        ),
    ]
}

async fn run_tool(api: &Api, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "sdm_add" => {
            let url = args.get("url").and_then(Value::as_str).ok_or("url is missing")?;
            let mut source = json!({"link": url});
            if let Some(kind) = args.get("type").and_then(Value::as_str) {
                source["type"] = json!(kind);
            }
            if url.trim_start().starts_with("magnet:?") {
                source["type"] = json!("torrent");
            }
            match args.get("quality").and_then(Value::as_str) {
                Some("audio") => {
                    source["type"] = json!("video");
                    source["audioOnly"] = json!(true);
                }
                Some(q) if q == "1080" || q == "720" || q == "480" => {
                    source["type"] = json!("video");
                    source["videoFormat"] = json!(format!("bv*[height<={q}]+ba/b[height<={q}]/b"));
                }
                Some("best") => source["type"] = json!("video"),
                Some(q) => return Err(format!("quality is best, 1080, 720, 480 or audio, not {q}")),
                None => {}
            }
            if let Some(mirrors) = args.get("mirrors").and_then(Value::as_array) {
                source["mirrors"] = Value::Array(mirrors.clone());
            }
            let body = json!({
                "downloadSource": source,
                "folder": args.get("folder"),
                "name": args.get("name"),
                "startDownload": args.get("start").and_then(Value::as_bool).unwrap_or(true),
            });
            let answer = api.call(reqwest::Method::POST, "/start-headless-download", Some(body)).await?;
            let id = answer.get("id").and_then(Value::as_i64).unwrap_or_default();
            Ok(json!({"id": id, "text": format!("Added download {id}.")}))
        }
        "sdm_list" => {
            let list = api.call(reqwest::Method::GET, "/v1/downloads", None).await?;
            let rows: Vec<Value> = list
                .as_array()
                .into_iter()
                .flatten()
                .map(|v| {
                    json!({
                        "id": v["id"],
                        "name": v["name"],
                        "status": v["status"],
                        "progress": v["progress"],
                        "speed": v["speed"],
                        "error": v["error"],
                    })
                })
                .collect();
            Ok(json!({"count": rows.len(), "downloads": rows}))
        }
        "sdm_status" => {
            let id = args.get("id").and_then(Value::as_i64).ok_or("id is missing")?;
            api.call(reqwest::Method::GET, &format!("/v1/downloads/{id}"), None).await
        }
        "sdm_pause" => {
            let id = args.get("id").and_then(Value::as_i64).ok_or("id is missing")?;
            api.call(reqwest::Method::POST, &format!("/v1/downloads/{id}/pause"), Some(json!({}))).await?;
            Ok(json!({"text": format!("Paused download {id}.")}))
        }
        "sdm_resume" => {
            let id = args.get("id").and_then(Value::as_i64).ok_or("id is missing")?;
            api.call(reqwest::Method::POST, &format!("/v1/downloads/{id}/resume"), Some(json!({}))).await?;
            Ok(json!({"text": format!("Resumed download {id}.")}))
        }
        "sdm_remove" => {
            let id = args.get("id").and_then(Value::as_i64).ok_or("id is missing")?;
            let file = if args.get("delete_file").and_then(Value::as_bool).unwrap_or(false) { "?file=1" } else { "" };
            api.call(reqwest::Method::DELETE, &format!("/v1/downloads/{id}{file}"), None).await?;
            Ok(json!({"text": format!("Removed download {id}.")}))
        }
        _ => Err(format!("no tool called {name}")),
    }
}

fn reply(id: Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

fn reply_error(id: Value, code: i64, message: String) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let dir = std::env::args().nth(1).map(PathBuf::from).unwrap_or_else(data_dir);
    let mut stdin = BufReader::new(tokio::io::stdin());
    let mut stdout = tokio::io::stdout();
    let mut line = String::new();
    loop {
        line.clear();
        if stdin.read_line(&mut line).await.unwrap_or(0) == 0 {
            break;
        }
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let id = value.get("id").cloned().unwrap_or(Value::Null);
        let method = value.get("method").and_then(Value::as_str).unwrap_or_default().to_string();
        let out = match method.as_str() {
            "initialize" => reply(
                id,
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "seamless-download-manager", "version": env!("CARGO_PKG_VERSION")},
                }),
            ),
            "tools/list" => reply(id, json!({"tools": tools()})),
            "tools/call" => {
                let name = value["params"]["name"].as_str().unwrap_or_default().to_string();
                let args = value["params"]["arguments"].clone();
                match Api::from_dir(&dir) {
                    Ok(api) => match run_tool(&api, &name, &args).await {
                        Ok(mut result) => {
                            // Text first, then any structured answer, so both readers are happy.
                            let text = result.get("text").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| result.to_string());
                            result.as_object_mut().map(|o| o.remove("text"));
                            reply(id, json!({"content": [{"type": "text", "text": text}], "structuredContent": result}))
                        }
                        Err(e) => reply(id, json!({"content": [{"type": "text", "text": e}], "isError": true})),
                    },
                    Err(e) => reply(id, json!({"content": [{"type": "text", "text": e}], "isError": true})),
                }
            }
            // Notifications and unknown methods get no reply unless they are requests.
            _ => {
                if id.is_null() {
                    continue;
                }
                reply_error(id, 32601, format!("Method not found: {method}"))
            }
        };
        if stdout.write_all(out.as_bytes()).await.is_err() {
            break;
        }
        let _ = stdout.write_all(b"\n").await;
        let _ = stdout.flush().await;
    }
}
