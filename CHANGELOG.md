# Changelog

All notable changes to this project are documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0] - 2026-11-29

The project is now **tailor** (it was media_manager). The image moves to
`ghcr.io/bbareth/tailor`; the old one stays at 0.1.1. Swap the image name to
move over; the data volume carries across as it is.

### Added

- **Hardware encoding.** Pass an Intel or AMD GPU's render node into the
  container and video encodes run on it through VAAPI: on a UHD 630,
  compressing 30 s of 1440p60 to 1080p takes 4.6 s instead of 14.8 s at the
  same quality, and re-encoding to MP4 7.7 s instead of 36.2 s. A test encode
  at startup decides, a job the GPU cannot handle falls back to x264, and
  `MEDIA_HWACCEL=off` turns it off. The image now carries the Intel and Mesa
  VAAPI drivers.
- **Conversions copy what already fits.** An H.264 MKV becomes an MP4 in
  seconds, untouched, instead of being re-encoded; audio that suits the new
  container is copied the same way. "Always re-encode" forces the old
  behaviour.
- **A job queue.** Conversions and compressions run one at a time
  (`MEDIA_MAX_JOBS`), so the first file of a batch is ready sooner instead of
  all of them crawling together. Downloads are not held up.
- Deleting a running job stops it, and frees its slot for the next one.
- Convert accepts several files at once, like Compress.
- `GET /api/info` reports the version, the encoder in use, retention and the
  job limit.

### Changed

- A new interface: one job list for everything, size presets for Compress,
  format chips, upload progress, the encoder in the header, and light and dark
  themes that follow the system. The tab is kept in the URL (`#compress`).
- Image compression finds the best quality that fits with a binary search per
  scale, trying the lowest quality first to skip scales that cannot fit: at
  most four encodes per scale where it used to take up to seven.
- WebM encodes use libvpx's `cpu-used 4`, several times faster than the
  default with no visible difference at this quality.
- Every source is probed once instead of up to three times.

## [0.1.1] - 2026-09-17

### Changed

- The frontend moves to React 19, Vite 8 and TypeScript 7. No behaviour
  changes; the production bundle grows from 156 kB to 233 kB (50 kB to 73 kB
  gzipped), which is React 19's runtime.

### Fixed

- Video compression could finish above its target — an 8 s 720p source asked
  for 0.5 MB came back at 0.52 MB, because x264 does not promise to hit the
  bitrate it is given and the flat 3 % margin did not cover it. The encode is
  now measured and repeated at a corrected bitrate when it lands over, up to
  three attempts, reusing the first pass so a retry costs one encode rather
  than two. A target that cannot be reached fails with how close it got
  instead of quietly handing back an oversized file.

## [0.1.0] - 2026-09-17

First public release.

### Added

- **Download** tab — fetch video or audio from any site `yt-dlp` supports, with
  a choice of container (MP4, MKV, WebM, MP3, M4A, OPUS, OGG, WAV, FLAC) and a
  quality ceiling up to 4K.
- **Transcode** tab — convert an uploaded file to another format with `ffmpeg`,
  with a real progress bar derived from the source duration via `ffprobe`.
- **Compress** tab — hit a target file size. The encoder picks a resolution and
  frame rate that the target bitrate can actually support instead of re-encoding
  at the source's own dimensions, which is both faster and less blocky.
- Automatic cleanup: a sweep every 30 minutes deletes job folders older than
  `MEDIA_RETENTION_SECS`, so the data volume cannot grow without bound.
- Multi-architecture container images (`linux/amd64`, `linux/arm64`) published
  to GitHub Container Registry.

### Security

- Download URLs are restricted to `http://` and `https://`; `file://` and other
  schemes that `yt-dlp` would otherwise resolve are rejected.
- The URL is passed after a `--` terminator so a value starting with a dash
  cannot be reinterpreted as a `yt-dlp` option such as `--exec`.
- The container runs as uid 10001 rather than root. A bind-mounted data
  directory must be writable by that uid —
  `sudo chown -R 10001:10001 <dir>`. Named volumes need nothing.

[Unreleased]: https://github.com/BBareth/tailor/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/BBareth/tailor/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/BBareth/tailor/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/BBareth/tailor/releases/tag/v0.1.0
