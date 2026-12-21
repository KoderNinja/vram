import type { ReactNode } from "react";
import type { Metric } from "../services/types";
import { provenance, UNAVAILABLE } from "../services/format";
import { ApiError } from "../services/api";

const KIND_LABEL: Record<Metric<unknown>["kind"], string> = {
  measured: "Measured",
  derived: "Derived",
  estimated: "Estimate",
  configured: "Configured",
  unavailable: "Unavailable",
};

export function ProvenanceBadge({ m }: { m: Metric<unknown> | null | undefined }) {
  const kind = m?.kind ?? "unavailable";
  return (
    <span className={`badge badge-${kind}`} title={provenance(m)}>
      {KIND_LABEL[kind]}
    </span>
  );
}

/** Renders a Metric with its provenance. Unavailable metrics never show a number. */
export function MetricText<T>({ m, fmt }: { m: Metric<T> | null | undefined; fmt: (v: T) => string }) {
  if (!m || m.kind === "unavailable") {
    return <span className="unavailable" title={provenance(m)}>{UNAVAILABLE}</span>;
  }
  return <span title={provenance(m)}>{fmt(m.value)}</span>;
}

export function Stat<T>({ label, m, fmt, hint }: { label: string; m: Metric<T> | null | undefined; fmt: (v: T) => string; hint?: string }) {
  return (
    <div className="stat">
      <div className="stat-head">
        <span className="stat-label">{label}</span>
        <ProvenanceBadge m={m as Metric<unknown>} />
      </div>
      <div className="stat-value"><MetricText m={m} fmt={fmt} /></div>
      {hint && <div className="stat-hint">{hint}</div>}
    </div>
  );
}

/** For plain values that the API reports as nullable numbers. */
export function PlainStat({ label, value, kind, hint }: { label: string; value: string; kind: "measured" | "derived" | "estimated" | "configured" | "unavailable"; hint?: string }) {
  return (
    <div className="stat">
      <div className="stat-head">
        <span className="stat-label">{label}</span>
        <span className={`badge badge-${kind}`}>{KIND_LABEL[kind]}</span>
      </div>
      <div className={`stat-value ${value === UNAVAILABLE ? "unavailable" : ""}`}>{value}</div>
      {hint && <div className="stat-hint">{hint}</div>}
    </div>
  );
}

export function Card({ title, children, actions, className }: { title?: string; children: ReactNode; actions?: ReactNode; className?: string }) {
  return (
    <section className={`card ${className ?? ""}`}>
      {(title || actions) && (
        <header className="card-head">
          {title && <h2>{title}</h2>}
          {actions && <div className="card-actions">{actions}</div>}
        </header>
      )}
      {children}
    </section>
  );
}

export function ErrorBanner({ error }: { error: ApiError | null }) {
  if (!error) return null;
  const hint =
    error.status === 401 ? " Set the API token in Settings (run `vramd token`)." : error.status === 0 ? " Start it with `vramd run`." : "";
  return <div className="banner banner-error">{error.message}{hint}</div>;
}

export function Notice({ children, tone = "info" }: { children: ReactNode; tone?: "info" | "warn" }) {
  return <div className={`banner banner-${tone}`}>{children}</div>;
}

export function LevelPill({ level }: { level: string | null | undefined }) {
  const l = level ?? "unknown";
  return <span className={`pill level-${l}`}>{l === "unknown" ? UNAVAILABLE : l}</span>;
}

export function Loading() {
  return <div className="muted">Loading…</div>;
}
