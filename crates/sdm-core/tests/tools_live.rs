//! Live check of the managed video helpers, run by hand:
//! `cargo test -p sdm-core --test tools_live -- --ignored --nocapture`.
//! Downloads the release pack into a throwaway folder and runs yt-dlp from it.

use sdm_core::tools;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn helpers_install_and_run() {
    let dir = tempfile::tempdir().unwrap();
    let version = tools::update(dir.path()).await.expect("update");
    eprintln!("yt-dlp {version}");
    assert!(version != "unknown");
    assert!(tools::helpers_ready(dir.path(), false));
    assert!(tools::ffmpeg_path(dir.path()).is_file());
    assert!(tools::ytdlp_path(dir.path()).is_file());
}
