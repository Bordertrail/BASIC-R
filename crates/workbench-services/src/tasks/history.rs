use super::*;
use crate::workspace::Store;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
const LIMIT: u64 = 512 * 1024;
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Record {
    #[serde(default)]
    pub id: String,
    pub task: Task,
    pub date: u64,
    pub seconds: f64,
    pub status: Option<i32>,
    pub stopped: bool,
    pub output: String,
    pub error: Option<String>,
}
impl Record {
    pub fn summary(mut self) -> Self {
        self.output = String::new();
        self.error = None;
        self
    }
    pub fn new(task: Task, elapsed: Duration, result: io::Result<Completion>, text: &str) -> Self {
        let start = text.ceil_char_boundary(text.len().saturating_sub(16_384));
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            task,
            date: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            seconds: elapsed.as_secs_f64(),
            status: result.as_ref().ok().map(|v| v.status),
            stopped: result.as_ref().is_ok_and(|v| v.stopped),
            output: text[start..].into(),
            error: result
                .err()
                .map(|e| e.to_string().chars().take(4096).collect()),
        }
    }
}
impl Store {
    fn history_path(&self, root: &Path) -> PathBuf {
        let digest = Sha256::digest(root.as_os_str().as_encoded_bytes());
        self.0.join("WorkspaceTaskHistory").join(format!(
            "{}.json",
            digest
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ))
    }
    pub fn task_history(&self, root: &Path) -> io::Result<Vec<Record>> {
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
            .open(self.history_path(root))
        {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            v => v?,
        };
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("无效的任务历史记录"));
        }
        let mut data = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut data)?;
        if data.len() as u64 > LIMIT {
            return Err(io::Error::other("任务历史超过 512 KiB"));
        }
        let mut history: Vec<Record> = serde_json::from_slice(&data)?;
        for record in &mut history {
            if record.id.is_empty() {
                // Before IDs were persisted, each record only had its content.
                let digest = Sha256::digest(serde_json::to_vec(&record)?);
                record.id = format!(
                    "legacy-{}",
                    digest
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                );
            }
        }
        Ok(history)
    }
    pub fn record_task(&self, root: &Path, record: Record) -> io::Result<Vec<Record>> {
        let path = self.history_path(root);
        let folder = path.parent().unwrap();
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;
        let lock = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
            .open(folder.join("history.lock"))?;
        if !lock.metadata()?.is_file() {
            return Err(io::Error::other("无效的任务历史锁"));
        }
        // Other application instances may finish tasks at the same time.
        // Bound the wait so a stalled writer cannot disable future task runs.
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(e) => return Err(e.into()),
            }
        }
        let mut history = self.task_history(root)?;
        history.insert(0, record);
        let mut counts = std::collections::HashMap::new();
        history.retain(|v| {
            let n = counts
                .entry(crate::configuration::task_key(&v.task.name))
                .or_insert(0);
            *n += 1;
            *n <= 3
        });
        history.truncate(24);
        loop {
            let data = serde_json::to_vec(&history)?;
            if data.len() as u64 <= LIMIT {
                let mut tmp = tempfile::NamedTempFile::new_in(folder)?;
                tmp.write_all(&data)?;
                tmp.as_file().sync_all()?;
                tmp.persist(&path).map_err(|e| e.error)?;
                fs::File::open(folder)?.sync_all()?;
                break;
            }
            if history.len() == 1 {
                return Err(io::Error::other("单次任务历史超过 512 KiB"));
            }
            history.pop();
        }
        Ok(history)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(task_name: &str, run: u64) -> Record {
        Record::new(
            Task {
                name: task_name.into(),
                command: "echo build".into(),
                directory: None,
                artifacts: None,
            },
            Duration::from_secs(run),
            Ok(Completion {
                status: 0,
                stopped: false,
            }),
            &format!("{}完成 {run}", "😀".repeat(5_000)),
        )
    }

    #[test]
    fn equivalent_task_names_share_three_history_slots_without_changing_display() -> io::Result<()>
    {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let store = Store::new(root.join("support"));
        for (i, spelling) in ["Café", "Cafe\u{301}", "Café", "Cafe\u{301}", "CAFÉ"]
            .into_iter()
            .enumerate()
        {
            store.record_task(&root, sample(spelling, i as u64))?;
        }
        let history = store.task_history(&root)?;
        assert_eq!(
            history
                .iter()
                .map(|r| r.task.name.as_str())
                .collect::<Vec<_>>(),
            ["CAFÉ", "Cafe\u{301}", "Café", "Cafe\u{301}"]
        );
        assert_eq!(history.last().unwrap().seconds, 1.);
        Ok(())
    }

    #[test]
    fn concurrent_processes_keep_latest_three_per_task() -> io::Result<()> {
        const ROOT: &str = "BASIC_R_TEST_TASK_HISTORY_DIR";
        const WRITER: &str = "BASIC_R_TEST_TASK_HISTORY_WRITER";
        if let (Some(dir), Ok(name)) = (std::env::var_os(ROOT), std::env::var(WRITER)) {
            let root = PathBuf::from(dir);
            assert_eq!(
                root.parent(),
                Some(std::env::temp_dir().canonicalize()?.as_path())
            );
            assert!(
                root.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("task-history-")
            );
            let store = Store::new(root.join("support"));
            for i in 0..4 {
                store.record_task(&root, sample(&name, i))?;
            }
            return Ok(());
        }
        let tmp = tempfile::Builder::new().prefix("task-history-").tempdir()?;
        let root = tmp.path().canonicalize()?;
        let executable = std::env::current_exe()?;
        thread::scope(|scope| {
            let barrier = Arc::new(std::sync::Barrier::new(6));
            for i in 0..6 {
                let mut command = Command::new(&executable);
                command
                    .args([
                        "--exact",
                        "tasks::history::tests::concurrent_processes_keep_latest_three_per_task",
                    ])
                    .env(ROOT, &root)
                    .env(WRITER, format!("构建{i}"));
                let barrier = barrier.clone();
                scope.spawn(move || {
                    barrier.wait();
                    let output = command.output().unwrap();
                    assert!(output.status.success(), "{output:?}");
                });
            }
        });
        let store = Store::new(root.join("support"));
        let records = store.task_history(&root)?;
        assert_eq!(records.len(), 18);
        for i in 0..6 {
            let name = format!("构建{i}");
            let runs = records.iter().filter(|r| r.task.name == name);
            assert_eq!(
                runs.map(|r| r.seconds as u64).collect::<Vec<_>>(),
                [3, 2, 1]
            );
        }
        for run in &records {
            assert!(run.output.len() <= 16_384);
            assert!(run.output.ends_with(&format!("完成 {}", run.seconds)));
        }
        Ok(())
    }

    #[test]
    fn busy_or_invalid_history_keeps_last_successful_file() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let store = Store::new(root.join("support"));
        let path = store.history_path(&root);
        store.record_task(&root, sample("测试", 0))?;
        let saved = fs::read(&path)?;
        let lock_path = path.parent().unwrap().join("history.lock");
        let lock = fs::File::open(&lock_path)?;
        lock.lock()?;
        let error = store.record_task(&root, sample("测试", 1)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        drop(lock);
        let mut huge = sample("测试", 2);
        huge.output = "x".repeat(LIMIT as usize);
        assert!(store.record_task(&root, huge).is_err());
        fs::remove_file(&lock_path)?;
        std::os::unix::fs::symlink(&path, &lock_path)?;
        assert!(store.record_task(&root, sample("测试", 3)).is_err());
        assert_eq!(fs::read(&path)?, saved);
        fs::remove_file(&lock_path)?;
        fs::write(&path, b"[broken")?;
        assert!(store.record_task(&root, sample("测试", 4)).is_err());
        assert_eq!(fs::read(&path)?, b"[broken");
        Ok(())
    }

    #[test]
    fn archived_id_is_stable_for_legacy_files_and_unique_for_new_runs() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let store = Store::new(root.clone());
        let task = Task {
            name: "打包".into(),
            command: "false".into(),
            directory: None,
            artifacts: None,
        };
        let failure = || {
            Record::new(
                task.clone(),
                Duration::ZERO,
                Err(io::Error::other("错误")),
                "日志",
            )
        };
        let first = failure();
        let id = first.id.clone();
        let second = failure();
        assert_ne!(id, second.id);
        let summary = first.clone().summary();
        assert!(summary.output.is_empty() && summary.error.is_none());
        assert_eq!(id, summary.id);
        let mut data = serde_json::to_value(&first)?;
        data.as_object_mut().unwrap().remove("id");
        let path = store.history_path(&root);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, serde_json::to_vec(&[data])?)?;
        let legacy = store.task_history(&root)?[0].id.clone();
        assert!(legacy.starts_with("legacy-"));
        assert_eq!(legacy, store.task_history(&root)?[0].id);
        store.record_task(&root, second)?;
        let updated = store.task_history(&root)?;
        assert_eq!(updated[1].id, legacy);
        assert_eq!(updated[1].output, "日志");
        Ok(())
    }
}
