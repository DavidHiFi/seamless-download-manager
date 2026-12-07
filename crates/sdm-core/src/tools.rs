//! Managed helpers for video pages: yt-dlp and ffmpeg live in one folder the app
//! owns, so no system install and no PATH hunting. `update` downloads the current
//! Windows build from the project's own GitHub release (both binaries in one zip),
//! so a missing or broken helper is one call from fresh.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Where the helpers live: `<data folder>\tools`. Stable across updates so a
/// paused video job finds its helper again.
pub fn tools_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("tools")
}

pub fn ytdlp_path(data_dir: &Path) -> PathBuf {
    tools_dir(data_dir).join("yt-dlp.exe")
}

pub fn ffmpeg_path(data_dir: &Path) -> PathBuf {
    tools_dir(data_dir).join("ffmpeg.exe")
}

/// True when the helpers this job needs are on disk.
pub fn helpers_ready(data_dir: &Path, audio_only: bool) -> bool {
    ytdlp_path(data_dir).is_file() && (!audio_only || ffmpeg_path(data_dir).is_file())
}

/// The release asset that carries both helpers for Windows.
pub const TOOLS_ASSET: &str = "sdm-video-tools-windows.zip";

fn tools_release_url() -> String {
    "https://github.com/DavidHiFi/seamless-download-manager/releases/latest/download/sdm-video-tools-windows.zip"
        .to_string()
}

fn client() -> Result<reqwest::Client, anyhow::Error> {
    Ok(reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36")
        .connect_timeout(TIMEOUT)
        .timeout(TIMEOUT)
        .build()?)
}

/// Downloads and unpacks the helper pack, replacing what is there. Returns the
/// helper version that landed (yt-dlp prints its own).
pub async fn update(data_dir: &Path) -> Result<String> {
    let dir = tools_dir(data_dir);
    std::fs::create_dir_all(&dir).with_context(|| "could not create the helpers folder")?;
    let bytes = client()?
        .get(tools_release_url())
        .send()
        .await
        .context("could not reach the helpers download")?
        .error_for_status()
        .context("the helpers download was refused")?
        .bytes()
        .await
        .context("the helpers download stopped part way")?;
    let staging = dir.join("update");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;
    let archive = staging.join("tools.zip");
    std::fs::write(&archive, &bytes)?;
    let ok = std::process::Command::new(r"C:\Windows\System32\tar.exe")
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(&staging)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    anyhow::ensure!(ok, "the helper pack would not unpack");
    let _ = std::fs::remove_file(&archive);
    for name in ["yt-dlp.exe", "ffmpeg.exe"] {
        let from = staging.join(name);
        anyhow::ensure!(from.is_file(), "the helper pack is missing {name}");
        std::fs::rename(&from, dir.join(name)).with_context(|| format!("could not put {name} in place"))?;
    }
    let _ = std::fs::remove_dir_all(&staging);
    Ok(helper_version(&ytdlp_path(data_dir)))
}

/// Runs `yt-dlp --version`; an unreadable helper reports "unknown".
pub fn helper_version(path: &Path) -> String {
    std::process::Command::new(path)
        .arg("--version")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

#[cfg(windows)]
use std::os::windows::process::CommandExt as _;
