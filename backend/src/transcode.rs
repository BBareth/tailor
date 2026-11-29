use std::fs;
use std::path::{Path, PathBuf};

use axum::{
    extract::{Multipart, State},
    http::StatusCode,
    Json,
};
use chrono::Utc;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use uuid::Uuid;

use crate::hw;
use crate::probe::{parse_ffmpeg_time, probe, MediaInfo};
use crate::proc::run_with_progress;
use crate::state::{AppState, Job, JobKind, JobStatus};

const TARGET_FORMATS: &[&str] = &[
    // video containers
    "mp4", "mkv", "mov", "webm", "avi", // audio
    "mp3", "m4a", "ogg", "opus", "wav", "flac",
];

/// POST /api/transcode — multipart upload of a source file plus a `format`
/// field. Streams the upload to disk, then converts in the background:
/// streams that already fit the target are copied, the rest re-encoded.
/// `reencode=true` re-encodes everything.
pub async fn start_transcode(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Json<Job>, (StatusCode, String)> {
    let id = Uuid::new_v4().to_string();
    let dir = state.job_dir(&id);
    if let Err(e) = fs::create_dir_all(&dir) {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("mkdir failed: {e}"),
        ));
    }

    let mut target_format: Option<String> = None;
    let mut source_path: Option<PathBuf> = None;
    let mut original_name: Option<String> = None;
    let mut combine_audio = false;
    let mut reencode = false;

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| bad(format!("invalid multipart body: {e}")))?
    {
        match field.name() {
            Some("format") => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| bad(format!("could not read format field: {e}")))?;
                target_format = Some(text.trim().to_lowercase());
            }
            Some("combine_audio") => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| bad(format!("could not read combine_audio field: {e}")))?;
                combine_audio = text.trim().eq_ignore_ascii_case("true");
            }
            Some("reencode") => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| bad(format!("could not read reencode field: {e}")))?;
                reencode = text.trim().eq_ignore_ascii_case("true");
            }
            Some("file") => {
                let fname = field
                    .file_name()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "upload".to_string());
                original_name = Some(fname.clone());
                let ext = Path::new(&fname)
                    .extension()
                    .map(|e| e.to_string_lossy().to_string())
                    .unwrap_or_else(|| "bin".to_string());
                let src = dir.join(format!("source.{ext}"));
                let mut file = tokio::fs::File::create(&src)
                    .await
                    .map_err(|e| internal(format!("cannot create upload file: {e}")))?;
                while let Some(chunk) = field
                    .chunk()
                    .await
                    .map_err(|e| internal(format!("upload stream error: {e}")))?
                {
                    file.write_all(&chunk)
                        .await
                        .map_err(|e| internal(format!("write error: {e}")))?;
                }
                file.flush()
                    .await
                    .map_err(|e| internal(format!("flush error: {e}")))?;
                source_path = Some(src);
            }
            _ => {}
        }
    }

    let target_format = target_format.ok_or_else(|| bad("missing 'format' field".into()))?;
    if !TARGET_FORMATS.contains(&target_format.as_str()) {
        let _ = fs::remove_dir_all(&dir);
        return Err(bad(format!("unsupported target format: {target_format}")));
    }
    let source_path = source_path.ok_or_else(|| bad("missing 'file' upload".into()))?;
    let original_name = original_name.unwrap_or_else(|| "upload".to_string());

    let stem = Path::new(&original_name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".to_string());
    let output_name = format!("{stem}.{target_format}");
    let output_path = dir.join(&output_name);

    let source_ext = Path::new(&original_name)
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_else(|| "?".to_string());

    let job = Job {
        id: id.clone(),
        kind: JobKind::Transcode,
        status: JobStatus::Queued,
        progress: 0.0,
        title: original_name,
        detail: format!("{source_ext} → {target_format}"),
        output_name: None,
        output_size: None,
        error: None,
        created_at: Utc::now().timestamp(),
        output_path: None,
        dir,
    };
    state.insert_job(job.clone());

    let work = run_transcode(
        state.clone(),
        id.clone(),
        source_path,
        output_path,
        output_name,
        target_format,
        combine_audio,
        reencode,
    );
    state.spawn_job(&id, work);

    Ok(Json(job))
}

/// How the video stream is produced on one attempt.
#[derive(Debug, Clone, PartialEq)]
enum Video {
    /// Audio-only target: no video at all.
    None,
    /// Stream copy: the codec already fits the container.
    Copy,
    /// h264 on the GPU.
    Vaapi(PathBuf),
    /// The CPU encoder for the target.
    Software,
}

impl Video {
    fn label(&self) -> Option<&'static str> {
        match self {
            Video::None => None,
            Video::Copy => Some("copied"),
            Video::Vaapi(_) => Some("GPU"),
            Video::Software => Some("CPU"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Attempt {
    video: Video,
    copy_audio: bool,
}

#[allow(clippy::too_many_arguments)]
async fn run_transcode(
    state: AppState,
    id: String,
    source: PathBuf,
    output: PathBuf,
    output_name: String,
    target: String,
    combine_audio: bool,
    reencode: bool,
) {
    let _permit = state.encode_permit().await;
    state.update_job(&id, |j| j.status = JobStatus::Running);

    let info = probe(&source).await.unwrap_or_default();
    let audio_streams = info.audio.len();
    let mix = combine_audio && audio_streams >= 2;
    if audio_streams >= 2 && !mix && is_audio_target(&target) && !supports_multiple_audio(&target) {
        // Keeping tracks separate is impossible in a single-stream container;
        // fail with guidance instead of silently dropping tracks.
        return fail(
            &state,
            &id,
            format!(
                "the source has {audio_streams} audio tracks but {} files can only hold one — \
                 turn on \"Merge audio tracks\", or convert to MKV, MP4, M4A or OGG to keep them separate",
                target.to_uppercase()
            ),
        );
    }

    let attempts = plan_attempts(&target, &info, mix, reencode, state.accel.device());
    let base_detail = state.get_job(&id).map(|j| j.detail).unwrap_or_default();
    let mut last_error = String::from("ffmpeg exited with an error");

    for (i, attempt) in attempts.iter().enumerate() {
        let label = match (&attempt.video, attempt.copy_audio) {
            (Video::None, true) => Some("copied"),
            (v, _) => v.label(),
        };
        state.update_job(&id, |j| {
            j.progress = 0.0;
            j.detail = match label {
                Some(l) => format!("{base_detail} · {l}"),
                None => base_detail.clone(),
            };
        });

        let args = ffmpeg_args(&source, &output, &target, &info, mix, attempt);
        let mut cmd = Command::new("ffmpeg");
        cmd.args(&args);

        let state_for_lines = state.clone();
        let id_for_lines = id.clone();
        let duration = info.duration;
        let result = run_with_progress(&mut cmd, |line| {
            let (Some(total), Some(cur)) = (
                duration,
                line.strip_prefix("out_time=").and_then(parse_ffmpeg_time),
            ) else {
                return;
            };
            if total > 0.0 {
                let pct = ((cur / total) * 100.0).clamp(0.0, 99.0) as f32;
                state_for_lines.update_job(&id_for_lines, |j| {
                    if pct > j.progress {
                        j.progress = pct;
                    }
                });
            }
        })
        .await;

        match result {
            Ok(r) if r.success && output.is_file() => {
                let size = fs::metadata(&output).ok().map(|m| m.len());
                // Source no longer needed once the output exists.
                let _ = fs::remove_file(&source);
                state.update_job(&id, |j| {
                    j.status = JobStatus::Completed;
                    j.progress = 100.0;
                    j.output_path = Some(output.clone());
                    j.output_name = Some(output_name.clone());
                    j.output_size = size;
                });
                return;
            }
            Ok(r) => {
                if !r.error_tail.is_empty() {
                    last_error = r.error_tail;
                }
            }
            Err(e) => last_error = format!("failed to run ffmpeg: {e}"),
        }
        let _ = fs::remove_file(&output);
        if i + 1 < attempts.len() {
            tracing::warn!(job = %id, ?attempt, error = %last_error, "conversion attempt failed; trying the next way");
        }
    }
    fail(&state, &id, last_error);
}

/// The ways to try, best first: copy what already fits, otherwise the GPU,
/// otherwise the CPU. Every fallback re-encodes the audio too, in case the
/// copy was what failed.
fn plan_attempts(
    target: &str,
    info: &MediaInfo,
    mix: bool,
    reencode: bool,
    gpu: Option<&Path>,
) -> Vec<Attempt> {
    let copy_audio = !reencode
        && !mix
        && !info.audio.is_empty()
        && info.audio.iter().all(|c| audio_fits(target, c));

    if is_audio_target(target) {
        let mut v = vec![Attempt {
            video: Video::None,
            copy_audio,
        }];
        if copy_audio {
            v.push(Attempt {
                video: Video::None,
                copy_audio: false,
            });
        }
        return v;
    }

    let copy_video = !reencode
        && info
            .video
            .as_ref()
            .is_some_and(|v| video_fits(target, &v.codec));
    let gpu = gpu
        .filter(|_| info.video.is_some() && matches!(target, "mp4" | "mkv" | "mov"))
        .map(|d| Video::Vaapi(d.to_path_buf()));

    let mut ways: Vec<Video> = Vec::new();
    if copy_video {
        ways.push(Video::Copy);
    }
    ways.extend(gpu);
    ways.push(Video::Software);

    ways.into_iter()
        .enumerate()
        .map(|(i, video)| Attempt {
            video,
            copy_audio: copy_audio && i == 0,
        })
        .collect()
}

/// Video codecs each container takes as they are. Copying is limited to the
/// combinations that play back widely; anything else is re-encoded.
fn video_fits(target: &str, codec: &str) -> bool {
    match target {
        "mkv" => true,
        "mp4" => matches!(codec, "h264" | "hevc" | "av1"),
        "mov" => matches!(codec, "h264" | "hevc" | "prores"),
        "webm" => matches!(codec, "vp8" | "vp9" | "av1"),
        "avi" => matches!(codec, "mpeg4"),
        _ => false,
    }
}

/// Audio codecs each container takes as they are.
fn audio_fits(target: &str, codec: &str) -> bool {
    match target {
        "mkv" => true,
        "mp4" | "mov" => matches!(codec, "aac" | "mp3"),
        "m4a" => matches!(codec, "aac" | "alac"),
        "webm" => matches!(codec, "opus" | "vorbis"),
        "avi" | "mp3" => codec == "mp3",
        "ogg" => matches!(codec, "vorbis" | "opus"),
        "opus" => codec == "opus",
        "wav" => codec == "pcm_s16le",
        "flac" => codec == "flac",
        _ => false,
    }
}

/// The full ffmpeg command line for one attempt.
fn ffmpeg_args(
    source: &Path,
    output: &Path,
    target: &str,
    info: &MediaInfo,
    mix: bool,
    attempt: &Attempt,
) -> Vec<String> {
    let mut a: Vec<String> = vec!["-y".into()];
    if let Video::Vaapi(device) = &attempt.video {
        a.extend(hw::input_args(device));
    }
    a.push("-i".into());
    a.push(source.to_string_lossy().into_owned());

    let is_audio = attempt.video == Video::None;
    let gpu_filter = matches!(attempt.video, Video::Vaapi(_)).then(|| hw::video_filter(None, None));
    let push = |a: &mut Vec<String>, items: &[&str]| a.extend(items.iter().map(|s| s.to_string()));

    if mix {
        // Mix every source audio stream into a single track.
        let n = info.audio.len();
        let labels: String = (0..n).map(|i| format!("[0:a:{i}]")).collect();
        let audio = format!("{labels}amix=inputs={n}:duration=longest:normalize=0[aout]");
        match (is_audio, &gpu_filter) {
            (true, _) => push(&mut a, &["-filter_complex", &audio, "-map", "[aout]"]),
            (false, Some(vf)) => push(
                &mut a,
                &[
                    "-filter_complex",
                    &format!("[0:v:0]{vf}[vout];{audio}"),
                    "-map",
                    "[vout]",
                    "-map",
                    "[aout]",
                ],
            ),
            (false, None) => push(
                &mut a,
                &[
                    "-filter_complex",
                    &audio,
                    "-map",
                    "0:v:0?",
                    "-map",
                    "[aout]",
                ],
            ),
        }
    } else if is_audio {
        if info.audio.len() >= 2 {
            // Multi-track-capable audio container: keep every track.
            push(&mut a, &["-map", "0:a"]);
        }
    } else {
        // Video containers can carry multiple audio tracks: keep them all
        // instead of ffmpeg's default single-stream pick.
        push(&mut a, &["-map", "0:v:0?", "-map", "0:a?"]);
        if let Some(vf) = &gpu_filter {
            push(&mut a, &["-vf", vf]);
        }
    }

    match &attempt.video {
        Video::None => push(&mut a, &["-vn"]),
        Video::Copy => {
            push(&mut a, &["-c:v", "copy"]);
            // Apple players only accept HEVC in MP4/MOV under this tag.
            let hevc = info.video.as_ref().is_some_and(|v| v.codec == "hevc");
            if hevc && matches!(target, "mp4" | "mov") {
                push(&mut a, &["-tag:v", "hvc1"]);
            }
        }
        // Constant QP: the GPU's equivalent of x264's CRF. The result is a
        // little larger than x264 at the same look, in a fifth of the time.
        Video::Vaapi(_) => push(
            &mut a,
            &["-c:v", "h264_vaapi", "-rc_mode", "CQP", "-qp", "24"],
        ),
        Video::Software => push(&mut a, software_video_args(target)),
    }
    if attempt.copy_audio {
        push(&mut a, &["-c:a", "copy"]);
    } else {
        push(&mut a, audio_args(target));
    }
    if matches!(target, "mp4" | "mov" | "m4a") {
        push(&mut a, &["-movflags", "+faststart"]);
    }
    push(&mut a, &["-progress", "pipe:1", "-nostats"]);
    a.push(output.to_string_lossy().into_owned());
    a
}

/// Whether the target container is audio-only (single audio stream).
fn is_audio_target(target: &str) -> bool {
    matches!(target, "mp3" | "m4a" | "ogg" | "opus" | "wav" | "flac")
}

/// Audio-only containers that can still hold more than one audio stream.
fn supports_multiple_audio(target: &str) -> bool {
    matches!(target, "m4a" | "ogg")
}

/// CPU video encoder for a container.
fn software_video_args(target: &str) -> &'static [&'static str] {
    match target {
        "mp4" | "mov" => &[
            "-c:v", "libx264", "-preset", "medium", "-crf", "23", "-pix_fmt", "yuv420p",
        ],
        "mkv" => &["-c:v", "libx264", "-preset", "medium", "-crf", "23"],
        // cpu-used 4 is several times faster than libvpx's default of 1 and
        // still looks the same at this CRF.
        "webm" => &[
            "-c:v",
            "libvpx-vp9",
            "-b:v",
            "0",
            "-crf",
            "32",
            "-row-mt",
            "1",
            "-deadline",
            "good",
            "-cpu-used",
            "4",
        ],
        "avi" => &["-c:v", "mpeg4", "-vtag", "XVID", "-qscale:v", "4"],
        _ => &[],
    }
}

/// Audio encoder for a container.
fn audio_args(target: &str) -> &'static [&'static str] {
    match target {
        "mp4" | "mov" | "mkv" | "m4a" => &["-c:a", "aac", "-b:a", "192k"],
        "webm" | "opus" => &["-c:a", "libopus", "-b:a", "160k"],
        "avi" => &["-c:a", "libmp3lame", "-q:a", "4"],
        "mp3" => &["-c:a", "libmp3lame", "-q:a", "2"],
        "ogg" => &["-c:a", "libvorbis", "-q:a", "5"],
        "wav" => &["-c:a", "pcm_s16le"],
        "flac" => &["-c:a", "flac"],
        _ => &[],
    }
}

fn fail(state: &AppState, id: &str, msg: String) {
    state.update_job(id, |j| {
        j.status = JobStatus::Failed;
        j.error = Some(msg);
    });
}

fn bad(msg: String) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, msg)
}

fn internal(msg: String) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::VideoInfo;

    fn media(video: Option<&str>, audio: &[&str]) -> MediaInfo {
        MediaInfo {
            duration: Some(10.0),
            video: video.map(|c| VideoInfo {
                codec: c.into(),
                height: Some(1080),
                fps: Some(30.0),
            }),
            audio: audio.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn ways(target: &str, info: &MediaInfo, gpu: bool) -> Vec<Attempt> {
        let dev = PathBuf::from("/dev/dri/renderD128");
        plan_attempts(target, info, false, false, gpu.then_some(dev.as_path()))
    }

    #[test]
    fn a_fitting_source_is_copied_first() {
        let a = ways("mp4", &media(Some("h264"), &["aac"]), true);
        assert_eq!(
            a[0],
            Attempt {
                video: Video::Copy,
                copy_audio: true
            }
        );
        assert!(matches!(a[1].video, Video::Vaapi(_)));
        assert_eq!(
            a[2],
            Attempt {
                video: Video::Software,
                copy_audio: false
            }
        );
    }

    #[test]
    fn mkv_takes_anything() {
        let a = ways("mkv", &media(Some("vp9"), &["opus", "flac"]), false);
        assert_eq!(
            a[0],
            Attempt {
                video: Video::Copy,
                copy_audio: true
            }
        );
    }

    #[test]
    fn a_codec_the_container_cannot_hold_is_encoded_on_the_gpu() {
        let a = ways("mp4", &media(Some("vp9"), &["opus"]), true);
        assert!(matches!(a[0].video, Video::Vaapi(_)));
        assert!(!a[0].copy_audio);
        assert_eq!(a[1].video, Video::Software);
    }

    #[test]
    fn audio_copies_when_only_the_video_needs_work() {
        let a = ways("mp4", &media(Some("prores"), &["aac"]), false);
        assert_eq!(
            a,
            vec![Attempt {
                video: Video::Software,
                copy_audio: true
            }]
        );
    }

    #[test]
    fn webm_never_uses_the_h264_gpu_encoder() {
        let a = ways("webm", &media(Some("h264"), &["aac"]), true);
        assert_eq!(
            a,
            vec![Attempt {
                video: Video::Software,
                copy_audio: false
            }]
        );
    }

    #[test]
    fn reencode_skips_copying() {
        let dev = PathBuf::from("/dev/dri/renderD128");
        let a = plan_attempts(
            "mp4",
            &media(Some("h264"), &["aac"]),
            false,
            true,
            Some(&dev),
        );
        assert!(matches!(a[0].video, Video::Vaapi(_)));
        assert!(a.iter().all(|x| !x.copy_audio));
    }

    #[test]
    fn audio_targets_copy_then_encode() {
        let a = ways("m4a", &media(Some("h264"), &["aac"]), true);
        assert_eq!(
            a,
            vec![
                Attempt {
                    video: Video::None,
                    copy_audio: true
                },
                Attempt {
                    video: Video::None,
                    copy_audio: false
                },
            ]
        );
        assert_eq!(ways("mp3", &media(None, &["flac"]), false).len(), 1);
    }

    #[test]
    fn hevc_in_mp4_gets_the_apple_tag() {
        let info = media(Some("hevc"), &["aac"]);
        let args = ffmpeg_args(
            Path::new("in.mkv"),
            Path::new("out.mp4"),
            "mp4",
            &info,
            false,
            &Attempt {
                video: Video::Copy,
                copy_audio: true,
            },
        );
        let line = args.join(" ");
        assert!(line.contains("-c:v copy -tag:v hvc1"), "{line}");
        assert!(line.contains("-c:a copy"), "{line}");
        assert!(line.contains("-map 0:v:0? -map 0:a?"), "{line}");
    }

    #[test]
    fn a_gpu_encode_mixing_audio_puts_both_in_one_graph() {
        let info = media(Some("h264"), &["aac", "aac"]);
        let dev = PathBuf::from("/dev/dri/renderD128");
        let args = ffmpeg_args(
            Path::new("in.mp4"),
            Path::new("out.mkv"),
            "mkv",
            &info,
            true,
            &Attempt {
                video: Video::Vaapi(dev),
                copy_audio: false,
            },
        );
        let line = args.join(" ");
        assert!(
            line.starts_with("-y -init_hw_device vaapi=va:/dev/dri/renderD128"),
            "{line}"
        );
        assert!(line.contains("[0:v:0]format=nv12|vaapi,hwupload,scale_vaapi=format=nv12[vout];[0:a:0][0:a:1]amix"), "{line}");
        assert!(line.contains("-map [vout] -map [aout]"), "{line}");
        assert!(line.contains("-c:v h264_vaapi"), "{line}");
        assert!(!line.contains("-vf"), "{line}");
    }
}
