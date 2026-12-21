import { api } from "../services/api";
import { usePoll } from "../services/usePoll";
import type { MemoryResponse, PolicyResponse, PressureView, TierReport } from "../services/types";
import { bytes, metricValue, pct, ratio, UNAVAILABLE } from "../services/format";
import { Card, ErrorBanner, LevelPill, Loading, PlainStat, Stat } from "../components/ui";

export default function Overview() {
  const mem = usePoll(() => api.get<MemoryResponse>("/memory"), 2000);
  const pr = usePoll(() => api.get<PressureView>("/pressure"), 2000);
  const tiers = usePoll(() => api.get<TierReport>("/tiers"), 2000);
  const pol = usePoll(() => api.get<PolicyResponse>("/policy"), 5000);
  const err = mem.error ?? pr.error ?? tiers.error ?? pol.error;
  if (!mem.data) return <>{err ? <ErrorBanner error={err} /> : <Loading />}</>;

  const m = mem.data.memory;
  const t1 = tiers.data?.tiers.find((t) => t.tier === 1);
  const total = metricValue(m.total_physical);
  const used = metricValue(m.used);
  const compCost = metricValue(t1?.ram_cost_bytes);
  const swapUsed = metricValue(m.swap_used);
  const some = metricValue(pr.data?.stats.some);
  const full = metricValue(pr.data?.stats.full);
  const osLevel = metricValue(pr.data?.stats.os_level ?? null);

  // Distribution bar: RAM used vs free, plus compressed RAM cost and storage-backed use.
  const segs = total
    ? [
        { label: "RAM in use", v: used ?? 0, cls: "seg-ram" },
        { label: "RAM available", v: Math.max(0, total - (used ?? 0)), cls: "seg-free" },
      ]
    : [];

  return (
    <div className="page">
      <ErrorBanner error={err} />
      <div className="grid stats">
        <Stat label="Physical RAM" m={m.total_physical} fmt={bytes} hint="Installed DRAM visible to the OS" />
        <Stat label="RAM in use" m={m.used} fmt={bytes} hint={total && used !== null ? pct(used / total) + " of physical" : undefined} />
        <Stat label="Available RAM" m={m.available} fmt={bytes} hint="Kernel estimate of reclaimable + free (MemAvailable)" />
        <Stat label="Compressed memory (stored)" m={t1?.stored_bytes} fmt={bytes} hint={t1?.present ? `costs ${bytes(compCost)} of RAM` : "No zram or zswap active"} />
        <Stat label="Storage-backed (swap used)" m={m.swap_used} fmt={bytes} hint="Disk swap is far slower than RAM" />
        <div className="stat">
          <div className="stat-head"><span className="stat-label">Memory pressure</span><span className="badge badge-measured">{some ? "PSI" : osLevel ? "OS level" : "derived"}</span></div>
          <div className="stat-value"><LevelPill level={pr.data?.level} /></div>
          <div className="stat-hint">
            {some
              ? `some ${some.avg10.toFixed(2)}% · full ${full ? full.avg10.toFixed(2) + "%" : UNAVAILABLE} (10 s)`
              : osLevel
                ? `OS reports: ${osLevel === "none" ? "normal" : osLevel === "high" ? "warning" : osLevel}`
                : "PSI unavailable; based on available memory"}
          </div>
        </div>
        <PlainStat label="V-RAM CPU usage" value={pct(mem.data.vram_cpu_fraction, 2)} kind={mem.data.vram_cpu_fraction === null ? "unavailable" : "measured"} hint="Share of one core used by vramd" />
        <Stat label="Compression ratio" m={t1?.compression_ratio} fmt={ratio} hint="orig / RAM used, incl. allocator overhead" />
        <PlainStat label="Optimization mode" value={pol.data ? `${pol.data.policy.mode}${pol.data.optimization_active ? " · active" : " · monitoring only"}` : UNAVAILABLE} kind={pol.data ? "configured" : "unavailable"} />
      </div>

      <Card title="Memory distribution">
        {total ? (
          <>
            <div className="dist-bar">
              {segs.map((s) => (
                <div key={s.label} className={`seg ${s.cls}`} style={{ width: `${(s.v / total) * 100}%` }} title={`${s.label}: ${bytes(s.v)}`} />
              ))}
            </div>
            <div className="legend">
              {segs.map((s) => (
                <span key={s.label}><i className={s.cls} /> {s.label}: {bytes(s.v)}</span>
              ))}
              <span><i className="seg-comp" /> Compressed RAM cost: {compCost === null ? UNAVAILABLE : bytes(compCost)}</span>
              <span><i className="seg-swap" /> Swap used (not RAM): {swapUsed === null ? UNAVAILABLE : bytes(swapUsed)}</span>
            </div>
            <p className="muted small">
              Total virtual capacity (RAM + swap): {bytes(metricValue(tiers.data?.total_virtual_capacity_bytes ?? null))}. Swap and compressed memory extend
              capacity but are slower than physical RAM and are never counted as RAM.
            </p>
          </>
        ) : (
          <div className="unavailable">Unavailable</div>
        )}
      </Card>
    </div>
  );
}
