use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::AbortHandle;

use crate::hw::Accel;

/// What kind of work a job represents.
#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum JobKind {
    Download,
    Transcode,
    Compress,
}

/// Lifecycle of a job.
#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Queued,
    Running,
    Completed,
    Failed,
}

impl JobStatus {
    /// Whether the job is over and only waiting for retention.
    pub fn is_finished(self) -> bool {
        matches!(self, JobStatus::Completed | JobStatus::Failed)
    }
}

/// A single unit of work plus everything the UI needs to render it.
#[derive(Clone, Serialize)]
pub struct Job {
    pub id: String,
    pub kind: JobKind,
    pub status: JobStatus,
    /// 0.0 – 100.0
    pub progress: f32,
    /// Primary label (source URL or uploaded filename).
    pub title: String,
    /// Secondary label, e.g. "1080p · mp4" or "avi → mp4".
    pub detail: String,
    /// Suggested filename when downloading the finished output.
    pub output_name: Option<String>,
    /// Size of the finished output in bytes.
    pub output_size: Option<u64>,
    pub error: Option<String>,
    /// Unix seconds.
    pub created_at: i64,

    // --- fields not exposed to the API ---
    /// Unix seconds when the job reached completed or failed. Retention runs
    /// from here, so a long encode is never deleted while still working.
    #[serde(skip)]
    pub finished_at: Option<i64>,
    #[serde(skip)]
    pub output_path: Option<PathBuf>,
    #[serde(skip)]
    pub dir: PathBuf,
}

pub type JobMap = Arc<Mutex<HashMap<String, Job>>>;

/// Shared application state handed to every request handler.
#[derive(Clone)]
pub struct AppState {
    jobs: JobMap,
    pub data_dir: PathBuf,
    /// How long finished jobs and their files live after they finish.
    pub retention_secs: i64,
    /// The video encoder: the GPU when one answered at startup, else x264.
    pub accel: Arc<Accel>,
    /// Conversions and compressions take a permit, so a batch runs one (or
    /// `MEDIA_MAX_JOBS`) at a time: the first file is ready sooner, and a pile
    /// of uploads cannot starve the machine. Downloads are network-bound and
    /// do not wait for it.
    encode_slots: Arc<Semaphore>,
    pub max_jobs: usize,
    /// The background task of every job still working, so deleting a job can
    /// stop it.
    tasks: Arc<Mutex<HashMap<String, AbortHandle>>>,
}

impl AppState {
    pub fn new(data_dir: PathBuf, retention_secs: i64, accel: Accel, max_jobs: usize) -> Self {
        let max_jobs = max_jobs.max(1);
        Self {
            jobs: Arc::new(Mutex::new(HashMap::new())),
            data_dir,
            retention_secs,
            accel: Arc::new(accel),
            encode_slots: Arc::new(Semaphore::new(max_jobs)),
            max_jobs,
            tasks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn tasks(&self) -> MutexGuard<'_, HashMap<String, AbortHandle>> {
        self.tasks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Runs a job's work in the background where [`AppState::cancel`] can
    /// reach it. Aborting the task drops the ffmpeg or yt-dlp child it is
    /// waiting on, which kills the process (`kill_on_drop`), and drops its
    /// encode permit, so the next queued job starts at once.
    pub fn spawn_job<F>(&self, id: &str, work: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let tasks = Arc::clone(&self.tasks);
        let key = id.to_string();
        // Held across the spawn so a job that finishes at once cannot remove
        // its entry before it has been added.
        let mut map = self.tasks();
        let handle = tokio::spawn(async move {
            work.await;
            tasks.lock().unwrap_or_else(|p| p.into_inner()).remove(&key);
        });
        map.insert(id.to_string(), handle.abort_handle());
    }

    /// Stops a job's work if it is still running.
    pub fn cancel(&self, id: &str) {
        if let Some(handle) = self.tasks().remove(id) {
            handle.abort();
        }
    }

    /// Waits for an encode slot. The job stays "queued" until it has one.
    pub async fn encode_permit(&self) -> OwnedSemaphorePermit {
        Arc::clone(&self.encode_slots)
            .acquire_owned()
            .await
            .expect("the encode semaphore is never closed")
    }

    /// Take the lock, recovering it if a previous holder panicked.
    ///
    /// Every accessor here used to swallow a poisoned lock with `if let Ok(..)` or `.ok()`, which
    /// turns one panic anywhere in one job into a process that silently stops recording progress
    /// for *all* jobs, forever: every update becomes a no-op, the UI shows 0 % until the retention
    /// sweep removes the row, and nothing is logged. The map holds plain data with no invariant a
    /// panic could have broken half-way, so carrying on with it is both safe and the only useful
    /// option — an unhelpful process is worse than a loud one.
    fn jobs(&self) -> MutexGuard<'_, HashMap<String, Job>> {
        self.jobs.lock().unwrap_or_else(|poisoned| {
            tracing::error!("job map lock was poisoned by an earlier panic; continuing with it");
            poisoned.into_inner()
        })
    }

    pub fn insert_job(&self, job: Job) {
        self.jobs().insert(job.id.clone(), job);
    }

    pub fn get_job(&self, id: &str) -> Option<Job> {
        self.jobs().get(id).cloned()
    }

    /// Apply a mutation to a job in place, if it still exists.
    pub fn update_job<F: FnOnce(&mut Job)>(&self, id: &str, f: F) {
        if let Some(job) = self.jobs().get_mut(id) {
            let was_finished = job.status.is_finished();
            f(job);
            if !was_finished && job.status.is_finished() {
                job.finished_at = Some(chrono::Utc::now().timestamp());
            }
        }
    }

    /// Jobs sorted newest-first.
    pub fn list_jobs(&self) -> Vec<Job> {
        let mut jobs: Vec<Job> = self.jobs().values().cloned().collect();
        jobs.sort_by_key(|j| std::cmp::Reverse(j.created_at));
        jobs
    }

    pub fn remove_job(&self, id: &str) -> Option<Job> {
        self.jobs().remove(id)
    }

    /// Stops a job, forgets it and deletes its files. False when there was no
    /// such job.
    pub fn discard(&self, id: &str) -> bool {
        self.cancel(id);
        match self.remove_job(id) {
            Some(job) => {
                let _ = std::fs::remove_dir_all(&job.dir);
                true
            }
            None => false,
        }
    }

    /// Ids of the finished jobs that finished before `cutoff` (Unix seconds).
    /// Queued and running jobs are never returned, however old they are.
    pub fn finished_before(&self, cutoff: i64) -> Vec<String> {
        self.jobs()
            .values()
            .filter(|j| j.status.is_finished() && j.finished_at.is_some_and(|t| t < cutoff))
            .map(|j| j.id.clone())
            .collect()
    }

    /// Directory that holds all files for a given job.
    pub fn job_dir(&self, id: &str) -> PathBuf {
        self.data_dir.join(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: &str, created_at: i64) -> Job {
        Job {
            id: id.into(),
            kind: JobKind::Download,
            status: JobStatus::Completed,
            progress: 100.0,
            title: id.into(),
            detail: String::new(),
            output_name: None,
            output_size: None,
            error: None,
            created_at,
            finished_at: Some(created_at),
            output_path: None,
            dir: std::env::temp_dir().join(format!("tailor-test-{}", uuid::Uuid::new_v4())),
        }
    }

    /// One panic while the lock was held must not blind the retention sweep
    /// for the rest of the process's life.
    #[test]
    fn expiry_survives_a_poisoned_lock() {
        let state = AppState::new(std::env::temp_dir(), 60, Accel::Software, 1);
        state.insert_job(job("old", 10));
        state.insert_job(job("new", 1_000));

        let jobs = Arc::clone(&state.jobs);
        let _ = std::thread::spawn(move || {
            let _guard = jobs.lock().unwrap();
            panic!("poison the job map");
        })
        .join();
        assert!(state.jobs.is_poisoned());

        assert_eq!(state.finished_before(500), vec!["old".to_string()]);
        assert!(state.discard("old"));
        assert!(!state.discard("old"));
        assert!(state.get_job("new").is_some());
    }

    #[test]
    fn only_finished_jobs_expire_and_only_after_their_finish_time() {
        let state = AppState::new(std::env::temp_dir(), 60, Accel::Software, 1);
        let mut queued = job("queued", 10);
        queued.status = JobStatus::Queued;
        queued.finished_at = None;
        let mut running = job("running", 10);
        running.status = JobStatus::Running;
        running.finished_at = None;
        let mut recent = job("recent", 10);
        recent.finished_at = Some(900);
        let mut failed = job("failed", 20);
        failed.status = JobStatus::Failed;
        failed.finished_at = Some(20);
        for j in [queued, running, recent, failed, job("old", 10)] {
            state.insert_job(j);
        }

        let mut expired = state.finished_before(500);
        expired.sort();
        assert_eq!(expired, vec!["failed".to_string(), "old".to_string()]);
    }

    #[test]
    fn finishing_a_job_records_when_it_finished() {
        let state = AppState::new(std::env::temp_dir(), 60, Accel::Software, 1);
        let mut queued = job("a", 10);
        queued.status = JobStatus::Queued;
        queued.finished_at = None;
        state.insert_job(queued);

        let before = chrono::Utc::now().timestamp();
        state.update_job("a", |j| j.status = JobStatus::Running);
        assert_eq!(state.get_job("a").unwrap().finished_at, None);
        state.update_job("a", |j| j.status = JobStatus::Failed);
        let after = chrono::Utc::now().timestamp();
        let finished = state.get_job("a").unwrap().finished_at.unwrap();
        assert!((before..=after).contains(&finished));
    }
}
