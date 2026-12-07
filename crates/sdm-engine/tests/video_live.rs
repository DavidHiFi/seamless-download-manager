//! Live video grab, run by hand: `cargo test -p sdm-engine --test video_live -- --ignored --nocapture`.
//! Installs the helpers into a throwaway folder and pulls a short public video through the engine.

use std::time::Duration;

use sdm_engine::{Engine, EngineConfig, Event, JobSpec, SourceKind};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn video_job_completes() {
    let tools = tempfile::tempdir().unwrap();
    let version = sdm_core::tools::update(tools.path()).await.expect("helpers");
    eprintln!("helpers ready, yt-dlp {version}");

    let dest = tempfile::tempdir().unwrap();
    let engine = Engine::new(EngineConfig::default()).expect("engine");
    let mut spec = JobSpec::new("https://www.dailymotion.com/video/x57wvao", dest.path());
    spec.kind = SourceKind::Video;
    spec.tools_dir = Some(sdm_core::tools::tools_dir(tools.path()));
    let handle = engine.start(spec, None);
    let mut events = handle.events;
    let done = tokio::time::timeout(Duration::from_secs(600), async {
        loop {
            let Some(event) = events.recv().await else {
                panic!("the stream ended without a completion");
            };
            match event {
                Event::Progress(p) => eprintln!("at {} ({:.0} KiB/s)", p.downloaded, p.speed as f64 / 1024.0),
                Event::Completed(c) => break c.path,
                Event::Failed { error, .. } => panic!("failed: {error:?}"),
                other => eprintln!("event {other:?}"),
            }
        }
    })
    .await
    .expect("the video did not finish in ten minutes");
    let meta = std::fs::metadata(&done).expect("finished file");
    eprintln!("finished: {}", done.display());
    assert!(meta.len() > 100_000, "the video is suspiciously small: {} bytes", meta.len());
}
