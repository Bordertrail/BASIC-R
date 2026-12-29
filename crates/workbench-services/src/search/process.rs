//! Pipe handling for the app's pinned search helper. No shell, no user
//! configuration. Drop always reaps this query's own child.
use super::*;
use std::{
    io::{Error, ErrorKind, Read},
    os::fd::AsRawFd,
    process::{Child, Command, Stdio},
    time::Duration,
};

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(super) fn check(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(ErrorKind::Interrupted.into());
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum Format {
    Json,
    Count,
}
const RECORD_LIMIT: usize = 8 * 1024 * 1024;
const DIAGNOSTICS: usize = 4096;

#[derive(Default)]
struct Pending {
    bytes: Vec<u8>,
    checked: usize,
    after_path: bool,
}
impl Pending {
    fn push(
        &mut self,
        fmt: Format,
        chunk: &[u8],
        cancel: &AtomicBool,
        consume: &mut impl FnMut(&[u8]) -> io::Result<bool>,
    ) -> io::Result<bool> {
        self.bytes.extend_from_slice(chunk);
        let mut start = 0;
        loop {
            let path = matches!(fmt, Format::Count) && !self.after_path;
            let delimiter = if path { 0 } else { b'\n' };
            let Some(n) = self.bytes[self.checked..]
                .iter()
                .position(|&v| v == delimiter)
            else {
                break;
            };
            let end = self.checked + n;
            self.checked = end + 1;
            if path {
                self.after_path = true;
                continue;
            }
            check(cancel)?;
            if end - start > RECORD_LIMIT {
                return Err(Error::other("某一行上的正则匹配项过多，请缩小匹配范围。"));
            }
            if !consume(&self.bytes[start..end])? {
                return Ok(false);
            }
            start = self.checked;
            self.after_path = false;
        }
        self.bytes.drain(..start);
        self.checked = self.bytes.len();
        if self.checked > RECORD_LIMIT {
            return Err(Error::other("某一行上的正则匹配项过多，请缩小匹配范围。"));
        }
        Ok(true)
    }
}
pub(super) fn stream(
    mut command: Command,
    fmt: Format,
    cancel: &AtomicBool,
    mut consume: impl FnMut(&[u8]) -> io::Result<bool>,
) -> io::Result<()> {
    check(cancel)?;
    let mut process = Running(
        command
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?,
    );
    let mut stdout = process
        .0
        .stdout
        .take()
        .ok_or_else(|| Error::other("无法读取项目搜索结果"))?;
    let mut stderr = process
        .0
        .stderr
        .take()
        .ok_or_else(|| Error::other("无法读取项目搜索诊断"))?;
    let mut fds = [stdout.as_raw_fd(), stderr.as_raw_fd()].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    let mut pending = Pending::default();
    let mut diagnostic = Vec::new();
    let mut chunk = [0; 8192];
    // Drain both pipes, including after the diagnostic limit. An idle
    // scanner must still notice cancellation promptly on an empty project.
    while fds.iter().any(|f| f.fd >= 0) {
        check(cancel)?;
        // SAFETY: poll receives the exact array length and both descriptors
        // are owned by the live child pipe handles above.
        let count = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 20) };
        if count < 0 {
            let e = Error::last_os_error();
            if e.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if count == 0 {
            continue;
        }
        for (i, fd) in fds.iter_mut().enumerate() {
            if fd.fd < 0 || fd.revents == 0 {
                continue;
            }
            let read = if i == 0 {
                stdout.read(&mut chunk)
            } else {
                stderr.read(&mut chunk)
            };
            match read {
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
                Ok(0) => fd.fd = -1,
                Ok(n) if i == 1 => {
                    diagnostic.extend_from_slice(&chunk[..n.min(DIAGNOSTICS - diagnostic.len())])
                }
                Ok(n) => {
                    if !pending.push(fmt, &chunk[..n], cancel, &mut consume)? {
                        return check(cancel);
                    }
                }
            }
        }
    }
    let status = loop {
        check(cancel)?;
        if let Some(status) = process.0.try_wait()? {
            break status;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    if !(matches!(status.code(), Some(0 | 1)) || status.code() == Some(2) && diagnostic.is_empty())
    {
        let detail = String::from_utf8_lossy(&diagnostic);
        if matches!(fmt, Format::Json) && detail.contains("regex parse error") {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                detail.trim().to_owned(),
            ));
        }
        return Err(Error::other(format!(
            "项目搜索已退出，状态码为 {}。",
            status.code().unwrap_or(-1)
        )));
    }
    if !pending.bytes.is_empty() {
        return Err(Error::new(ErrorKind::InvalidData, "项目搜索结果不完整。"));
    }
    check(cancel)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn records_preserve_split_paths_and_utf8_lines() -> io::Result<()> {
        for (fmt, records) in [
            (Format::Count, ["./中文\n目录/b\x001", "./foo\x001"]),
            (Format::Json, ["{第一行}", "{第二行}"]),
        ] {
            let bytes = format!("{}\n{}\n", records[0], records[1]);
            for width in 1..=bytes.len() {
                let mut parsed = Vec::new();
                let mut pending = Pending::default();
                for chunk in bytes.as_bytes().chunks(width) {
                    assert!(pending.push(fmt, chunk, &AtomicBool::new(false), &mut |r| {
                        parsed.push(String::from_utf8(r.to_vec()).unwrap());
                        Ok(true)
                    })?);
                }
                assert_eq!(parsed, records);
                assert!(pending.bytes.is_empty());
            }
        }
        Ok(())
    }
    #[test]
    fn oversized_record_and_early_stop_are_bounded() -> io::Result<()> {
        let mut pending = Pending::default();
        let cancel = AtomicBool::new(false);
        let mut visited = 0;
        assert!(
            !pending.push(Format::Json, b"one\ntwo\n", &cancel, &mut |_| {
                visited += 1;
                Ok(false)
            })?
        );
        assert_eq!(visited, 1);
        let e = Pending::default()
            .push(
                Format::Json,
                &vec![b'a'; RECORD_LIMIT + 1],
                &cancel,
                &mut |_| unreachable!(),
            )
            .unwrap_err();
        assert!(e.to_string().contains("正则匹配项过多"));
        Ok(())
    }
}
