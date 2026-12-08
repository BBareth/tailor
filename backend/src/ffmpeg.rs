//! ffmpeg argument pieces that convert and compress both build.

/// What happens to the video while the audio tracks are mixed.
#[derive(Clone, Copy)]
pub enum MixVideo<'a> {
    /// No video in the output (an audio-only target).
    Drop,
    /// The first video stream, as it is (copied or encoded without a filter).
    Map,
    /// The first video stream through this filter chain.
    Filter(&'a str),
}

/// `-filter_complex` and `-map` arguments that mix all `tracks` audio streams
/// of the input into one, plus the video as asked.
///
/// `-vf` and `-filter_complex` cannot both be given, so a video filter has to
/// move into the same graph. An unfiltered video is mapped as optional
/// (`0:v:0?`), the same as without mixing: a source that turns out to have no
/// video still converts instead of failing on the map.
pub fn mix_audio_args(tracks: usize, video: MixVideo) -> Vec<String> {
    let labels: String = (0..tracks).map(|i| format!("[0:a:{i}]")).collect();
    let audio = format!("{labels}amix=inputs={tracks}:duration=longest:normalize=0[aout]");
    let (graph, video_map) = match video {
        MixVideo::Drop => (audio, None),
        MixVideo::Map => (audio, Some("0:v:0?")),
        MixVideo::Filter(vf) => (format!("[0:v:0]{vf}[vout];{audio}"), Some("[vout]")),
    };
    let mut args = vec!["-filter_complex".to_string(), graph];
    if let Some(v) = video_map {
        args.extend(["-map".into(), v.into()]);
    }
    args.extend(["-map".into(), "[aout]".into()]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unfiltered_video_is_mapped_as_optional() {
        assert_eq!(
            mix_audio_args(2, MixVideo::Map).join(" "),
            "-filter_complex [0:a:0][0:a:1]amix=inputs=2:duration=longest:normalize=0[aout] \
             -map 0:v:0? -map [aout]"
        );
    }

    #[test]
    fn a_video_filter_joins_the_audio_graph() {
        assert_eq!(
            mix_audio_args(3, MixVideo::Filter("scale=-2:720")).join(" "),
            "-filter_complex [0:v:0]scale=-2:720[vout];[0:a:0][0:a:1][0:a:2]amix=inputs=3:duration=longest:normalize=0[aout] \
             -map [vout] -map [aout]"
        );
    }

    #[test]
    fn an_audio_target_maps_only_the_mix() {
        let args = mix_audio_args(2, MixVideo::Drop);
        assert_eq!(args[2..], ["-map", "[aout]"]);
        assert!(!args.iter().any(|a| a.contains("0:v")));
    }
}
