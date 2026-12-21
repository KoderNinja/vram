//! Persistent metric history (SQLite). Stores aggregate numbers only — never
//! memory contents or per-process data.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum TelemetryError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("schema version {0} is newer than supported {1}")]
    FutureSchema(i64, i64),
}

pub const SCHEMA_VERSION: i64 = 1;

/// One stored sample. `None` = metric was unavailable (stored as NULL, never 0).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SampleRow {
    pub ts_ms: i64,
    pub mem_total: Option<i64>,
    pub mem_available: Option<i64>,
    pub mem_used: Option<i64>,
    pub swap_total: Option<i64>,
    pub swap_used: Option<i64>,
    pub compressed_orig: Option<i64>,
    pub compressed_mem_used: Option<i64>,
    pub psi_some_avg10: Option<f64>,
    pub psi_full_avg10: Option<f64>,
    pub swap_in_bps: Option<f64>,
    pub swap_out_bps: Option<f64>,
    pub major_faults_ps: Option<f64>,
    pub vram_cpu_fraction: Option<f64>,
    pub pressure_level: Option<String>,
    pub forecast_used_fraction: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventRow {
    pub ts_ms: i64,
    pub severity: String,
    pub kind: String,
    pub message: String,
}

pub struct TelemetryStore {
    conn: Connection,
}

impl TelemetryStore {
    pub fn open(path: &Path) -> Result<Self, TelemetryError> {
        Self::init(Connection::open(path)?)
    }
    pub fn open_in_memory() -> Result<Self, TelemetryError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self, TelemetryError> {
        conn.pragma_update(None, "journal_mode", "WAL").ok();
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.busy_timeout(std::time::Duration::from_secs(2))?;
        let v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if v > SCHEMA_VERSION {
            return Err(TelemetryError::FutureSchema(v, SCHEMA_VERSION));
        }
        if v < 1 {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS samples (
                    ts_ms INTEGER PRIMARY KEY,
                    mem_total INTEGER, mem_available INTEGER, mem_used INTEGER,
                    swap_total INTEGER, swap_used INTEGER,
                    compressed_orig INTEGER, compressed_mem_used INTEGER,
                    psi_some_avg10 REAL, psi_full_avg10 REAL,
                    swap_in_bps REAL, swap_out_bps REAL, major_faults_ps REAL,
                    vram_cpu_fraction REAL, pressure_level TEXT, forecast_used_fraction REAL
                 );
                 CREATE TABLE IF NOT EXISTS events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    ts_ms INTEGER NOT NULL, severity TEXT NOT NULL, kind TEXT NOT NULL, message TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS events_ts ON events(ts_ms);
                 CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 PRAGMA user_version = 1;
                 COMMIT;",
            )?;
        }
        Ok(Self { conn })
    }

    pub fn insert_sample(&self, r: &SampleRow) -> Result<(), TelemetryError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO samples VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            params![
                r.ts_ms, r.mem_total, r.mem_available, r.mem_used, r.swap_total, r.swap_used,
                r.compressed_orig, r.compressed_mem_used, r.psi_some_avg10, r.psi_full_avg10,
                r.swap_in_bps, r.swap_out_bps, r.major_faults_ps, r.vram_cpu_fraction,
                r.pressure_level, r.forecast_used_fraction
            ],
        )?;
        Ok(())
    }

    /// Samples with `ts_ms >= since_ms`, evenly decimated to at most `max_points`.
    pub fn history(
        &self,
        since_ms: i64,
        max_points: usize,
    ) -> Result<Vec<SampleRow>, TelemetryError> {
        let max_points = max_points.clamp(1, 10_000) as i64;
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM samples WHERE ts_ms >= ?1",
            [since_ms],
            |r| r.get(0),
        )?;
        let step = ((count + max_points - 1) / max_points).max(1);
        let mut stmt = self.conn.prepare(
            "SELECT * FROM (SELECT *, ROW_NUMBER() OVER (ORDER BY ts_ms) - 1 AS rn FROM samples WHERE ts_ms >= ?1)
             WHERE rn % ?2 = 0 ORDER BY ts_ms",
        )?;
        let rows = stmt.query_map(params![since_ms, step], |r| {
            Ok(SampleRow {
                ts_ms: r.get(0)?,
                mem_total: r.get(1)?,
                mem_available: r.get(2)?,
                mem_used: r.get(3)?,
                swap_total: r.get(4)?,
                swap_used: r.get(5)?,
                compressed_orig: r.get(6)?,
                compressed_mem_used: r.get(7)?,
                psi_some_avg10: r.get(8)?,
                psi_full_avg10: r.get(9)?,
                swap_in_bps: r.get(10)?,
                swap_out_bps: r.get(11)?,
                major_faults_ps: r.get(12)?,
                vram_cpu_fraction: r.get(13)?,
                pressure_level: r.get(14)?,
                forecast_used_fraction: r.get(15)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn insert_event(&self, e: &EventRow) -> Result<(), TelemetryError> {
        self.conn.execute(
            "INSERT INTO events (ts_ms, severity, kind, message) VALUES (?1, ?2, ?3, ?4)",
            params![e.ts_ms, e.severity, e.kind, e.message],
        )?;
        Ok(())
    }

    pub fn recent_events(&self, limit: usize) -> Result<Vec<EventRow>, TelemetryError> {
        let mut stmt = self.conn.prepare(
            "SELECT ts_ms, severity, kind, message FROM events ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit.min(1000) as i64], |r| {
            Ok(EventRow {
                ts_ms: r.get(0)?,
                severity: r.get(1)?,
                kind: r.get(2)?,
                message: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Delete samples and events older than `cutoff_ms`. Returns rows removed.
    pub fn prune(&self, cutoff_ms: i64) -> Result<usize, TelemetryError> {
        let a = self
            .conn
            .execute("DELETE FROM samples WHERE ts_ms < ?1", [cutoff_ms])?;
        let b = self
            .conn
            .execute("DELETE FROM events WHERE ts_ms < ?1", [cutoff_ms])?;
        Ok(a + b)
    }

    pub fn put_kv(&self, key: &str, value: &str) -> Result<(), TelemetryError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO kv (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }
    pub fn get_kv(&self, key: &str) -> Result<Option<String>, TelemetryError> {
        Ok(self
            .conn
            .query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }
    pub fn sample_count(&self) -> Result<i64, TelemetryError> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM samples", [], |r| r.get(0))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(ts: i64) -> SampleRow {
        SampleRow {
            ts_ms: ts,
            mem_total: Some(100),
            mem_used: Some(ts),
            psi_some_avg10: None,
            ..Default::default()
        }
    }

    #[test]
    fn insert_history_decimate_prune() {
        let s = TelemetryStore::open_in_memory().unwrap();
        for t in 0..1000 {
            s.insert_sample(&row(t)).unwrap();
        }
        let h = s.history(0, 100).unwrap();
        assert_eq!(h.len(), 100);
        assert_eq!(h[0].ts_ms, 0);
        assert_eq!(h[1].ts_ms, 10);
        assert_eq!(
            h[0].psi_some_avg10, None,
            "NULL must round-trip as None, not 0"
        );
        assert_eq!(s.history(990, 100).unwrap().len(), 10);
        assert_eq!(s.prune(500).unwrap(), 500);
        assert_eq!(s.sample_count().unwrap(), 500);
    }

    #[test]
    fn persists_across_reopen_and_kv() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.db");
        {
            let s = TelemetryStore::open(&p).unwrap();
            s.insert_sample(&row(1)).unwrap();
            s.put_kv("policy", "{\"mode\":\"balanced\"}").unwrap();
            s.insert_event(&EventRow {
                ts_ms: 1,
                severity: "info".into(),
                kind: "start".into(),
                message: "x".into(),
            })
            .unwrap();
        }
        let s = TelemetryStore::open(&p).unwrap();
        assert_eq!(s.sample_count().unwrap(), 1);
        assert_eq!(
            s.get_kv("policy").unwrap().as_deref(),
            Some("{\"mode\":\"balanced\"}")
        );
        assert_eq!(s.get_kv("missing").unwrap(), None);
        assert_eq!(s.recent_events(10).unwrap().len(), 1);
    }

    #[test]
    fn rejects_future_schema() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.db");
        Connection::open(&p)
            .unwrap()
            .pragma_update(None, "user_version", 99)
            .unwrap();
        assert!(matches!(
            TelemetryStore::open(&p),
            Err(TelemetryError::FutureSchema(99, _))
        ));
    }
}
