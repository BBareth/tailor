import { useState } from "react";
import { startCompress } from "../api";
import { formatBytes } from "../format";
import Chips from "./Chips";
import FileField from "./FileField";
import FormMessage from "./FormMessage";
import SubmitButtons from "./SubmitButtons";
import { useUploads } from "./useUploads";

const PRESETS = ["10", "25", "50", "100"];
const MB = 1024 * 1024;

/** The target in MB, or null when it is not one the server accepts. */
function parseTarget(text: string): number | null {
  const mb = Number(text);
  return Number.isFinite(mb) && mb >= 0.1 && mb <= 100_000 ? mb : null;
}

export default function CompressTab({ onChanged }: { onChanged: () => void }) {
  const [targetMb, setTargetMb] = useState("25");
  const [combineAudio, setCombineAudio] = useState(false);
  const target = parseTarget(targetMb);

  const uploads = useUploads({
    onChanged,
    empty: "Choose at least one video or image.",
    validate: () => (target === null ? "Enter a target size between 0.1 and 100000 MB, e.g. 25." : null),
    // The server turns these away anyway, after the whole upload; the browser
    // already knows the size.
    hold: (file) =>
      target !== null && file.size <= Math.floor(target * MB)
        ? `Already ${formatBytes(file.size)}, within ${targetMb} MB: nothing to compress.`
        : null,
    send: (file, onProgress, signal) =>
      startCompress(file, { targetMb: target ?? 0, combineAudio }, onProgress, signal),
  });

  function submit(e: React.FormEvent) {
    e.preventDefault();
    uploads.run();
  }

  return (
    <form className="card form" onSubmit={submit}>
      <FileField uploads={uploads} accept="video/*,image/*,.avi,.mkv,.mov,.flv,.wmv,.m4v" />

      <fieldset className="field">
        <legend className="label">Fit each file into</legend>
        <div className="size-row">
          <Chips
            name="size-preset"
            aria-label="Size presets"
            options={PRESETS.map((p) => ({ value: p, label: `${p} MB` }))}
            value={targetMb}
            onChange={setTargetMb}
          />
          <label className="size-input">
            <input
              type="number"
              min="0.1"
              max="100000"
              step="any"
              inputMode="decimal"
              value={targetMb}
              aria-label="Target size in MB"
              onChange={(e) => setTargetMb(e.target.value)}
            />
            <span>MB</span>
          </label>
        </div>
      </fieldset>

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
        <SubmitButtons uploads={uploads} verb="Compress" />
      </div>
      <FormMessage message={uploads.message} />
    </form>
  );
}
