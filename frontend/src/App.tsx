import { useCallback, useEffect, useRef, useState } from "react";
import { getInfo, Info, Job, JobKind, JobStatus, listJobs } from "./api";
import CompressTab from "./components/CompressTab";
import ConvertTab from "./components/ConvertTab";
import DownloadTab from "./components/DownloadTab";
import Icon from "./components/Icon";
import JobList from "./components/JobList";
import { formatSpan } from "./format";

type Tab = "download" | "convert" | "compress";

const TABS: { id: Tab; label: string; icon: JobKind }[] = [
  { id: "download", label: "Download", icon: "download" },
  { id: "convert", label: "Convert", icon: "transcode" },
  { id: "compress", label: "Compress", icon: "compress" },
];

/** The tab named in the URL (#convert), so a tab can be bookmarked. */
function tabFromHash(): Tab {
  const name = window.location.hash.slice(1);
  return TABS.find((t) => t.id === name)?.id ?? "download";
}

/** What a screen reader should hear about jobs that changed since the last poll. */
function jobChanges(before: Map<string, JobStatus>, jobs: Job[]): string[] {
  return jobs.flatMap((j) => {
    const was = before.get(j.id);
    if (was === j.status) return [];
    if (j.status === "completed") return [`${j.title} is ready.`];
    if (j.status === "failed") return [`${j.title} failed.`];
    if (was === undefined) return [`${j.title} added to jobs.`];
    return [];
  });
}

export default function App() {
  const [tab, setTab] = useState<Tab>(tabFromHash);
  const [jobs, setJobs] = useState<Job[] | null>(null);
  const [info, setInfo] = useState<Info | null>(null);
  const [connected, setConnected] = useState(true);
  const [announcement, setAnnouncement] = useState("");
  const tabRefs = useRef<Partial<Record<Tab, HTMLButtonElement | null>>>({});
  const seen = useRef<Map<string, JobStatus> | null>(null);
  const wasConnected = useRef(true);

  const refresh = useCallback(async () => {
    try {
      setJobs(await listJobs());
      setConnected(true);
    } catch {
      setConnected(false);
    }
  }, []);

  // Poll quickly while something is in flight, slowly otherwise, and keep
  // trying every few seconds while the server is unreachable.
  const busy = jobs?.some((j) => j.status === "running" || j.status === "queued") ?? false;
  useEffect(() => {
    refresh();
    const id = setInterval(refresh, busy ? 1000 : connected ? 4000 : 3000);
    return () => clearInterval(id);
  }, [refresh, busy, connected]);

  // On load and whenever the server comes back, which may be a new version or
  // may have found a GPU since.
  useEffect(() => {
    if (connected) getInfo().then(setInfo, () => {});
  }, [connected]);

  useEffect(() => {
    const messages: string[] = [];
    if (connected !== wasConnected.current) {
      wasConnected.current = connected;
      messages.push(connected ? "Connected to the server again." : "Can't reach the server. Retrying.");
    }
    if (jobs) {
      if (seen.current) messages.push(...jobChanges(seen.current, jobs));
      seen.current = new Map(jobs.map((j) => [j.id, j.status]));
    }
    if (messages.length > 0) setAnnouncement(messages.join(" "));
  }, [jobs, connected]);

  useEffect(() => {
    history.replaceState(null, "", tab === "download" ? window.location.pathname : `#${tab}`);
  }, [tab]);

  useEffect(() => {
    const follow = () => setTab(tabFromHash());
    window.addEventListener("hashchange", follow);
    return () => window.removeEventListener("hashchange", follow);
  }, []);

  /** Arrow keys, Home and End move between tabs (the WAI-ARIA tabs pattern). */
  function onTabKey(e: React.KeyboardEvent, index: number) {
    const last = TABS.length - 1;
    const next =
      e.key === "ArrowRight" ? (index === last ? 0 : index + 1)
      : e.key === "ArrowLeft" ? (index === 0 ? last : index - 1)
      : e.key === "Home" ? 0
      : e.key === "End" ? last
      : null;
    if (next === null) return;
    e.preventDefault();
    setTab(TABS[next].id);
    tabRefs.current[TABS[next].id]?.focus();
  }

  return (
    <div className="app">
      <header className="app-header">
        <div className="brand">
          <img src="/favicon.svg" alt="" width="34" height="34" />
          <div>
            <h1>tailor</h1>
            <p>Download, convert and shrink media to fit.</p>
          </div>
        </div>
        <div className="header-status">
          {info && (
            <span className={info.hardware ? "pill gpu" : "pill"} title={info.encoder}>
              {info.hardware ? "GPU encoding" : "CPU encoding"}
            </span>
          )}
          <span
            className={`dot ${connected ? "online" : "offline"}`}
            title={connected ? "Connected" : "Server unreachable"}
            aria-hidden="true"
          />
        </div>
      </header>

      <div className="sr-only" role="status" aria-live="polite" aria-atomic="true">
        {announcement}
      </div>

      {!connected && (
        <div className="offline-banner">
          <span className="dot offline" aria-hidden="true" />
          <p>
            <strong>Can't reach the server.</strong> Retrying every few seconds; uploads and new jobs will fail until it
            answers.
          </p>
          <button type="button" className="btn small" onClick={refresh}>
            Retry now
          </button>
        </div>
      )}

      <nav className="tabs" role="tablist" aria-label="Task">
        {TABS.map((t, i) => (
          <button
            key={t.id}
            ref={(el) => {
              tabRefs.current[t.id] = el;
            }}
            type="button"
            role="tab"
            id={`tab-${t.id}`}
            aria-controls={`panel-${t.id}`}
            aria-selected={tab === t.id}
            tabIndex={tab === t.id ? 0 : -1}
            className={tab === t.id ? "tab on" : "tab"}
            onClick={() => setTab(t.id)}
            onKeyDown={(e) => onTabKey(e, i)}
          >
            <Icon name={t.icon} size={16} />
            {t.label}
          </button>
        ))}
      </nav>

      <main>
        {/* Every form stays mounted, so switching tabs keeps what was chosen
            and an upload in progress keeps going where it can be seen. */}
        {TABS.map((t) => (
          <div key={t.id} role="tabpanel" id={`panel-${t.id}`} aria-labelledby={`tab-${t.id}`} hidden={tab !== t.id}>
            {t.id === "download" ? (
              <DownloadTab onChanged={refresh} />
            ) : t.id === "convert" ? (
              <ConvertTab onChanged={refresh} />
            ) : (
              <CompressTab onChanged={refresh} />
            )}
          </div>
        ))}

        <section className="jobs-section" aria-labelledby="jobs-heading">
          <h2 id="jobs-heading" tabIndex={-1}>
            Jobs {jobs && jobs.length > 0 && <span className="count">{jobs.length}</span>}
          </h2>
          <JobList jobs={jobs} connected={connected} onChanged={refresh} />
        </section>
      </main>

      <footer className="app-footer">
        Files are deleted {info ? formatSpan(info.retention_secs) : "a day"} after they are made, so save what you
        need.
        {info && (
          <>
            {" · "}
            <a href="https://github.com/BBareth/tailor" target="_blank" rel="noreferrer">
              tailor {info.version}
            </a>
          </>
        )}
      </footer>
    </div>
  );
}
