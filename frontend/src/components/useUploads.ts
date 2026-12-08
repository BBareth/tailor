import { useRef, useState } from "react";
import { UploadCancelled, type Progress } from "../api";

export interface QueuedFile {
  key: string;
  file: File;
  /** Why the last upload of this file failed. */
  error: string | null;
}

export interface FormMessage {
  tone: "error" | "info";
  text: string;
}

interface Options {
  onChanged: () => void;
  send: (file: File, onProgress: Progress, signal: AbortSignal) => Promise<unknown>;
  /** Shown when there is nothing to send. */
  empty: string;
  /** Why the options as set cannot be sent, or null. Checked before any upload. */
  validate?: () => string | null;
  /** Why this file should not be sent as things stand, or null. Such files stay queued. */
  hold?: (file: File) => string | null;
}

export interface Uploads {
  items: QueuedFile[];
  /** Adds files to the queue; a file already in it is not added twice. */
  add: (files: File[]) => void;
  remove: (key: string) => void;
  clear: () => void;
  /** The upload in progress: which file, its place in the batch, how far along. */
  current: { key: string; index: number; total: number; fraction: number } | null;
  message: FormMessage | null;
  setMessage: (m: FormMessage | null) => void;
  /** Sends every queued file, or only `keys`. */
  run: (keys?: string[]) => Promise<void>;
  /** Stops the upload in progress; the file and the rest stay queued. */
  cancel: () => void;
  hold: (file: File) => string | null;
}

const keyOf = (f: File) => `${f.name}:${f.size}:${f.lastModified}`;
const plural = (n: number, one: string, many: string) => (n === 1 ? one : many);

/**
 * Files waiting to be sent. Uploads go one at a time so a pile of large
 * videos does not saturate the connection, and each file becomes its own job
 * on the server as soon as its upload finishes. A file leaves the queue only
 * once the server has it: a failed or cancelled upload stays, ready to retry.
 */
export function useUploads({ onChanged, send, empty, validate, hold }: Options): Uploads {
  const [items, setItems] = useState<QueuedFile[]>([]);
  const [current, setCurrent] = useState<Uploads["current"]>(null);
  const [message, setMessage] = useState<FormMessage | null>(null);
  const abort = useRef<AbortController | null>(null);
  const holdReason = (file: File) => hold?.(file) ?? null;

  const setError = (key: string, error: string | null) =>
    setItems((prev) => prev.map((i) => (i.key === key ? { ...i, error } : i)));

  return {
    items,
    add: (files) => {
      setItems((prev) => {
        const next = [...prev];
        const known = new Set(prev.map((i) => i.key));
        for (const file of files) {
          const key = keyOf(file);
          if (known.has(key)) continue;
          known.add(key);
          next.push({ key, file, error: null });
        }
        return next;
      });
      setMessage(null);
    },
    remove: (key) => setItems((prev) => prev.filter((i) => i.key !== key)),
    clear: () => {
      setItems([]);
      setMessage(null);
    },
    current,
    message,
    setMessage,
    hold: holdReason,
    cancel: () => abort.current?.abort(),
    run: async (keys) => {
      if (abort.current) return;
      setMessage(null);
      const invalid = validate?.();
      if (invalid) return setMessage({ tone: "error", text: invalid });
      const chosen = keys ? items.filter((i) => keys.includes(i.key)) : items;
      if (chosen.length === 0) return setMessage({ tone: "error", text: empty });
      const batch = chosen.filter((i) => !holdReason(i.file));
      const held = chosen.length - batch.length;
      if (batch.length === 0) {
        return setMessage({
          tone: "error",
          text: `Nothing to upload: ${plural(held, "the file is", `all ${held} files are`)} already small enough. Lower the target or choose other files.`,
        });
      }

      const controller = new AbortController();
      abort.current = controller;
      let failed = 0;
      let sent = 0;
      for (let index = 0; index < batch.length && !controller.signal.aborted; index++) {
        const { key, file } = batch[index];
        setCurrent({ key, index, total: batch.length, fraction: 0 });
        setError(key, null);
        try {
          await send(
            file,
            (fraction) => setCurrent((c) => (c && c.key === key ? { ...c, fraction } : c)),
            controller.signal
          );
          sent++;
          setItems((prev) => prev.filter((i) => i.key !== key));
          onChanged();
        } catch (err) {
          if (err instanceof UploadCancelled) break;
          failed++;
          setError(key, err instanceof Error ? err.message : String(err));
        }
      }
      abort.current = null;
      setCurrent(null);

      const notes: string[] = [];
      if (controller.signal.aborted) {
        notes.push(
          `Upload cancelled.${sent > 0 ? ` ${sent} ${plural(sent, "file was", "files were")} sent first.` : ""} The rest are still in the list.`
        );
      }
      if (failed > 0) {
        notes.push(
          `${failed} of ${batch.length} ${plural(batch.length, "upload", "uploads")} failed. ${plural(failed, "It is", "They are")} still in the list: retry or remove ${plural(failed, "it", "them")}.`
        );
      }
      if (held > 0) {
        notes.push(`${held} ${plural(held, "file was", "files were")} already small enough and not uploaded.`);
      }
      if (notes.length > 0) setMessage({ tone: failed > 0 ? "error" : "info", text: notes.join(" ") });
    },
  };
}

/** "Compress", "Compress 3 files", "Uploading 2 of 3 · 40%". */
export function submitLabel(u: Uploads, verb: string): string {
  if (u.current) {
    const pct = Math.round(u.current.fraction * 100);
    const of = u.current.total > 1 ? ` ${u.current.index + 1} of ${u.current.total}` : "";
    return `Uploading${of} · ${pct}%`;
  }
  const ready = u.items.filter((i) => !u.hold(i.file)).length;
  return ready > 1 ? `${verb} ${ready} files` : verb;
}
