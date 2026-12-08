//! What the upload handlers (convert, compress) share: a job directory that
//! cleans itself up, and one reading of the multipart fields.

use std::fs;
use std::path::{Path, PathBuf};

use axum::extract::multipart::Field;
use axum::http::StatusCode;
use tokio::io::AsyncWriteExt;

pub type ApiError = (StatusCode, String);

pub fn bad(msg: impl Into<String>) -> ApiError {
    (StatusCode::BAD_REQUEST, msg.into())
}

pub fn internal(msg: impl Into<String>) -> ApiError {
    (StatusCode::INTERNAL_SERVER_ERROR, msg.into())
}

/// A job's directory while its request is still being handled.
///
/// It is removed when dropped unless [`JobDir::keep`] was called, so every
/// early return, every `?` and a client that disconnects mid-upload (axum
/// drops the handler future) all clean up the partial upload, instead of
/// leaving it on disk until the retention sweep.
pub struct JobDir {
    path: PathBuf,
    keep: bool,
}

impl JobDir {
    pub fn create(path: PathBuf) -> Result<Self, ApiError> {
        fs::create_dir_all(&path).map_err(|e| internal(format!("mkdir failed: {e}")))?;
        Ok(Self { path, keep: false })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The job exists now and owns the directory: stop guarding it.
    pub fn keep(mut self) -> PathBuf {
        self.keep = true;
        std::mem::take(&mut self.path)
    }
}

impl Drop for JobDir {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// A file field written to disk.
pub struct Upload {
    pub path: PathBuf,
    /// The name the browser sent, or "upload".
    pub name: String,
    pub size: u64,
}

/// Streams a file field to `source.<ext>` in `dir`.
pub async fn save_file(mut field: Field<'_>, dir: &JobDir) -> Result<Upload, ApiError> {
    let name = field.file_name().unwrap_or("upload").to_string();
    let ext = extension(&name).unwrap_or_else(|| "bin".into());
    let path = dir.path().join(format!("source.{ext}"));
    let mut file = tokio::fs::File::create(&path)
        .await
        .map_err(|e| internal(format!("cannot create upload file: {e}")))?;
    let mut size = 0u64;
    while let Some(chunk) = field
        .chunk()
        .await
        .map_err(|e| internal(format!("upload stream error: {e}")))?
    {
        size += chunk.len() as u64;
        file.write_all(&chunk)
            .await
            .map_err(|e| internal(format!("write error: {e}")))?;
    }
    file.flush()
        .await
        .map_err(|e| internal(format!("flush error: {e}")))?;
    Ok(Upload { path, name, size })
}

/// Reads a text field; a body that cannot be read is the client's fault.
pub async fn text(field: Field<'_>) -> Result<String, ApiError> {
    let name = field.name().unwrap_or("field").to_string();
    field
        .text()
        .await
        .map_err(|e| bad(format!("could not read {name}: {e}")))
}

/// The one truthiness rule for checkbox-style fields.
pub fn flag(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "true" | "1" | "on" | "yes"
    )
}

/// A filename's extension, lowercased: `Clip.MKV` and `clip.mkv` are the same
/// kind of file.
pub fn extension(name: &str) -> Option<String> {
    Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> PathBuf {
        std::env::temp_dir().join(format!("tailor-test-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn an_abandoned_job_dir_is_removed() {
        let path = scratch();
        {
            let dir = JobDir::create(path.clone()).unwrap();
            fs::write(dir.path().join("source.mp4"), b"partial").unwrap();
        }
        assert!(!path.exists());
    }

    #[test]
    fn a_kept_job_dir_stays() {
        let path = scratch();
        let dir = JobDir::create(path.clone()).unwrap();
        assert_eq!(dir.keep(), path);
        assert!(path.is_dir());
        fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn flags_read_the_same_everywhere() {
        for yes in ["true", "TRUE", " 1 ", "on", "yes"] {
            assert!(flag(yes), "{yes}");
        }
        for no in ["", "false", "0", "off", "no", "maybe"] {
            assert!(!flag(no), "{no}");
        }
    }

    #[test]
    fn extensions_are_lowercased() {
        assert_eq!(extension("Clip.MKV").as_deref(), Some("mkv"));
        assert_eq!(extension("photo.Jpeg").as_deref(), Some("jpeg"));
        assert_eq!(extension("noext"), None);
    }
}
