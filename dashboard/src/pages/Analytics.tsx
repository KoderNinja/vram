import { useState } from "react";
import { api } from "../services/api";
import { usePoll } from "../services/usePoll";
import type { SampleRow } from "../services/types";
import { bytes, rate } from "../services/format";
import { Card, ErrorBanner } from "../components/ui";
import { TimeChart } from "../charts/TimeChart";

const RANGES = [
  { label: "15 min", s: 900 },
  { label: "1 h", s: 3600 },
  { label: "6 h", s: 21600 },
  { label: "24 h", s: 86400 },
];

export default function Analytics() {
  const [range, setRange] = useState(900);
  const h = usePoll(() => api.get<{ samples: SampleRow[] }>(`/history?seconds=${range}&points=400`), 5000, [range]);
  const rows = h.data?.samples ?? [];
  const d = rows.map((r) => ({
    ts: r.ts_ms,
    used: r.mem_used,
    available: r.mem_available,
    swap_used: r.swap_used,
    comp_orig: r.compressed_orig,
    comp_cost: r.compressed_mem_used,
    psi_some: r.psi_some_avg10,
    psi_full: r.psi_full_avg10,
    swap_in: r.swap_in_bps,
    swap_out: r.swap_out_bps,
    majflt: r.major_faults_ps,
    cpu: r.vram_cpu_fraction === null ? null : r.vram_cpu_fraction * 100,
  }));
  return (
    <div className="page">
      <ErrorBanner error={h.error} />
      <div className="toolbar">
        {RANGES.map((r) => (
          <button key={r.s} className={range === r.s ? "btn active" : "btn"} onClick={() => setRange(r.s)}>{r.label}</button>
        ))}
        <span className="muted small">{rows.length} samples from the daemon's SQLite history</span>
      </div>
      <div className="grid two">
        <Card title="Memory utilization (measured)">
          <TimeChart data={d} yFmt={bytes} series={[{ key: "used", name: "RAM used", color: "var(--c1)" }, { key: "available", name: "Available", color: "var(--c2)" }]} />
        </Card>
        <Card title="Memory pressure (PSI avg10, %; Linux only)">
          <TimeChart data={d} yFmt={(v) => v.toFixed(1) + "%"} series={[{ key: "psi_some", name: "some", color: "var(--c3)" }, { key: "psi_full", name: "full", color: "var(--c4)" }]} />
        </Card>
        <Card title="Swap activity (derived from /proc/vmstat)">
          <TimeChart data={d} yFmt={rate} series={[{ key: "swap_in", name: "swap-in", color: "var(--c1)" }, { key: "swap_out", name: "swap-out", color: "var(--c4)" }]} />
        </Card>
        <Card title="Compressed & storage-backed memory">
          <TimeChart data={d} yFmt={bytes} series={[{ key: "comp_orig", name: "compressed (stored)", color: "var(--c2)" }, { key: "comp_cost", name: "compressed (RAM cost)", color: "var(--c3)" }, { key: "swap_used", name: "swap used", color: "var(--c4)" }]} />
        </Card>
        <Card title="V-RAM CPU overhead (% of one core)">
          <TimeChart data={d} yFmt={(v) => v.toFixed(2) + "%"} series={[{ key: "cpu", name: "vramd", color: "var(--c5)" }]} />
        </Card>
        <Card title="Major page faults / s">
          <TimeChart data={d} yFmt={(v) => v.toFixed(0)} series={[{ key: "majflt", name: "major faults", color: "var(--c3)" }]} />
        </Card>
      </div>
      <p className="muted small">Storage throughput per device is not sampled yet; swap-in/out rates cover all swap devices including zram.</p>
    </div>
  );
}
