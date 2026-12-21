import { api } from "../services/api";
import { usePoll } from "../services/usePoll";
import type { PredictionResponse, SampleRow } from "../services/types";
import { duration, pct } from "../services/format";
import { Card, ErrorBanner, Loading, Notice, PlainStat } from "../components/ui";
import { TimeChart } from "../charts/TimeChart";

export default function Prediction() {
  const p = usePoll(() => api.get<PredictionResponse>("/prediction"), 3000);
  const h = usePoll(() => api.get<{ samples: SampleRow[] }>("/history?seconds=1800&points=300"), 5000);
  if (!p.data) return p.error ? <ErrorBanner error={p.error} /> : <Loading />;
  const f = p.data.forecast;
  const horizonMs = (f?.horizon_s ?? 0) * 1000;
  // Plot the forecast at its *target* time next to the measured value.
  const map = new Map<number, Record<string, number | null>>();
  for (const r of h.data?.samples ?? []) {
    const used = r.mem_total && r.mem_available !== null ? 1 - r.mem_available / r.mem_total : null;
    map.set(r.ts_ms, { ...(map.get(r.ts_ms) ?? { ts: r.ts_ms, forecast: null }), ts: r.ts_ms, actual: used });
    if (r.forecast_used_fraction !== null) {
      const t = r.ts_ms + horizonMs;
      map.set(t, { ...(map.get(t) ?? { ts: t, actual: null }), ts: t, forecast: r.forecast_used_fraction });
    }
  }
  const data = [...map.values()].sort((a, b) => (a.ts as number) - (b.ts as number));
  const acc = f?.accuracy;
  const rel = acc && acc.scored > 0 && acc.mae_naive > 0 ? acc.mae_model / acc.mae_naive : null;

  return (
    <div className="page">
      <ErrorBanner error={p.error ?? h.error} />
      <Notice>Predictions are <b>estimates</b> and advisory only. They never trigger actions; the policy engine may only show them as informational notes.</Notice>
      <div className="grid stats">
        <PlainStat label={`Forecast used fraction (+${f ? duration(f.horizon_s) : "?"})`} value={pct(f?.predicted)} kind={f ? "estimated" : "unavailable"} />
        <PlainStat label="Trend" value={f ? `${(f.trend_per_min * 100).toFixed(3)} pp/min` : "Unavailable"} kind={f ? "estimated" : "unavailable"} />
        <PlainStat label="EMA (fast / slow)" value={f ? `${pct(f.ema_fast)} / ${pct(f.ema_slow)}` : "Unavailable"} kind={f ? "derived" : "unavailable"} />
        <PlainStat label="Forecasts scored" value={acc ? String(acc.scored) : "Unavailable"} kind={acc ? "measured" : "unavailable"} />
        <PlainStat label="Mean abs. error: model vs naive" value={acc && acc.scored > 0 ? `${pct(acc.mae_model, 2)} vs ${pct(acc.mae_naive, 2)}` : "Unavailable"} kind={acc && acc.scored > 0 ? "measured" : "unavailable"} hint={rel === null ? "needs forecasts whose horizon has passed" : rel < 1 ? "model beats last-value baseline" : "model does NOT beat the baseline"} />
      </div>
      <Card title="Forecast vs measured (used fraction)">
        <TimeChart data={data} yFmt={(v) => pct(v)} series={[{ key: "actual", name: "measured", color: "var(--c1)" }, { key: "forecast", name: "forecast (at target time)", color: "var(--c3)", dashed: true }]} />
      </Card>
      <p className="muted small">Method: {p.data.method}. Signal: {p.data.signal}.</p>
    </div>
  );
}
