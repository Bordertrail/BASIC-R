//! Read only identifiers and ownership metadata. Do not inspect prompts or credentials.
use rusqlite::{Connection, OpenFlags, params};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use uuid::Uuid;

pub fn normalize(value: &str) -> Option<String> {
    (value.len() == 36)
        .then(|| Uuid::parse_str(value).ok())
        .flatten()
        .map(|id| id.to_string())
}
pub fn footer(screen: &str) -> Option<String> {
    screen.lines().rev().take(6).find_map(|line| {
        let line = line.trim();
        let line = line.strip_prefix("Session ID: ").unwrap_or(line);
        let (id, tail) = line.split_at_checked(36)?;
        let tail = tail.trim();
        if tail.is_empty() || tail.starts_with(['·', '|']) {
            normalize(id)
        } else {
            None
        }
    })
}
pub struct History(PathBuf);
impl History {
    pub fn configured() -> Option<Self> {
        env::var_os("CODEX_SQLITE_HOME")
            .or_else(|| env::var_os("CODEX_HOME"))
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".codex")))
            .filter(|p| p.is_absolute())
            .map(Self)
    }
    fn open(&self, prefix: &str) -> Option<Connection> {
        self.open_before(prefix, None)
    }
    fn open_before(&self, prefix: &str, deadline: Option<Instant>) -> Option<Connection> {
        if deadline.is_some_and(|end| Instant::now() >= end) {
            return None;
        }
        let (_, path) = fs::read_dir(&self.0)
            .ok()?
            .flatten()
            .filter_map(|e| {
                if !e.file_type().ok()?.is_file() {
                    return None;
                }
                let name = e.file_name();
                let version = name
                    .to_str()?
                    .strip_prefix(prefix)?
                    .strip_suffix(".sqlite")?
                    .parse::<u32>()
                    .ok()?;
                Some((version, e.path()))
            })
            .max()?;
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .ok()?;
        let wait = Duration::from_millis(80);
        if let Some(end) = deadline {
            let remaining = end.checked_duration_since(Instant::now())?;
            db.busy_timeout(remaining.min(wait)).ok()?;
            db.progress_handler(2048, Some(move || Instant::now() >= end));
        } else {
            db.busy_timeout(wait).ok()?;
        }
        Some(db)
    }
    pub fn latest(&self, cwd: &Path, excluded: &[String]) -> Option<String> {
        let state = self.open("state_")?;
        let mut stmt=state.prepare("SELECT id FROM threads WHERE cwd=?1 AND archived=0 AND preview<>'' AND source IN ('cli','vscode') AND (thread_source IS NULL OR thread_source='user') ORDER BY recency_at_ms DESC,id DESC").ok()?;
        let mut rows = stmt.query([cwd.to_str()?]).ok()?;
        while let Some(row) = rows.next().ok()? {
            if let Some(id) = normalize(&row.get::<_, String>(0).ok()?)
                && !excluded.contains(&id)
            {
                return Some(id);
            }
        }
        None
    }
    pub fn identify(&self, cwd: &Path, process: [u64; 3], visible: Option<&str>) -> Option<String> {
        self.identify_before(cwd, process, visible, None)
    }
    pub fn identify_before(
        &self,
        cwd: &Path,
        [pid, secs, micros]: [u64; 3],
        visible: Option<&str>,
        deadline: Option<Instant>,
    ) -> Option<String> {
        let state = self.open_before("state_", deadline)?;
        let mut saved=state.prepare("SELECT id FROM threads WHERE id=?1 AND cwd=?2 AND archived=0 AND source IN ('cli','vscode') AND (thread_source IS NULL OR thread_source='user') LIMIT 1").ok()?;
        let cwd = cwd.to_str()?;
        if let Some(id) = visible.and_then(normalize)
            && saved.exists([id.as_str(), cwd]).ok()?
        {
            return Some(id);
        }
        let logs = self.open_before("logs_", deadline)?;
        let mut stmt=logs.prepare("SELECT DISTINCT thread_id FROM logs WHERE ts>=?1 AND (ts>?1 OR ts_nanos>=?2) AND process_uuid LIKE ?3 AND thread_id IS NOT NULL LIMIT 65").ok()?;
        let mut rows = stmt
            .query(params![
                secs,
                micros.checked_mul(1000)?,
                format!("pid:{pid}:%")
            ])
            .ok()?;
        let mut candidate = None;
        let mut count = 0;
        while let Some(row) = rows.next().ok()? {
            count += 1;
            if count > 64 {
                return None;
            }
            if let Some(id) = normalize(&row.get::<_, String>(0).ok()?)
                && saved.exists([id.as_str(), cwd]).ok()?
            {
                if candidate.as_ref().is_some_and(|prior| prior != &id) {
                    return None;
                }
                candidate = Some(id);
            }
        }
        candidate
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: &str = "01234567-89ab-cdef-0123-456789abcdef";
    const B: &str = "11234567-89ab-cdef-0123-456789abcdef";
    #[test]
    fn only_status_line() {
        assert_eq!(
            footer(&format!("prompt\n Session ID: {A} · model")).as_deref(),
            Some(A)
        );
        assert_eq!(footer(&format!("{B} | title")).as_deref(), Some(B));
        for line in [
            format!("{A} message"),
            format!("run {B}"),
            format!("{A}\n1\n2\n3\n4\n5\n6"),
            "一".repeat(20),
        ] {
            assert_eq!(footer(&line), None);
        }
    }
    #[test]
    fn reject_stale_pid_ambiguous_thread_and_other_directory() {
        let dir = tempfile::tempdir().unwrap();
        let history = History(dir.path().into());
        let cwd = Path::new("/目录 '");
        assert!(history.latest(cwd, &[]).is_none());
        let state = Connection::open(dir.path().join("state_10.sqlite")).unwrap();
        Connection::open(dir.path().join("state_9.sqlite")).unwrap();
        state
            .execute_batch(
                "CREATE TABLE threads(id,cwd,archived,preview,source,thread_source,recency_at_ms)",
            )
            .unwrap();
        for (id, ts) in [(A, 1), (B, 2)] {
            state
                .execute(
                    "INSERT INTO threads VALUES (?1,?2,0,'x','cli','user',?3)",
                    params![id, cwd.to_str(), ts],
                )
                .unwrap();
        }
        let logs = Connection::open(dir.path().join("logs_1.sqlite")).unwrap();
        logs.execute_batch("CREATE TABLE logs(ts,ts_nanos,process_uuid,thread_id)")
            .unwrap();
        let process = [44, 123, 20];
        let detect = || history.identify(cwd, process, None);
        let record = |id, nanos| {
            logs.execute(
                "INSERT INTO logs VALUES(123,?1,'pid:44:x',?2)",
                params![nanos, id],
            )
            .unwrap()
        };
        record(A, 19999);
        assert_eq!(detect(), None);
        record(B, 20000);
        assert_eq!(detect().as_deref(), Some(B));
        assert!(
            history
                .identify(Path::new("/other"), process, Some(A))
                .is_none()
        );
        record(A, 20001);
        assert_eq!(detect(), None);
        assert_eq!(history.identify(cwd, process, Some(A)).as_deref(), Some(A));
        assert_eq!(history.latest(cwd, &[B.into()]).as_deref(), Some(A));
        state
            .execute("UPDATE threads SET archived=1 WHERE id=?1", [B])
            .unwrap();
        assert_eq!(detect().as_deref(), Some(A));
        assert_eq!(history.latest(cwd, &[A.into()]), None);
        assert!(history.open("state_").unwrap().is_readonly("main").unwrap());
        assert_eq!(
            history.identify_before(cwd, process, Some(A), Some(Instant::now())),
            None
        );
        assert_eq!(
            history
                .identify_before(
                    cwd,
                    process,
                    None,
                    Some(Instant::now() + Duration::from_secs(1))
                )
                .as_deref(),
            Some(A)
        );
        let db = history
            .open_before("state_", Some(Instant::now() + Duration::from_millis(100)))
            .unwrap();
        let expensive = db.query_row("WITH RECURSIVE seq(n) AS (VALUES (0) UNION ALL SELECT n+1 FROM seq WHERE n<100000000) SELECT sum(n) FROM seq", [], |r|r.get::<_,i64>(0));
        assert_eq!(
            expensive.unwrap_err().sqlite_error_code(),
            Some(rusqlite::ErrorCode::OperationInterrupted)
        );
    }
}
