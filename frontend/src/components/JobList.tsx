import { useEffect, useRef, useState } from "react";
import { Job, deleteJob, fileUrl } from "../api";
import { formatBytes, timeAgo } from "../format";
import Icon from "./Icon";

const STATUS_LABEL: Record<Job["status"], string> = {
  queued: "Waiting",
  running: "Working",
  completed: "Ready",
  failed: "Failed",
};

export const KIND_LABEL: Record<Job["kind"], string> = {
  download: "Download",
  transcode: "Convert",
  compress: "Compress",
};

interface Props {
  /** null until the first answer from the server. */
  jobs: Job[] | null;
  connected: boolean;
  onChanged: () => void;
}

export default function JobList({ jobs, connected, onChanged }: Props) {
  if (jobs === null || jobs.length === 0) {
    if (!connected) {
      return (
        <div className="empty">
          <p>Can't reach the server.</p>
          <p className="muted">Jobs show up here again as soon as it answers.</p>
        </div>
      );
    }
    if (jobs === null) return null;
    return (
      <div className="empty">
        <p>Nothing here yet.</p>
        <p className="muted">Downloads, conversions and compressions show up here while they run.</p>
      </div>
    );
  }

  return (
    <ul className="jobs">
      {jobs.map((job) => (
        <JobRow key={job.id} job={job} onChanged={onChanged} />
      ))}
    </ul>
  );
}

function JobRow({ job, onChanged }: { job: Job; onChanged: () => void }) {
  const [confirming, setConfirming] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const confirmRef = useRef<HTMLButtonElement>(null);
  const removeRef = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef(false);

  const active = job.status === "running" || job.status === "queued";
  const verb = active ? "Stop" : job.status === "completed" ? "Delete" : "Dismiss";

  useEffect(() => {
    if (confirming) {
      confirmRef.current?.focus();
    } else if (returnFocus.current) {
      returnFocus.current = false;
      removeRef.current?.focus();
    }
  }, [confirming]);

  function keep() {
    returnFocus.current = true;
    setConfirming(false);
  }

  async function remove() {
    setPending(true);
    setError(null);
    try {
      await deleteJob(job.id);
      // The row is about to go; leave focus somewhere sensible.
      document.getElementById("jobs-heading")?.focus();
      onChanged();
    } catch (err) {
      setError(`Could not ${verb.toLowerCase()} it: ${err instanceof Error ? err.message : String(err)}`);
      setPending(false);
      if (confirming) keep();
    }
  }

  return (
    <li className={`job ${job.status}`}>
      <span className={`job-icon ${job.kind}`} role="img" aria-label={KIND_LABEL[job.kind]} title={KIND_LABEL[job.kind]}>
        <Icon name={job.kind} />
      </span>
      <div className="job-main">
        <div className="job-title" title={job.title}>
          {job.title}
        </div>
        <div className="job-meta">
          <span className={`status ${job.status}`}>{STATUS_LABEL[job.status]}</span>
          {job.detail && <span>{job.detail}</span>}
          {job.output_size ? <span>{formatBytes(job.output_size)}</span> : null}
          <span className="muted">{timeAgo(job.created_at)}</span>
        </div>
        {active && (
          <div
            className="progress"
            role="progressbar"
            aria-label={`Progress of ${job.title}`}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={job.status === "running" ? Math.round(job.progress) : undefined}
            aria-valuetext={job.status === "queued" ? "Waiting" : undefined}
          >
            <span style={{ width: `${Math.max(job.progress, job.status === "running" ? 2 : 0)}%` }} />
          </div>
        )}
        {job.status === "failed" && job.error && <pre className="job-error">{job.error}</pre>}
        {confirming && (
          <div
            className="job-confirm"
            role="group"
            aria-label={`${verb} ${job.title}?`}
            onKeyDown={(e) => e.key === "Escape" && keep()}
          >
            <span>{active ? "Stop this job?" : "Delete the finished file?"}</span>
            <button ref={confirmRef} type="button" className="btn small danger" disabled={pending} onClick={remove}>
              {pending ? `${verb === "Stop" ? "Stopping" : "Deleting"}…` : verb}
            </button>
            <button type="button" className="btn small" disabled={pending} onClick={keep}>
              Keep
            </button>
          </div>
        )}
        {error && (
          <p className="job-action-error" role="alert">
            {error}
          </p>
        )}
      </div>
      <div className="job-actions">
        {job.status === "running" && <span className="pct">{Math.round(job.progress)}%</span>}
        {job.status === "completed" && (
          <a
            className="btn primary small"
            href={fileUrl(job.id)}
            download={job.output_name ?? undefined}
            aria-label={`Save ${job.output_name ?? job.title}`}
          >
            Save
          </a>
        )}
        {!confirming && (
          <button
            ref={removeRef}
            type="button"
            className="icon-btn remove"
            title={verb}
            aria-label={`${verb} ${job.title}`}
            disabled={pending}
            // A failed job has nothing left to lose; anything else asks first.
            onClick={() => (job.status === "failed" ? remove() : setConfirming(true))}
          >
            <Icon name="close" size={16} />
          </button>
        )}
      </div>
    </li>
  );
}
