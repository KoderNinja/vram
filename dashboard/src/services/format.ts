import type { Metric } from "./types";

export const UNAVAILABLE = "Unavailable";

export function metricValue<T>(m: Metric<T> | null | undefined): T | null {
  if (!m || m.kind === "unavailable") return null;
  return m.value;
}

export function provenance(m: Metric<unknown> | null | undefined): string {
  if (!m) return "No data";
  switch (m.kind) {
    case "measured": return `Measured from ${m.source}`;
    case "derived": return `Derived: ${m.formula}`;
    case "estimated": return `Estimate (${m.method})`;
    case "configured": return "Configured limit";
    case "unavailable": return `Unavailable: ${m.reason}`;
  }
}

export function bytes(n: number | null | undefined): string {
  if (n === null || n === undefined || !Number.isFinite(n)) return UNAVAILABLE;
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let v = Math.abs(n);
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  const s = v >= 100 || i === 0 ? v.toFixed(0) : v.toFixed(1);
  return `${n < 0 ? "-" : ""}${s} ${units[i]}`;
}

export function rate(n: number | null | undefined): string {
  return n === null || n === undefined ? UNAVAILABLE : `${bytes(n)}/s`;
}

export function pct(n: number | null | undefined, digits = 1): string {
  return n === null || n === undefined || !Number.isFinite(n) ? UNAVAILABLE : `${(n * 100).toFixed(digits)}%`;
}

export function ratio(n: number | null | undefined): string {
  return n === null || n === undefined || !Number.isFinite(n) ? UNAVAILABLE : `${n.toFixed(2)}×`;
}

export function duration(s: number): string {
  if (s < 60) return `${s.toFixed(0)} s`;
  if (s < 3600) return `${(s / 60).toFixed(0)} min`;
  if (s < 86400) return `${(s / 3600).toFixed(1)} h`;
  return `${(s / 86400).toFixed(1)} d`;
}

export const time = (ms: number) => new Date(ms).toLocaleTimeString();
