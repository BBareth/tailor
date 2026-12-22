//! Hardware video encoding through VAAPI (Intel iGPUs and Arc cards).
//!
//! Measured on a homelab i7-8700K container (six cores, UHD 630), 30 s of
//! 1440p60 footage:
//!
//! ```text
//!   compress to 1080p30 at 3 Mbps   x264 two-pass faster  14.8 s   SSIM 0.963
//!                                   h264_vaapi VBR         4.6 s   SSIM 0.962
//!   convert, re-encoding            x264 medium crf 23    36.2 s
//!                                   h264_vaapi qp 24       7.7 s   (larger file)
//! ```
//!
//! Detection is a real one-frame encode rather than a check that the device
//! node exists: the node can be there without a driver that encodes, or
//! without permission to open it. Anything that fails here, or later during a
//! job, falls back to x264.

use std::path::{Path, PathBuf};

use tokio::process::Command;

#[derive(Debug, Clone, PartialEq)]
pub enum Accel {
    Vaapi { device: PathBuf, driver: String },
    Software,
}

impl Accel {
    pub fn device(&self) -> Option<&Path> {
        match self {
            Accel::Vaapi { device, .. } => Some(device),
            Accel::Software => None,
        }
    }

    /// For the UI: "Intel iHD driver ... 23.1.1" or "CPU (x264)".
    pub fn label(&self) -> String {
        match self {
            Accel::Vaapi { driver, .. } => driver.clone(),
            Accel::Software => "CPU (x264)".into(),
        }
    }
}

/// `MEDIA_HWACCEL`: `auto` (default) uses VAAPI when a test encode works,
/// `vaapi` insists and logs loudly when it cannot, `off` never tries.
pub async fn detect(mode: &str, device: &Path) -> Accel {
    let mode = mode.trim().to_ascii_lowercase();
    if mode == "off" || mode == "none" || mode == "software" {
        tracing::info!("hardware encoding: off (MEDIA_HWACCEL={mode})");
        return Accel::Software;
    }
    if !device.exists() {
        if mode == "vaapi" {
            tracing::warn!(device = %device.display(), "MEDIA_HWACCEL=vaapi but the device is missing; using x264");
        } else {
            tracing::info!(
                "hardware encoding: no {} in the container; using x264",
                device.display()
            );
        }
        return Accel::Software;
    }
    match test_encode(device).await {
        Ok(driver) => {
            tracing::info!(device = %device.display(), %driver, "hardware encoding: VAAPI");
            Accel::Vaapi {
                device: device.to_path_buf(),
                driver,
            }
        }
        Err(e) => {
            tracing::warn!(device = %device.display(), error = %e, "VAAPI test encode failed; using x264");
            Accel::Software
        }
    }
}

async fn test_encode(device: &Path) -> Result<String, String> {
    let out = Command::new("ffmpeg")
        .kill_on_drop(true)
        .args(["-hide_banner", "-v", "verbose"])
        .args(input_args(device))
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=30",
            "-frames:v",
            "5",
        ])
        .args([
            "-vf",
            "format=nv12,hwupload",
            "-c:v",
            "h264_vaapi",
            "-b:v",
            "500k",
            "-f",
            "null",
            "-",
        ])
        .output()
        .await
        .map_err(|e| format!("cannot run ffmpeg: {e}"))?;
    let log = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        let tail: Vec<&str> = log.lines().rev().take(3).collect();
        return Err(tail.into_iter().rev().collect::<Vec<_>>().join(" | "));
    }
    Ok(driver_name(&log).unwrap_or_else(|| "VAAPI".into()))
}

/// ffmpeg logs e.g. "VAAPI driver: Intel iHD driver for Intel(R) Gen
/// Graphics - 23.1.1 ()." while opening the device.
fn driver_name(log: &str) -> Option<String> {
    let line = log
        .lines()
        .find_map(|l| l.split_once("VAAPI driver: ").map(|(_, r)| r))?;
    let name = line
        .trim()
        .trim_end_matches('.')
        .trim_end_matches("()")
        .trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Arguments before `-i` that open the device for decoding, filtering and
/// encoding. Decoding falls back to the CPU by itself for codecs the GPU
/// cannot decode, and the filter chain below accepts either kind of frame.
pub fn input_args(device: &Path) -> Vec<String> {
    vec![
        "-init_hw_device".into(),
        format!("vaapi=va:{}", device.display()),
        "-filter_hw_device".into(),
        "va".into(),
        "-hwaccel".into(),
        "vaapi".into(),
        "-hwaccel_device".into(),
        "va".into(),
        "-hwaccel_output_format".into(),
        "vaapi".into(),
    ]
}

/// The video filter for a VAAPI encode: optional frame-rate change, then onto
/// the GPU (a no-op for frames the GPU decoded), then scale and convert to
/// 8-bit 4:2:0 there.
pub fn video_filter(height: Option<u32>, fps: Option<u32>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(f) = fps {
        parts.push(format!("fps={f}"));
    }
    parts.push("format=nv12|vaapi".into());
    parts.push("hwupload".into());
    parts.push(match height {
        Some(h) => format!("scale_vaapi=w=-2:h={h}:format=nv12"),
        None => "scale_vaapi=format=nv12".into(),
    });
    parts.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_driver_name() {
        let log = "[AVHWDeviceContext @ 0x1] Initialised VAAPI connection: version 1.17\n\
                   [AVHWDeviceContext @ 0x1] VAAPI driver: Intel iHD driver for Intel(R) Gen Graphics - 23.1.1 ().\n";
        assert_eq!(
            driver_name(log).as_deref(),
            Some("Intel iHD driver for Intel(R) Gen Graphics - 23.1.1")
        );
        assert_eq!(driver_name("nothing here"), None);
    }

    #[test]
    fn filters_scale_on_the_gpu() {
        assert_eq!(
            video_filter(Some(1080), Some(30)),
            "fps=30,format=nv12|vaapi,hwupload,scale_vaapi=w=-2:h=1080:format=nv12"
        );
        assert_eq!(
            video_filter(None, None),
            "format=nv12|vaapi,hwupload,scale_vaapi=format=nv12"
        );
    }

    #[tokio::test]
    async fn off_means_software_without_probing() {
        assert_eq!(
            detect("off", Path::new("/dev/dri/renderD128")).await,
            Accel::Software
        );
    }

    #[tokio::test]
    async fn a_missing_device_means_software() {
        assert_eq!(
            detect("auto", Path::new("/nonexistent/renderD999")).await,
            Accel::Software
        );
    }
}
