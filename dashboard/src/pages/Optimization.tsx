import { useEffect, useState } from "react";
import { api, ApiError } from "../services/api";
import { usePoll } from "../services/usePoll";
import type { Budgets, CapabilityReport, PolicyMode, PolicyResponse } from "../services/types";
import { Card, ErrorBanner, LevelPill, Loading, Notice } from "../components/ui";

const MODES: { id: PolicyMode; desc: string }[] = [
  { id: "performance", desc: "Prioritize responsiveness. Compressed RAM suggested only at critical pressure." },
  { id: "balanced", desc: "Adapt to observed pressure. Compressed RAM suggested at sustained high pressure." },
  { id: "capacity", desc: "Accommodate larger workloads. Expect higher latency from compressed and swapped memory." },
  { id: "custom", desc: "Your own budgets and thresholds, within V-RAM's hard safety limits." },
];

interface PlanResp { executed: boolean; note: string; plan: { device_size_bytes: number; algorithm: string; apply: string[]; verify: string[]; rollback: string[]; warnings: string[] } }

export default function Optimization() {
  const p = usePoll(() => api.get<PolicyResponse>("/policy"), 3000);
  const caps = usePoll(() => api.get<CapabilityReport>("/platform-capabilities"), 30000);
  const [mode, setMode] = useState<PolicyMode>("balanced");
  const [b, setB] = useState<Budgets | null>(null);
  const [msg, setMsg] = useState<string | null>(null);
  const [err, setErr] = useState<ApiError | null>(null);
  const [plan, setPlan] = useState<PlanResp | null>(null);
  const [planErr, setPlanErr] = useState<string | null>(null);

  useEffect(() => {
    if (p.data && !b) {
      setMode(p.data.policy.mode);
      setB(p.data.policy.budgets);
    }
  }, [p.data, b]);

  if (!p.data || !b) return p.error ? <ErrorBanner error={p.error} /> : <Loading />;
  const d = p.data.decision;

  const save = async () => {
    setErr(null);
    setMsg(null);
    try {
      await api.post("/policy", { mode, budgets: b });
      setMsg("Policy saved and persisted to vramd.toml.");
      p.refresh();
    } catch (e) {
      setErr(e as ApiError);
    }
  };
  const toggle = async () => {
    setErr(null);
    try {
      await api.post(p.data!.optimization_active ? "/optimization/stop" : "/optimization/start");
      p.refresh();
    } catch (e) {
      setErr(e as ApiError);
    }
  };
  const loadPlan = async () => {
    setPlanErr(null);
    try {
      setPlan(await api.get<PlanResp>(`/zram-plan?fraction=${b.max_compressed_fraction}&algorithm=${b.preferred_algorithm === "lz4" ? "lz4" : "zstd"}`));
    } catch (e) {
      setPlan(null);
      setPlanErr((e as ApiError).message);
    }
  };
  const num = (k: keyof Budgets, step: number, scale = 1) => (
    <input type="number" step={step} value={Number(b[k]) * scale} disabled={mode !== "custom"}
      onChange={(e) => setB({ ...b, [k]: Number(e.target.value) / scale })} />
  );
  const configurable = caps.data?.capabilities.find((c) => c.id === "compressed.configure");

  return (
    <div className="page">
      <ErrorBanner error={p.error ?? err} />
      <Card title="Optimization" actions={<button className={`btn ${p.data.optimization_active ? "danger" : "primary"}`} onClick={toggle}>{p.data.optimization_active ? "Stop" : "Start"}</button>}>
        <p>
          Status: <b>{p.data.optimization_active ? "active" : "monitoring only"}</b> · pressure <LevelPill level={d?.level} />
          {d?.thrashing && <span className="pill level-critical">thrashing</span>}
        </p>
        <Notice tone="warn">
          V-RAM optimization is <b>advisory</b> in this release: it evaluates policy and produces recommendations, and throttles its own sampling to
          stay within its CPU budget. It does not change swap, zram or kernel settings. {configurable ? `(${configurable.detail})` : ""}
        </Notice>
        <h3>Recommendations</h3>
        {!p.data.optimization_active ? (
          <p className="muted">Start optimization to evaluate recommendations.</p>
        ) : d && d.recommendations.length > 0 ? (
          <ul className="recs">
            {d.recommendations.map((r) => (
              <li key={r.id} className={`rec rec-${r.severity}`}>
                <b>{r.severity}</b> {r.message} {r.from_forecast && <span className="badge badge-estimated">Estimate</span>}
              </li>
            ))}
          </ul>
        ) : (
          <p className="muted">No recommendations at current pressure.</p>
        )}
      </Card>

      <Card title="Policy">
        <div className="modes">
          {MODES.map((m) => (
            <label key={m.id} className={`mode ${mode === m.id ? "selected" : ""}`}>
              <input type="radio" name="mode" checked={mode === m.id} onChange={() => setMode(m.id)} />
              <b>{m.id}</b>
              <span className="muted small">{m.desc}</span>
            </label>
          ))}
        </div>
        <div className="form-grid">
          <label>Max compressed RAM (% of physical){num("max_compressed_fraction", 1, 100)}</label>
          <label>V-RAM CPU budget (% of one core){num("max_cpu_fraction", 0.5, 100)}</label>
          <label>High-pressure PSI threshold (%){num("high_pressure_psi", 1)}</label>
          <label>Thrash swap-in threshold (MiB/s){num("thrash_swapin_bytes_per_s", 1, 1 / 1048576)}</label>
          <label>Min dwell between level changes (s){num("min_dwell_s", 1)}</label>
          <label>Preferred algorithm
            <select value={b.preferred_algorithm} disabled={mode !== "custom"} onChange={(e) => setB({ ...b, preferred_algorithm: e.target.value as Budgets["preferred_algorithm"] })}>
              <option value="adaptive">adaptive</option><option value="lz4">lz4</option><option value="zstd">zstd</option>
            </select>
          </label>
        </div>
        <p className="muted small">Budgets are configured limits. Hard safety limits: compressed ≤ 150% of RAM, CPU ≤ 50%, dwell 5–3600 s. The daemon validates every value.</p>
        <button className="btn primary" onClick={save}>Save policy</button> {msg && <span className="ok small">{msg}</span>}
      </Card>

      <Card title="zram setup plan (opt-in, never executed by V-RAM)" actions={<button className="btn" onClick={loadPlan}>Generate plan</button>}>
        {planErr && <Notice tone="warn">{planErr}</Notice>}
        {plan && (
          <>
            {plan.plan.warnings.map((w) => <Notice key={w} tone="warn">{w}</Notice>)}
            <h3>Apply (as root)</h3><pre>{plan.plan.apply.join("\n")}</pre>
            <h3>Verify</h3><pre>{plan.plan.verify.join("\n")}</pre>
            <h3>Rollback</h3><pre>{plan.plan.rollback.join("\n")}</pre>
          </>
        )}
        {!plan && !planErr && <p className="muted">Generates commands sized from your budget. Existing zram configuration is never overwritten.</p>}
      </Card>
    </div>
  );
}
