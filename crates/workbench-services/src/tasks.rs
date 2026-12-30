//! Explicitly launched project commands. Only the worker owns and reaps the child.
mod history;
mod log;
use crate::configuration::Task;
pub use history::Record;
pub use log::{Location, Log, LogParser};
use std::{
    collections::VecDeque,
    io::{self, Read},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{MetadataExt, OpenOptionsExt},
            process::{CommandExt, ExitStatusExt},
        },
    },
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const MAX_OUTPUT: usize = 128 * 1024;
#[derive(Debug, Clone, Copy)]
pub struct Completion {
    pub status: i32,
    pub stopped: bool,
}
#[derive(Default)]
struct Control {
    stop: AtomicU8,
    latest: Mutex<Option<Log>>,
}
pub struct Execution {
    control: Arc<Control>,
    worker: Option<thread::JoinHandle<io::Result<Completion>>>,
}
impl Execution {
    pub fn start(root: &Path, task: &Task) -> io::Result<Self> {
        Self::launch(root, task, false)
    }
    pub fn isolated(root: &Path, task: &Task) -> io::Result<Self> {
        Self::launch(root, task, true)
    }
    fn launch(root: &Path, task: &Task, isolated: bool) -> io::Result<Self> {
        let root = root.to_owned();
        let task = task.clone();
        let control = Arc::new(Control::default());
        let state = control.clone();
        let worker = thread::Builder::new()
            .name("project-task".into())
            .spawn(move || run(&root, &task, &state, isolated))?;
        Ok(Self {
            control,
            worker: Some(worker),
        })
    }
    pub fn cancel(&self) {
        self.control.stop.fetch_max(1, Ordering::Release);
    }
    pub fn output(&self) -> Option<Log> {
        self.control.latest.lock().unwrap().take()
    }
    pub fn finished(&self) -> bool {
        self.worker
            .as_ref()
            .is_none_or(thread::JoinHandle::is_finished)
    }
    pub fn join(&mut self) -> io::Result<Completion> {
        self.worker
            .take()
            .ok_or_else(|| io::Error::other("任务已经结束"))?
            .join()
            .map_err(|_| io::Error::other("任务线程中断"))?
    }
}
impl Drop for Execution {
    fn drop(&mut self) {
        self.control.stop.store(2, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
/// Remember the selected directory, not just the path that currently names it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ManagedDirectory {
    dev: u64,
    ino: u64,
}
impl ManagedDirectory {
    fn from_metadata(metadata: std::fs::Metadata) -> io::Result<Self> {
        if !metadata.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        Ok(Self {
            dev: metadata.dev(),
            ino: metadata.ino(),
        })
    }

    pub fn capture(directory: &Path) -> io::Result<Self> {
        if !directory.is_absolute() {
            return Err(io::Error::other("工作目录必须是绝对路径"));
        }
        Self::from_metadata(directory.metadata()?)
    }

    fn checked_script(self, script: &str, label: &str, logical: bool) -> String {
        let mode = if logical { "-L" } else { "-P" };
        // A login profile can move the shell. Check the destination before cd runs
        // chpwd hooks, then check the actual cwd before executing the task.
        let matches_folder = |path| {
            format!(
                r#"builtin zstat -A __basic_r_task_dir +device -- {path} && [[ "${{__basic_r_task_dir[*]}}" = {} ]] &&
builtin zstat -A __basic_r_task_dir +inode -- {path} && [[ "${{__basic_r_task_dir[*]}}" = {} ]]"#,
                self.dev, self.ino
            )
        };
        format!(
            r#"builtin zmodload -F zsh/stat b:zstat &&
{} && builtin cd {mode} -- "$1" && [[ "$PWD" = "$1" ]] && {} ||
{{ builtin print -ru2 -- "{label}目录已更改或无法确认，请重新加载项目"; exit 125; }}
builtin unset __basic_r_task_dir
{{ shift; {script}
}}"#,
            matches_folder(r#""$1""#),
            matches_folder(".")
        )
    }

    /// Launch a service in its physical project root, or Codex in an explicit
    /// terminal directory (which can be a logical path). Verify once during
    /// preparation and again in the actual login shell, after reading its profile.
    pub fn command(
        self,
        root: &Path,
        program: ManagedProgram<'_>,
        isolated: bool,
    ) -> io::Result<String> {
        let path = root
            .to_str()
            .filter(|path| !path.chars().any(char::is_control))
            .ok_or_else(|| io::Error::other("工作目录无效"))?;
        let quote = |value: &str| format!("'{}'", value.replace('\'', r#"'"'"'"#));
        let (script, label) = match program {
            ManagedProgram::Service(script) => (script, "服务"),
            ManagedProgram::Codex(script) => (script, "Codex"),
        };
        if script.trim().is_empty()
            || script
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        {
            return Err(io::Error::other("启动命令无效"));
        }
        let codex = matches!(program, ManagedProgram::Codex(_));
        let current = if codex {
            Self::capture(root)?
        } else {
            if !root.is_absolute() || root.canonicalize()? != root {
                return Err(io::Error::other("服务目录已更改，请重新打开项目"));
            }
            let folder = std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY)
                .open(root)?;
            Self::from_metadata(folder.metadata()?)?
        };
        if current != self {
            return Err(io::Error::other("工作目录已更改，请重新打开项目"));
        }
        let flags = if !isolated {
            "-il"
        } else if codex {
            "-fi"
        } else {
            "-f"
        };
        let mut body = self.checked_script(script, label, codex);
        if codex {
            // Keep the wrapper alive on SIGINT, and return to an ordinary shell
            // after the foreground command exits. A failed cwd check exits instead.
            body = format!(
                "trap : INT\n{body} || :\nbuiltin unset WORKBENCH_CLI WORKBENCH_PROJECT\nexec /bin/zsh {flags}"
            );
        }
        let name = if codex { "codex" } else { "service" };
        Ok(format!(
            "/bin/zsh {flags}c {} rustworkbench-{name} {}",
            quote(&body),
            quote(path)
        ))
    }
}

pub enum ManagedProgram<'a> {
    Service(&'a str),
    Codex(&'a str),
}

fn prepare_shell(
    root: &Path,
    task: &Task,
    directory: &Path,
    folder: &std::fs::File,
    isolated: bool,
) -> io::Result<Command> {
    let mut cmd = Command::new("/bin/zsh");
    if isolated {
        cmd.env_clear()
            .env("HOME", root)
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "en_US.UTF-8");
    }
    cmd.process_group(0)
        .arg(if isolated { "-fc" } else { "-ilc" })
        .arg(
            ManagedDirectory::from_metadata(folder.metadata()?)?.checked_script(
                &task.command,
                "任务",
                false,
            ),
        )
        .arg("rustworkbench-task")
        .arg(directory)
        .stdin(Stdio::null());
    Ok(cmd)
}
fn run(root: &Path, task: &Task, control: &Control, isolated: bool) -> io::Result<Completion> {
    let directory = task.directory_in(root)?;
    if !directory.starts_with(root) || root.canonicalize()? != root {
        return Err(io::Error::other("项目目录已更改，请重新打开项目"));
    }
    let folder = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY)
        .open(&directory)?;
    let (mut input, output) = io::pipe()?;
    let mut cmd = prepare_shell(root, task, &directory, &folder, isolated)?;
    cmd.stdout(output.try_clone()?).stderr(output);
    // Pin the checked directory until fchdir so a renamed parent cannot redirect the child.
    let fd = folder.as_raw_fd();
    unsafe {
        cmd.pre_exec(move || {
            if libc::fchdir(fd) == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        });
    }
    if control.stop.load(Ordering::Acquire) != 0 {
        return Ok(Completion {
            status: 130,
            stopped: true,
        });
    }
    // The pipe owner must never wait for filesystem lookups while a build
    // is running. One waiting snapshot plus the current tail bounds memory.
    thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<(Vec<u8>, bool)>(1);
        let parser = thread::Builder::new()
            .name("task-diagnostics".into())
            .spawn_scoped(scope, || {
                let mut parser = LogParser::new(root, &directory);
                for (bytes, last) in rx {
                    let text = String::from_utf8_lossy(&bytes);
                    if last {
                        let log = parser.finish(&text);
                        *control.latest.lock().unwrap() = Some(log);
                        break;
                    }
                    let log = parser.update(&text);
                    *control.latest.lock().unwrap() = Some(log);
                }
            })?;
        let result = drain(cmd, &mut input, control, tx);
        parser
            .join()
            .map_err(|_| io::Error::other("任务日志线程中断"))?;
        result
    })
}

fn drain(
    mut cmd: Command,
    input: &mut io::PipeReader,
    control: &Control,
    tx: std::sync::mpsc::SyncSender<(Vec<u8>, bool)>,
) -> io::Result<Completion> {
    let mut child = cmd.spawn()?;
    drop(cmd);
    let group = -(child.id() as i32);
    // Drop old bytes from the front without shifting a full log for each
    // chunk. A contiguous UTF-8 view is needed only when a snapshot is sent.
    let mut buffer = VecDeque::with_capacity(MAX_OUTPUT);
    let mut chunk = [0u8; 8192];
    let mut dirty = false;
    let mut eof = false;
    let mut last = Instant::now();
    let mut stopping = None;
    let mut failure = None;
    let status = loop {
        let stop = control.stop.load(Ordering::Acquire);
        if (stop != 0 || failure.is_some()) && stopping.is_none() {
            stopping = Some(Instant::now());
            unsafe {
                libc::kill(group, libc::SIGTERM);
            }
        }
        if let Some(at) = stopping {
            // Keep the leader unreaped until the final signal to prevent PID reuse.
            if stop == 2 || failure.is_some() || at.elapsed() >= Duration::from_secs(2) {
                unsafe {
                    libc::kill(group, libc::SIGKILL);
                }
                break child.wait()?;
            }
        } else if let Some(status) = child.try_wait()? {
            break status;
        }
        if eof {
            thread::sleep(Duration::from_millis(40));
        } else {
            match read_chunk(input, &mut buffer, &mut chunk, 60) {
                Ok(Some(0)) => eof = true,
                Ok(Some(_)) => dirty = true,
                Ok(None) => {}
                Err(e) => failure = Some(e),
            }
        }
        if dirty && last.elapsed() >= Duration::from_millis(120) {
            dirty = tx
                .try_send((buffer.make_contiguous().to_vec(), false))
                .is_err();
            last = Instant::now();
        }
    };
    if let Some(e) = failure {
        return Err(e);
    }
    for _ in 0..128 {
        if !matches!(read_chunk(input,&mut buffer,&mut chunk,0)?,Some(n)if n>0) {
            break;
        }
    }
    if !buffer.is_empty() {
        tx.send((buffer.into(), true))
            .map_err(|_| io::Error::other("任务日志线程中断"))?;
    }
    Ok(Completion {
        status: status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)),
        stopped: stopping.is_some(),
    })
}
fn read_chunk(
    input: &mut io::PipeReader,
    buffer: &mut VecDeque<u8>,
    chunk: &mut [u8],
    timeout: i32,
) -> io::Result<Option<usize>> {
    let mut poll = libc::pollfd {
        fd: input.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let result = unsafe { libc::poll(&mut poll, 1, timeout) };
    if result < 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    if result <= 0 {
        return Ok(None);
    }
    let n = loop {
        match input.read(chunk) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => break result?,
        }
    };
    buffer.drain(..(buffer.len() + n).saturating_sub(MAX_OUTPUT));
    buffer.extend(&chunk[..n]);
    Ok(Some(n))
}
#[cfg(test)]
mod tests;
