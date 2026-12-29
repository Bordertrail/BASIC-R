//! All exchanges and unlinks are relative to the opened parent. A moved
//! project or a reused temporary name must never redirect cleanup.
use super::*;
use std::{ffi::OsStr, fs::Metadata, os::fd::FromRawFd};

pub(super) struct Staged<'a> {
    parent: &'a File,
    name: CString,
    pub file: File,
    published: bool,
}

impl<'a> Staged<'a> {
    pub fn new(parent: &'a File) -> io::Result<Self> {
        let name =
            CString::new(format!(".rustworkbench-{}", uuid::Uuid::new_v4().simple())).unwrap();
        // SAFETY: the single-component name and directory outlive openat.
        // O_EXCL also excludes existing symlinks and other directory entries.
        let fd = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                name.as_ptr(),
                libc::O_CREAT | libc::O_EXCL | libc::O_RDWR | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o600 as libc::c_int,
            )
        };
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: openat succeeded and ownership of its fd is transferred once.
        let file = unsafe { File::from_raw_fd(fd) };
        Ok(Self {
            parent,
            name,
            file,
            published: false,
        })
    }

    pub fn name(&self) -> &OsStr {
        OsStr::from_bytes(self.name.as_bytes())
    }

    pub fn verify(&self, expected: &Metadata) -> io::Result<()> {
        if expected.nlink() != 1 || !unchanged(expected, &self.file.metadata()?) {
            return Err(changed());
        }
        verify_name(self.parent, &self.name, expected)
    }

    pub fn confirm_data(&self, expected: &[u8]) -> io::Result<()> {
        use std::os::unix::fs::FileExt;
        if self.file.metadata()?.len() != expected.len() as u64 {
            return Err(changed());
        }
        let mut buf = [0_u8; 32 * 1024];
        let mut offset = 0;
        for bytes in expected.chunks(buf.len()) {
            self.file.read_exact_at(&mut buf[..bytes.len()], offset)?;
            if &buf[..bytes.len()] != bytes {
                return Err(changed());
            }
            offset += bytes.len() as u64;
        }
        Ok(())
    }

    pub fn publish_copy(&mut self, target: &CString) -> io::Result<()> {
        self.rename(target, libc::RENAME_EXCL)
    }

    pub fn publish(&mut self, target: &CString) -> io::Result<()> {
        self.rename(target, libc::RENAME_SWAP)
    }

    fn rename(&mut self, target: &CString, flags: u32) -> io::Result<()> {
        let fd = self.parent.as_raw_fd();
        // SAFETY: both names are single components relative to this open directory.
        let status =
            unsafe { libc::renameatx_np(fd, self.name.as_ptr(), fd, target.as_ptr(), flags) };
        if status != 0 {
            return Err(Error::last_os_error());
        }
        // After a swap this name contains someone else's bytes, and after
        // an exclusive rename it no longer belongs to us.
        // Keep it on every error, including an unwinding callback.
        self.published = true;
        Ok(())
    }

    pub fn remove_displaced(&self, before_read: &Metadata, original: &File) -> io::Result<()> {
        if !self.published
            || before_read.nlink() != 1
            || !unchanged(before_read, &original.metadata()?)
        {
            return Err(Error::other("复核期间保留的文件发生变化"));
        }
        remove_verified(self.parent, &self.name, before_read)
    }

    pub fn recovery_paths(&self, target: &Path) -> (PathBuf, PathBuf) {
        // F_GETPATH is used only for reporting. Do not use a reconstructed path for mutations.
        let mut buf = [0u8; libc::PATH_MAX as usize];
        // SAFETY: buf has the full size required by F_GETPATH.
        let result =
            unsafe { libc::fcntl(self.parent.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) };
        let current = if result == 0 {
            std::ffi::CStr::from_bytes_until_nul(&buf)
                .ok()
                .map(|s| Path::new(OsStr::from_bytes(s.to_bytes())))
        } else {
            None
        };
        let parent = current
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| target.parent().unwrap());
        (
            parent.join(target.file_name().unwrap()),
            parent.join(self.name()),
        )
    }
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        if !self.published
            && let Ok(meta) = self.file.metadata()
        {
            let _ = remove_verified(self.parent, &self.name, &meta);
        }
    }
}

pub(super) fn unchanged(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev()
        && a.ino() == b.ino()
        && a.len() == b.len()
        && a.ctime() == b.ctime()
        && a.ctime_nsec() == b.ctime_nsec()
        && a.mtime() == b.mtime()
        && a.mtime_nsec() == b.mtime_nsec()
        && a.mode() == b.mode()
        && a.nlink() == b.nlink()
        && a.uid() == b.uid()
        && a.gid() == b.gid()
}

pub(super) fn verify_name(parent: &File, name: &CString, expected: &Metadata) -> io::Result<()> {
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: both inputs are alive and stat is read only on success.
    if unsafe {
        libc::fstatat(
            parent.as_raw_fd(),
            name.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return Err(Error::last_os_error());
    }
    let stat = unsafe { stat.assume_init() };
    if stat.st_dev as u64 != expected.dev()
        || stat.st_ino != expected.ino()
        || stat.st_size as u64 != expected.len()
        || u64::from(stat.st_nlink) != expected.nlink()
        || stat.st_ctime != expected.ctime()
        || stat.st_ctime_nsec != expected.ctime_nsec()
        || stat.st_mtime != expected.mtime()
        || stat.st_mtime_nsec != expected.mtime_nsec()
    {
        return Err(changed());
    }
    Ok(())
}

fn remove_verified(parent: &File, name: &CString, expected: &Metadata) -> io::Result<()> {
    verify_name(parent, name, expected)?;
    // SAFETY: the name is a single component and the parent is pinned.
    if unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), 0) } != 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}
