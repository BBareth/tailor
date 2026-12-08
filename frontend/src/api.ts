export type JobKind = "download" | "transcode" | "compress";
export type JobStatus = "queued" | "running" | "completed" | "failed";

export interface Job {
  id: string;
  kind: JobKind;
  status: JobStatus;
  progress: number;
  title: string;
  detail: string;
  output_name?: string | null;
  output_size?: number | null;
  error?: string | null;
  created_at: number;
}

export interface Info {
  version: string;
  /** What video encodes run on, e.g. "Intel iHD driver … 23.1.1" or "CPU (x264)". */
  encoder: string;
  hardware: boolean;
  retention_secs: number;
  max_jobs: number;
}

const API = "/api";

async function asError(res: Response): Promise<never> {
  let message = `${res.status} ${res.statusText}`;
  try {
    const text = await res.text();
    if (text) message = text;
  } catch {
    /* ignore */
  }
  throw new Error(message);
}

export interface DownloadParams {
  url: string;
  format: string;
  quality: string;
}

export async function startDownload(params: DownloadParams): Promise<Job> {
  const res = await fetch(`${API}/downloads`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(params),
  });
  if (!res.ok) return asError(res);
  return res.json();
}

export type Progress = (fraction: number) => void;

/** Thrown when an upload is cancelled through its AbortSignal. */
export class UploadCancelled extends Error {
  constructor() {
    super("upload cancelled");
    this.name = "UploadCancelled";
  }
}

/** POST a form with upload progress, which fetch() cannot report. */
function upload(path: string, form: FormData, onProgress?: Progress, signal?: AbortSignal): Promise<Job> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) return reject(new UploadCancelled());
    const xhr = new XMLHttpRequest();
    signal?.addEventListener("abort", () => xhr.abort(), { once: true });
    xhr.onabort = () => reject(new UploadCancelled());
    xhr.open("POST", `${API}${path}`);
    xhr.upload.onprogress = (e) => {
      if (e.lengthComputable && onProgress) onProgress(e.loaded / e.total);
    };
    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300) {
        try {
          resolve(JSON.parse(xhr.responseText));
        } catch {
          reject(new Error("unexpected response from the server"));
        }
      } else {
        reject(new Error(xhr.responseText || `${xhr.status} ${xhr.statusText}`));
      }
    };
    xhr.onerror = () => reject(new Error("upload failed — is the server reachable?"));
    xhr.send(form);
  });
}

export function startTranscode(
  file: File,
  opts: { format: string; combineAudio: boolean; reencode: boolean },
  onProgress?: Progress,
  signal?: AbortSignal
): Promise<Job> {
  const form = new FormData();
  form.append("format", opts.format);
  form.append("combine_audio", String(opts.combineAudio));
  form.append("reencode", String(opts.reencode));
  form.append("file", file);
  return upload("/transcode", form, onProgress, signal);
}

export function startCompress(
  file: File,
  opts: { targetMb: number; combineAudio: boolean },
  onProgress?: Progress,
  signal?: AbortSignal
): Promise<Job> {
  const form = new FormData();
  form.append("target_mb", String(opts.targetMb));
  form.append("combine_audio", String(opts.combineAudio));
  form.append("file", file);
  return upload("/compress", form, onProgress, signal);
}

export async function listJobs(): Promise<Job[]> {
  const res = await fetch(`${API}/jobs`);
  if (!res.ok) return asError(res);
  return res.json();
}

export async function getInfo(): Promise<Info> {
  const res = await fetch(`${API}/info`);
  if (!res.ok) return asError(res);
  return res.json();
}

export async function deleteJob(id: string): Promise<void> {
  const res = await fetch(`${API}/jobs/${id}`, { method: "DELETE" });
  if (!res.ok && res.status !== 404) return asError(res);
}

export function fileUrl(id: string): string {
  return `${API}/jobs/${id}/file`;
}
