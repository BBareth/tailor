import { useId, useState } from "react";
import { startDownload } from "../api";
import FormMessage from "./FormMessage";
import FormatPicker from "./FormatPicker";

const VIDEO_FORMATS = ["mp4", "mkv", "webm"];
const AUDIO_FORMATS = ["mp3", "m4a", "opus", "ogg", "wav", "flac"];

const QUALITIES = [
  { value: "best", label: "Best available" },
  { value: "2160", label: "2160p (4K)" },
  { value: "1440", label: "1440p" },
  { value: "1080", label: "1080p" },
  { value: "720", label: "720p" },
  { value: "480", label: "480p" },
  { value: "360", label: "360p" },
];

export default function DownloadTab({ onChanged }: { onChanged: () => void }) {
  const [url, setUrl] = useState("");
  const [format, setFormat] = useState("mp4");
  const [quality, setQuality] = useState("best");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const isAudio = AUDIO_FORMATS.includes(format);
  const errorId = useId();

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);
    if (!url.trim()) return setError("Paste a link to a video first.");
    setBusy(true);
    try {
      await startDownload({ url: url.trim(), format, quality });
      setUrl("");
      onChanged();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form className="card form" onSubmit={submit}>
      <div className="url-row">
        <input
          type="url"
          className="url-input"
          placeholder="Paste a link: YouTube, Vimeo, X, Twitch, SoundCloud…"
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          aria-label="Video link"
          aria-invalid={error !== null}
          aria-describedby={error ? errorId : undefined}
        />
        <button className="btn primary" type="submit" disabled={busy}>
          {busy ? "Starting…" : "Download"}
        </button>
      </div>

      <FormatPicker legend="Save as" video={VIDEO_FORMATS} audio={AUDIO_FORMATS} value={format} onChange={setFormat} />

      <label className="field inline">
        <span className="label">Quality</span>
        <select value={quality} onChange={(e) => setQuality(e.target.value)} disabled={isAudio}>
          {QUALITIES.map((q) => (
            <option key={q.value} value={q.value}>
              {q.label}
            </option>
          ))}
        </select>
        {isAudio && <small className="muted">Audio formats take the best audio available.</small>}
      </label>
      <FormMessage id={errorId} message={error ? { tone: "error", text: error } : null} />
    </form>
  );
}
