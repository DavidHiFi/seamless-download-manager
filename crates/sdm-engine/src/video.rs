//! Video page downloads (YouTube, Vimeo, ...) through managed yt-dlp. The helper
//! binary lives in the tools folder the app maintains; a job is one yt-dlp run whose
//! progress lines are translated into the same events every other job speaks. A
//! paused or interrupted job resumes because yt-dlp keeps and continues its `.part`
//! file when it is started again with the same output template.

use std::path::PathBuf;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

use crate::{Control, EngineError, Event, JobSpec, ProbeInfo, ResumeState, Validator};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

struct Progress {
    downloaded: u64,
    total: Option<u64>,
    speed: u64,
}

fn parse_progress(line: &str) -> Option<Progress> {
    let rest = line.strip_prefix("SDMPROG ")?;
    let mut fields = rest.split_whitespace();
    let num = |text: Option<&str>| -> Option<u64> { text.and_then(|t| t.parse::<f64>().ok().map(|v| v as u64)) };
    Some(Progress {
        downloaded: num(fields.next())?,
        total: num(fields.next()),
        speed: num(fields.next()).unwrap_or(0),
    })
}

fn final_path(line: &str) -> Option<String> {
    line.strip_prefix("SDMDONE ").map(|p| p.trim().to_string()).filter(|p| !p.is_empty())
}

fn limit_rate(speed_limit: u64) -> Option<String> {
    (speed_limit > 0).then(|| format!("{}K", (speed_limit / 1024).max(1)))
}

fn output_template(spec: &JobSpec) -> String {
    let folder = spec.dest_dir.to_string_lossy().into_owned();
    match &spec.file_name {
        // Audio-only jobs change the extension, so the name keeps only its stem.
        Some(name) if !spec.audio_only => format!("{folder}\\{name}"),
        Some(name) => {
            let stem = std::path::Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| name.clone());
            format!("{folder}\\{stem}.%(ext)s")
        }
        None => format!("{folder}\\%(title)s.%(ext)s"),
    }
}

fn format_expr(spec: &JobSpec, has_ffmpeg: bool) -> String {
    if spec.audio_only {
        return "bestaudio/best".into();
    }
    match &spec.video_format {
        Some(expr) => expr.clone(),
        None if has_ffmpeg => "bv*+ba/b".into(),
        None => "b".into(),
    }
}

pub(crate) async fn run(
    _inner: std::sync::Arc<crate::EngineInner>,
    spec: JobSpec,
    _resume: Option<ResumeState>,
    events: mpsc::UnboundedSender<Event>,
    mut ctrl: mpsc::UnboundedReceiver<Control>,
) {
    let fail = |error: EngineError| {
        let state = ResumeState {
            file_name: spec.file_name.clone().unwrap_or_default(),
            working_path: spec.dest_dir.clone(),
            resumable: true,
            ..ResumeState::default()
        };
        let _ = events.send(Event::Failed { error, state });
    };

    let Some(tools) = &spec.tools_dir else {
        return fail(EngineError::Other("video downloads are not set up on this install".into()));
    };
    let ytdlp = tools.join("yt-dlp.exe");
    let ffmpeg = tools.join("ffmpeg.exe");
    if !ytdlp.is_file() {
        return fail(EngineError::Other("the video helper is missing; update it from Settings".into()));
    }
    let has_ffmpeg = ffmpeg.is_file();
    if spec.audio_only && !has_ffmpeg {
        return fail(EngineError::Other("saving the sound on its own needs the audio helper; update it from Settings".into()));
    }
    if format_expr(&spec, has_ffmpeg).contains('+') && !has_ffmpeg {
        return fail(EngineError::Other("that quality needs the audio helper to join the streams; update it from Settings".into()));
    }

    let mut args: Vec<String> = vec![
        "--no-playlist".into(),
        "--newline".into(),
        "--windows-filenames".into(),
        "--trim-filenames".into(),
        "150".into(),
        "--no-overwrites".into(),
        "--retries".into(),
        spec.max_retries.to_string(),
        "--concurrent-fragments".into(),
        spec.threads.max(1).to_string(),
        "--progress-template".into(),
        "download:SDMPROG %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.speed)s".into(),
        "--print".into(),
        "after_move:SDMDONE %(filepath)s".into(),
        "-f".into(),
        format_expr(&spec, has_ffmpeg),
        "-o".into(),
        output_template(&spec),
    ];
    if spec.audio_only {
        args.extend(["-x".into(), "--audio-format".into(), "mp3".into(), "--audio-quality".into(), "0".into()]);
    }
    if let Some(rate) = limit_rate(spec.speed_limit) {
        args.extend(["--limit-rate".into(), rate]);
    }
    args.push(spec.url.clone());

    let mut cmd = Command::new(&ytdlp);
    cmd.args(&args).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).stdin(std::process::Stdio::null());
    cmd.kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return fail(EngineError::Other(format!("the video helper could not start: {e}"))),
    };
    let _ = events.send(Event::Probed(ProbeInfo {
        final_url: spec.url.clone(),
        file_name: spec.file_name.clone().unwrap_or_else(|| "video".into()),
        total: None,
        resumable: true,
        content_type: None,
        is_web_page: false,
        needs_auth: false,
        validator: Validator::default(),
    }));

    let stdout = child.stdout.take().map(BufReader::new).expect("yt-dlp stdout");
    let stderr = child.stderr.take().map(BufReader::new).expect("yt-dlp stderr");
    let err_tail: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    {
        let tail = err_tail.clone();
        tokio::spawn(async move {
            let mut lines = stderr.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut tail = tail.lock().unwrap_or_else(|e| e.into_inner());
                tail.push(line);
                if tail.len() > 8 {
                    tail.remove(0);
                }
            }
        });
    }

    let name = spec.file_name.clone().unwrap_or_else(|| "video".into());
    let mut last_speed = 0u64;
    let mut done_path: Option<String> = None;
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    let mut lines = stdout.lines();
    loop {
        tokio::select! {
            line = lines.next_line() => {
                match line {
                    Ok(Some(line)) => {
                        if let Some(done) = final_path(&line) {
                            done_path = Some(done);
                        }
                        if let Some(p) = parse_progress(&line) {
                            last_speed = (last_speed * 2 + p.speed) / 3;
                            let _ = events.send(Event::Progress(crate::Progress {
                                downloaded: p.downloaded,
                                total: p.total,
                                speed: last_speed,
                                active_connections: spec.threads.max(1),
                                parts: Vec::new(),
                            }));
                        }
                    }
                    // The helper closed its output: wait for the exit code below.
                    Ok(None) | Err(_) => break,
                }
            }
            msg = ctrl.recv() => match msg {
                None | Some(Control::Pause) => {
                    let _ = child.kill().await;
                    let _ = events.send(Event::Paused(ResumeState {
                        file_name: name.clone(),
                        working_path: spec.dest_dir.clone(),
                        resumable: true,
                        ..ResumeState::default()
                    }));
                    return;
                }
                // yt-dlp cannot change its rate mid-run; the next start picks it up.
                Some(Control::SetSpeedLimit(_)) | Some(Control::SetThreads(_)) | Some(Control::RefreshLink(_)) => {}
            },
            _ = tick.tick() => {
                // A heartbeat only; progress arrives on its own lines.
            }
        }
    }

    let status = match child.wait().await {
        Ok(s) => s,
        Err(e) => return fail(EngineError::Other(format!("the video helper stopped reporting: {e}"))),
    };
    if !status.success() {
        let tail = err_tail.lock().unwrap_or_else(|e| e.into_inner()).join(" ");
        let detail = if tail.is_empty() { "no reason was printed".to_string() } else { tail };
        return fail(EngineError::Other(format!("the video page would not download: {detail}")));
    }

    // Prefer the path yt-dlp reported; fall back to the newest file it left behind.
    let path = done_path.map(PathBuf::from).unwrap_or_else(|| {
        let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
        if let Ok(entries) = std::fs::read_dir(&spec.dest_dir) {
            for entry in entries.flatten() {
                if let Ok(meta) = entry.metadata() && meta.is_file() {
                    let modified = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                    if newest.as_ref().is_none_or(|(t, _)| modified > *t) {
                        newest = Some((modified, entry.path()));
                    }
                }
            }
        }
        newest.map(|(_, p)| p).unwrap_or_else(|| spec.dest_dir.join(&name))
    });
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| name.clone());
    let _ = events.send(Event::Completed(crate::Completed { path, file_name, size }));
}
