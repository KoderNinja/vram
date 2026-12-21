import { useEffect, useState } from "react";
import { api, ApiError, clearToken, getToken, setToken } from "../services/api";
import { usePoll } from "../services/usePoll";
import type { PublicConfig } from "../services/types";
import { Card, ErrorBanner, Notice } from "../components/ui";

export default function Settings() {
  const [tok, setTok] = useState(getToken());
  const [saved, setSaved] = useState<string | null>(null);
  const cfg = usePoll(() => api.get<PublicConfig>("/configuration"), 0);
  const [interval, setInterval_] = useState(1000);
  const [retention, setRetention] = useState(24);
  const [onStart, setOnStart] = useState(false);
  const [err, setErr] = useState<ApiError | null>(null);

  useEffect(() => {
    if (cfg.data) {
      setInterval_(cfg.data.sample_interval_ms);
      setRetention(cfg.data.retention_hours);
      setOnStart(cfg.data.optimization_on_start);
    }
  }, [cfg.data]);

  const saveCfg = async () => {
    setErr(null);
    setSaved(null);
    try {
      await api.post("/configuration", { sample_interval_ms: interval, retention_hours: retention, optimization_on_start: onStart });
      setSaved("Configuration saved.");
      cfg.refresh();
    } catch (e) {
      setErr(e as ApiError);
    }
  };

  return (
    <div className="page">
      <Card title="API token">
        <p className="muted small">
          The daemon only answers requests carrying its token. Get it with <code>vramd token</code>, or open the URL printed by <code>vramd token --url</code>.
          The token is kept in this window's session storage only.
        </p>
        <div className="row">
          <input type="password" className="grow" value={tok} placeholder="64 hex characters" onChange={(e) => setTok(e.target.value)} />
          <button className="btn primary" onClick={() => { setToken(tok); cfg.refresh(); setSaved("Token stored for this session."); }}>Save</button>
          <button className="btn" onClick={() => { clearToken(); setTok(""); }}>Clear</button>
        </div>
      </Card>
      <ErrorBanner error={cfg.error ?? err} />
      <Card title="Daemon configuration">
        {cfg.data ? (
          <>
            <div className="form-grid">
              <label>Sample interval (ms, 250–60000)<input type="number" value={interval} onChange={(e) => setInterval_(Number(e.target.value))} /></label>
              <label>History retention (hours, 1–2160)<input type="number" value={retention} onChange={(e) => setRetention(Number(e.target.value))} /></label>
              <label className="check"><input type="checkbox" checked={onStart} onChange={(e) => setOnStart(e.target.checked)} /> Start optimization when the daemon starts</label>
            </div>
            <button className="btn primary" onClick={saveCfg}>Save</button>
            <dl className="kv">
              <dt>Listen</dt><dd>{cfg.data.listen} (change in vramd.toml; restart required)</dd>
              <dt>Data directory</dt><dd>{cfg.data.data_dir}</dd>
              <dt>Dashboard directory</dt><dd>{cfg.data.dashboard_dir ?? "not set"}</dd>
            </dl>
          </>
        ) : (
          <Notice>Configuration unavailable until the token is accepted.</Notice>
        )}
        {saved && <p className="ok small">{saved}</p>}
      </Card>
    </div>
  );
}
