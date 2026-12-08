mod cleanup;
mod compress;
mod download;
mod encode_plan;
mod ffmpeg;
mod hw;
mod jobs;
mod probe;
mod proc;
mod state;
mod transcode;
mod upload;

use std::net::SocketAddr;
use std::path::PathBuf;

use axum::{
    extract::{DefaultBodyLimit, State},
    routing::{delete, get, post},
    Json, Router,
};
use serde::Serialize;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

use state::AppState;

/// Default retention: files older than this are deleted by the cleanup sweep.
const DEFAULT_RETENTION_SECS: i64 = 24 * 60 * 60;
/// Upload ceiling for transcode sources (50 GiB).
const MAX_UPLOAD_BYTES: usize = 50 * 1024 * 1024 * 1024;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "tailor=info,tower_http=warn".into()),
        )
        .init();

    let data_dir = PathBuf::from(env_or("MEDIA_DATA_DIR", "./data"));
    let static_dir = PathBuf::from(env_or("MEDIA_STATIC_DIR", "./static"));
    let retention_secs = std::env::var("MEDIA_RETENTION_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_RETENTION_SECS);
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8080);

    if let Err(e) = std::fs::create_dir_all(&data_dir) {
        eprintln!("failed to create data dir {}: {e}", data_dir.display());
        std::process::exit(1);
    }

    // One encode at a time by default: ffmpeg already uses every core, so a
    // second job only makes both slower. A GPU can take two.
    let max_jobs: usize = std::env::var("MEDIA_MAX_JOBS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(1);
    let accel = hw::detect(
        &env_or("MEDIA_HWACCEL", "auto"),
        &PathBuf::from(env_or("MEDIA_VAAPI_DEVICE", "/dev/dri/renderD128")),
    )
    .await;

    let state = AppState::new(data_dir.clone(), retention_secs, accel, max_jobs);

    // Background TTL cleanup.
    tokio::spawn(cleanup::run_cleanup(state.clone()));

    let api = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/info", get(info))
        .route("/downloads", post(download::start_download))
        .route("/transcode", post(transcode::start_transcode))
        .route("/compress", post(compress::start_compress))
        .route("/jobs", get(jobs::list_jobs))
        .route("/jobs/{id}", get(jobs::get_job))
        .route("/jobs/{id}", delete(jobs::delete_job))
        .route("/jobs/{id}/file", get(jobs::download_output))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES));

    // Serve the built frontend, falling back to index.html for SPA routing.
    let index = static_dir.join("index.html");
    let static_service = ServeDir::new(&static_dir).not_found_service(ServeFile::new(index));

    let app = Router::new()
        .nest("/api", api)
        .fallback_service(static_service)
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .unwrap_or_else(|e| panic!("cannot bind {addr}: {e}"));

    tracing::info!(
        "tailor {} listening on http://{addr}",
        env!("CARGO_PKG_VERSION")
    );
    tracing::info!("data dir: {}", data_dir.display());
    tracing::info!("retention: {retention_secs}s, encodes at a time: {max_jobs}");

    axum::serve(listener, app).await.expect("server error");
}

#[derive(Serialize)]
struct Info {
    version: &'static str,
    /// What video encodes run on, for the footer.
    encoder: String,
    hardware: bool,
    retention_secs: i64,
    max_jobs: usize,
}

/// GET /api/info — what this instance is and what it encodes with.
async fn info(State(state): State<AppState>) -> Json<Info> {
    Json(Info {
        version: env!("CARGO_PKG_VERSION"),
        encoder: state.accel.label(),
        hardware: state.accel.device().is_some(),
        retention_secs: state.retention_secs,
        max_jobs: state.max_jobs,
    })
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}
