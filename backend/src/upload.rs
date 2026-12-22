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
        let setup = fs::create_dir_all(path.join("input"))
            .and_then(|_| fs::create_dir_all(path.join("output")));
        if let Err(e) = setup {
            let _ = fs::remove_dir_all(&path);
            return Err(internal(format!("mkdir failed: {e}")));
        }
        Ok(Self { path, keep: false })
    }

    /// Where the uploaded source goes. The name comes from the extension
    /// alone, inside its own directory, so it can never collide with the
    /// result: an upload named `source.mp4` converted to MP4 used to write
    /// over its own input and then delete it.
    pub fn source_path(&self, ext: &str) -> PathBuf {
        self.path.join("input").join(format!("source.{ext}"))
    }

    /// Where the finished output goes. The basename is fixed by the server:
    /// the request's filename only ever becomes the download name.
    pub fn output_path(&self, ext: &str) -> PathBuf {
        self.path.join("output").join(format!("result.{ext}"))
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

/// Streams a file field to `input/source.<ext>` in `dir`.
pub async fn save_file(mut field: Field<'_>, dir: &JobDir) -> Result<Upload, ApiError> {
    let name = field.file_name().unwrap_or("upload").to_string();
    let ext = extension(&name).unwrap_or_else(|| "bin".into());
    let path = dir.source_path(&ext);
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
            fs::write(dir.source_path("mp4"), b"partial").unwrap();
        }
        assert!(!path.exists());
    }

    /// An upload named `source.mp4` converted to MP4 used to resolve to the
    /// same path as the result; the failed attempt then deleted the source.
    #[test]
    fn an_upload_named_like_its_result_cannot_collide_with_it() {
        let path = scratch();
        let dir = JobDir::create(path.clone()).unwrap();
        let source = dir.source_path("mp4");
        let output = dir.output_path("mp4");
        assert_ne!(source, output);
        assert_eq!(source, path.join("input").join("source.mp4"));
        assert_eq!(output, path.join("output").join("result.mp4"));

        fs::write(&source, b"input").unwrap();
        fs::write(&output, b"output").unwrap();
        fs::remove_file(&source).unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"output");
        drop(dir);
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
