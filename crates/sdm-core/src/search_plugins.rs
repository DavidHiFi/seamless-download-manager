//! Unified torrent search: windowless nova3 Python plugins plus native Prowlarr and Jackett.
//! Dedupes by info hash and redacts API keys from anything shown or logged.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::settings::SearchSettings;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchHit {
    pub name: String,
    /// Magnet link, HTTP .torrent URL, or plugin download URL.
    pub link: String,
    /// Size in bytes (-1 or 0 when unknown).
    pub size: i64,
    /// Seeders (-1 when unknown).
    pub seeders: i64,
    /// Leechers (-1 when unknown).
    pub leechers: i64,
    /// Display name of the plugin/indexer.
    pub engine: String,
    /// Plugin short id (e.g. "vimm", "prowlarr") or site URL.
    pub engine_id: String,
    /// Description page URL, if provided.
    pub desc_link: String,
    /// Publish timestamp (unix seconds) or formatted date string.
    pub pub_date: String,
    /// Extracted 40-char hex info hash if present (used for deduplication & copy-hash).
    pub info_hash: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SiteStatus {
    pub id: String,
    pub name: String,
    /// "ok" | "empty" | "error" | "skipped"
    pub state: String,
    pub count: usize,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchResponse {
    pub hits: Vec<SearchHit>,
    pub statuses: Vec<SiteStatus>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub url: String,
    pub categories: Vec<String>,
    pub enabled: bool,
    /// "nova3" | "native"
    pub kind: String,
    pub has_download: bool,
}

pub fn search_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("search").join("nova3")
}

pub fn engines_dir(data_dir: &Path) -> PathBuf {
    search_dir(data_dir).join("engines")
}

pub fn qbt_nova3_dir() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    let p = PathBuf::from(local).join("qBittorrent").join("nova3");
    p.is_dir().then_some(p)
}

/// Redacts `apikey=...` or `api_key=...` query parameters before any string is logged or shown.
pub fn redact_secrets(text: &str) -> String {
    let mut out = text.to_string();
    for key in ["apikey=", "api_key=", "passkey=", "token="] {
        let lower = out.to_ascii_lowercase();
        let mut search_from = 0;
        let mut rebuilt = String::with_capacity(out.len());
        while let Some(pos) = lower[search_from..].find(key) {
            let abs = search_from + pos;
            rebuilt.push_str(&out[search_from..abs + key.len()]);
            rebuilt.push_str("[REDACTED]");
            let rest = &out[abs + key.len()..];
            let end = rest
                .find(|c: char| c == '&' || c == ' ' || c == '"' || c == '\'' || c == '\r' || c == '\n')
                .unwrap_or(rest.len());
            search_from = abs + key.len() + end;
        }
        rebuilt.push_str(&out[search_from..]);
        out = rebuilt;
    }
    out
}

/// Extract info-hash from a magnet URI if present.
pub fn extract_info_hash(link: &str) -> String {
    let lower = link.to_ascii_lowercase();
    if let Some(pos) = lower.find("xt=urn:btih:") {
        let rest = &lower[pos + 12..];
        let hash: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if hash.len() >= 32 {
            return hash;
        }
    }
    String::new()
}

/// Find a usable Python 3.13+ (or any Python 3) executable for running nova3 plugins.
pub fn find_python(data_dir: &Path, configured: &str) -> Option<PathBuf> {
    let cfg = configured.trim();
    if !cfg.is_empty() {
        let p = PathBuf::from(cfg);
        if p.is_file() {
            return Some(p);
        }
    }
    let managed = data_dir.join("python").join("python.exe");
    if managed.is_file() {
        return Some(managed);
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let base = PathBuf::from(local);
        for candidate in [
            base.join("Programs").join("Python").join("Python314").join("python.exe"),
            base.join("Programs").join("Python").join("Python313").join("python.exe"),
            base.join("Programs").join("Python").join("Python312").join("python.exe"),
            base.join("Microsoft").join("WindowsApps").join("python3.exe"),
        ] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for name in ["python3.exe", "python.exe"] {
        if let Ok(path_env) = std::env::var("PATH") {
            for dir in std::env::split_paths(&path_env) {
                let p = dir.join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// Copy qBittorrent's `nova3` scripts, all search plugins, and RSS feeds into SDM's data dir,
/// and return any discovered Prowlarr/Jackett URLs & API keys.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ImportSummary {
    pub plugins_copied: usize,
    pub rss_copied: bool,
    pub prowlarr_url: Option<String>,
    pub prowlarr_key: Option<String>,
    pub jackett_url: Option<String>,
    pub jackett_key: Option<String>,
}

pub fn import_from_qbittorrent(data_dir: &Path) -> Result<ImportSummary> {
    let src_root = qbt_nova3_dir().ok_or_else(|| anyhow!("qBittorrent's plugin folder was not found on this PC"))?;
    let dst_root = search_dir(data_dir);
    let dst_engines = engines_dir(data_dir);
    fs::create_dir_all(&dst_engines)?;

    for file in ["__init__.py", "nova2.py", "nova2dl.py", "novaprinter.py", "helpers.py", "socks.py", "tracker_scrape.py"] {
        let src = src_root.join(file);
        if src.is_file() {
            let dst = dst_root.join(file);
            if dst.exists() {
                if let Ok(mut perms) = fs::metadata(&dst).map(|m| m.permissions()) {
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(&dst, perms);
                }
            }
            let _ = fs::copy(&src, &dst);
        }
    }

    let mut summary = ImportSummary::default();
    let src_engines = src_root.join("engines");
    if src_engines.is_dir() {
        for entry in fs::read_dir(&src_engines)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.contains(".bak-") || name.ends_with(".pyc") || name.ends_with(".zip") {
                continue;
            }
            let dst = dst_engines.join(&name);
            let _ = fs::copy(&path, &dst);
            if name.ends_with(".py") && !name.starts_with('_') {
                summary.plugins_copied += 1;
            }
        }
    }

    if let Ok(text) = fs::read_to_string(dst_engines.join("prowlarr.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            summary.prowlarr_url = v.get("url").and_then(|x| x.as_str()).map(|s| s.to_string());
            summary.prowlarr_key = v.get("api_key").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string());
        }
    }
    if let Ok(text) = fs::read_to_string(dst_engines.join("jackett.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            summary.jackett_url = v.get("url").and_then(|x| x.as_str()).map(|s| s.to_string());
            summary.jackett_key = v.get("api_key").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string());
        }
    }

    if let Some(roaming) = std::env::var_os("APPDATA") {
        let qbt_rss = PathBuf::from(roaming).join("qBittorrent").join("rss");
        if qbt_rss.is_dir() {
            let dst_rss = data_dir.join("rss");
            let _ = fs::create_dir_all(&dst_rss);
            for f in ["feeds.json", "download_rules.json"] {
                let s = qbt_rss.join(f);
                if s.is_file() && fs::copy(&s, dst_rss.join(f)).is_ok() {
                    summary.rss_copied = true;
                }
            }
        }
    }

    Ok(summary)
}

/// The search plugins shipped with the program, in a `plugins\nova3` folder beside the exe.
pub fn bundled_nova3_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let p = exe.parent()?.join("plugins").join("nova3");
    p.is_dir().then_some(p)
}

/// Ensure SDM's own nova3 folder is seeded on first use: from the plugins shipped
/// with the program, or from qBittorrent on this PC if the bundle is missing.
pub fn ensure_imported(data_dir: &Path) {
    let eng = engines_dir(data_dir);
    // Empty means no engine scripts at all, so a stray cache folder cannot block seeding forever.
    let has_engines = eng.is_dir()
        && fs::read_dir(&eng)
            .map(|d| {
                d.flatten()
                    .any(|e| e.path().extension().is_some_and(|x| x == "py") && !e.file_name().to_string_lossy().starts_with('_'))
            })
            .unwrap_or(false);
    if has_engines {
        return;
    }
    if let Some(src) = bundled_nova3_dir()
        && seed_from(data_dir, &src).is_ok()
    {
        return;
    }
    if seed_from_embedded(data_dir).is_ok() {
        return;
    }
    if qbt_nova3_dir().is_some() {
        let _ = import_from_qbittorrent(data_dir);
    }
}

include!(concat!(env!("OUT_DIR"), "/bundled_nova3.rs"));

/// Writes the plugins packed inside the program into SDM's own folder.
pub fn seed_from_embedded(data_dir: &Path) -> Result<()> {
    if BUNDLED_NOVA3.is_empty() {
        anyhow::bail!("no plugins packed into this build");
    }
    let dst_root = search_dir(data_dir);
    for (rel, bytes) in BUNDLED_NOVA3 {
        let dst = dst_root.join(rel.replace('/', "\\"));
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(dst, bytes)?;
    }
    Ok(())
}

/// Copies the nova3 scripts and every engine from `src` into SDM's own folder.
/// A copy that lands nothing is an error, so the embedded pack gets its turn.
fn seed_from(data_dir: &Path, src: &Path) -> Result<()> {
    let dst_root = search_dir(data_dir);
    let dst_engines = engines_dir(data_dir);
    fs::create_dir_all(&dst_engines)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        if !entry.path().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.contains(".bak-") || name.ends_with(".pyc") || name.ends_with(".zip") {
            continue;
        }
        let _ = fs::copy(entry.path(), dst_root.join(entry.file_name()));
    }
    let src_engines = src.join("engines");
    let mut copied = 0usize;
    if src_engines.is_dir() {
        for entry in fs::read_dir(&src_engines)? {
            let entry = entry?;
            if !entry.path().is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.contains(".bak-") || name.ends_with(".pyc") || name.ends_with(".zip") {
                continue;
            }
            if fs::copy(entry.path(), dst_engines.join(&name)).is_ok() {
                copied += 1;
            }
        }
    }
    if copied == 0 {
        anyhow::bail!("no search plugins could be copied from {src:?}");
    }
    Ok(())
}

/// Parse plugin metadata directly from its Python source (fast, never blocks).
fn parse_plugin_file(path: &Path, disabled: &HashSet<String>) -> Option<PluginInfo> {
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    if stem.starts_with('_') {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    let mut version = String::new();
    let mut name = stem.clone();
    let mut url = String::new();
    let mut categories = vec!["all".to_string()];
    let mut has_download = false;

    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if idx < 15 && version.is_empty() {
            let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
            if let Some(rest) = compact.to_ascii_uppercase().strip_prefix("#VERSION:") {
                let raw_start = compact.len() - rest.len();
                version = compact[raw_start..].to_string();
            }
        }
        if trimmed.starts_with("name") && trimmed.contains('=') && name == stem {
            if let Some(v) = extract_py_str(trimmed) {
                name = v.trim().to_string();
            }
        }
        if trimmed.starts_with("url") && trimmed.contains('=') && url.is_empty() {
            if let Some(v) = extract_py_str(trimmed) {
                url = v.trim().to_string();
            }
        }
        if trimmed.starts_with("supported_categories") {
            for cat in ["anime", "books", "games", "movies", "music", "pictures", "software", "tv"] {
                if trimmed.contains(&format!("'{cat}'")) || trimmed.contains(&format!("\"{cat}\"")) {
                    categories.push(cat.to_string());
                }
            }
        }
        if trimmed.starts_with("def download_torrent(") {
            has_download = true;
        }
    }

    Some(PluginInfo {
        enabled: !disabled.contains(&stem),
        id: stem,
        name,
        version: if version.is_empty() { "1.0".into() } else { version },
        url,
        categories,
        kind: "nova3".into(),
        has_download,
    })
}

fn extract_py_str(line: &str) -> Option<String> {
    let after_eq = line.split_once('=')?.1.trim();
    let quote = after_eq.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let rest = &after_eq[1..];
    let end = rest.find(quote)?;
    Some(rest[..end].to_string())
}

/// Sites that only answer through a self-hosted FlareSolverr; off until its address is set.
pub const NEEDS_FLARESOLVERR: [&str; 3] = ["dodi_repacks", "fitgirl_repacks", "onlinefix"];

pub fn list_plugins(data_dir: &Path, settings: &SearchSettings) -> Vec<PluginInfo> {
    ensure_imported(data_dir);
    let disabled: HashSet<String> = settings.disabled_plugins.iter().cloned().collect();
    let mut out = Vec::new();

    if !settings.prowlarr_url.trim().is_empty() && !settings.prowlarr_api_key.trim().is_empty() {
        out.push(PluginInfo {
            id: "native_prowlarr".into(),
            name: "Prowlarr".into(),
            version: "built-in".into(),
            url: settings.prowlarr_url.clone(),
            categories: vec!["all", "anime", "books", "games", "movies", "music", "pictures", "software", "tv"]
                .into_iter()
                .map(String::from)
                .collect(),
            enabled: !disabled.contains("native_prowlarr"),
            kind: "native".into(),
            has_download: false,
        });
    }
    if !settings.jackett_url.trim().is_empty() && !settings.jackett_api_key.trim().is_empty() {
        out.push(PluginInfo {
            id: "native_jackett".into(),
            name: "Jackett".into(),
            version: "built-in".into(),
            url: settings.jackett_url.clone(),
            categories: vec!["all", "anime", "books", "games", "movies", "music", "pictures", "software", "tv"]
                .into_iter()
                .map(String::from)
                .collect(),
            enabled: !disabled.contains("native_jackett"),
            kind: "native".into(),
            has_download: false,
        });
    }

    let eng = engines_dir(data_dir);
    if let Ok(entries) = fs::read_dir(&eng) {
        let mut files: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("py"))
            .collect();
        files.sort();
        let flare_ready = !settings.flaresolverr_url.trim().is_empty();
        for path in files {
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            // Prowlarr and Jackett are built in natively above; their script copies would
            // only show twice, and fail with no key.
            if stem == "prowlarr" || stem == "jackett" {
                continue;
            }
            if let Some(mut info) = parse_plugin_file(&path, &disabled) {
                if NEEDS_FLARESOLVERR.contains(&stem) && !flare_ready {
                    info.enabled = false;
                }
                out.push(info);
            }
        }
    }
    out
}

pub fn install_plugin_file(data_dir: &Path, source: &Path) -> Result<PluginInfo> {
    if source.extension().and_then(|s| s.to_str()) != Some("py") {
        bail!("Only .py search plugin files can be installed.");
    }
    let name = source.file_name().ok_or_else(|| anyhow!("Invalid plugin path"))?;
    let dst_dir = engines_dir(data_dir);
    fs::create_dir_all(&dst_dir)?;
    let dst = dst_dir.join(name);
    fs::copy(source, &dst).context("Could not copy plugin file")?;
    clear_pycache(&search_dir(data_dir));
    parse_plugin_file(&dst, &HashSet::new()).ok_or_else(|| anyhow!("That file does not look like a search plugin."))
}

pub async fn install_plugin_url(data_dir: &Path, url: &str) -> Result<PluginInfo> {
    let parsed = url::Url::parse(url.trim()).context("Invalid plugin URL")?;
    let file_name = parsed
        .path_segments()
        .and_then(|mut s| s.next_back())
        .filter(|s| s.ends_with(".py"))
        .ok_or_else(|| anyhow!("The link must point to a .py plugin file."))?
        .to_string();
    let client = reqwest::Client::builder().timeout(Duration::from_secs(20)).build()?;
    let body = client.get(url.trim()).send().await?.error_for_status()?.text().await?;
    let dst_dir = engines_dir(data_dir);
    fs::create_dir_all(&dst_dir)?;
    let dst = dst_dir.join(&file_name);
    fs::write(&dst, body)?;
    clear_pycache(&search_dir(data_dir));
    parse_plugin_file(&dst, &HashSet::new()).ok_or_else(|| anyhow!("Downloaded file is not a valid search plugin."))
}

pub fn remove_plugin(data_dir: &Path, plugin_id: &str) -> Result<()> {
    let eng = engines_dir(data_dir);
    let clean = plugin_id.trim();
    if clean.is_empty() || clean.contains(['/', '\\', '.']) {
        bail!("Invalid plugin name.");
    }
    if let Ok(entries) = fs::read_dir(&eng) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.file_stem().and_then(|s| s.to_str()) == Some(clean) {
                let _ = fs::remove_file(p);
            }
        }
    }
    clear_pycache(&search_dir(data_dir));
    Ok(())
}

fn clear_pycache(root: &Path) {
    let cache = root.join("__pycache__");
    if cache.is_dir() {
        let _ = fs::remove_dir_all(&cache);
    }
    let eng_cache = root.join("engines").join("__pycache__");
    if eng_cache.is_dir() {
        let _ = fs::remove_dir_all(&eng_cache);
    }
}

/// Basic adult-name filter matching the owner's novaprinter.py filter.
fn is_nsfw(name: &str) -> bool {
    const TERMS: &[&str] = &[
        "xxx", "porn", "hentai", "jav ", "brazzers", "bangbros", "naughtyamerica",
        "onlyfans", "chaturbate", "myfreecams", "xvideos", "pornhub", "milf",
        "stepmom", "stepsis", "anal ", "blowjob", "creampie", "gangbang", "nsfw",
    ];
    let lower = name.to_ascii_lowercase();
    TERMS.iter().any(|t| lower.contains(t))
}

/// Run a full search across enabled nova3 plugins + native Prowlarr/Jackett + public fallbacks.
pub async fn search(
    data_dir: &Path,
    settings: &SearchSettings,
    query: &str,
    category: &str,
    plugin_scope: &str, // "enabled" | "all" | comma-separated plugin ids
) -> Result<SearchResponse> {
    let query = query.trim();
    anyhow::ensure!(!query.is_empty(), "Type what you want to search for first.");
    ensure_imported(data_dir);

    let all_plugins = list_plugins(data_dir, settings);
    let selected: Vec<PluginInfo> = match plugin_scope {
        "all" => all_plugins.clone(),
        "" | "enabled" => all_plugins.iter().filter(|p| p.enabled).cloned().collect(),
        custom => {
            let wanted: HashSet<&str> = custom.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
            all_plugins.iter().filter(|p| wanted.contains(p.id.as_str())).cloned().collect()
        }
    };

    let nova_plugins: Vec<String> = selected
        .iter()
        .filter(|p| p.kind == "nova3")
        .map(|p| p.id.clone())
        .collect();
    let use_native_prowlarr = selected.iter().any(|p| p.id == "native_prowlarr");
    let use_native_jackett = selected.iter().any(|p| p.id == "native_jackett");

    let mut all_hits: Vec<SearchHit> = Vec::new();
    let mut statuses: Vec<SiteStatus> = Vec::new();

    let mut tasks = Vec::new();

    if !nova_plugins.is_empty() {
        let data_dir_c = data_dir.to_path_buf();
        let py_cfg = settings.python_path.clone();
        let q = query.to_string();
        let cat = if category.is_empty() { "all" } else { category }.to_string();
        let timeout_secs = settings.search_timeout_secs.max(15);
        let plugin_map: HashMap<String, (String, String)> = selected
            .iter()
            .filter(|p| p.kind == "nova3")
            .map(|p| (p.url.trim_end_matches('/').to_ascii_lowercase(), (p.id.clone(), p.name.clone())))
            .collect();
        let flare_url = settings.flaresolverr_url.clone();
        tasks.push(tokio::spawn(async move {
            run_nova3(&data_dir_c, &py_cfg, &nova_plugins, &cat, &q, timeout_secs, &plugin_map, &flare_url).await
        }));
    }

    // What to ask each server for: the global cap (0 = no cap, so ask big), floored so a
    // tiny cap never starves a server that could return more.
    let server_limit = if settings.results_limit == 0 { 5000 } else { settings.results_limit.max(40) };
    if use_native_prowlarr {
        let url = settings.prowlarr_url.clone();
        let key = settings.prowlarr_api_key.clone();
        let q = query.to_string();
        let timeout_secs = settings.site_timeout_secs.max(10);
        tasks.push(tokio::spawn(async move {
            search_prowlarr_native(&url, &key, &q, timeout_secs, server_limit).await
        }));
    }

    if use_native_jackett {
        let url = settings.jackett_url.clone();
        let key = settings.jackett_api_key.clone();
        let q = query.to_string();
        let timeout_secs = settings.site_timeout_secs.max(10);
        tasks.push(tokio::spawn(async move {
            search_jackett_native(&url, &key, &q, timeout_secs, server_limit).await
        }));
    }

    // Fall back to built-in trackers when nothing else ran.
    if tasks.is_empty() {
        let q = query.to_string();
        let limit = settings.results_limit.max(40);
        tasks.push(tokio::spawn(async move {
            match crate::torrent::search(&q, None, limit).await {
                Ok(list) => {
                    let hits: Vec<SearchHit> = list
                        .into_iter()
                        .map(|r| {
                            let hash = extract_info_hash(&r.magnet);
                            SearchHit {
                                name: r.name,
                                link: r.magnet,
                                size: r.size as i64,
                                seeders: r.seeders as i64,
                                leechers: r.leechers as i64,
                                engine: r.site.to_string(),
                                engine_id: r.site.to_string(),
                                desc_link: r.page,
                                pub_date: r.published,
                                info_hash: hash,
                            }
                        })
                        .collect();
                    let count = hits.len();
                    (
                        hits,
                        vec![SiteStatus {
                            id: "builtin".into(),
                            name: "Built-in trackers".into(),
                            state: if count > 0 { "ok" } else { "empty" }.into(),
                            count,
                            message: String::new(),
                        }],
                    )
                }
                Err(e) => (
                    Vec::new(),
                    vec![SiteStatus {
                        id: "builtin".into(),
                        name: "Built-in trackers".into(),
                        state: "error".into(),
                        count: 0,
                        message: e.to_string(),
                    }],
                ),
            }
        }));
    }

    for t in tasks {
        if let Ok((mut hits, mut st)) = t.await {
            all_hits.append(&mut hits);
            statuses.append(&mut st);
        }
    }

    let mut seen = HashSet::new();
    let hide_adult = settings.hide_adult;
    let min_seeds = settings.min_seeds as i64;
    all_hits.retain(|h| {
        if hide_adult && is_nsfw(&h.name) {
            return false;
        }
        if min_seeds > 0 && h.seeders >= 0 && h.seeders < min_seeds {
            return false;
        }
        let key = if !h.info_hash.is_empty() {
            h.info_hash.clone()
        } else {
            h.link.clone()
        };
        seen.insert(key)
    });

    all_hits.sort_by(|a, b| b.seeders.cmp(&a.seeders).then_with(|| b.size.cmp(&a.size)));
    if settings.results_limit > 0 && all_hits.len() > settings.results_limit {
        all_hits.truncate(settings.results_limit);
    }

    Ok(SearchResponse { hits: all_hits, statuses })
}

/// The FlareSolverr settings value as the endpoint the repack plugins POST to.
fn flaresolverr_endpoint(url: &str) -> Option<String> {
    let u = url.trim().trim_end_matches('/');
    if u.is_empty() {
        None
    } else if u.ends_with("/v1") {
        Some(u.to_string())
    } else {
        Some(format!("{u}/v1"))
    }
}

/// The saved FlareSolverr address, read without going through a full Settings load
/// (which can write a fresh key back). Used on the download-resolve path.
fn flaresolverr_from_settings(data_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(data_dir.join("settings.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    flaresolverr_endpoint(v.get("search")?.get("flaresolverr_url")?.as_str()?)
}

async fn run_nova3(
    data_dir: &Path,
    configured_py: &str,
    plugins: &[String],
    category: &str,
    query: &str,
    timeout_secs: u64,
    plugin_map: &HashMap<String, (String, String)>,
    flaresolverr_url: &str,
) -> (Vec<SearchHit>, Vec<SiteStatus>) {
    let Some(python) = find_python(data_dir, configured_py) else {
        return (
            Vec::new(),
            vec![SiteStatus {
                id: "nova3".into(),
                name: "Python plugins".into(),
                state: "error".into(),
                count: 0,
                message: "Python 3 was not found. Set its path in Settings -> Search.".into(),
            }],
        );
    };
    let nova2 = search_dir(data_dir).join("nova2.py");
    if !nova2.is_file() {
        return (
            Vec::new(),
            vec![SiteStatus {
                id: "nova3".into(),
                name: "Python plugins".into(),
                state: "error".into(),
                count: 0,
                message: "nova2.py is missing. Use Import from qBittorrent in Search Plugins.".into(),
            }],
        );
    }

    let mut cmd = Command::new(&python);
    cmd.arg("-I")
        .arg("-Xutf8=1")
        .arg(&nova2)
        .arg(plugins.join(","))
        .arg(category);
    for word in query.split_whitespace() {
        cmd.arg(word);
    }
    // Stderr is discarded: piped but never read, a chatty plugin would fill the pipe
    // buffer, block, and stall the whole search until timeout.
    cmd.stdout(Stdio::piped()).stderr(Stdio::null());
    cmd.kill_on_drop(true);
    if let Some(endpoint) = flaresolverr_endpoint(flaresolverr_url) {
        cmd.env("SDM_FLARESOLVERR_URL", endpoint);
    }
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let Ok(mut child) = cmd.spawn() else {
        return (
            Vec::new(),
            vec![SiteStatus {
                id: "nova3".into(),
                name: "Python plugins".into(),
                state: "error".into(),
                count: 0,
                message: "Could not start Python for search plugins.".into(),
            }],
        );
    };

    let stdout = child.stdout.take();
    let mut hits = Vec::new();
    let mut per_engine: HashMap<String, usize> = HashMap::new();

    let read_fut = async {
        if let Some(out) = stdout {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(hit) = parse_nova_line(&line, plugin_map) {
                    *per_engine.entry(hit.engine.clone()).or_default() += 1;
                    hits.push(hit);
                }
            }
        }
        let _ = child.wait().await;
    };

    if tokio::time::timeout(Duration::from_secs(timeout_secs), read_fut).await.is_err() {
        let _ = child.kill().await;
    }

    let mut statuses: Vec<SiteStatus> = per_engine
        .into_iter()
        .map(|(name, count)| SiteStatus {
            id: name.to_ascii_lowercase(),
            name,
            state: "ok".into(),
            count,
            message: String::new(),
        })
        .collect();
    if statuses.is_empty() {
        statuses.push(SiteStatus {
            id: "nova3".into(),
            name: format!("{} plugins", plugins.len()),
            state: "empty".into(),
            count: 0,
            message: "No matching results".into(),
        });
    }
    (hits, statuses)
}

fn parse_nova_line(line: &str, plugin_map: &HashMap<String, (String, String)>) -> Option<SearchHit> {
    let parts: Vec<&str> = line.split('|').collect();
    if parts.len() < 6 {
        return None;
    }
    let link = parts[0].trim().to_string();
    if link.is_empty() {
        return None;
    }
    let raw_name = parts[1].trim();
    let name = percent_encoding::percent_decode_str(raw_name).decode_utf8_lossy().into_owned();
    let size = parts[2].trim().parse::<i64>().unwrap_or(-1);
    let seeders = parts[3].trim().parse::<i64>().unwrap_or(-1);
    let leechers = parts[4].trim().parse::<i64>().unwrap_or(-1);
    let engine_url = parts[5].trim().to_string();
    let desc_link = parts.get(6).map(|s| s.trim().to_string()).unwrap_or_default();
    let pub_date = parts.get(7).map(|s| s.trim().to_string()).unwrap_or_default();
    let norm = engine_url.trim_end_matches('/').to_ascii_lowercase();
    let (engine_id, engine) = plugin_map
        .get(&norm)
        .cloned()
        .unwrap_or_else(|| (engine_url.clone(), engine_url.clone()));
    let info_hash = extract_info_hash(&link);

    Some(SearchHit {
        name,
        link,
        size,
        seeders,
        leechers,
        engine,
        engine_id,
        desc_link,
        pub_date,
        info_hash,
    })
}

#[derive(Deserialize)]
struct ProwlarrItem {
    #[serde(default)]
    title: String,
    #[serde(rename = "magnetUrl", default)]
    magnet_url: Option<String>,
    #[serde(rename = "downloadUrl", default)]
    download_url: Option<String>,
    #[serde(rename = "infoUrl", default)]
    info_url: Option<String>,
    #[serde(default)]
    size: i64,
    #[serde(default)]
    seeders: Option<i64>,
    #[serde(default)]
    leechers: Option<i64>,
    #[serde(default)]
    indexer: String,
    #[serde(rename = "publishDate", default)]
    publish_date: String,
    #[serde(rename = "infoHash", default)]
    info_hash: Option<String>,
}

async fn search_prowlarr_native(base_url: &str, api_key: &str, query: &str, timeout_secs: u64, limit: usize) -> (Vec<SearchHit>, Vec<SiteStatus>) {
    let base = base_url.trim().trim_end_matches('/');
    let url = format!("{base}/api/v1/search?query={}&type=search&limit={limit}", urlencoding(query));
    let client = match reqwest::Client::builder().timeout(Duration::from_secs(timeout_secs)).build() {
        Ok(c) => c,
        Err(e) => {
            return (
                Vec::new(),
                vec![SiteStatus {
                    id: "native_prowlarr".into(),
                    name: "Prowlarr".into(),
                    state: "error".into(),
                    count: 0,
                    message: redact_secrets(&e.to_string()),
                }],
            )
        }
    };
    let resp = match client.get(&url).header("X-Api-Key", api_key.trim()).send().await {
        Ok(r) => match r.error_for_status() {
            Ok(ok) => ok,
            Err(e) => {
                return (
                    Vec::new(),
                    vec![SiteStatus {
                        id: "native_prowlarr".into(),
                        name: "Prowlarr".into(),
                        state: "error".into(),
                        count: 0,
                        message: redact_secrets(&e.to_string()),
                    }],
                )
            }
        },
        Err(e) => {
            return (
                Vec::new(),
                vec![SiteStatus {
                    id: "native_prowlarr".into(),
                    name: "Prowlarr".into(),
                    state: "error".into(),
                    count: 0,
                    message: format!("Prowlarr is not reachable: {}", redact_secrets(&e.to_string())),
                }],
            )
        }
    };
    let items: Vec<ProwlarrItem> = match resp.json().await {
        Ok(list) => list,
        Err(e) => {
            return (
                Vec::new(),
                vec![SiteStatus {
                    id: "native_prowlarr".into(),
                    name: "Prowlarr".into(),
                    state: "error".into(),
                    count: 0,
                    message: redact_secrets(&e.to_string()),
                }],
            )
        }
    };
    let mut hits = Vec::new();
    for it in items {
        let link = it
            .magnet_url
            .filter(|s| !s.is_empty())
            .or_else(|| it.download_url.filter(|s| !s.is_empty()))
            .unwrap_or_default();
        if link.is_empty() {
            continue;
        }
        let hash = it
            .info_hash
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| extract_info_hash(&link));
        hits.push(SearchHit {
            name: it.title,
            link,
            size: it.size,
            seeders: it.seeders.unwrap_or(-1),
            leechers: it.leechers.unwrap_or(-1),
            engine: if it.indexer.is_empty() { "Prowlarr".into() } else { format!("Prowlarr ({})", it.indexer) },
            engine_id: "native_prowlarr".into(),
            desc_link: it.info_url.unwrap_or_default(),
            pub_date: it.publish_date.chars().take(10).collect(),
            info_hash: hash.to_ascii_lowercase(),
        });
    }
    let count = hits.len();
    (
        hits,
        vec![SiteStatus {
            id: "native_prowlarr".into(),
            name: "Prowlarr".into(),
            state: if count > 0 { "ok" } else { "empty" }.into(),
            count,
            message: String::new(),
        }],
    )
}

async fn search_jackett_native(base_url: &str, api_key: &str, query: &str, timeout_secs: u64, limit: usize) -> (Vec<SearchHit>, Vec<SiteStatus>) {
    let base = base_url.trim().trim_end_matches('/');
    let url = format!(
        "{base}/api/v2.0/indexers/all/results?apikey={}&Query={}&limit={limit}",
        urlencoding(api_key.trim()),
        urlencoding(query)
    );
    let client = match reqwest::Client::builder().timeout(Duration::from_secs(timeout_secs)).build() {
        Ok(c) => c,
        Err(e) => {
            return (
                Vec::new(),
                vec![SiteStatus {
                    id: "native_jackett".into(),
                    name: "Jackett".into(),
                    state: "error".into(),
                    count: 0,
                    message: redact_secrets(&e.to_string()),
                }],
            )
        }
    };
    let text = match client.get(&url).send().await {
        Ok(r) => match r.error_for_status() {
            Ok(ok) => ok.text().await.unwrap_or_default(),
            Err(e) => {
                return (
                    Vec::new(),
                    vec![SiteStatus {
                        id: "native_jackett".into(),
                        name: "Jackett".into(),
                        state: "error".into(),
                        count: 0,
                        message: redact_secrets(&e.to_string()),
                    }],
                )
            }
        },
        Err(e) => {
            return (
                Vec::new(),
                vec![SiteStatus {
                    id: "native_jackett".into(),
                    name: "Jackett".into(),
                    state: "error".into(),
                    count: 0,
                    message: format!("Jackett is not reachable: {}", redact_secrets(&e.to_string())),
                }],
            )
        }
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) else {
        return (
            Vec::new(),
            vec![SiteStatus {
                id: "native_jackett".into(),
                name: "Jackett".into(),
                state: "error".into(),
                count: 0,
                message: "Jackett returned unexpected data".into(),
            }],
        );
    };
    let mut hits = Vec::new();
    if let Some(arr) = val.get("Results").and_then(|v| v.as_array()) {
        for item in arr {
            let link = item
                .get("MagnetUri")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .or_else(|| item.get("Link").and_then(|v| v.as_str()).filter(|s| !s.is_empty()))
                .unwrap_or_default()
                .to_string();
            if link.is_empty() {
                continue;
            }
            let title = item.get("Title").and_then(|v| v.as_str()).unwrap_or_default().to_string();
            let size = item.get("Size").and_then(|v| v.as_i64()).unwrap_or(-1);
            let seeders = item.get("Seeders").and_then(|v| v.as_i64()).unwrap_or(-1);
            let leechers = item.get("Peers").and_then(|v| v.as_i64()).unwrap_or(-1);
            let tracker = item.get("Tracker").and_then(|v| v.as_str()).unwrap_or("Jackett");
            let desc = item.get("Details").and_then(|v| v.as_str()).unwrap_or_default().to_string();
            let date = item.get("PublishDate").and_then(|v| v.as_str()).unwrap_or_default().chars().take(10).collect();
            let hash = item
                .get("InfoHash")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_else(|| extract_info_hash(&link));
            hits.push(SearchHit {
                name: title,
                link,
                size,
                seeders,
                leechers,
                engine: format!("Jackett ({tracker})"),
                engine_id: "native_jackett".into(),
                desc_link: desc,
                pub_date: date,
                info_hash: hash,
            });
        }
    }
    let count = hits.len();
    (
        hits,
        vec![SiteStatus {
            id: "native_jackett".into(),
            name: "Jackett".into(),
            state: if count > 0 { "ok" } else { "empty" }.into(),
            count,
            message: String::new(),
        }],
    )
}

/// Resolve a non-magnet search hit through `nova2dl.py` (windowless, with timeout and redacted errors).
pub async fn resolve_download(
    data_dir: &Path,
    configured_py: &str,
    engine_id: &str,
    link: &str,
) -> Result<String> {
    let trimmed = link.trim();
    if trimmed.starts_with("magnet:?") {
        return Ok(trimmed.to_string());
    }
    // Native Prowlarr/Jackett HTTP links can redirect to magnet: or serve a .torrent directly
    if engine_id == "native_prowlarr" || engine_id == "native_jackett" {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()?;
        if let Ok(resp) = client.get(trimmed).send().await {
            if let Some(loc) = resp.headers().get("location").and_then(|v| v.to_str().ok()) {
                if loc.starts_with("magnet:?") {
                    return Ok(loc.to_string());
                }
            }
        }
        return Ok(trimmed.to_string());
    }

    let Some(python) = find_python(data_dir, configured_py) else {
        return Ok(trimmed.to_string());
    };
    let nova2dl = search_dir(data_dir).join("nova2dl.py");
    if !nova2dl.is_file() {
        return Ok(trimmed.to_string());
    }

    let mut cmd = Command::new(&python);
    cmd.arg("-I")
        .arg("-Xutf8=1")
        .arg(&nova2dl)
        .arg(engine_id)
        .arg(trimmed)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.kill_on_drop(true);
    if let Some(endpoint) = flaresolverr_from_settings(data_dir) {
        cmd.env("SDM_FLARESOLVERR_URL", endpoint);
    }
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().context("Could not run the plugin download helper.")?;
    let output = tokio::time::timeout(Duration::from_secs(180), child.wait_with_output())
        .await
        .map_err(|_| anyhow!("Timed out waiting for the plugin to prepare that download."))?
        .context("Could not run the plugin download helper.")?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let first_line = stdout.lines().next().unwrap_or("").trim();
    if let Some((resolved, _)) = first_line.split_once(' ') {
        if !resolved.trim().is_empty() {
            return Ok(resolved.trim().to_string());
        }
    }
    if !output.status.success() {
        let err = redact_secrets(String::from_utf8_lossy(&output.stderr).trim());
        bail!("Plugin download failed: {}", if err.is_empty() { "unknown error".into() } else { err });
    }
    Ok(trimmed.to_string())
}

fn urlencoding(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_api_keys_in_urls() {
        let s = "Failed GET http://127.0.0.1:9696/api?apikey=SECRET123&q=test";
        let clean = redact_secrets(s);
        assert!(!clean.contains("SECRET123"));
        assert!(clean.contains("apikey=[REDACTED]"));
    }

    #[test]
    fn parses_nova_output_line() {
        let mut map = HashMap::new();
        map.insert("https://example.org".into(), ("example".into(), "Example".into()));
        let line = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567|My%20File|1024|15|3|https://example.org|https://example.org/1|2026-12-11";
        let hit = parse_nova_line(line, &map).unwrap();
        assert_eq!(hit.name, "My File");
        assert_eq!(hit.size, 1024);
        assert_eq!(hit.seeders, 15);
        assert_eq!(hit.leechers, 3);
        assert_eq!(hit.engine, "Example");
        assert_eq!(hit.info_hash, "0123456789abcdef0123456789abcdef01234567");
    }

    #[test]
    fn nsfw_filter_catches_adult_names() {
        assert!(is_nsfw("Some XXX Video 1080p"));
        assert!(!is_nsfw("Ubuntu 24.04 Desktop ISO"));
    }
}
