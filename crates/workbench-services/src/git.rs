//! Worktree-bound Git commands. No shell expansion, implicit pathspecs or inherited index.
mod diagnostic;
pub use diagnostic::Issue;
pub mod file;
pub mod remotes;
pub mod round;
pub mod sync;
mod worktrees;
pub use worktrees::Worktree;
mod branches;
pub mod conflict;
mod operation;
pub use branches::{Branch, Destination, Preparation, Switch};
mod refresh;
pub use refresh::Refresh;
mod history;
pub use history::{History, Revision, RevisionAction, Run};
mod amend;
pub use amend::Amend;
mod changes;
mod restore;
pub use restore::RestoreReview;
mod refs;
mod status;
pub use refs::{Tag, TagPush};
pub use status::{Change, Status};
use std::{
    io::{Error, Read, Result, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
pub(crate) const PREVIEW: usize = 180_000;
const LIMIT: usize = 32 * 1024 * 1024;
fn read(mut stream: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    stream
        .by_ref()
        .take(limit as u64 + 1)
        .read_to_end(&mut out)?;
    std::io::copy(&mut stream, &mut std::io::sink())?;
    Ok(out)
}
fn run(dir: &Path, args: &[&str], input: Option<&[u8]>, accepted: &[i32]) -> Result<Vec<u8>> {
    execute(dir, args, input, accepted, None, LIMIT)
}
fn execute(
    dir: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    accepted: &[i32],
    cancel: Option<&file::ReadToken>,
    limit: usize,
) -> Result<Vec<u8>> {
    execute_with(
        dir,
        args,
        input,
        accepted,
        cancel,
        move |stdout| read(stdout, limit),
        Vec::as_slice,
    )
    .map(|(data, _)| data)
}
fn execute_with<T: Send + 'static>(
    dir: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    accepted: &[i32],
    cancel: Option<&file::ReadToken>,
    collect: impl FnOnce(std::process::ChildStdout) -> Result<T> + Send + 'static,
    raw: fn(&T) -> &[u8],
) -> Result<(T, i32)> {
    let mut command = Command::new("/usr/bin/git");
    command.current_dir(dir).arg("--no-optional-locks");
    // Apply only to commands with literal file arguments. Propagating this
    // into stash push breaks Git's own cleanup of untracked paths.
    if matches!(
        args.first().copied(),
        Some(
            "check-attr"
                | "checkout"
                | "add"
                | "rm"
                | "restore"
                | "diff"
                | "show"
                | "ls-files"
                | "blame"
                | "log"
        )
    ) {
        command.arg("--literal-pathspecs");
    }
    command
        .args(args)
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "/usr/bin/true")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in [
        "GIT_DIR",
        "GIT_LITERAL_PATHSPECS",
        "GIT_GLOB_PATHSPECS",
        "GIT_NOGLOB_PATHSPECS",
        "GIT_ICASE_PATHSPECS",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_WORK_TREE",
        "GIT_NAMESPACE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_PREFIX",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
    ] {
        command.env_remove(name);
    }
    if cfg!(test) {
        command
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Workbench Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Workbench Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid");
    }
    if let Some(bytes) = input {
        let mut file = tempfile::tempfile()?;
        file.write_all(bytes)?;
        file.rewind()?;
        command.stdin(file);
    } else {
        command.stdin(Stdio::null());
    }
    if let Some(token) = cancel {
        use std::os::unix::process::CommandExt;
        token.check()?;
        command.process_group(0);
    }
    let mut child = command.spawn()?;
    let stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || read(stderr, LIMIT));
    let stdout = child.stdout.take().unwrap();
    let mut stopped_page = false;
    let (data, status) = if let Some(token) = cancel {
        // A finished pipe usually indicates the child is exiting. Wake up
        // promptly instead of adding an 8 ms poll to every short Git read.
        // Only this thread can wait on the child or signal its process group.
        let (notify, done) = std::sync::mpsc::sync_channel(1);
        let reader = std::thread::spawn(move || {
            let result = collect(stdout);
            let _ = notify.send(());
            result
        });
        let mut drained = false;
        let mut delay = std::time::Duration::from_micros(200);
        let poll = std::time::Duration::from_millis(8);
        let status = loop {
            if token.check().is_err() {
                // Only this worker reaps the child. Until wait, its process
                // group ID cannot be recycled for an unrelated process.
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                break child.wait()?;
            }
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if token.page_ready() {
                // Never signal a reaped process. Only paged history readers
                // can request this, after validating the last required row.
                stopped_page = unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) } == 0;
                break child.wait()?;
            }
            if drained {
                std::thread::sleep(delay);
                delay = (delay * 2).min(poll);
            } else {
                drained = !matches!(
                    done.recv_timeout(poll),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                );
            }
        };
        (
            reader
                .join()
                .map_err(|_| Error::other("无法读取 Git 输出"))?,
            status,
        )
    } else {
        (collect(stdout), child.wait()?)
    };
    let err = errors
        .join()
        .map_err(|_| Error::other("无法读取 Git 诊断"))??;
    if let Some(token) = cancel {
        token.check()?;
    }
    let collected = data?;
    let out = raw(&collected);
    use std::os::unix::process::ExitStatusExt;
    // A real Git error (including a non-zero exit after writing matching
    // records) is not completion. Cancellation above always takes priority.
    let ended_page = cancel.is_some_and(file::ReadToken::page_ready)
        && err.is_empty()
        && (status.signal() == Some(libc::SIGPIPE)
            || (stopped_page && status.signal() == Some(libc::SIGKILL)));
    if !ended_page && !status.code().is_some_and(|code| accepted.contains(&code)) {
        let code = status.code().or_else(|| status.signal()).unwrap_or(-1);
        return Err(failed_command(code, &err, out));
    }
    if out.len() > LIMIT {
        return Err(Error::other("Git 返回内容超过 32 MiB，已停止处理"));
    }
    Ok((collected, status.code().unwrap_or(0)))
}
fn failed_command(code: i32, stderr: &[u8], stdout: &[u8]) -> Error {
    for buffer in [stderr, &stdout[..stdout.len().min(12_000)]] {
        if let Ok(text) = std::str::from_utf8(buffer) {
            let message = crate::collation::trim(text);
            if !message.is_empty() {
                return Error::other(message.to_owned());
            }
        }
    }
    Issue::Exit(code).error()
}
#[test]
fn diagnostics_match_git_and_keep_the_exit_code_only_as_fallback() {
    assert_eq!(
        failed_command(1, b" \nerror\n", b"stdout").to_string(),
        "error"
    );
    assert_eq!(
        failed_command(2, b"\xff", b" stdout\n").to_string(),
        "stdout"
    );
    assert_eq!(
        failed_command(3, b" \n", &[b'a'; 14_000]).to_string().len(),
        12_000
    );
    assert_eq!(
        failed_command(4, b" ", b"\xff").to_string(),
        "Git 已退出，状态码为 4。"
    );
}
fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    run(dir, args, None, &[0])
}
fn read_git(dir: &Path, args: &[&str], token: Option<&file::ReadToken>) -> Result<Vec<u8>> {
    execute(dir, args, None, &[0], token, LIMIT)
}

// Only equality is needed to reject a stale index before writing. Hash the
// complete raw output (including NULs and non-UTF-8 paths) while draining it.
// Keep the same size limit and short diagnostic prefix as other Git reads.
fn index_snapshot(mut input: impl Read) -> Result<([u8; 32], Vec<u8>)> {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    let mut diagnostic = Vec::new();
    let mut total = 0;
    let mut chunk = [0u8; 32 * 1024];
    loop {
        let n = match input.read(&mut chunk) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if n == 0 {
            break;
        }
        total += n;
        if total > LIMIT {
            std::io::copy(&mut input, &mut std::io::sink())?;
            return Err(Error::other("Git 返回内容超过 32 MiB，已停止处理"));
        }
        digest.update(&chunk[..n]);
        diagnostic.extend_from_slice(&chunk[..n.min(12_000 - diagnostic.len())]);
    }
    Ok((digest.finalize().into(), diagnostic))
}

#[test]
fn index_identity_includes_hidden_records_and_rejects_oversize_data() -> Result<()> {
    let mut raw = vec![b'x'; 130_000];
    raw.extend_from_slice(b"\0dir/\xff\0");
    let (first, snippet) = index_snapshot(raw.as_slice())?;
    assert_eq!(snippet, &raw[..12_000]);
    raw[130_005] = 0xfe;
    let (second, next) = index_snapshot(raw.as_slice())?;
    assert_eq!(snippet, next);
    assert_ne!(first, second);
    assert!(index_snapshot(std::io::repeat(0).take(LIMIT as u64 + 1)).is_err());
    Ok(())
}
/// NUL-delimited picker data only. Never use it to count, stage or commit.
fn display_paths(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .filter_map(|p| std::str::from_utf8(p).ok().map(str::to_owned))
        .collect()
}
fn line_value(bytes: Vec<u8>, issue: Issue) -> Result<String> {
    let text = String::from_utf8(bytes).map_err(|_| issue.error())?;
    Ok(text
        .trim_matches([
            '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
        ])
        .to_owned())
}
fn value(bytes: Vec<u8>) -> Result<String> {
    let mut s = String::from_utf8(bytes).map_err(Error::other)?;
    if s.ends_with('\n') {
        s.pop();
    }
    Ok(s)
}
#[derive(Clone, Debug)]
pub struct Repository {
    pub root: PathBuf,
    pub status: Status,
    index: [u8; 32],
    in_progress: Option<operation::Operation>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub file_exists: bool,
    pub sides: Option<[Option<conflict::Version>; 2]>,
    pub change: Change,
    pub staged: bool,
    pub text: String,
    pub truncated: bool,
    raw: Vec<u8>,
    // The visible prefix alone is never sufficient for a write operation.
    digest: [u8; 32],
}
fn preview_text(raw: &[u8]) -> String {
    let file::FileDiff {
        mut text,
        truncated,
    } = file::FileDiff::from_bytes(raw);
    if truncated {
        text.push_str("\n… 差异预览已截断");
    }
    text
}
fn stale() -> Error {
    Issue::Stale.error()
}
impl Repository {
    pub fn in_project(root: &Path, folder: &Path) -> Result<Option<Self>> {
        Self::in_project_with(root, folder, None)
    }
    fn in_project_with(
        root: &Path,
        folder: &Path,
        token: Option<&file::ReadToken>,
    ) -> Result<Option<Self>> {
        if let Some(t) = token {
            t.check()?;
        }
        let dir = crate::files::checked(root, folder)?;
        if !dir.is_dir() {
            return Err(stale());
        }
        let repo = Self::open_with(&dir, token)?;
        if repo.as_ref().is_some_and(|r| !dir.starts_with(&r.root)) {
            return Err(Error::other("仓库根目录与选中目录不匹配"));
        }
        Ok(repo)
    }
    pub fn open(dir: &Path) -> Result<Option<Self>> {
        Self::open_with(dir, None)
    }
    fn open_with(dir: &Path, token: Option<&file::ReadToken>) -> Result<Option<Self>> {
        let raw = match read_git(dir, &["rev-parse", "--show-toplevel"], token) {
            Err(e) if e.to_string().contains("not a git repository") => return Ok(None),
            other => other?,
        };
        let root = PathBuf::from(value(raw)?).canonicalize()?;
        let status = Status::parse(&read_git(
            &root,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=all",
                "--ahead-behind",
            ],
            token,
        )?)?;
        let ((index, _), _) = execute_with(
            &root,
            &[
                "diff",
                "--cached",
                "--raw",
                "--no-abbrev",
                "--no-ext-diff",
                "--no-textconv",
                "-z",
                "--",
            ],
            None,
            &[0],
            token,
            index_snapshot,
            |(_, diagnostic)| diagnostic,
        )?;
        let mut repo = Self {
            root,
            status,
            index,
            in_progress: None,
        };
        repo.in_progress = repo.operation_snapshot(token)?;
        Ok(Some(repo))
    }
    fn ensure_current(&self) -> Result<Self> {
        let now = Self::open(&self.root)?.ok_or_else(stale)?;
        if now.root != self.root
            || now.status.oid != self.status.oid
            || now.status.branch != self.status.branch
        {
            return Err(stale());
        }
        Ok(now)
    }
    pub fn toggle_stage(&self, review: &Preview) -> Result<()> {
        let fresh = self.ensure_current()?;
        let change = &review.change;
        if change.conflict || fresh.preview(change, review.staged)? != *review {
            return Err(stale());
        }
        let mut args = if !review.staged {
            vec!["add", "-A", "--"]
        } else if self.status.oid.is_some() {
            vec!["restore", "--staged", "--"]
        } else {
            vec!["rm", "--cached", "-f", "--ignore-unmatch", "--"]
        };
        args.extend(change.paths(review.staged));
        git(&self.root, &args)?;
        Ok(())
    }
}
#[cfg(test)]
mod tests;
