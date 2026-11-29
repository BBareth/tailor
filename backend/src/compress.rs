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

use crate::encode_plan::{plan_encode, EncodePlan};
use crate::hw;
use crate::probe::{parse_ffmpeg_time, probe};
use crate::proc::run_with_progress;
use crate::state::{AppState, Job, JobKind, JobStatus};

const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "tiff", "tif"];

/// Leave a little headroom under the requested size so container overhead
/// doesn't push the result past the target.
const SIZE_MARGIN: f64 = 0.97;

/// Below this a re-encode stops being worth delivering, so it is where the
/// search gives up rather than a number to creep past.
const MIN_VIDEO_BPS: f64 = 40_000.0;

/// How many times the final pass may run. The first attempt is the common
/// case; the retries exist for sources where the encoder overshoots its
/// requested bitrate.
const MAX_PASS2_ATTEMPTS: usize = 3;

/// POST /api/compress — multipart upload with a `target_mb` field and a
/// `file`. Videos are re-encoded with a bitrate computed to land under the
/// target (on the GPU, or two-pass x264); images are searched for the best
/// quality that fits.
pub async fn start_compress(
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

    let mut target_mb: Option<f64> = None;
    let mut source_path: Option<PathBuf> = None;
    let mut original_name: Option<String> = None;
    let mut upload_size: u64 = 0;
    let mut combine_audio = false;

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| bad(format!("invalid multipart body: {e}")))?
    {
        match field.name() {
            Some("target_mb") => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| bad(format!("could not read target_mb: {e}")))?;
                target_mb = text.trim().parse::<f64>().ok();
            }
            Some("combine_audio") => {
                let text = field.text().await.unwrap_or_default();
                combine_audio = matches!(text.trim(), "true" | "1" | "on" | "yes");
            }
            Some("file") => {
                let fname = field
                    .file_name()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "upload".to_string());
                original_name = Some(fname.clone());
                let ext = Path::new(&fname)
                    .extension()
                    .map(|e| e.to_string_lossy().to_lowercase())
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
                    upload_size += chunk.len() as u64;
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

    let target_mb = match target_mb {
        Some(v) if (0.1..=100_000.0).contains(&v) => v,
        Some(_) => {
            let _ = fs::remove_dir_all(&dir);
            return Err(bad("target_mb must be between 0.1 and 100000".into()));
        }
        None => {
            let _ = fs::remove_dir_all(&dir);
            return Err(bad("missing or invalid 'target_mb' field".into()));
        }
    };
    let source_path = source_path.ok_or_else(|| bad("missing 'file' upload".into()))?;
    let original_name = original_name.unwrap_or_else(|| "upload".to_string());

    let target_bytes = (target_mb * 1024.0 * 1024.0) as u64;
    if upload_size <= target_bytes {
        let _ = fs::remove_dir_all(&dir);
        return Err(bad(format!(
            "'{original_name}' is already {:.1} MB, at or under the {target_mb} MB target",
            upload_size as f64 / (1024.0 * 1024.0)
        )));
    }

    let ext = Path::new(&original_name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let is_image = IMAGE_EXTS.contains(&ext.as_str());

    let stem = Path::new(&original_name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".to_string());
    // Videos always come out as mp4; images keep jpg/webp, everything else
    // becomes jpg (png at reduced quality would change format anyway).
    let out_ext = if is_image {
        if ext == "webp" {
            "webp"
        } else {
            "jpg"
        }
    } else {
        "mp4"
    };
    let output_name = format!("{stem}.compressed.{out_ext}");
    let output_path = dir.join(&output_name);

    let job = Job {
        id: id.clone(),
        kind: JobKind::Compress,
        status: JobStatus::Queued,
        progress: 0.0,
        title: original_name,
        detail: {
            let base = format!(
                "{:.1} MB → ≤ {} MB",
                upload_size as f64 / (1024.0 * 1024.0),
                trim_float(target_mb)
            );
            if combine_audio && !is_image {
                format!("{base} · merge audio")
            } else {
                base
            }
        },
        output_name: None,
        output_size: None,
        error: None,
        created_at: Utc::now().timestamp(),
        output_path: None,
        dir,
    };
    state.insert_job(job.clone());

    if is_image {
        let work = compress_image(
            state.clone(),
            id.clone(),
            source_path,
            output_path,
            output_name,
            target_bytes,
        );
        state.spawn_job(&id, work);
    } else {
        let work = compress_video(
            state.clone(),
            id.clone(),
            source_path,
            output_path,
            output_name,
            target_bytes,
            combine_audio,
        );
        state.spawn_job(&id, work);
    }

    Ok(Json(job))
}

/// Everything an encode attempt needs to know about the job.
struct VideoJob {
    source: PathBuf,
    output: PathBuf,
    duration: f64,
    plan: EncodePlan,
    /// amix graph producing `[aout]`, when the audio tracks are being merged.
    audio_filter: Option<String>,
    audio_kbps: String,
    target_bytes: u64,
    video_bps: f64,
}

#[derive(Clone)]
enum Encoder {
    /// Single pass on the GPU; the size check below does the correcting.
    Vaapi(PathBuf),
    /// Two-pass x264: an analysis pass, then the real one.
    X264,
}

enum EncodeError {
    /// The GPU path failed before producing anything; x264 may still work.
    Hardware(String),
    /// Nothing will work; show this to the user.
    Fatal(String),
}

/// Re-encode at a bitrate computed from the clip duration so the result lands
/// just under the byte target: on the GPU when there is one, falling back to
/// two-pass x264 when it cannot handle the source.
async fn compress_video(
    state: AppState,
    id: String,
    source: PathBuf,
    output: PathBuf,
    output_name: String,
    target_bytes: u64,
    combine_audio: bool,
) {
    let _permit = state.encode_permit().await;
    state.update_job(&id, |j| j.status = JobStatus::Running);

    let info = probe(&source).await.unwrap_or_default();
    let Some(duration) = info.duration else {
        return fail(
            &state,
            &id,
            "could not read media duration — is this a valid video file?".into(),
        );
    };

    // When asked, mix every audio stream into one track (e.g. ShadowPlay's
    // separate game/mic tracks). Only meaningful with 2+ audio streams.
    let audio_streams = if combine_audio { info.audio.len() } else { 0 };
    let audio_filter = (audio_streams >= 2).then(|| {
        let labels: String = (0..audio_streams).map(|i| format!("[0:a:{i}]")).collect();
        format!("{labels}amix=inputs={audio_streams}:duration=longest:normalize=0[aout]")
    });

    let total_bps = (target_bytes as f64 * 8.0 * SIZE_MARGIN) / duration;
    // Give audio a slice of the budget appropriate to how tight it is.
    let audio_bps: f64 = if total_bps > 1_000_000.0 {
        128_000.0
    } else if total_bps > 400_000.0 {
        96_000.0
    } else {
        64_000.0
    };
    let video_bps = (total_bps - audio_bps).max(MIN_VIDEO_BPS);

    // Decide what to encode before deciding how hard to work at it. Handing ffmpeg a 1440p60
    // source when the budget only stretches to 0.007 bits per pixel is both the slowest and the
    // ugliest option available; see encode_plan.rs for the measurements.
    let (src_h, src_fps) = info
        .video
        .as_ref()
        .map_or((None, None), |v| (v.height, v.fps));
    let plan = plan_encode(video_bps, src_h, src_fps);
    if let Some(note) = plan.describe() {
        state.update_job(&id, |j| j.detail = format!("{} · {note}", j.detail));
    }
    let base_detail = state.get_job(&id).map(|j| j.detail).unwrap_or_default();

    let job = VideoJob {
        source: source.clone(),
        output: output.clone(),
        duration,
        plan,
        audio_filter,
        audio_kbps: format!("{}k", (audio_bps / 1000.0) as u64),
        target_bytes,
        video_bps,
    };

    let mut result = Err(EncodeError::Hardware(String::new()));
    if let Some(device) = state.accel.device() {
        state.update_job(&id, |j| j.detail = format!("{base_detail} · GPU"));
        result = encode_to_size(&state, &id, &job, Encoder::Vaapi(device.to_path_buf())).await;
        if let Err(EncodeError::Hardware(ref why)) = result {
            tracing::warn!(job = %id, error = %why, "GPU encode failed; retrying with x264");
        }
    }
    if let Err(EncodeError::Hardware(_)) = result {
        state.update_job(&id, |j| {
            j.detail = format!("{base_detail} · CPU");
            j.progress = 0.0;
        });
        result = encode_to_size(&state, &id, &job, Encoder::X264).await;
    }
    clear_passlog(&source);

    match result {
        Ok(()) => {
            let _ = fs::remove_file(&source);
            finish(&state, &id, output, output_name)
        }
        Err(EncodeError::Fatal(msg) | EncodeError::Hardware(msg)) => fail(&state, &id, msg),
    }
}

/// Encodes, measures, and encodes again at a corrected bitrate while the file
/// is still too big.
///
/// x264 aims at the bitrate it is given but does not promise to hit it, and on
/// a short clip it has few frames to converge over while the container overhead
/// is proportionally large; a GPU encoder is looser still. SIZE_MARGIN alone
/// does not cover that, and a size target is usually a hard upload limit: a
/// file 4 % over is as rejected as one twice the size. Only the final pass
/// repeats; x264's pass-1 log describes the source rather than the bitrate,
/// which is the whole premise of multi-pass.
async fn encode_to_size(
    state: &AppState,
    id: &str,
    job: &VideoJob,
    encoder: Encoder,
) -> Result<(), EncodeError> {
    let bands: [(f32, f32); MAX_PASS2_ATTEMPTS] = match encoder {
        Encoder::X264 => [(40.0, 80.0), (80.0, 90.0), (90.0, 99.0)],
        Encoder::Vaapi(_) => [(0.0, 85.0), (85.0, 93.0), (93.0, 99.0)],
    };

    if let Encoder::X264 = encoder {
        let mut pass1 = x264_analysis(job);
        let r = run_with_progress(&mut pass1, progress(state, id, job.duration, 0.0, 40.0)).await;
        match r {
            Ok(r) if r.success => {}
            Ok(r) => {
                return Err(EncodeError::Fatal(pick_err(
                    r.error_tail,
                    "ffmpeg pass 1 failed",
                )))
            }
            Err(e) => return Err(EncodeError::Fatal(format!("failed to run ffmpeg: {e}"))),
        }
    }

    let base_detail = state.get_job(id).map(|j| j.detail).unwrap_or_default();
    let mut attempt_bps = job.video_bps;
    let mut closest: Option<u64> = None;

    for (attempt, (band_lo, band_hi)) in bands.iter().copied().enumerate() {
        let mut cmd = final_pass(job, &encoder, attempt_bps);
        let r = run_with_progress(
            &mut cmd,
            progress(state, id, job.duration, band_lo, band_hi),
        )
        .await;
        let produced = matches!(&r, Ok(r) if r.success) && job.output.is_file();
        if !produced {
            let why = match r {
                Ok(r) => pick_err(r.error_tail, "ffmpeg failed"),
                Err(e) => format!("failed to run ffmpeg: {e}"),
            };
            let _ = fs::remove_file(&job.output);
            // The first GPU attempt failing means the GPU cannot take this
            // source at all (a codec it cannot decode into a format it can
            // encode, say); that is worth one more try on the CPU.
            return Err(match (&encoder, attempt) {
                (Encoder::Vaapi(_), 0) => EncodeError::Hardware(why),
                _ => EncodeError::Fatal(why),
            });
        }

        let size = fs::metadata(&job.output)
            .map(|m| m.len())
            .unwrap_or(u64::MAX);
        if size <= job.target_bytes {
            return Ok(());
        }
        closest = Some(closest.map_or(size, |best: u64| best.min(size)));

        let next_bps = retry_video_bps(attempt_bps, job.duration, size, job.target_bytes);
        // At the floor there is nothing left to give up, so stop rather than
        // spend another whole encode producing the same file.
        if next_bps >= attempt_bps || next_bps <= MIN_VIDEO_BPS {
            break;
        }
        attempt_bps = next_bps;
        state.update_job(id, |j| {
            j.detail = format!("{base_detail} · retry {}", attempt + 1)
        });
    }

    let _ = fs::remove_file(&job.output);
    let closest_mb = closest.unwrap_or(0) as f64 / (1024.0 * 1024.0);
    let target_mb = job.target_bytes as f64 / (1024.0 * 1024.0);
    Err(EncodeError::Fatal(format!(
        "could not get this under {target_mb:.1} MB — the closest was {closest_mb:.1} MB. Try a larger target."
    )))
}

/// Maps ffmpeg's `out_time` onto a slice of the job's progress bar.
fn progress(state: &AppState, id: &str, duration: f64, lo: f32, hi: f32) -> impl FnMut(&str) {
    let state = state.clone();
    let id = id.to_string();
    move |line: &str| {
        if let Some(cur) = line.strip_prefix("out_time=").and_then(parse_ffmpeg_time) {
            let pct = (lo + (cur / duration) as f32 * (hi - lo)).clamp(lo, hi);
            state.update_job(&id, |j| {
                if pct > j.progress {
                    j.progress = pct
                }
            });
        }
    }
}

fn passlog(job: &VideoJob) -> String {
    job.source
        .with_file_name("ffmpeg2pass")
        .to_string_lossy()
        .to_string()
}

/// x264 pass 1: analysis only, no audio, output discarded.
fn x264_analysis(job: &VideoJob) -> Command {
    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-y").arg("-i").arg(&job.source);
    // Both passes must see the same frames, or pass 2's statistics describe a different video.
    if let Some(f) = job.plan.video_filter() {
        cmd.args(["-vf", &f]);
    }
    cmd.args(["-c:v", "libx264", "-preset", job.plan.preset])
        .args(["-b:v", &kbps(job.video_bps)])
        .args(["-pass", "1", "-passlogfile", &passlog(job)])
        .args(["-an", "-f", "mp4", "-progress", "pipe:1", "-nostats"])
        .arg("/dev/null");
    cmd
}

/// The pass that writes the file.
fn final_pass(job: &VideoJob, encoder: &Encoder, video_bps: f64) -> Command {
    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-y");
    let vf = match encoder {
        Encoder::Vaapi(device) => {
            cmd.args(hw::input_args(device));
            Some(job.plan.vaapi_filter())
        }
        Encoder::X264 => job.plan.video_filter(),
    };
    cmd.arg("-i").arg(&job.source);
    // -vf and -filter_complex cannot both be given, so when the audio streams are being mixed
    // the video filter has to move into the complex graph alongside them.
    match (&job.audio_filter, &vf) {
        (Some(audio), Some(v)) => {
            cmd.args(["-filter_complex", &format!("[0:v:0]{v}[vout];{audio}")])
                .args(["-map", "[vout]", "-map", "[aout]"]);
        }
        (Some(audio), None) => {
            cmd.args(["-filter_complex", audio])
                .args(["-map", "0:v:0", "-map", "[aout]"]);
        }
        (None, Some(v)) => {
            cmd.args(["-vf", v]);
        }
        (None, None) => {}
    }
    let rate = kbps(video_bps);
    match encoder {
        Encoder::Vaapi(_) => {
            cmd.args(["-c:v", "h264_vaapi", "-rc_mode", "VBR"])
                .args(["-b:v", &rate, "-maxrate", &rate]);
        }
        Encoder::X264 => {
            cmd.args(["-c:v", "libx264", "-preset", job.plan.preset, "-b:v", &rate])
                .args([
                    "-pass",
                    "2",
                    "-passlogfile",
                    &passlog(job),
                    "-pix_fmt",
                    "yuv420p",
                ]);
        }
    }
    cmd.args(["-c:a", "aac", "-b:a", &job.audio_kbps])
        .args(["-movflags", "+faststart"])
        .args(["-progress", "pipe:1", "-nostats"])
        .arg(&job.output);
    cmd
}

fn kbps(bps: f64) -> String {
    format!("{}k", (bps / 1000.0) as u64)
}

/// Bitrate to aim at next when an encode landed over target.
///
/// Correcting by the overall ratio would under-correct every time: the audio
/// track, the container and the moov atom do not shrink when the video bitrate
/// does. Estimate that fixed part from what the last attempt asked for, take it
/// off the target, and solve for the video bitrate that is actually left.
fn retry_video_bps(previous_bps: f64, duration: f64, actual_bytes: u64, target_bytes: u64) -> f64 {
    if duration <= 0.0 || !previous_bps.is_finite() {
        return MIN_VIDEO_BPS;
    }
    let video_bytes = previous_bps * duration / 8.0;
    let fixed_bytes = (actual_bytes as f64 - video_bytes).max(0.0);
    let budget_bytes = target_bytes as f64 * SIZE_MARGIN - fixed_bytes;
    ((budget_bytes * 8.0) / duration).max(MIN_VIDEO_BPS)
}

/// Pass logs are scratch; remove them whatever the outcome.
fn clear_passlog(source: &std::path::Path) {
    for suffix in ["-0.log", "-0.log.mbtree"] {
        let _ = fs::remove_file(source.with_file_name(format!("ffmpeg2pass{suffix}")));
    }
}

/// Finds the best quality that fits, shrinking the image only when even the
/// lowest quality is too big.
///
/// For each scale the lowest quality is tried first: if that does not fit,
/// nothing at this scale will, so it moves on after one encode instead of
/// walking every quality step. If it does fit, a binary search finds the best
/// quality that still does. That is at most four encodes per scale where the
/// linear walk took up to seven.
async fn compress_image(
    state: AppState,
    id: String,
    source: PathBuf,
    output: PathBuf,
    output_name: String,
    target_bytes: u64,
) {
    let _permit = state.encode_permit().await;
    state.update_job(&id, |j| j.status = JobStatus::Running);

    let is_webp = output.extension().map(|e| e == "webp").unwrap_or(false);
    let ext = if is_webp { "webp" } else { "jpg" };
    let scales = [1.0_f64, 0.75, 0.5, 0.35, 0.25];

    for (si, scale) in scales.iter().copied().enumerate() {
        let attempt = |q: usize| source.with_file_name(format!("attempt-{si}-{q}.{ext}"));
        let encode = |q: usize| {
            let path = attempt(q);
            let mut cmd = Command::new("ffmpeg");
            cmd.arg("-y").arg("-i").arg(&source);
            if scale < 1.0 {
                cmd.args(["-vf", &format!("scale=iw*{scale}:ih*{scale}")]);
            }
            let (flag, value) = image_quality(is_webp, q);
            cmd.args([flag, &value]).arg(&path);
            async move {
                let ok = matches!(run_with_progress(&mut cmd, |_| {}).await, Ok(r) if r.success);
                ok.then(|| fs::metadata(&path).map(|m| m.len()).unwrap_or(u64::MAX))
            }
        };

        let worst = IMAGE_QUALITY_STEPS - 1;
        let Some(size) = encode(worst).await else {
            return fail(&state, &id, "ffmpeg could not process this image".into());
        };
        state.update_job(&id, |j| {
            j.progress = ((si + 1) as f32 / scales.len() as f32 * 90.0).max(j.progress)
        });
        if size > target_bytes {
            let _ = fs::remove_file(attempt(worst));
            continue;
        }

        // Invariant: `hi` fits. Look for the best (lowest) index that also does.
        let (mut lo, mut hi) = (0, worst);
        while lo < hi {
            let mid = (lo + hi) / 2;
            match encode(mid).await {
                Some(size) if size <= target_bytes => {
                    let _ = fs::remove_file(attempt(hi));
                    hi = mid;
                }
                Some(_) => {
                    let _ = fs::remove_file(attempt(mid));
                    lo = mid + 1;
                }
                None => return fail(&state, &id, "ffmpeg could not process this image".into()),
            }
        }
        if fs::rename(attempt(hi), &output).is_err() {
            return fail(
                &state,
                &id,
                "could not move the compressed image into place".into(),
            );
        }
        let _ = fs::remove_file(&source);
        return finish(&state, &id, output, output_name);
    }

    fail(
        &state,
        &id,
        "could not get the image under the target size even at minimum quality — try a larger target".into(),
    )
}

/// Quality steps from best to worst.
const IMAGE_QUALITY_STEPS: usize = 7;

/// ffmpeg's quality flag and value for step `i`: JPEG `-q:v` runs 2 (best) to
/// 31 (worst), WebP `-quality` 100 (best) to 0.
fn image_quality(webp: bool, i: usize) -> (&'static str, String) {
    const JPEG: [u32; IMAGE_QUALITY_STEPS] = [3, 6, 10, 15, 20, 25, 31];
    const WEBP: [u32; IMAGE_QUALITY_STEPS] = [90, 75, 60, 45, 30, 20, 10];
    if webp {
        ("-quality", WEBP[i].to_string())
    } else {
        ("-q:v", JPEG[i].to_string())
    }
}

fn finish(state: &AppState, id: &str, output: PathBuf, output_name: String) {
    let size = fs::metadata(&output).ok().map(|m| m.len());
    state.update_job(id, |j| {
        j.status = JobStatus::Completed;
        j.progress = 100.0;
        j.output_path = Some(output.clone());
        j.output_name = Some(output_name.clone());
        j.output_size = size;
    });
}

fn fail(state: &AppState, id: &str, msg: String) {
    state.update_job(id, |j| {
        j.status = JobStatus::Failed;
        j.error = Some(msg);
    });
}

fn pick_err(tail: String, fallback: &str) -> String {
    if tail.is_empty() {
        fallback.to_string()
    } else {
        tail
    }
}

/// "25" instead of "25.0", but keep "2.5".
fn trim_float(v: f64) -> String {
    if (v - v.round()).abs() < f64::EPSILON {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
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

    const MB: f64 = 1024.0 * 1024.0;

    /// The case that prompted this: an 8 s clip asked for 0.5 MB came back at
    /// 0.52 MB. The next attempt has to aim meaningfully lower.
    #[test]
    fn an_overshoot_lowers_the_bitrate() {
        let duration = 8.0;
        let previous = 470_000.0;
        let next = retry_video_bps(previous, duration, 545_880, (0.5 * MB) as u64);
        assert!(next < previous, "{next} should be below {previous}");
        assert!(
            next > MIN_VIDEO_BPS,
            "a 4 % overshoot is not a hopeless one"
        );
    }

    /// Scaling the video bitrate by the overall ratio always under-corrects,
    /// because the audio and the container do not shrink with it. The
    /// correction has to be sharper than that to be worth an extra encode.
    #[test]
    fn it_corrects_harder_than_the_naive_ratio() {
        let duration = 60.0;
        let previous = 1_000_000.0;
        let actual = 12_582_912; // 12 MB
        let target = 10 * 1024 * 1024; // 10 MB

        let naive = previous * (target as f64 / actual as f64);
        let next = retry_video_bps(previous, duration, actual, target);
        assert!(next < naive, "{next} should undercut the naive {naive}");
    }

    /// A target no bitrate can reach lands on the floor, which is the signal
    /// the caller uses to stop retrying.
    #[test]
    fn an_impossible_target_lands_on_the_floor() {
        // 0.1 MB for ten minutes of video, where the audio alone already
        // exceeds the target.
        let next = retry_video_bps(200_000.0, 600.0, 9_000_000, (0.1 * MB) as u64);
        assert_eq!(next, MIN_VIDEO_BPS);
    }

    #[test]
    fn a_zero_duration_cannot_divide_by_zero() {
        assert_eq!(retry_video_bps(500_000.0, 0.0, 1_000, 500), MIN_VIDEO_BPS);
        assert_eq!(retry_video_bps(f64::NAN, 10.0, 1_000, 500), MIN_VIDEO_BPS);
    }

    /// Each attempt must move, or the retry budget is spent re-encoding the
    /// same file at the same bitrate.
    #[test]
    fn successive_attempts_keep_descending() {
        let duration = 30.0;
        let mut bps = 2_000_000.0;
        let target = (5.0 * MB) as u64;
        // Pretend every attempt lands 20 % over.
        for _ in 0..3 {
            let actual = (target as f64 * 1.2) as u64;
            let next = retry_video_bps(bps, duration, actual, target);
            assert!(next < bps, "{next} should be below {bps}");
            bps = next;
        }
    }
}
