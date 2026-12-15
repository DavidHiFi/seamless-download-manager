use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use sdm_engine::ProxyConfig;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UnitMode {
    #[default]
    BinaryBytes,
    DecimalBytes,
    BinaryBits,
    DecimalBits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SpeedLimitMode {
    #[default]
    Disabled,
    Enabled,
    #[serde(alias = "EnabledWhenBessy")]
    EnabledWhenBusy,
}

/// Settings for links from one site. `host` may hold `*`; the rule with the fewest `*` wins.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PerHostRule {
    pub host: String,
    pub username: String,
    pub password: String,
    pub user_agent: String,
    /// 0 keeps the global setting.
    pub threads: u32,
    /// Bytes per second, 0 = none.
    pub speed_limit: u64,
}

impl fmt::Debug for PerHostRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PerHostRule").field("host", &self.host).finish_non_exhaustive()
    }
}

impl PerHostRule {
    pub fn matches(&self, host: &str) -> bool {
        let pattern = self.host.trim();
        !pattern.is_empty() && crate::util::wildcard_match(pattern, host)
    }
}

/// A user-added Torznab search site (e.g., custom Jackett/Prowlarr or tracker endpoint).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CustomSearchSite {
    pub name: String,
    pub url: String,
    pub api_key: String,
    pub enabled: bool,
}

impl fmt::Debug for CustomSearchSite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomSearchSite")
            .field("name", &self.name)
            .field("url", &self.url)
            .field("enabled", &self.enabled)
            .finish_non_exhaustive()
    }
}

/// Torrent client settings, matching qBittorrent's core behaviour.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TorrentSettings {
    /// Default save folder for torrents. Empty uses `default_download_folder`.
    pub default_save_path: String,
    /// Download into an incomplete folder first, then move when complete.
    pub incomplete_enabled: bool,
    pub incomplete_path: String,
    /// Incoming listening port (0 = automatic).
    pub listen_port: u16,
    /// Keep seeding after the torrent finishes.
    pub seed_enabled: bool,
    /// Stop/remove when upload ratio reaches this value (0.0 = stop immediately when done).
    pub max_ratio: f32,
    /// Stop/remove after seeding this many minutes (0 = no time limit).
    pub max_seed_minutes: u32,
    /// When the seeding limit is hit, remove from the active session (files always stay).
    pub remove_on_limit: bool,
    /// Global torrent upload speed limit in KB/s (0 = unlimited).
    pub upload_limit_kbs: u64,
    /// Global torrent download speed limit in KB/s (0 = unlimited).
    pub download_limit_kbs: u64,
    /// Seconds to wait for magnet metadata before retrying/failing.
    pub metadata_timeout_secs: u64,
    /// Download pieces in order by default.
    pub sequential_default: bool,
    /// Optional Discord webhook URL notified when a torrent is added.
    pub discord_webhook: String,
    /// Poll RSS feeds automatically in the background.
    pub rss_enabled: bool,
    /// Minutes between RSS feed checks.
    pub rss_poll_minutes: u32,
}

impl Default for TorrentSettings {
    fn default() -> Self {
        Self {
            default_save_path: String::new(),
            incomplete_enabled: false,
            incomplete_path: String::new(),
            listen_port: 7776,
            seed_enabled: false,
            max_ratio: 0.0,
            max_seed_minutes: 0,
            remove_on_limit: true,
            upload_limit_kbs: 0,
            download_limit_kbs: 0,
            metadata_timeout_secs: 120,
            sequential_default: false,
            discord_webhook: String::new(),
            rss_enabled: false,
            rss_poll_minutes: 15,
        }
    }
}

impl fmt::Debug for TorrentSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TorrentSettings")
            .field("listen_port", &self.listen_port)
            .field("seed_enabled", &self.seed_enabled)
            .field("max_ratio", &self.max_ratio)
            .finish_non_exhaustive()
    }
}

/// Search tab and plugin settings (nova3 Python plugins + native Prowlarr/Jackett).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchSettings {
    /// Plugin names switched off by the user.
    pub disabled_plugins: Vec<String>,
    /// Default category ("all", "anime", "books", "games", "movies", "music", "pictures", "software", "tv").
    pub default_category: String,
    /// Maximum results kept per search tab.
    pub results_limit: usize,
    /// Per-plugin timeout in seconds.
    pub site_timeout_secs: u64,
    /// Overall search timeout in seconds.
    pub search_timeout_secs: u64,
    /// Filter out adult-named results.
    pub hide_adult: bool,
    /// Default minimum seeders filter (0 = show all).
    pub min_seeds: u32,
    /// Remember open search tabs and query history between restarts.
    pub remember_tabs: bool,
    /// How many past search queries to keep (0 to 99).
    pub history_limit: usize,
    /// Path to python.exe for nova3 plugins. Empty = auto-detect or managed embeddable Python.
    pub python_path: String,
    /// Path to full pythonw.exe for Vimm's Cloudflare session helper.
    pub vimm_helper_python: String,
    /// Native Prowlarr server address.
    pub prowlarr_url: String,
    /// Native Prowlarr API key (never logged).
    pub prowlarr_api_key: String,
    /// Native Jackett server address.
    pub jackett_url: String,
    /// Native Jackett API key (never logged).
    pub jackett_api_key: String,
    /// FlareSolverr address used by repack plugins.
    pub flaresolverr_url: String,
    /// Extra custom Torznab search sites.
    pub custom_sites: Vec<CustomSearchSite>,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            disabled_plugins: vec!["bitsearch".into()],
            default_category: "all".into(),
            results_limit: 5000,
            site_timeout_secs: 20,
            search_timeout_secs: 60,
            hide_adult: true,
            min_seeds: 0,
            remember_tabs: true,
            history_limit: 50,
            python_path: String::new(),
            vimm_helper_python: String::new(),
            prowlarr_url: "http://127.0.0.1:9696".into(),
            prowlarr_api_key: String::new(),
            jackett_url: "http://127.0.0.1:9117".into(),
            jackett_api_key: String::new(),
            flaresolverr_url: String::new(),
            custom_sites: Vec::new(),
        }
    }
}

impl fmt::Debug for SearchSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SearchSettings")
            .field("default_category", &self.default_category)
            .field("results_limit", &self.results_limit)
            .field("prowlarr_url", &self.prowlarr_url)
            .field("jackett_url", &self.jackett_url)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    pub font: Option<String>,
    pub ui_scale: Option<f32>,
    pub language: Option<String>,
    pub show_icon_labels: bool,
    pub use_relative_date_time: bool,
    pub thread_count: u32,
    /// 0 means unlimited.
    pub max_concurrent_downloads: u32,
    pub max_retry_count: u32,
    pub dynamic_part_creation: bool,
    pub use_server_last_modified_time: bool,
    pub append_extension_to_incomplete_downloads: bool,
    pub temp_suffix: String,
    pub use_sparse_file_allocation: bool,
    pub use_average_speed: bool,
    pub show_download_progress_dialog: bool,
    pub show_download_completion_dialog: bool,
    pub speed_limit_mode: SpeedLimitMode,
    /// Bytes per second.
    pub speed_limit: u64,
    pub min_part_size: u64,
    pub auto_start_on_boot: bool,
    pub notification_sound: bool,
    pub general_notification_sound: String,
    pub error_notification_sound: String,
    pub success_notification_sound: String,
    pub default_download_folder: String,
    pub track_deleted_files_on_disk: bool,
    pub delete_partial_file_on_cancellation: bool,
    pub size_unit: UnitMode,
    pub speed_unit: UnitMode,
    pub ignore_ssl_certificates: bool,
    pub use_category_by_default: bool,
    pub user_agent: String,
    pub block_add_when_loading: bool,
    pub use_system_tray: bool,
    pub api_enabled: bool,
    pub api_port: u16,
    pub api_key: String,
    pub window_tint: f32,
    pub start_minimized_to_tray: bool,
    pub proxy: ProxyConfig,
    /// Per-site rules, checked when a link is added.
    pub per_host: Vec<PerHostRule>,
    /// Empty: Windows looks up names. Otherwise an https address that answers DNS questions.
    pub dns_over_https: String,
    /// A download that would leave its drive with less than this many MB is stopped. 0 = off.
    pub min_free_space_mb: u64,
    /// Unpack zip, 7z, rar and tar files next to themselves when they finish.
    pub extract_archives: bool,
    /// Move the archive to the Recycle Bin after it unpacked cleanly.
    pub delete_archive_after_extract: bool,
    /// Ask Windows Security to scan programs and archives when they finish.
    pub scan_downloads: bool,
    /// Finished entries older than this many days leave the list. Files stay. 0 = never.
    pub clear_finished_after_days: u32,
    /// A new file with a name already in the folder replaces it instead of getting _1.
    pub replace_same_name: bool,
    /// A link that already finished and whose file is still there is not downloaded again.
    pub skip_already_downloaded: bool,
    /// When a server says a link expired, hold the download open and wait this many
    /// seconds for a fresh link (from the app, the command line or the browser).
    pub wait_for_fresh_links: bool,
    /// How long to wait for the fresh link, in seconds.
    pub link_wait_secs: u64,
    /// Where the main window was, in physical pixels, so it reopens where it was.
    pub window: Option<WindowRect>,
    /// The left sidebar is open, and how wide it was dragged.
    pub sidebar_open: bool,
    pub sidebar_width: u32,
    /// The typing caret: blue to mauve instead of one colour.
    pub caret_gradient: bool,
    /// Top colour of the caret, as #rrggbb.
    pub caret_top: String,
    /// Bottom colour of the caret, as #rrggbb.
    pub caret_bottom: String,
    /// Caret width in pixels, 1 to 4.
    pub caret_width: u32,
    /// Space between the caret and the letter beside it, in pixels, 2 to 4.
    pub caret_gap: u32,
    /// The caret fades in and out.
    pub caret_blink: bool,
    /// One full fade, in milliseconds, 400 to 3000.
    pub caret_blink_ms: u32,
    /// Torrent engine settings (seeding, ports, limits, incomplete folder, RSS).
    pub torrent: TorrentSettings,
    /// Torrent & plugin search settings (nova3 Python plugins, Prowlarr, Jackett).
    pub search: SearchSettings,
}

/// Physical pixel rect of the main window, saved on close and applied at start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowRect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub maximized: bool,
}

impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Settings").field("api_port", &self.api_port).finish_non_exhaustive()
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "catppuccin_mocha".into(),
            font: None,
            ui_scale: None,
            language: None,
            show_icon_labels: true,
            use_relative_date_time: true,
            thread_count: 8,
            max_concurrent_downloads: 3,
            max_retry_count: 3,
            dynamic_part_creation: true,
            use_server_last_modified_time: false,
            append_extension_to_incomplete_downloads: true,
            temp_suffix: ".sdm-part".into(),
            use_sparse_file_allocation: true,
            use_average_speed: true,
            show_download_progress_dialog: false,
            show_download_completion_dialog: false,
            speed_limit_mode: SpeedLimitMode::Disabled,
            speed_limit: 262_144,
            min_part_size: 524_288,
            auto_start_on_boot: false,
            notification_sound: true,
            general_notification_sound: String::new(),
            error_notification_sound: String::new(),
            success_notification_sound: String::new(),
            default_download_folder: default_download_folder(),
            track_deleted_files_on_disk: false,
            delete_partial_file_on_cancellation: true,
            size_unit: UnitMode::BinaryBytes,
            speed_unit: UnitMode::BinaryBytes,
            ignore_ssl_certificates: false,
            use_category_by_default: true,
            user_agent: String::new(),
            block_add_when_loading: true,
            use_system_tray: true,
            api_enabled: true,
            api_port: 15161,
            api_key: String::new(),
            window_tint: 0.45,
            start_minimized_to_tray: false,
            proxy: ProxyConfig::System,
            per_host: Vec::new(),
            dns_over_https: String::new(),
            min_free_space_mb: 2048,
            extract_archives: true,
            delete_archive_after_extract: false,
            scan_downloads: true,
            clear_finished_after_days: 30,
            replace_same_name: false,
            skip_already_downloaded: true,
            wait_for_fresh_links: true,
            link_wait_secs: 300,
            window: None,
            sidebar_open: true,
            sidebar_width: 236,
            caret_gradient: true,
            caret_top: "#89b4fa".into(),
            caret_bottom: "#cba6f7".into(),
            caret_width: 2,
            caret_gap: 3,
            caret_blink: true,
            caret_blink_ms: 1150,
            torrent: TorrentSettings::default(),
            search: SearchSettings::default(),
        }
    }
}

fn default_download_folder() -> String {
    let base = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Downloads").join("SDM").to_string_lossy().into_owned()
}

pub fn generate_api_key() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut key = String::with_capacity(32);
    let mut buf = [0u8; 64];
    while key.len() < 32 {
        getrandom::fill(&mut buf).expect("system random source");
        for byte in buf {
            if byte < 248 && key.len() < 32 {
                key.push(ALPHABET[(byte % 62) as usize] as char);
            }
        }
    }
    key
}

impl Settings {
    /// Reads the file, falling back to defaults per missing key. A missing file or empty key
    /// gets a fresh api key and is written back.
    pub fn load(path: &Path) -> Result<Settings> {
        let mut settings = match fs::read_to_string(path) {
            Ok(text) if !text.trim().is_empty() => {
                match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
                    Ok(parsed) => parsed,
                    Err(e) => {
                        tracing::warn!("settings.json is corrupt ({e}); backing up and falling back to defaults");
                        let backup = path.with_extension("json.corrupt");
                        let _ = fs::copy(path, &backup);
                        Settings::default()
                    }
                }
            }
            Ok(_) => Settings::default(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(e) => return Err(e).context("could not read settings.json"),
        };
        if settings.api_key.trim().is_empty() {
            settings.api_key = generate_api_key();
            settings.save(path)?;
        }
        Ok(settings)
    }

    /// Pretty JSON through a temp file and a rename. Saves are serialised and each
    /// one writes its own temp file, so two threads saving at once cannot interleave
    /// writes on one temp file or rename each other's work away.
    pub fn save(&self, path: &Path) -> Result<()> {
        static SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = path.with_extension(format!("json.tmp-{}-{n}", std::process::id()));
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&tmp, path).context("could not replace settings.json")?;
        Ok(())
    }

    pub fn effective_speed_limit(&self) -> u64 {
        match self.speed_limit_mode {
            SpeedLimitMode::Disabled => 0,
            _ => self.speed_limit,
        }
    }

    pub fn default_folder(&self) -> PathBuf {
        PathBuf::from(&self.default_download_folder)
    }

    /// The rule for a link, if any: fewest `*` first, then the longest fixed text, then list order.
    pub fn rule_for(&self, url: &str) -> Option<&PerHostRule> {
        let host = url::Url::parse(url).ok()?.host_str()?.to_ascii_lowercase();
        let mut rules: Vec<&PerHostRule> = self.per_host.iter().filter(|r| r.matches(&host)).collect();
        rules.sort_by_key(|r| {
            let stars = r.host.matches('*').count();
            (stars, std::cmp::Reverse(r.host.trim().len() - stars))
        });
        rules.into_iter().next()
    }

    /// The DNS-over-HTTPS address in use, or None for the system resolver.
    pub fn doh_url(&self) -> Option<String> {
        let url = self.dns_over_https.trim();
        (!url.is_empty()).then(|| url.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_generates_key_and_persists() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let first = Settings::load(&path).unwrap();
        assert_eq!(first.api_key.len(), 32);
        assert!(first.api_key.chars().all(|c| c.is_ascii_alphanumeric()));
        let second = Settings::load(&path).unwrap();
        assert_eq!(first.api_key, second.api_key);
        assert_eq!(second.api_port, 15161);
    }

    #[test]
    fn missing_keys_fall_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"thread_count": 4, "api_key": "abc"}"#).unwrap();
        let s = Settings::load(&path).unwrap();
        assert_eq!(s.thread_count, 4);
        assert_eq!(s.temp_suffix, ".sdm-part");
        assert_eq!(s.api_key, "abc");
        assert_eq!(s.min_free_space_mb, 2048);
        assert!(s.extract_archives && s.scan_downloads && s.skip_already_downloaded);
        assert!(!s.delete_archive_after_extract && !s.replace_same_name);
        assert_eq!(s.clear_finished_after_days, 30);
    }

    #[test]
    fn save_is_atomic_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let s = Settings { api_key: "k".into(), proxy: ProxyConfig::Manual { url: "http://p:1".into() }, ..Settings::default() };
        s.save(&path).unwrap();
        assert!(!dir.path().join("settings.json.tmp").exists());
        assert_eq!(Settings::load(&path).unwrap(), s);
    }

    #[test]
    fn per_host_prefers_fewest_wildcards() {
        let rule = |host: &str, threads| PerHostRule { host: host.into(), threads, ..Default::default() };
        let s = Settings {
            per_host: vec![rule("*", 1), rule("*.example.com", 2), rule("files.example.com", 3), rule("", 9)],
            ..Settings::default()
        };
        assert_eq!(s.rule_for("https://files.example.com/a.zip").unwrap().threads, 3);
        assert_eq!(s.rule_for("https://cdn.Example.com/a.zip").unwrap().threads, 2);
        assert_eq!(s.rule_for("https://other.net/a.zip").unwrap().threads, 1);
        assert!(Settings::default().rule_for("https://other.net/").is_none());
        assert!(s.rule_for("not a link").is_none());
    }

    #[test]
    fn keys_are_unique() {
        assert_ne!(generate_api_key(), generate_api_key());
    }

    #[test]
    fn window_rect_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut s = Settings::load(&path).unwrap();
        assert!(s.window.is_none());
        s.window = Some(WindowRect { x: -400, y: 120, w: 1120, h: 700, maximized: false });
        s.save(&path).unwrap();
        let reloaded = Settings::load(&path).unwrap();
        assert_eq!(reloaded.window, Some(WindowRect { x: -400, y: 120, w: 1120, h: 700, maximized: false }));
    }

    #[test]
    fn missing_window_key_falls_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"thread_count": 4, "api_key": "abc"}"#).unwrap();
        let s = Settings::load(&path).unwrap();
        assert_eq!(s.window, None);
        assert_eq!(s.thread_count, 4);
    }
}
