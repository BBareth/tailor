//! One `ffprobe` call per source, read as JSON.
//!
//! Every job used to ask ffprobe up to three separate questions (duration,
//! audio stream count, video shape), each a process start and a full header
//! parse. One call answers all of them, and also says which codecs the source
//! uses, which is what decides whether a conversion can copy streams instead
//! of re-encoding them.

use std::path::Path;
use std::time::Duration;

use serde::Deserialize;
use tokio::process::Command;

/// A probe runs inside the encode slot, so a wedged ffprobe must not hold it
/// forever; a valid file answers in well under a second.
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaInfo {
    /// Seconds, when the container states it.
    pub duration: Option<f64>,
    /// The first real video stream; cover art is not one.
    pub video: Option<VideoInfo>,
    /// Codec of every audio stream, in order.
    pub audio: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoInfo {
    pub codec: String,
    pub height: Option<u32>,
    pub fps: Option<f64>,
}

#[derive(Deserialize)]
struct Raw {
    #[serde(default)]
    streams: Vec<RawStream>,
    format: Option<RawFormat>,
}

#[derive(Deserialize)]
struct RawStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    height: Option<u32>,
    r_frame_rate: Option<String>,
    #[serde(default)]
    disposition: RawDisposition,
}

#[derive(Deserialize, Default)]
struct RawDisposition {
    #[serde(default)]
    attached_pic: u8,
}

#[derive(Deserialize)]
struct RawFormat {
    duration: Option<String>,
}

pub async fn probe(path: &Path) -> Option<MediaInfo> {
    let mut cmd = Command::new("ffprobe");
    cmd.args([
        "-v",
        "error",
        "-show_entries",
        "format=duration:stream=codec_type,codec_name,height,r_frame_rate:stream_disposition=attached_pic",
        "-of",
        "json",
    ])
    .arg(path)
    .kill_on_drop(true);
    let output = run_probe(&mut cmd, PROBE_TIMEOUT).await?;
    if !output.status.success() {
        return None;
    }
    parse(&String::from_utf8_lossy(&output.stdout))
}

async fn run_probe(cmd: &mut Command, timeout: Duration) -> Option<std::process::Output> {
    tokio::time::timeout(timeout, cmd.output()).await.ok()?.ok()
}

pub fn parse(json: &str) -> Option<MediaInfo> {
    let raw: Raw = serde_json::from_str(json).ok()?;
    let duration = raw
        .format
        .and_then(|f| f.duration)
        .and_then(|d| d.trim().parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0);
    let mut info = MediaInfo {
        duration,
        ..Default::default()
    };
    for s in raw.streams {
        let codec = s.codec_name.unwrap_or_default();
        match s.codec_type.as_deref() {
            Some("video") if info.video.is_none() && s.disposition.attached_pic == 0 => {
                info.video = Some(VideoInfo {
                    codec,
                    height: s.height.filter(|h| *h > 0),
                    fps: s
                        .r_frame_rate
                        .as_deref()
                        .and_then(parse_rational)
                        .filter(|f| *f > 0.0),
                });
            }
            Some("audio") => info.audio.push(codec),
            _ => {}
        }
    }
    Some(info)
}

/// "60/1" -> 60.0, "30000/1001" -> 29.97, "0/0" -> None.
pub fn parse_rational(s: &str) -> Option<f64> {
    let (num, den) = s.trim().split_once('/')?;
    let num: f64 = num.parse().ok()?;
    let den: f64 = den.parse().ok()?;
    if den == 0.0 {
        None
    } else {
        Some(num / den)
    }
}

/// Parse ffmpeg's `out_time` value ("HH:MM:SS.microseconds") into seconds.
pub fn parse_ffmpeg_time(s: &str) -> Option<f64> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: f64 = parts[0].parse().ok()?;
    let m: f64 = parts[1].parse().ok()?;
    let sec: f64 = parts[2].parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHADOWPLAY: &str = r#"{
        "streams": [
            {"codec_name": "h264", "codec_type": "video", "height": 1440, "r_frame_rate": "60/1", "disposition": {"attached_pic": 0}},
            {"codec_name": "aac", "codec_type": "audio", "r_frame_rate": "0/0", "disposition": {"attached_pic": 0}},
            {"codec_name": "aac", "codec_type": "audio", "r_frame_rate": "0/0", "disposition": {"attached_pic": 0}}
        ],
        "format": {"duration": "61.250000"}
    }"#;

    #[test]
    fn reads_a_game_capture() {
        let i = parse(SHADOWPLAY).unwrap();
        assert_eq!(i.duration, Some(61.25));
        let v = i.video.unwrap();
        assert_eq!(v.codec, "h264");
        assert_eq!(v.height, Some(1440));
        assert_eq!(v.fps, Some(60.0));
        assert_eq!(i.audio, vec!["aac", "aac"]);
    }

    #[test]
    fn cover_art_is_not_video() {
        let json = r#"{"streams": [
            {"codec_name": "mp3", "codec_type": "audio"},
            {"codec_name": "mjpeg", "codec_type": "video", "height": 500, "r_frame_rate": "90000/1", "disposition": {"attached_pic": 1}}
        ], "format": {"duration": "200.0"}}"#;
        let i = parse(json).unwrap();
        assert!(i.video.is_none());
        assert_eq!(i.audio, vec!["mp3"]);
    }

    #[test]
    fn missing_values_stay_missing() {
        let i =
            parse(r#"{"streams": [{"codec_type": "video", "r_frame_rate": "0/0"}], "format": {}}"#)
                .unwrap();
        assert_eq!(i.duration, None);
        let v = i.video.unwrap();
        assert_eq!(v.height, None);
        assert_eq!(v.fps, None);
        assert!(parse("not json").is_none());
        assert_eq!(
            parse(r#"{"format": {"duration": "N/A"}}"#)
                .unwrap()
                .duration,
            None
        );
    }

    #[test]
    fn rationals_divide() {
        assert_eq!(parse_rational("60/1"), Some(60.0));
        assert!((parse_rational("30000/1001").unwrap() - 29.97).abs() < 0.01);
        assert_eq!(parse_rational("0/0"), None);
        assert_eq!(parse_rational("abc"), None);
    }

    #[test]
    fn ffmpeg_times_parse() {
        assert_eq!(parse_ffmpeg_time("00:01:02.500000"), Some(62.5));
        assert_eq!(parse_ffmpeg_time("N/A"), None);
    }

    #[tokio::test]
    async fn a_hanging_probe_times_out_like_a_failed_one() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "exec sleep 5"]).kill_on_drop(true);
        let started = std::time::Instant::now();
        assert!(run_probe(&mut cmd, Duration::from_millis(100))
            .await
            .is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(probe(Path::new("/nonexistent/tailor-probe"))
            .await
            .is_none());
    }
}
