import { api } from "../services/api";
import { usePoll } from "../services/usePoll";
import type { CapabilityReport } from "../services/types";
import { Card, ErrorBanner, Loading } from "../components/ui";

const LABEL: Record<string, string> = {
  available: "Available",
  not_present: "Not present",
  requires_privilege: "Requires privilege",
  unsupported: "Unsupported",
  not_implemented: "Not implemented",
};

export default function Capabilities() {
  const c = usePoll(() => api.get<CapabilityReport>("/platform-capabilities"), 30000);
  if (!c.data) return c.error ? <ErrorBanner error={c.error} /> : <Loading />;
  return (
    <div className="page">
      <Card title={`Platform: ${c.data.platform} · daemon ${c.data.privileged ? "running as root" : "unprivileged"}`}>
        <table className="table">
          <thead><tr><th>Capability</th><th>Status</th><th>Detail</th><th>ID</th></tr></thead>
          <tbody>
            {c.data.capabilities.map((x) => (
              <tr key={x.id}>
                <td>{x.name}</td>
                <td><span className={`cap cap-${x.status}`}>{LABEL[x.status] ?? x.status}</span></td>
                <td className="muted">{x.detail}</td>
                <td><code>{x.id}</code></td>
              </tr>
            ))}
          </tbody>
        </table>
      </Card>
    </div>
  );
}
