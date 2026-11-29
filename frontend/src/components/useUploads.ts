import { useState } from "react";
import type { Progress } from "../api";

export interface Uploads {
  files: File[];
  pick: (files: File[]) => void;
  remove: (index: number) => void;
  /** The file being uploaded now and how far along it is. */
  current: { index: number; fraction: number } | null;
  error: string | null;
  setError: (e: string | null) => void;
  run: (send: (file: File, onProgress: Progress) => Promise<unknown>) => Promise<void>;
}

/**
 * Files waiting to be sent. Uploads go one at a time so a pile of large
 * videos does not saturate the connection, and each file becomes its own job
 * on the server as soon as its upload finishes.
 */
export function useUploads(onChanged: () => void): Uploads {
  const [files, setFiles] = useState<File[]>([]);
  const [current, setCurrent] = useState<Uploads["current"]>(null);
  const [error, setError] = useState<string | null>(null);

  return {
    files,
    pick: (picked) => {
      setFiles(picked);
      setError(null);
    },
    remove: (index) => setFiles((prev) => prev.filter((_, i) => i !== index)),
    current,
    error,
    setError,
    run: async (send) => {
      const failures: string[] = [];
      for (let i = 0; i < files.length; i++) {
        setCurrent({ index: i, fraction: 0 });
        try {
          await send(files[i], (fraction) => setCurrent({ index: i, fraction }));
          onChanged();
        } catch (err) {
          failures.push(`${files[i].name}: ${err instanceof Error ? err.message : String(err)}`);
        }
      }
      setCurrent(null);
      setFiles([]);
      setError(failures.length > 0 ? failures.join("\n") : null);
    },
  };
}

/** "Compress", "Compress 3 files", "Uploading 2 of 3 · 40 %". */
export function submitLabel(u: Uploads, verb: string): string {
  if (u.current) {
    const pct = Math.round(u.current.fraction * 100);
    const of = u.files.length > 1 ? ` ${u.current.index + 1} of ${u.files.length}` : "";
    return `Uploading${of} · ${pct}%`;
  }
  return u.files.length > 1 ? `${verb} ${u.files.length} files` : verb;
}
