//! Loopback speed check, run by hand: `cargo test --test bench -- --ignored --nocapture`.
//! Downloads a generated 256 MiB stream through the engine and reports MiB/s.

use std::io;
use std::net::SocketAddr;
use std::time::Instant;

use axum::Router;
use axum::body::Body;
use axum::extract::Path as UrlPath;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use bytes::Bytes;
use sha2::{Digest, Sha256};
use sdm_engine::{Engine, EngineConfig, Event, JobSpec};

const SIZE: u64 = 256 * 1024 * 1024;
const CHUNK: u64 = 256 * 1024;

fn byte(i: u64) -> u8 {
    (i.wrapping_mul(31).wrapping_add(i / 251) % 256) as u8
}

async fn serve() -> String {
    let app = Router::new()
        .route("/big", get(big))
        .with_state(());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

async fn big(UrlPath(_): UrlPath<String>, req: HeaderMap) -> Response {
    let size = SIZE;
    let from = req
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes="))
        .and_then(|s| s.split_once('-'))
        .map(|(a, _)| a.parse::<u64>().unwrap_or(0))
        .unwrap_or(0);
    let to = size.saturating_sub(1);
    let len = to - from + 1;
    let body = futures_util::stream::unfold((from, 0u64), move |(pos, sent)| async move {
        if sent >= len {
            return None;
        }
        let n = CHUNK.min(len - sent);
        let chunk: Vec<u8> = (pos..pos + n).map(byte).collect();
        Some((Ok::<_, io::Error>(Bytes::from(chunk)), (pos + n, sent + n)))
    });
    Response::builder()
        .status(if from > 0 { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK })
        .header(header::CONTENT_LENGTH, len)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, "\"bench\"")
        .body(Body::from_stream(body))
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn loopback_speed() {
    let base = serve().await;
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new(EngineConfig::default()).expect("engine");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut spec = JobSpec::new(format!("{base}/big"), dir.path());
    spec.threads = 8;
    let handle = engine.start(spec, None);
    let started = Instant::now();
    let run = async {
        let mut printed = 0u64;
        while let Some(event) = rx.recv().await {
            match event {
                Event::Probed(info) => println!("probed: {} bytes, resumable={}", info.total.map(|t| t.to_string()).as_deref().unwrap_or("?"), info.resumable),
                Event::Progress(p) => {
                    if p.downloaded >= printed + 32 * 1024 * 1024 {
                        println!("at {} of {} ({:.1} MiB/s)", p.downloaded, p.total.unwrap_or(0), p.speed as f64 / 1024.0 / 1024.0);
                        printed = p.downloaded;
                    }
                }
                Event::Completed(c) => {
                    let secs = started.elapsed().as_secs_f64();
                    let mibs = SIZE as f64 / 1024.0 / 1024.0 / secs;
                    println!("{SIZE} bytes in {secs:.2}s = {mibs:.1} MiB/s (8 connections)");
                    let got = Sha256::digest(std::fs::read(&c.path).unwrap());
                    let mut want = Sha256::new();
                    let mut buf = vec![0u8; 1024 * 1024];
                    for (i, b) in buf.iter_mut().enumerate() {
                        *b = byte(i as u64);
                    }
                    let mut done = 0u64;
                    while done < SIZE {
                        want.update(&buf[..buf.len().min((SIZE - done) as usize)]);
                        done += buf.len() as u64;
                    }
                    assert_eq!(got[..8], want.finalize()[..8]);
                    return;
                }
                Event::Failed { error, .. } => panic!("failed: {error:?}"),
                _ => {}
            }
        }
    };
    // A silent hang here is a bug; say so instead of sitting forever.
    if tokio::time::timeout(std::time::Duration::from_secs(300), run).await.is_err() {
        panic!("the download stalled for five minutes with no completion");
    }
    let _ = handle;
}
