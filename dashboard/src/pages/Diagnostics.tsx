import { api } from "../services/api";
import { usePoll } from "../services/usePoll";
import type { EventRow, HealthStatus, SystemResponse } from "../services/types";
import { duration } from "../services/format";
import { Card, ErrorBanner, Loading } from "../components/ui";

export default function Diagnostics() {
  const sys = usePoll(() => api.get<SystemResponse>("/system"), 5000);
  const h = usePoll(() => api.get<HealthStatus>("/health"), 3000);
  const ev = usePoll(() => api.get<{ events: EventRow[] }>("/events?limit=200"), 5000);
  if (!sys.data) return sys.error ? <ErrorBanner error={sys.error} /> : <Loading />;
  const s = sys.data;
  return (
    <div className="page">
      <ErrorBanner error={h.error ?? ev.error} />
      <div className="grid two">
        <Card title="System">
          <dl className="kv">
            <dt>V-RAM</dt><dd>{s.version} (API {s.api_version})</dd>
            <dt>Platform</dt><dd>{s.platform} · kernel {s.host.kernel ?? "Unavailable"}</dd>
            <dt>CPU</dt><dd>{s.host.cpu_model ?? "Unavailable"} · {s.host.logical_cpus} logical</dd>
            <dt>Host</dt><dd>{s.host.hostname ?? "Unavailable"}</dd>
            <dt>Privileges</dt><dd>{s.privileged ? "root" : "unprivileged (monitoring only)"}</dd>
            <dt>Uptime</dt><dd>{duration(s.uptime_s)}</dd>
            <dt>Sampling</dt><dd>{s.sample_interval_ms} ms configured · {s.effective_interval_ms} ms effective</dd>
            <dt>Optimization</dt><dd>{s.optimization_active ? "active" : "inactive"} — {s.optimization_scope}</dd>
          </dl>
        </Card>
        <Card title={`Health: ${h.data?.state ?? "Unavailable"}`}>
          {h.data ? (
            <table className="table">
              <thead><tr><th>Subsystem</th><th>OK</th><th>Consecutive failures</th><th>Total</th><th>Last error</th></tr></thead>
              <tbody>
                {h.data.subsystems.map((x) => (
                  <tr key={x.name}><td>{x.name}</td><td className={x.ok ? "ok" : "bad"}>{x.ok ? "yes" : "no"}</td><td>{x.consecutive_failures}</td><td>{x.total_failures}</td><td className="muted">{x.last_error ?? "—"}</td></tr>
                ))}
              </tbody>
            </table>
          ) : <Loading />}
        </Card>
      </div>
      <Card title="Event log">
        <div className="table-wrap tall">
          <table className="table">
            <thead><tr><th>Time</th><th>Severity</th><th>Kind</th><th>Message</th></tr></thead>
            <tbody>
              {(ev.data?.events ?? []).map((e, i) => (
                <tr key={i}><td>{new Date(e.ts_ms).toLocaleString()}</td><td className={`sev-${e.severity}`}>{e.severity}</td><td>{e.kind}</td><td>{e.message}</td></tr>
              ))}
            </tbody>
          </table>
        </div>
      </Card>
    </div>
  );
}
