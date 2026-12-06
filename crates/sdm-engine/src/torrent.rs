//! Torrent downloads through librqbit. A magnet or .torrent link becomes a session
//! in the destination folder; the job reports the same events the HTTP jobs do, so
//! the rest of the app never learns the difference.

use std::time::Duration;

use librqbit::{AddTorrent, AddTorrentOptions, Session};
use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, interval};

use crate::{Control, EngineError, Event, JobSpec, OnExists, ProbeInfo, ResumeState, Validator};

/// How long the swarm gets to hand over the file list before the job gives up.
const METADATA_TIMEOUT: Duration = Duration::from_secs(120);

pub(crate) async fn run(
    _inner: std::sync::Arc<crate::EngineInner>,
    spec: JobSpec,
    _resume: Option<ResumeState>,
    events: mpsc::UnboundedSender<Event>,
    mut ctrl: mpsc::UnboundedReceiver<Control>,
) {
    let fail = |error: EngineError| {
        let state = ResumeState { file_name: spec.file_name.clone().unwrap_or_default(), ..ResumeState::default() };
        let _ = events.send(Event::Failed { error, state });
    };

    // librqbit writes into the destination folder and rechecks what is already
    // there, so a paused or interrupted torrent simply picks up where it left off.
    let session = match Session::new(spec.dest_dir.clone()).await {
        Ok(s) => s,
        Err(e) => return fail(EngineError::Other(format!("the torrent client could not start: {e}"))),
    };
    let mut opts = AddTorrentOptions::default();
    opts.output_folder = Some(spec.dest_dir.to_string_lossy().into_owned());
    opts.overwrite = matches!(spec.on_exists, OnExists::Overwrite);
    opts.paused = false;
    let handle = match session.add_torrent(AddTorrent::from_url(spec.url.as_str()), Some(opts)).await {
        Ok(response) => match response.into_handle() {
            Some(h) => h,
            None => return fail(EngineError::Other("that torrent is already running".into())),
        },
        Err(e) => return fail(EngineError::Other(format!("the torrent could not be added: {e}"))),
    };

    // The file list (metadata) arrives over the swarm for magnets; wait for it so
    // the name and size are known before the first event goes out.
    match tokio::time::timeout(METADATA_TIMEOUT, handle.wait_until_initialized()).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => return fail(EngineError::Other(format!("the torrent never got started: {err}"))),
        Err(_) => {
            return fail(EngineError::Other("no one told us what files this torrent holds within two minutes".into()))
        }
    }
    let name = handle.name().map(|n| n.to_string()).unwrap_or_else(|| {
        crate::file_name_from_url(&spec.url).unwrap_or_else(|| "torrent download".into())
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
        working_path: spec.dest_dir.clone(),
        total: (total > 0).then_some(total),
        resumable: true,
        ..ResumeState::default()
    };

    let mut tick = interval(Duration::from_millis(500));
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_downloaded = 0u64;
    let mut last_speed = 0u64;
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let stats = handle.stats();
                let speed = ((stats.progress_bytes.saturating_sub(last_downloaded)) as f64 / 0.5) as u64;
                // Smooth like the HTTP jobs: a third of the new sample per tick.
                last_speed = (last_speed * 2 + speed) / 3;
                last_downloaded = stats.progress_bytes;
                let _ = events.send(Event::Progress(crate::Progress {
                    downloaded: stats.progress_bytes,
                    total: (stats.total_bytes > 0).then_some(stats.total_bytes),
                    speed: last_speed,
                    active_connections: 0,
                    parts: Vec::new(),
                }));
            }
            msg = ctrl.recv() => match msg {
                None | Some(Control::Pause) => {
                    let _ = session.pause(&handle).await;
                    let stats = handle.stats();
                    let _ = events.send(Event::Paused(paused_state(&name, stats.total_bytes)));
                    let _ = session.stop().await;
                    return;
                }
                // Torrents share one speed for upload and download inside the client
                // library; a live limit change lands in a later version.
                Some(Control::SetSpeedLimit(_)) | Some(Control::SetThreads(_)) | Some(Control::RefreshLink(_)) => {}
            },
            completed = handle.wait_until_completed() => {
                match completed {
                    Ok(_) => {
                        // Done means we stop seeding: pause keeps the files and ends
                        // the uploads the moment the last piece lands.
                        let _ = session.pause(&handle).await;
                        let stats = handle.stats();
                        let _ = events.send(Event::Completed(crate::Completed {
                            path: spec.dest_dir.join(&name),
                            file_name: name.clone(),
                            size: stats.total_bytes,
                        }));
                    }
                    Err(e) => fail(EngineError::Other(format!("the torrent gave up: {e}"))),
                }
                let _ = session.stop().await;
                return;
            }
        }
    }
}
