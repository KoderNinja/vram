import { useState } from "react";
import { api } from "./services/api";
import { usePoll } from "./services/usePoll";
import type { HealthStatus } from "./services/types";
import Overview from "./pages/Overview";
import Analytics from "./pages/Analytics";
import Compression from "./pages/Compression";
import Tiers from "./pages/Tiers";
import Optimization from "./pages/Optimization";
import Prediction from "./pages/Prediction";
import Benchmarks from "./pages/Benchmarks";
import Capabilities from "./pages/Capabilities";
import Settings from "./pages/Settings";
import Diagnostics from "./pages/Diagnostics";

const PAGES = [
  { id: "overview", label: "Overview", C: Overview },
  { id: "analytics", label: "Memory Analytics", C: Analytics },
  { id: "compression", label: "Compression", C: Compression },
  { id: "tiers", label: "Memory Tiers", C: Tiers },
  { id: "optimization", label: "Optimization", C: Optimization },
  { id: "prediction", label: "Prediction", C: Prediction },
  { id: "benchmarks", label: "Performance Benchmarks", C: Benchmarks },
  { id: "capabilities", label: "Platform Capabilities", C: Capabilities },
  { id: "settings", label: "Settings", C: Settings },
  { id: "diagnostics", label: "Diagnostics", C: Diagnostics },
] as const;

export default function App() {
  const [page, setPage] = useState<(typeof PAGES)[number]["id"]>("overview");
  const health = usePoll(() => api.get<HealthStatus>("/health"), 5000);
  const Current = PAGES.find((p) => p.id === page)!;
  const state = health.error ? (health.error.status === 401 ? "unauthorized" : "offline") : health.data?.state ?? "connecting";
  return (
    <div className="app">
      <nav className="sidebar">
        <div className="brand">
          <span className="logo">V</span>
          <div>
            <div className="brand-name">V-RAM</div>
            <div className="brand-sub">memory optimization</div>
          </div>
        </div>
        {PAGES.map((p) => (
          <button key={p.id} className={`nav ${page === p.id ? "active" : ""}`} onClick={() => setPage(p.id)}>{p.label}</button>
        ))}
        <div className="sidebar-foot">
          <span className={`dot dot-${state}`} /> daemon: {state}
        </div>
      </nav>
      <main className="main">
        <header className="topbar">
          <h1>{Current.label}</h1>
          <span className="muted small">Live data from vramd · values are labelled Measured, Derived, Estimate, Configured or Unavailable</span>
        </header>
        <Current.C />
      </main>
    </div>
  );
}
