import { CartesianGrid, Legend, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { time } from "../services/format";

export interface Series {
  key: string;
  name: string;
  color: string;
  dashed?: boolean;
}

/** Line chart over time. Null points are gaps (never drawn as zero). */
export function TimeChart({ data, series, yFmt, height = 220, yDomain }: { data: Record<string, number | null>[]; series: Series[]; yFmt: (v: number) => string; height?: number; yDomain?: [number | "auto", number | "auto"] }) {
  if (data.length === 0) return <div className="chart-empty">No history yet</div>;
  return (
    <ResponsiveContainer width="100%" height={height}>
      <LineChart data={data} margin={{ top: 8, right: 16, bottom: 0, left: 8 }}>
        <CartesianGrid stroke="var(--grid)" vertical={false} />
        <XAxis dataKey="ts" tickFormatter={time} stroke="var(--muted)" fontSize={11} minTickGap={48} type="number" domain={["dataMin", "dataMax"]} scale="time" />
        <YAxis tickFormatter={yFmt} stroke="var(--muted)" fontSize={11} width={72} domain={yDomain ?? ["auto", "auto"]} />
        <Tooltip
          contentStyle={{ background: "var(--panel-2)", border: "1px solid var(--border)", borderRadius: 8 }}
          labelFormatter={(v) => time(Number(v))}
          formatter={(v) => (v === null || v === undefined ? "Unavailable" : yFmt(Number(v)))}
        />
        <Legend wrapperStyle={{ fontSize: 12 }} />
        {series.map((s) => (
          <Line key={s.key} dataKey={s.key} name={s.name} stroke={s.color} dot={false} isAnimationActive={false} strokeWidth={1.8} strokeDasharray={s.dashed ? "5 4" : undefined} connectNulls={false} />
        ))}
      </LineChart>
    </ResponsiveContainer>
  );
}
