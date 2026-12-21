import { api } from "../services/api";
import { usePoll } from "../services/usePoll";
import type { TierReport } from "../services/types";
import { bytes, rate, ratio } from "../services/format";
import { Card, ErrorBanner, Loading, Stat } from "../components/ui";

export default function Tiers() {
  const t = usePoll(() => api.get<TierReport>("/tiers"), 3000);
  if (!t.data) return t.error ? <ErrorBanner error={t.error} /> : <Loading />;
  return (
    <div className="page">
      <ErrorBanner error={t.error} />
      <div className="grid two">
        {t.data.tiers.map((x) => (
          <Card key={x.id} title={`Tier ${x.tier} · ${x.name}`} actions={<span className={`pill ${x.present ? "level-none" : "muted-pill"}`}>{x.present ? "present" : "not present"}</span>}>
            <div className="grid stats compact">
              <Stat label="Capacity" m={x.capacity_bytes} fmt={bytes} />
              <Stat label="Stored" m={x.stored_bytes} fmt={bytes} />
              <Stat label="RAM cost" m={x.ram_cost_bytes} fmt={bytes} />
              <Stat label="Compression" m={x.compression_ratio} fmt={ratio} />
              <Stat label="Read" m={x.read_bytes_per_s} fmt={rate} />
              <Stat label="Write" m={x.write_bytes_per_s} fmt={rate} />
            </div>
            <dl className="kv">
              <dt>Typical latency</dt><dd>{x.characteristics.latency_class} <span className="muted">(reference, not measured)</span></dd>
              <dt>CPU cost</dt><dd>{x.characteristics.cpu_cost}</dd>
              <dt>Volatile</dt><dd>{x.characteristics.volatile ? "yes" : "no"}</dd>
              <dt>Notes</dt><dd>{x.characteristics.notes}</dd>
            </dl>
          </Card>
        ))}
      </div>
    </div>
  );
}
