import { Bar, BarChart, CartesianGrid, Legend, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { ErrorBanner, Card, Loading, Notice } from "../components/ui";
import { useBenchmark } from "./Compression";

const us = (ns: number) => (ns / 1000).toFixed(1);

export default function Benchmarks() {
  const { c, running, run, err } = useBenchmark();
  if (!c.data) return c.error ? <ErrorBanner error={c.error} /> : <Loading />;
  const r = c.data.userspace_engine.last_benchmark;
  return (
    <div className="page">
      <ErrorBanner error={err} />
      <Card title="Compression benchmark (quick suite)" actions={<button className="btn primary" disabled={running} onClick={run}>{running ? "Running…" : "Run"}</button>}>
        {!r ? (
          <Notice>No results yet. The full suite with environment details is `cargo run --release -p vram-bench` (see BENCHMARKS.md).</Notice>
        ) : (
          <>
            <ResponsiveContainer width="100%" height={240}>
              <BarChart data={r.results.filter((x) => x.data === "mixed").map((x) => ({ codec: x.codec, compress: Math.round(x.compress_mb_s), decompress: Math.round(x.decompress_mb_s) }))}>
                <CartesianGrid stroke="var(--grid)" vertical={false} />
                <XAxis dataKey="codec" stroke="var(--muted)" fontSize={11} />
                <YAxis stroke="var(--muted)" fontSize={11} tickFormatter={(v) => `${v}`} label={{ value: "MB/s (mixed data)", angle: -90, position: "insideLeft", fill: "var(--muted)", fontSize: 11 }} />
                <Tooltip contentStyle={{ background: "var(--panel-2)", border: "1px solid var(--border)" }} />
                <Legend wrapperStyle={{ fontSize: 12 }} />
                <Bar dataKey="compress" fill="var(--c1)" isAnimationActive={false} />
                <Bar dataKey="decompress" fill="var(--c2)" isAnimationActive={false} />
              </BarChart>
            </ResponsiveContainer>
            <div className="table-wrap">
              <table className="table">
                <thead>
                  <tr><th>Data</th><th>Codec</th><th>Ratio (eff.)</th><th>Raw %</th><th>Comp MB/s</th><th>Decomp MB/s</th><th>Comp p50 / p99 µs</th><th>Decomp p50 / p99 µs</th><th>CPU ns/B</th><th>Verified</th></tr>
                </thead>
                <tbody>
                  {r.results.map((x) => (
                    <tr key={x.data + x.codec}>
                      <td>{x.data}</td><td>{x.codec}</td><td>{x.effective_ratio.toFixed(2)}×</td><td>{(x.raw_fallback_fraction * 100).toFixed(0)}</td>
                      <td>{x.compress_mb_s.toFixed(0)}</td><td>{x.decompress_mb_s.toFixed(0)}</td>
                      <td>{us(x.compress_latency_ns.p50)} / {us(x.compress_latency_ns.p99)}</td>
                      <td>{us(x.decompress_latency_ns.p50)} / {us(x.decompress_latency_ns.p99)}</td>
                      <td>{x.compress_cpu_ns_per_byte?.toFixed(2) ?? "Unavailable"}</td>
                      <td className={x.integrity_verified ? "ok" : "bad"}>{x.integrity_verified ? "yes" : "NO"}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </>
        )}
      </Card>
      <Notice tone="warn">
        System-level comparisons (native OS vs native + zram vs V-RAM policies under identical workloads) are not implemented yet. No performance
        improvement is claimed.
      </Notice>
    </div>
  );
}
