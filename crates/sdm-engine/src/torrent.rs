//! Torrent downloads through one shared librqbit Session. Supports magnet links,
//! http(s) .torrent URLs, and local .torrent files, with incomplete folder moving,
//! configurable seeding limits, global/per-torrent rate limits, and live peer counts.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use librqbit::limits::LimitsConfig;
use librqbit::{AddTorrent, AddTorrentOptions, ListenerOptions, Session, SessionOptions};
use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, interval};

use crate::{Control, EngineError, Event, JobSpec, OnExists, ProbeInfo, ResumeState, Validator};

fn to_nz_u32(bps: u64) -> Option<NonZeroU32> {
    let clamped = bps.min(u32::MAX as u64) as u32;
    NonZeroU32::new(clamped)
}

async fn shared_session(inner: &crate::EngineInner, fallback_dir: &Path) -> Result<Arc<Session>, String> {
    let mut guard = inner.torrent_session.lock().await;
    if let Some(session) = guard.as_ref() {
        return Ok(session.clone());
    }
    let mut opts = SessionOptions::default();
    if inner.cfg.torrent_listen_port > 0 {
        opts.listen = Some(ListenerOptions {
            listen_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), inner.cfg.torrent_listen_port),
            ..ListenerOptions::default()
        });
    }
    opts.ratelimits = LimitsConfig {
        upload_bps: to_nz_u32(inner.cfg.torrent_upload_limit_bps),
        download_bps: to_nz_u32(inner.cfg.torrent_download_limit_bps),
    };
    opts.fastresume = true;
    let session = Session::new_with_opts(fallback_dir.to_path_buf(), opts)
        .await
        .map_err(|e| format!("the torrent client could not start: {e}"))?;
    *guard = Some(session.clone());
    Ok(session)
}

fn is_local_torrent_path(url: &str) -> bool {
    let t = url.trim();
    if t.starts_with("magnet:") || t.starts_with("http://") || t.starts_with("https://") {
        return false;
    }
    Path::new(t).is_file()
}

fn move_to_final(from: &Path, to: &Path) -> std::io::Result<()> {
    if from == to || !from.exists() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) => {
            // Cross-device move fallback
            if from.is_dir() {
                copy_dir_all(from, to)?;
                std::fs::remove_dir_all(from)
            } else {
                std::fs::copy(from, to)?;
                std::fs::remove_file(from)
            }
        }
    }
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

pub(crate) async fn run(
    inner: Arc<crate::EngineInner>,
    spec: JobSpec,
    _resume: Option<ResumeState>,
    events: mpsc::UnboundedSender<Event>,
    mut ctrl: mpsc::UnboundedReceiver<Control>,
) {
    let fail = |error: EngineError| {
        let state = ResumeState { file_name: spec.file_name.clone().unwrap_or_default(), ..ResumeState::default() };
        let _ = events.send(Event::Failed { error, state });
    };

    let work_dir: PathBuf = spec
        .torrent_incomplete_dir
        .clone()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| spec.dest_dir.clone());
    if let Err(e) = std::fs::create_dir_all(&work_dir) {
        return fail(EngineError::Disk(format!("could not create folder: {e}")));
    }

    let session = match shared_session(&inner, &work_dir).await {
        Ok(s) => s,
        Err(msg) => return fail(EngineError::Other(msg)),
    };

    let mut opts = AddTorrentOptions::default();
    opts.output_folder = Some(work_dir.to_string_lossy().into_owned());
    opts.overwrite = matches!(spec.on_exists, OnExists::Overwrite);
    opts.paused = false;
    let dl_limit = if spec.speed_limit > 0 {
        spec.speed_limit
    } else {
        inner.cfg.torrent_download_limit_bps
    };
    opts.ratelimits = LimitsConfig {
        upload_bps: to_nz_u32(inner.cfg.torrent_upload_limit_bps),
        download_bps: to_nz_u32(dl_limit),
    };

    let add_source = if is_local_torrent_path(&spec.url) {
        match AddTorrent::from_local_filename(spec.url.trim()) {
            Ok(src) => src,
            Err(e) => return fail(EngineError::Other(format!("could not read that torrent file: {e}"))),
        }
    } else {
        AddTorrent::from_url(spec.url.as_str())
    };

    let handle = match session.add_torrent(add_source, Some(opts)).await {
        Ok(response) => match response.into_handle() {
            Some(h) => h,
            None => return fail(EngineError::Other("that torrent is already running".into())),
        },
        Err(e) => return fail(EngineError::Other(format!("the torrent could not be added: {e}"))),
    };

    let meta_timeout = Duration::from_secs(spec.torrent_metadata_timeout_secs.max(15));
    let mut init_ok = false;
    for attempt in 0..2 {
        match tokio::time::timeout(meta_timeout, handle.wait_until_initialized()).await {
            Ok(Ok(())) => {
                init_ok = true;
                break;
            }
            Ok(Err(err)) => {
                let _ = session.pause(&handle).await;
                return fail(EngineError::Other(format!("the torrent never got started: {err}")));
            }
            Err(_) if attempt == 0 => {
                let _ = events.send(Event::Retrying {
                    attempt: 1,
                    error: EngineError::Other("still waiting for the torrent's file list".into()),
                });
            }
            Err(_) => {
                let _ = session.pause(&handle).await;
                return fail(EngineError::Other(format!(
                    "no one told us what files this torrent holds within {} seconds",
                    meta_timeout.as_secs()
                )));
            }
        }
    }
    if !init_ok {
        return;
    }

    let name = handle.name().map(|n| n.to_string()).unwrap_or_else(|| {
        crate::magnet_display_name(&spec.url)
            .or_else(|| crate::file_name_from_url(&spec.url))
            .unwrap_or_else(|| "torrent download".into())
    });
    let total_bytes = handle.stats().total_bytes;
    let _ = events.send(Event::Probed(ProbeInfo {
        final_url: spec.url.clone(),
        file_name: name.clone(),
        total: (total_bytes > 0).then_some(total_bytes),
        resumable: true,
        content_type: None,
        is_web_page: false,
        needs_auth: false,
        validator: Validator::default(),
    }));

    let paused_state = |name: &str, total: u64| ResumeState {
        file_name: name.to_string(),
        working_path: work_dir.clone(),
        total: (total > 0).then_some(total),
        resumable: true,
        ..ResumeState::default()
    };

    let mut tick = interval(Duration::from_millis(500));
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_downloaded = 0u64;
    let mut last_speed = 0u64;
    let mut finished_at: Option<Instant> = None;

    loop {
        tokio::select! {
            _ = tick.tick() => {
                let stats = handle.stats();
                let live_peers = stats
                    .live
                    .as_ref()
                    .map(|l| l.snapshot.peer_stats.live as u32)
                    .unwrap_or(0);
                let speed = ((stats.progress_bytes.saturating_sub(last_downloaded)) as f64 / 0.5) as u64;
                last_speed = (last_speed * 2 + speed) / 3;
                last_downloaded = stats.progress_bytes;
                let _ = events.send(Event::Progress(crate::Progress {
                    downloaded: stats.progress_bytes,
                    total: (stats.total_bytes > 0).then_some(stats.total_bytes),
                    speed: last_speed,
                    active_connections: live_peers,
                    parts: Vec::new(),
                }));

                // If seeding is active after completion, check ratio and time limits.
                if let Some(done_instant) = finished_at {
                    let ratio_hit = spec.torrent_max_ratio > 0.0
                        && stats.total_bytes > 0
                        && (stats.uploaded_bytes as f64 / stats.total_bytes as f64) >= spec.torrent_max_ratio as f64;
                    let time_hit = spec.torrent_max_seed_minutes > 0
                        && done_instant.elapsed() >= Duration::from_secs(spec.torrent_max_seed_minutes as u64 * 60);
                    if ratio_hit || time_hit {
                        let _ = session.pause(&handle).await;
                        let final_path = finish_and_move(&work_dir, &spec.dest_dir, &name);
                        let _ = events.send(Event::Completed(crate::Completed {
                            path: final_path,
                            file_name: name.clone(),
                            size: stats.total_bytes,
                        }));
                        return;
                    }
                }
            }
            msg = ctrl.recv() => match msg {
                None | Some(Control::Pause) => {
                    let _ = session.pause(&handle).await;
                    let stats = handle.stats();
                    let _ = events.send(Event::Paused(paused_state(&name, stats.total_bytes)));
                    return;
                }
                Some(Control::SetSpeedLimit(_)) | Some(Control::SetThreads(_)) | Some(Control::RefreshLink(_)) => {}
            },
            completed = handle.wait_until_completed(), if finished_at.is_none() => {
                match completed {
                    Ok(_) => {
                        let should_seed = spec.torrent_seed_enabled
                            && (spec.torrent_max_ratio > 0.0 || spec.torrent_max_seed_minutes > 0);
                        if should_seed {
                            finished_at = Some(Instant::now());
                        } else {
                            let _ = session.pause(&handle).await;
                            let stats = handle.stats();
                            let final_path = finish_and_move(&work_dir, &spec.dest_dir, &name);
                            let _ = events.send(Event::Completed(crate::Completed {
                                path: final_path,
                                file_name: name.clone(),
                                size: stats.total_bytes,
                            }));
                            return;
                        }
                    }
                    Err(e) => {
                        let _ = session.pause(&handle).await;
                        fail(EngineError::Other(format!("the torrent gave up: {e}")));
                        return;
                    }
                }
            }
        }
    }
}

fn finish_and_move(work_dir: &Path, dest_dir: &Path, name: &str) -> PathBuf {
    let src = work_dir.join(name);
    let dst = dest_dir.join(name);
    if work_dir != dest_dir && src.exists() {
        if let Err(e) = move_to_final(&src, &dst) {
            tracing::warn!("could not move finished torrent from {} to {}: {e}", src.display(), dst.display());
            return src;
        }
    }
    dst
}
