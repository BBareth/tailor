import { startCompress } from "../api";
import { useState } from "react";
import Chips from "./Chips";
import FileField from "./FileField";
import { submitLabel, useUploads } from "./useUploads";

const PRESETS = ["10", "25", "50", "100"];

export default function CompressTab({ onChanged }: { onChanged: () => void }) {
  const uploads = useUploads(onChanged);
  const [targetMb, setTargetMb] = useState("25");
  const [combineAudio, setCombineAudio] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (uploads.files.length === 0) return uploads.setError("Choose at least one video or image.");
    const target = Number(targetMb);
    if (!Number.isFinite(target) || target <= 0) return uploads.setError("Enter a target size in MB, e.g. 25.");
    await uploads.run((file, onProgress) => startCompress(file, { targetMb: target, combineAudio }, onProgress));
  }

  return (
    <form className="card form" onSubmit={submit}>
      <FileField uploads={uploads} accept="video/*,image/*,.avi,.mkv,.mov,.flv,.wmv,.m4v" />

      <div className="field">
        <span className="label">Fit each file into</span>
        <div className="size-row">
          <Chips
            label="Size presets"
            options={PRESETS.map((p) => ({ value: p, label: `${p} MB` }))}
            value={targetMb}
            onChange={setTargetMb}
          />
          <label className="size-input">
            <input
              type="number"
              min="0.1"
              step="any"
              inputMode="decimal"
              value={targetMb}
              aria-label="Target size in MB"
              onChange={(e) => setTargetMb(e.target.value)}
            />
            <span>MB</span>
          </label>
        </div>
      </div>

      <label className="toggle">
        <input type="checkbox" checked={combineAudio} onChange={(e) => setCombineAudio(e.target.checked)} />
        <span>
          Merge audio tracks
          <small>Mixes separate game and mic tracks (ShadowPlay, OBS) into one.</small>
        </span>
      </label>

      <div className="form-footer">
        <p className="hint">
          Videos become MP4 at a bitrate that lands under the target, scaled down when that looks better. Images keep the
          best quality that fits.
        </p>
        <button className="btn primary" type="submit" disabled={uploads.current !== null}>
          {submitLabel(uploads, "Compress")}
        </button>
      </div>
      {uploads.error && <p className="form-error">{uploads.error}</p>}
    </form>
  );
}
