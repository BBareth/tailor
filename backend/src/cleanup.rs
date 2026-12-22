use std::fs;
use std::time::{Duration, UNIX_EPOCH};

use chrono::Utc;

use crate::state::AppState;

/// How often the cleanup sweep runs.
const SWEEP_INTERVAL: Duration = Duration::from_secs(30 * 60);

/// Periodically delete finished jobs and on-disk files older than the
/// retention window. Runs forever; spawn it once at startup.
pub async fn run_cleanup(state: AppState) {
    // First sweep shortly after boot to clear anything left from a previous run.
    tokio::time::sleep(Duration::from_secs(10)).await;
    loop {
        // On a blocking thread, since it is all file system work, and in its
        // own task, so a panic in one sweep is logged and the next one still
        // runs instead of retention stopping for good.
        let s = state.clone();
        if let Err(e) = tokio::task::spawn_blocking(move || sweep(&s)).await {
            tracing::error!(error = %e, "cleanup sweep failed; retrying next interval");
        }
        tokio::time::sleep(SWEEP_INTERVAL).await;
    }
}

fn sweep(state: &AppState) {
    let now = Utc::now().timestamp();
    let cutoff = now - state.retention_secs;

    // 1. Expire tracked jobs that finished past the retention window. Queued
    //    and running jobs are never cancelled by retention.
    for id in state.finished_before(cutoff) {
        if state.discard(&id) {
            tracing::info!(job = %id, "cleanup: removed expired job");
        }
    }

    // 2. Remove orphaned directories on disk (e.g. left by a crash) whose
    //    modification time is older than the retention window.
    let cutoff_system = UNIX_EPOCH + Duration::from_secs(cutoff.max(0) as u64);
    let Ok(entries) = fs::read_dir(&state.data_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        // Skip directories still tracked as active jobs.
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if state.get_job(name).is_some() {
                continue;
            }
        }
        let too_old = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .map(|m| m < cutoff_system)
            .unwrap_or(false);
        if too_old {
            let _ = fs::remove_dir_all(&path);
            tracing::info!(dir = ?path, "cleanup: removed orphaned directory");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::hw::Accel;
    use crate::state::{Job, JobKind, JobStatus};

    fn scratch() -> PathBuf {
        std::env::temp_dir().join(format!("tailor-test-{}", uuid::Uuid::new_v4()))
    }

    fn job_in(dir: PathBuf, id: &str, status: JobStatus) -> Job {
        Job {
            id: id.into(),
            kind: JobKind::Download,
            status,
            progress: 0.0,
            title: id.into(),
            detail: String::new(),
            output_name: None,
            output_size: None,
            error: None,
            created_at: 0,
            finished_at: None,
            output_path: None,
            dir,
        }
    }

    #[test]
    fn sweep_expires_finished_jobs_but_keeps_running_and_orphans_go() {
        let data = scratch();
        fs::create_dir_all(&data).unwrap();
        // A negative retention puts the cutoff in the future, so a fresh
        // directory counts as old without waiting or touching timestamps.
        let state = AppState::new(data.clone(), -60, Accel::Software, 1);

        let running_dir = state.job_dir("running");
        fs::create_dir_all(&running_dir).unwrap();
        fs::write(running_dir.join("partial"), b"x").unwrap();
        state.insert_job(job_in(running_dir.clone(), "running", JobStatus::Running));

        let done_dir = state.job_dir("done");
        fs::create_dir_all(&done_dir).unwrap();
        let mut done = job_in(done_dir.clone(), "done", JobStatus::Completed);
        done.finished_at = Some(0);
        state.insert_job(done);

        let orphan = data.join("left-by-previous-run");
        fs::create_dir_all(&orphan).unwrap();

        sweep(&state);

        assert!(state.get_job("running").is_some());
        assert!(running_dir.exists());
        assert!(state.get_job("done").is_none());
        assert!(!done_dir.exists());
        assert!(!orphan.exists());
        fs::remove_dir_all(&data).unwrap();
    }
}
