//! Read only identifiers and ownership metadata. Do not inspect prompts or credentials.
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::{HashMap, HashSet},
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
/// A foreground CLI process sampled by the owning terminal. The start
/// timestamp disambiguates recycled macOS process ids.
pub struct Observation<'a> {
    pub cwd: &'a Path,
    pub process: [u64; 3],
    pub visible: Option<&'a str>,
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
        process: [u64; 3],
        visible: Option<&str>,
        deadline: Option<Instant>,
    ) -> Option<String> {
        self.identify_batch(
            &[Observation {
                cwd,
                process,
                visible,
            }],
            deadline,
        )
        .pop()?
    }

    /// Share read-only connections for one observation only. Never keep an
    /// open handle across ticks: the CLI can rotate or upgrade its databases.
    pub fn identify_batch(
        &self,
        probes: &[Observation<'_>],
        deadline: Option<Instant>,
    ) -> Vec<Option<String>> {
        let mut found = vec![None; probes.len()];
        if probes.is_empty() {
            return found;
        }
        let Some(state) = self.open_before("state_", deadline) else {
            return found;
        };
        let Ok(mut saved) = state.prepare(
            "SELECT id FROM threads WHERE id=?1 AND cwd=?2 AND archived=0
             AND source IN ('cli','vscode') AND (thread_source IS NULL OR thread_source='user') LIMIT 1"
        ) else { return found; };
        let mut pending: HashMap<String, Vec<usize>> = HashMap::new();
        let mut earliest = u64::MAX;
        for (i, probe) in probes.iter().enumerate() {
            let Some(cwd) = probe.cwd.to_str() else {
                continue;
            };
            if let Some(visible) = probe.visible {
                // A visible id must match this directory. An older log entry
                // may belong to a different thread in the same process.
                found[i] = normalize(visible)
                    .filter(|id| saved.exists([id.as_str(), cwd]).unwrap_or(false));
            } else {
                let [pid, seconds, micros] = probe.process;
                if pid == 0 || micros >= 1_000_000 {
                    continue;
                }
                pending.entry(pid.to_string()).or_default().push(i);
                earliest = earliest.min(seconds);
            }
        }
        if pending.is_empty() {
            return found;
        }
        let Some(logs) = self.open_before("logs_", deadline) else {
            return found;
        };
        let Ok(candidates) = scan_ids(&logs, probes, pending, earliest) else {
            // A timeout, busy reader or bad row may hide a second match.
            // Never promote a partial scan to a unique session.
            return found;
        };
        for (i, ids) in candidates.into_iter().enumerate() {
            if ids.is_empty() || ids.len() > 64 {
                continue;
            }
            let Some(cwd) = probes[i].cwd.to_str() else {
                continue;
            };
            let mut candidate = None;
            for id in ids.iter().filter_map(|id| normalize(id)) {
                match saved.exists([id.as_str(), cwd]) {
                    Ok(false) => continue,
                    Ok(true) if candidate.as_ref().is_none_or(|prior| prior == &id) => {
                        candidate = Some(id)
                    }
                    _ => {
                        candidate = None;
                        break;
                    }
                }
            }
            found[i] = candidate;
        }
        found
    }
}

/// DISTINCT thread_id used the thread index, repeatedly walking even logs
/// older than the CLI. Select the timestamp range once, then deduplicate only
/// matching processes, bounding the per-tab set at 64 plus an overflow marker.
fn scan_ids(
    db: &Connection,
    probes: &[Observation<'_>],
    pending: HashMap<String, Vec<usize>>,
    earliest: u64,
) -> rusqlite::Result<Vec<HashSet<String>>> {
    let mut candidates = vec![HashSet::new(); probes.len()];
    let mut stmt = db.prepare(
        "SELECT process_uuid, ts, ts_nanos, thread_id FROM logs
         WHERE ts>=?1 AND thread_id IS NOT NULL AND process_uuid IS NOT NULL",
    )?;
    let mut rows = stmt.query([earliest])?;
    while let Some(row) = rows.next()? {
        let Ok(process) = row.get_ref(0)?.as_str() else {
            continue;
        };
        let Some((prefix, suffix)) = process.split_once(':') else {
            continue;
        };
        let Some((pid, _)) = suffix.split_once(':') else {
            continue;
        };
        if !prefix.eq_ignore_ascii_case("pid") {
            continue;
        }
        let Some(indices) = pending.get(pid) else {
            continue;
        };
        let seconds = row.get::<_, u64>(1)?;
        for &i in indices {
            let ids = &mut candidates[i];
            let [_, started, micros] = probes[i].process;
            if ids.len() > 64
                || seconds < started
                || (seconds == started && row.get::<_, u64>(2)? < micros * 1000)
            {
                continue;
            }
            let id = row
                .get_ref(3)?
                .as_str()
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
            if id.len() > 128 {
                return Err(rusqlite::Error::InvalidQuery);
            }
            if !ids.contains(id) {
                ids.insert(id.to_owned());
            }
        }
    }
    Ok(candidates)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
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
    fn batch_isolates_reused_pids_ambiguous_ids_and_footer_mismatches() {
        let dir = tempfile::tempdir().unwrap();
        let history = History(dir.path().into());
        let cwd = Path::new("/中文");
        let state = Connection::open(dir.path().join("state_1.sqlite")).unwrap();
        state
            .execute_batch(
                "CREATE TABLE threads(id TEXT PRIMARY KEY,cwd,archived,source,thread_source)",
            )
            .unwrap();
        for id in [A, B] {
            state
                .execute(
                    "INSERT INTO threads VALUES(?1,?2,0,'cli','user')",
                    params![id, cwd.to_str()],
                )
                .unwrap();
        }
        let logs = Connection::open(dir.path().join("logs_1.sqlite")).unwrap();
        logs.execute_batch(
            "CREATE TABLE logs(ts,ts_nanos,process_uuid,thread_id);
                            CREATE INDEX idx_logs_ts ON logs(ts DESC, ts_nanos DESC)",
        )
        .unwrap();
        for (pid, nanos, id) in [
            (7, 1000, A),
            (7, 2000, B),
            (7, 2001, B),
            (70, 3000, A),
            (71, 2000, B),
            (72, 2000, A),
        ] {
            logs.execute(
                "INSERT INTO logs VALUES(50, ?1, ?2, ?3)",
                params![nanos, format!("pid:{pid}:test"), id],
            )
            .unwrap();
        }
        for n in 0..64 {
            logs.execute(
                "INSERT INTO logs VALUES(50, 3000, 'pid:72:x', ?1)",
                [format!("bad-{n}")],
            )
            .unwrap();
        }
        let probe = |pid, micros, visible| Observation {
            cwd,
            process: [pid, 50, micros],
            visible,
        };
        let probes = [
            probe(7, 1, None),
            probe(7, 2, None),
            probe(7, 3, None),
            probe(70, 1, None),
            probe(71, 1, Some("unknown")),
            probe(72, 1, None),
            probe(7, 1, Some(A)),
            probe(0, 1, None),
        ];
        let result = history.identify_batch(&probes, None);
        assert_eq!(
            result.iter().map(Option::as_deref).collect::<Vec<_>>(),
            [None, Some(B), None, Some(A), None, None, Some(A), None]
        );
        assert_eq!(
            history.identify_batch(&probes, Some(Instant::now())),
            vec![None; probes.len()]
        );
        // A new log generation with a broken schema cannot keep a stale
        // handle alive or interfere with an independently validated footer.
        Connection::open(dir.path().join("logs_2.sqlite")).unwrap();
        let result = history.identify_batch(&probes, None);
        assert_eq!(result[1], None);
        assert_eq!(result[6].as_deref(), Some(A));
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
