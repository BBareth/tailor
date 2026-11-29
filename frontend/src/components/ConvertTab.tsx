import { useState } from "react";
import { startTranscode } from "../api";
import FileField from "./FileField";
import FormatPicker from "./FormatPicker";
import { submitLabel, useUploads } from "./useUploads";

const VIDEO_FORMATS = ["mp4", "mkv", "mov", "webm", "avi"];
const AUDIO_FORMATS = ["mp3", "m4a", "ogg", "opus", "wav", "flac"];
const SINGLE_TRACK = ["mp3", "opus", "wav", "flac"];

export default function ConvertTab({ onChanged }: { onChanged: () => void }) {
  const uploads = useUploads(onChanged);
  const [format, setFormat] = useState("mp4");
  const [combineAudio, setCombineAudio] = useState(false);
  const [reencode, setReencode] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (uploads.files.length === 0) return uploads.setError("Choose at least one file to convert.");
    await uploads.run((file, onProgress) => startTranscode(file, { format, combineAudio, reencode }, onProgress));
  }

  return (
    <form className="card form" onSubmit={submit}>
      <FileField uploads={uploads} accept="audio/*,video/*,.avi,.mkv,.mov,.flv,.wmv,.m4v" />

      <div className="field">
        <span className="label">Convert to</span>
        <FormatPicker video={VIDEO_FORMATS} audio={AUDIO_FORMATS} value={format} onChange={setFormat} />
      </div>

      <div className="toggles">
        <label className="toggle">
          <input type="checkbox" checked={combineAudio} onChange={(e) => setCombineAudio(e.target.checked)} />
          <span>
            Merge audio tracks
            <small>
              {SINGLE_TRACK.includes(format)
                ? `${format.toUpperCase()} holds one track, so a source with several needs this.`
                : "Otherwise every track is kept."}
            </small>
          </span>
        </label>
        <label className="toggle">
          <input type="checkbox" checked={reencode} onChange={(e) => setReencode(e.target.checked)} />
          <span>
            Always re-encode
            <small>Streams that already suit the format are normally copied: instant and lossless.</small>
          </span>
        </label>
      </div>

      <div className="form-footer">
        <span />
        <button className="btn primary" type="submit" disabled={uploads.current !== null}>
          {submitLabel(uploads, "Convert")}
        </button>
      </div>
      {uploads.error && <p className="form-error">{uploads.error}</p>}
    </form>
  );
}
