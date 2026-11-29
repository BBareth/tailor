import { useCallback, useEffect, useState } from "react";
import { getInfo, Info, Job, JobKind, listJobs } from "./api";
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

export default function App() {
  const [tab, setTab] = useState<Tab>(tabFromHash);
  const [jobs, setJobs] = useState<Job[]>([]);
  const [info, setInfo] = useState<Info | null>(null);
  const [connected, setConnected] = useState(true);

  const refresh = useCallback(async () => {
    try {
      setJobs(await listJobs());
      setConnected(true);
    } catch {
      setConnected(false);
    }
  }, []);

  // Poll quickly while something is in flight, slowly otherwise.
  const busy = jobs.some((j) => j.status === "running" || j.status === "queued");
  useEffect(() => {
    refresh();
    const id = setInterval(refresh, busy ? 1000 : 4000);
    return () => clearInterval(id);
  }, [refresh, busy]);

  useEffect(() => {
    getInfo().then(setInfo, () => setInfo(null));
  }, []);

  useEffect(() => {
    history.replaceState(null, "", tab === "download" ? window.location.pathname : `#${tab}`);
  }, [tab]);

  useEffect(() => {
    const follow = () => setTab(tabFromHash());
    window.addEventListener("hashchange", follow);
    return () => window.removeEventListener("hashchange", follow);
  }, []);

  return (
    <div className="app">
      <header className="app-header">
        <div className="brand">
          <img src="/favicon.svg" alt="" width="34" height="34" />
          <div>
            <h1>Tailor</h1>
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
          />
        </div>
      </header>

      <nav className="tabs" role="tablist">
        {TABS.map((t) => (
          <button
            key={t.id}
            role="tab"
            aria-selected={tab === t.id}
            className={tab === t.id ? "tab on" : "tab"}
            onClick={() => setTab(t.id)}
          >
            <Icon name={t.icon} size={16} />
            {t.label}
          </button>
        ))}
      </nav>

      <main>
        {tab === "download" ? (
          <DownloadTab onChanged={refresh} />
        ) : tab === "convert" ? (
          <ConvertTab onChanged={refresh} />
        ) : (
          <CompressTab onChanged={refresh} />
        )}

        <section className="jobs-section">
          <h2>
            Jobs {jobs.length > 0 && <span className="count">{jobs.length}</span>}
          </h2>
          <JobList jobs={jobs} onChanged={refresh} />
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
