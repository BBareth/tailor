import { useState } from "react";
import { startTranscode } from "../api";
import FileField from "./FileField";
import FormMessage from "./FormMessage";
import FormatPicker from "./FormatPicker";
import SubmitButtons from "./SubmitButtons";
import { useUploads } from "./useUploads";

const VIDEO_FORMATS = ["mp4", "mkv", "mov", "webm", "avi"];
const AUDIO_FORMATS = ["mp3", "m4a", "ogg", "opus", "wav", "flac"];
const SINGLE_TRACK = ["mp3", "opus", "wav", "flac"];

export default function ConvertTab({ onChanged }: { onChanged: () => void }) {
  const [format, setFormat] = useState("mp4");
  const [combineAudio, setCombineAudio] = useState(false);
  const [reencode, setReencode] = useState(false);
  const uploads = useUploads({
    onChanged,
    empty: "Choose at least one file to convert.",
    send: (file, onProgress, signal) =>
      startTranscode(file, { format, combineAudio, reencode }, onProgress, signal),
  });

  function submit(e: React.FormEvent) {
    e.preventDefault();
    uploads.run();
  }

  return (
    <form className="card form" onSubmit={submit}>
      <FileField uploads={uploads} accept="audio/*,video/*,.avi,.mkv,.mov,.flv,.wmv,.m4v" />

      <FormatPicker
        legend="Convert to"
        video={VIDEO_FORMATS}
        audio={AUDIO_FORMATS}
        value={format}
        onChange={setFormat}
      />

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
        <SubmitButtons uploads={uploads} verb="Convert" />
      </div>
      <FormMessage message={uploads.message} />
    </form>
  );
}

