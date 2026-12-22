# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Two audiences, weighted equally:

- **The maintainer and the people they share it with**, using it day to day on a homelab: paste a link or drop in a recording, get a file back, move on.
- **Self-hosters who find it on GitHub** and run the container themselves, often on a small server or a Proxmox LXC, sometimes with an Intel or AMD iGPU passed through.

Both use it in short, task-shaped visits: they arrive with a file or a link and a destination in mind (a chat app with an upload limit, a player that wants another container, an offline copy).

## Product Purpose

tailor downloads, converts and shrinks media to fit, on the GPU when there is one, and then cleans up after itself. Three jobs carry equal weight:

- **Download**: video or audio from YouTube and any site yt-dlp supports, in a chosen format and quality, up to 4K.
- **Convert**: change a file's container/format, copying streams that already suit the target instead of re-encoding.
- **Compress**: name a size and every file lands under it.

Success is a correct file in the browser's downloads with no thought spent on codecs, bitrates or disk space.

## Positioning

- Size-targeted compression that plans the encode: it picks the resolution and frame rate the budget can actually carry (bits-per-pixel floor, halves 60 fps before dropping a resolution rung, never upscales), measures, and re-encodes if it came out over.
- Stream copy when possible, so a remux takes seconds and loses nothing.
- One container, no accounts, no library to curate; everything on the server is deleted after a retention period.

## Operating Context

- Self-hosted Docker container (linux/amd64 and arm64), reached over a trusted LAN or VPN. Default port 8080.
- Optional VAAPI hardware encoding (Intel iGPU/Arc, AMD); the header shows "GPU encoding" when the startup test encode succeeds, and job details say `GPU` or fall back to CPU.
- Several selected files queue up, one encode at a time by default (`MEDIA_MAX_JOBS`); downloads never wait. Deleting a job stops it.
- Finished files download straight to the browser. Finished files and job records are purged `MEDIA_RETENTION_SECS` after they finish (default one day); running jobs are never expired.
- Typical inputs include game captures (ShadowPlay, OBS multi-track) where game and microphone audio are separate tracks.

## Capabilities and Constraints

- Tabs: Download, Convert, Compress, with a shared job list showing real progress (ffprobe duration), the chosen plan (e.g. `1080p @ 30 fps · GPU`) and the output.
- Download formats: MP4, MKV, WebM, MP3, M4A, OPUS, OGG, WAV, FLAC. Compress presets 10, 25, 50, 100 MB or any custom size. Images compress to the best quality that fits.
- Convert and Compress can merge separate audio tracks into one.
- **No authentication.** Built for a trusted machine or LAN; the UI must not imply accounts, sharing links or public access.
- Stack: Rust (Axum) backend serving a React + TypeScript + Vite frontend; no component library, no state manager, state held in memory, no database. The frontend is an ordinary client of the public `/api`.
- Light and dark themes follow the system.
- Formerly named **media_manager** (until 0.2.0).

## Brand Commitments

- Name: **tailor**, written lowercase.
- Logo: `docs/logo.svg`.
- Voice (from the README): plain, concrete and measured; explains trade-offs with real numbers instead of superlatives.

## Evidence on Hand

- Screenshots: `docs/screenshot.jpg` (Download tab, light), `docs/screenshot-compress.jpg` (Compress tab, dark).
- Benchmarks in the README: CPU vs VAAPI timings on an i7-8700K / UHD 630, and the bits-per-pixel compression table.
- No testimonials, user counts or third-party endorsements exist; do not invent any.

## Product Principles

1. The file is the product: every screen exists to get a correct file out with the fewest decisions.
2. Show what was actually chosen (format, resolution, frame rate, GPU or CPU) instead of hiding it, but never require the user to understand it up front.
3. Leave nothing behind: temporary by design, no library, no history beyond the retention window.
4. Honest about the trust model: no auth means the UI never pretends otherwise.
5. Equal footing for Download, Convert and Compress; none is buried behind another.
