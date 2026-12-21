import { useState } from "react";
import { Bar, BarChart, CartesianGrid, Legend, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { api, ApiError } from "../services/api";
import { usePoll } from "../services/usePoll";
import type { BenchReport, CompressionResponse } from "../services/types";
import { bytes, ratio } from "../services/format";
import { Card, ErrorBanner, Loading, Notice, ProvenanceBadge } from "../components/ui";

export function useBenchmark() {
  const c = usePoll(() => api.get<CompressionResponse>("/compression"), 5000);
  const [running, setRunning] = useState(false);
  const [err, setErr] = useState<ApiError | null>(null);
  const run = async () => {
    setRunning(true);
    setErr(null);
    try {
      await api.post<BenchReport>("/compression/benchmark");
      c.refresh();
    } catch (e) {
      setErr(e as ApiError);
    } finally {
      setRunning(false);
    }
  };
  return { c, running: running || !!c.data?.userspace_engine.benchmark_running, run, err };
}

export default function Compression() {
  const { c, running, run, err } = useBenchmark();
  if (!c.data) return c.error ? <ErrorBanner error={c.error} /> : <Loading />;
  const devs = c.data.kernel_compressed_devices;
  const report = c.data.userspace_engine.last_benchmark;
  const byKind = new Map<string, Record<string, number | string>>();
  report?.results.forEach((r) => {
    const row = byKind.get(r.data) ?? { data: r.data };
    row[r.codec] = Number(r.effective_ratio.toFixed(2));
    byKind.set(r.data, row);
  });
  const codecs = [...new Set(report?.results.map((r) => r.codec) ?? [])];
  const colors = ["var(--c1)", "var(--c2)", "var(--c3)", "var(--c4)"];

  return (
    <div className="page">
      <ErrorBanner error={c.error ?? err} />
      <Card title="Kernel compressed memory (zram / zswap)" actions={<ProvenanceBadge m={devs} />}>
        {!devs || devs.kind === "unavailable" ? (
          <div className="unavailable">Unavailable{devs && devs.kind === "unavailable" ? `: ${devs.reason}` : ""}</div>
        ) : devs.value.length === 0 ? (
          <Notice>No zram device or zswap pool is active on this system. See Optimization → zram plan for an opt-in, reviewable setup.</Notice>
        ) : (
          <table className="table">
            <thead><tr><th>Device</th><th>Backend</th><th>Algorithm</th><th>Size</th><th>Stored</th><th>Compressed</th><th>RAM used</th><th>Ratio</th></tr></thead>
            <tbody>
              {devs.value.map((d) => (
                <tr key={d.name}>
                  <td>{d.name}</td><td>{d.backend}</td><td>{d.algorithm ?? "Unavailable"}</td>
                  <td>{d.disksize_bytes === null ? "—" : bytes(d.disksize_bytes)}</td>
                  <td>{bytes(d.orig_data_bytes)}</td><td>{bytes(d.compr_data_bytes)}</td><td>{bytes(d.mem_used_bytes)}</td>
                  <td>{d.mem_used_bytes > 0 ? ratio(d.orig_data_bytes / d.mem_used_bytes) : "Unavailable"}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Card>

      <Card
        title="Userspace compression engine — effective ratio by data type"
        actions={<button className="btn primary" disabled={running} onClick={run}>{running ? "Running…" : report ? "Re-run benchmark" : "Run benchmark"}</button>}
      >
        {report ? (
          <>
            <ResponsiveContainer width="100%" height={260}>
              <BarChart data={[...byKind.values()]}>
                <CartesianGrid stroke="var(--grid)" vertical={false} />
                <XAxis dataKey="data" stroke="var(--muted)" fontSize={11} />
                <YAxis scale="log" domain={[0.5, "auto"]} allowDataOverflow stroke="var(--muted)" fontSize={11} tickFormatter={(v) => `${v}×`} />
                <Tooltip contentStyle={{ background: "var(--panel-2)", border: "1px solid var(--border)" }} />
                <Legend wrapperStyle={{ fontSize: 12 }} />
                {codecs.map((k, i) => <Bar key={k} dataKey={k} fill={colors[i % colors.length]} isAnimationActive={false} />)}
              </BarChart>
            </ResponsiveContainer>
            <p className="muted small">
              Measured on this machine with synthetic, seeded data ({report.config.blocks} × {report.config.block_size} B blocks). Effective ratio
              includes raw fallback for incompressible blocks and per-block overhead, so random data shows &lt; 1×. Log scale.
            </p>
          </>
        ) : (
          <Notice>No benchmark has been run yet. Results appear only after a real run on this machine.</Notice>
        )}
      </Card>
    </div>
  );
}
