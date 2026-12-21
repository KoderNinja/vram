// Mirrors the Rust API contract (core/types, core/memory-tiers, daemon/src/api.rs).

export type Metric<T> =
  | { kind: "measured"; value: T; source: string }
  | { kind: "derived"; value: T; formula: string }
  | { kind: "estimated"; value: T; method: string }
  | { kind: "configured"; value: T }
  | { kind: "unavailable"; reason: string };

export interface MemoryStats {
  total_physical: Metric<number>;
  available: Metric<number>;
  free: Metric<number>;
  used: Metric<number>;
  buffers: Metric<number>;
  cached: Metric<number>;
  swap_total: Metric<number>;
  swap_free: Metric<number>;
  swap_used: Metric<number>;
  committed: Metric<number>;
  commit_limit: Metric<number>;
}

export interface SwapDevice {
  name: string;
  kind: string;
  size_bytes: number;
  used_bytes: number;
  priority: number;
  is_compressed_ram: boolean;
}

export interface Rates {
  interval_s: number;
  swap_in_bytes_per_s: number | null;
  swap_out_bytes_per_s: number | null;
  major_faults_per_s: number | null;
}

export interface MemoryResponse {
  timestamp_ms: number;
  memory: MemoryStats;
  swap_devices: Metric<SwapDevice[]>;
  rates: Rates | null;
  vram_cpu_fraction: number | null;
}

export interface PsiLine { avg10: number; avg60: number; avg300: number; total_us: number }
export type PressureLevel = "none" | "low" | "medium" | "high" | "critical";
export interface PressureView {
  stats: { some: Metric<PsiLine>; full: Metric<PsiLine>; os_level?: Metric<PressureLevel> };
  raw_level: PressureLevel;
  level: PressureLevel;
  thrashing: boolean;
}

export interface TierStats {
  id: string;
  tier: number;
  name: string;
  present: boolean;
  capacity_bytes: Metric<number>;
  stored_bytes: Metric<number>;
  ram_cost_bytes: Metric<number>;
  compression_ratio: Metric<number>;
  read_bytes_per_s: Metric<number>;
  write_bytes_per_s: Metric<number>;
  characteristics: { latency_class: string; cpu_cost: string; volatile: boolean; notes: string };
}
export interface TierReport { tiers: TierStats[]; total_virtual_capacity_bytes: Metric<number> }

export interface CompressedDevice {
  name: string;
  backend: string;
  algorithm: string | null;
  disksize_bytes: number | null;
  orig_data_bytes: number;
  compr_data_bytes: number;
  mem_used_bytes: number;
  mem_limit_bytes: number | null;
  same_pages: number | null;
}

export interface Percentiles { p50: number; p95: number; p99: number; max: number }
export interface BenchResult {
  codec: string;
  data: string;
  block_size: number;
  blocks: number;
  codec_ratio: number;
  effective_ratio: number;
  raw_fallback_fraction: number;
  compress_mb_s: number;
  decompress_mb_s: number;
  compress_cpu_ns_per_byte: number | null;
  decompress_cpu_ns_per_byte: number | null;
  compress_latency_ns: Percentiles;
  decompress_latency_ns: Percentiles;
  integrity_verified: boolean;
}
export interface BenchReport { config: { block_size: number; blocks: number; iterations: number; seed: number }; results: BenchResult[] }

export interface CompressionResponse {
  kernel_compressed_devices: Metric<CompressedDevice[]> | null;
  userspace_engine: { algorithms: string[]; benchmark_running: boolean; last_benchmark: BenchReport | null };
}

export type PolicyMode = "performance" | "balanced" | "capacity" | "custom";
export interface Budgets {
  max_compressed_fraction: number;
  max_cpu_fraction: number;
  high_pressure_psi: number;
  thrash_swapin_bytes_per_s: number;
  min_dwell_s: number;
  preferred_algorithm: "lz4" | "zstd" | "adaptive";
}
export interface MemoryPolicy { mode: PolicyMode; budgets: Budgets }
export interface Recommendation {
  id: string;
  severity: "info" | "warning" | "critical";
  message: string;
  action: { type: string; [k: string]: unknown };
  from_forecast: boolean;
}
export interface PolicyResponse {
  policy: MemoryPolicy;
  optimization_active: boolean;
  decision: { mode: PolicyMode; raw_level: PressureLevel; level: PressureLevel; thrashing: boolean; recommendations: Recommendation[] } | null;
}

export interface Capability { id: string; name: string; status: "available" | "not_present" | "requires_privilege" | "unsupported" | "not_implemented"; detail: string }
export interface CapabilityReport { platform: string; privileged: boolean; capabilities: Capability[] }

export interface SystemResponse {
  api_version: string;
  version: string;
  platform: string;
  host: { os: string; kernel: string | null; cpu_model: string | null; logical_cpus: number; page_size: number; hostname: string | null };
  privileged: boolean;
  uptime_s: number;
  optimization_active: boolean;
  optimization_scope: string;
  sample_interval_ms: number;
  effective_interval_ms: number;
  server_time_ms: number;
}

export interface HealthStatus {
  state: "starting" | "healthy" | "degraded" | "failed" | "stopped";
  uptime_s: number;
  subsystems: { name: string; ok: boolean; consecutive_failures: number; total_failures: number; last_error: string | null }[];
}

export interface Forecast {
  horizon_s: number;
  predicted: number;
  trend_per_min: number;
  ema_fast: number;
  ema_slow: number;
  window_points: number;
  accuracy: { scored: number; mae_model: number; mae_naive: number };
}
export interface PredictionResponse { kind: "estimated"; method: string; signal: string; forecast: Forecast | null }

export interface SampleRow {
  ts_ms: number;
  mem_total: number | null;
  mem_available: number | null;
  mem_used: number | null;
  swap_total: number | null;
  swap_used: number | null;
  compressed_orig: number | null;
  compressed_mem_used: number | null;
  psi_some_avg10: number | null;
  psi_full_avg10: number | null;
  swap_in_bps: number | null;
  swap_out_bps: number | null;
  major_faults_ps: number | null;
  vram_cpu_fraction: number | null;
  pressure_level: string | null;
  forecast_used_fraction: number | null;
}

export interface EventRow { ts_ms: number; severity: string; kind: string; message: string }
export interface PublicConfig {
  listen: string;
  sample_interval_ms: number;
  retention_hours: number;
  data_dir: string;
  dashboard_dir: string | null;
  optimization_on_start: boolean;
}
