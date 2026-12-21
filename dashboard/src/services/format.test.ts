import { describe, expect, it } from "vitest";
import { bytes, metricValue, pct, provenance, ratio, UNAVAILABLE } from "./format";

describe("format", () => {
  it("never turns missing data into zero", () => {
    expect(bytes(null)).toBe(UNAVAILABLE);
    expect(pct(undefined)).toBe(UNAVAILABLE);
    expect(ratio(NaN)).toBe(UNAVAILABLE);
    expect(metricValue({ kind: "unavailable", reason: "x" })).toBeNull();
  });
  it("formats bytes", () => {
    expect(bytes(0)).toBe("0 B");
    expect(bytes(1536)).toBe("1.5 KiB");
    expect(bytes(16 * 1024 ** 3)).toBe("16.0 GiB");
  });
  it("labels provenance", () => {
    expect(provenance({ kind: "measured", value: 1, source: "/proc/meminfo:MemTotal" })).toContain("Measured");
    expect(provenance({ kind: "estimated", value: 1, method: "ema" })).toContain("Estimate");
    expect(provenance({ kind: "unavailable", reason: "no zram" })).toBe("Unavailable: no zram");
  });
});
