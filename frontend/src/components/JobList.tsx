import { Job, deleteJob, fileUrl } from "../api";
import { formatBytes, timeAgo } from "../format";
import Icon from "./Icon";

const STATUS_LABEL: Record<Job["status"], string> = {
  queued: "Waiting",
  running: "Working",
  completed: "Ready",
  failed: "Failed",
};

const KIND_LABEL: Record<Job["kind"], string> = {
  download: "Download",
  transcode: "Convert",
  compress: "Compress",
};

export default function JobList({ jobs, onChanged }: { jobs: Job[]; onChanged: () => void }) {
  if (jobs.length === 0) {
    return (
      <div className="empty">
        <p>Nothing here yet.</p>
        <p className="muted">Downloads, conversions and compressions show up here while they run.</p>
      </div>
    );
  }

  async function remove(id: string) {
    await deleteJob(id);
    onChanged();
  }

  return (
    <ul className="jobs">
      {jobs.map((job) => {
        const active = job.status === "running" || job.status === "queued";
        return (
          <li key={job.id} className={`job ${job.status}`}>
            <span className={`job-icon ${job.kind}`} title={KIND_LABEL[job.kind]}>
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
                <div className="progress" aria-label={`${Math.round(job.progress)}%`}>
                  <span style={{ width: `${Math.max(job.progress, job.status === "running" ? 2 : 0)}%` }} />
                </div>
              )}
              {job.status === "failed" && job.error && <pre className="job-error">{job.error}</pre>}
            </div>
            <div className="job-actions">
              {job.status === "running" && <span className="pct">{Math.round(job.progress)}%</span>}
              {job.status === "completed" && (
                <a className="btn primary small" href={fileUrl(job.id)} download={job.output_name ?? undefined}>
                  Save
                </a>
              )}
              <button className="icon-btn" title={active ? "Cancel" : "Delete"} onClick={() => remove(job.id)}>
                <Icon name="close" size={16} />
              </button>
            </div>
          </li>
        );
      })}
    </ul>
  );
}
