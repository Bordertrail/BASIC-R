//! Non-overwriting file mutations. The destination directory is held open
//! across the final operation so a path replacement cannot redirect a write.
pub mod archive;
use super::checked;
use std::{
    ffi::CString,
    fs::{File, OpenOptions},
    io::{self, Error},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

fn component(name: &str) -> io::Result<CString> {
    if name.trim().is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.eq_ignore_ascii_case(".git")
    {
        return Err(Error::other("请输入有效名称，不能操作 Git 元数据"));
    }
    CString::new(name).map_err(Into::into)
}
fn directory(root: &Path, path: &Path) -> io::Result<File> {
    if path.iter().any(|v| v.eq_ignore_ascii_case(".git")) {
        return Err(Error::other("不能操作 Git 元数据"));
    }
    let path = checked(root, path)?;
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY)
        .open(path)
}
pub fn source(root: &Path, item: &Path) -> io::Result<PathBuf> {
    let (parent, name) = split(item)?;
    directory(root, parent)?;
    component(name)?;
    let path = checked(root, item)?;
    let meta = path.symlink_metadata()?;
    if !meta.is_dir() && !meta.is_file() {
        return Err(Error::other("请选择普通文件或目录"));
    }
    Ok(path)
}
/// Bind a confirmation to a particular directory entry. A file with the same
/// name is not necessarily the file the user reviewed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewedEntry {
    item: PathBuf,
    identity: (u64, u64),
    change: (i64, i64),
    modified: (i64, i64),
    size: u64,
}
impl ReviewedEntry {
    pub fn capture(root: &Path, item: &Path) -> io::Result<Self> {
        let path = source(root, item)?;
        let m = path.symlink_metadata()?;
        if !m.is_file() && !m.is_dir() {
            return Err(Error::other("请选择普通文件或目录"));
        }
        Ok(Self {
            item: item.to_owned(),
            identity: (m.dev(), m.ino()),
            change: (m.ctime(), m.ctime_nsec()),
            modified: (m.mtime(), m.mtime_nsec()),
            size: m.size(),
        })
    }
    pub fn verify(&self, root: &Path, item: &Path) -> io::Result<(u64, u64)> {
        if self.item != item || Self::capture(root, item).as_ref().ok() != Some(self) {
            return Err(Error::other(format!(
                "文件已变化，请重新确认，{}",
                self.item.display()
            )));
        }
        Ok(self.identity)
    }
    /// An atomic save replaces the editor's own inode and touches its parent.
    /// Never refresh an unrelated selection or adopt a newly substituted directory.
    pub fn after_editor_save(
        &self,
        root: &Path,
        item: &Path,
        saved: &super::Document,
    ) -> io::Result<Self> {
        if item != self.item || !(item == saved.path || saved.path.parent() == Some(item)) {
            self.verify(root, item)?;
            return Ok(self.clone());
        }
        let refreshed = Self::capture(root, item)?;
        let expected = if item == saved.path {
            saved.identity()
        } else {
            self.identity
        };
        if refreshed.identity != expected
            || !saved.same_baseline(&super::Document::read(root, &saved.path)?)
        {
            return Err(Error::other("保存后目标已变化，请重新确认"));
        }
        Ok(refreshed)
    }
    pub fn rename(&self, root: &Path, item: &Path, name: &str) -> io::Result<PathBuf> {
        let expected = self.verify(root, item)?;
        move_between(root, item, root, split(item)?.0, name, Some(expected))
    }
}

fn split(path: &Path) -> io::Result<(&Path, &str)> {
    path.parent()
        .zip(path.file_name().and_then(|v| v.to_str()))
        .ok_or_else(|| Error::other("不能操作项目根目录或无效路径"))
}

pub fn create(root: &Path, folder: &Path, name: &str, is_dir: bool) -> io::Result<PathBuf> {
    let target = directory(root, folder)?;
    let leaf = component(name)?;
    // SAFETY: target and leaf remain live, and the exclusive create never follows a link.
    if is_dir {
        if unsafe { libc::mkdirat(target.as_raw_fd(), leaf.as_ptr(), 0o777) } != 0 {
            return Err(Error::last_os_error());
        }
    } else {
        let fd = unsafe {
            libc::openat(
                target.as_raw_fd(),
                leaf.as_ptr(),
                libc::O_CREAT | libc::O_EXCL | libc::O_WRONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
                0o666 as libc::c_int,
            )
        };
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        drop(unsafe { File::from_raw_fd(fd) });
    }
    Ok(folder.join(name))
}
fn publish(from: &File, old: &str, to: &File, new: &str) -> io::Result<()> {
    let old = component(old)?;
    let new = component(new)?;
    // SAFETY: both names are single components and both directory FDs are held.
    if unsafe {
        libc::renameatx_np(
            from.as_raw_fd(),
            old.as_ptr(),
            to.as_raw_fd(),
            new.as_ptr(),
            libc::RENAME_EXCL,
        )
    } != 0
    {
        return Err(Error::last_os_error());
    }
    Ok(())
}
fn validate_destination(src: &Path, dest: &Path) -> io::Result<()> {
    let original = src.symlink_metadata()?;
    if original.is_dir() {
        for path in dest.ancestors() {
            let m = path.metadata()?;
            if (m.dev(), m.ino()) == (original.dev(), original.ino()) {
                return Err(Error::other("文件夹不能移入或复制到自身"));
            }
        }
    }
    Ok(())
}
pub fn move_item(root: &Path, item: &Path, folder: &Path, name: &str) -> io::Result<PathBuf> {
    move_between(root, item, root, folder, name, None)
}
pub fn move_between(
    origin: &Path,
    item: &Path,
    root: &Path,
    folder: &Path,
    name: &str,
    expected: Option<(u64, u64)>,
) -> io::Result<PathBuf> {
    move_reviewed(origin, item, root, folder, name, expected, None)
}
pub(super) fn move_reviewed(
    origin: &Path,
    item: &Path,
    root: &Path,
    folder: &Path,
    name: &str,
    expected: Option<(u64, u64)>,
    target_identity: Option<(u64, u64)>,
) -> io::Result<PathBuf> {
    let src = source(origin, item)?;
    let (parent, old) = split(item)?;
    let from = directory(origin, parent)?;
    let to = directory(root, folder)?;
    validate_destination(&src, &root.join(folder))?;
    let target = folder.join(name);
    component(name)?;
    if let Some(id) = target_identity {
        let m = to.metadata()?;
        if (m.dev(), m.ino()) != id {
            return Err(Error::other("目标目录已经变化"));
        }
    }
    if let Some(expected) = expected {
        let leaf = component(old)?;
        let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
        // Inspect the same directory entry that renameatx_np will use.
        // SAFETY: both descriptor and CString stay live and a successful call
        // initializes stat. The selected leaf is never followed.
        let entry = unsafe {
            if libc::fstatat(
                from.as_raw_fd(),
                leaf.as_ptr(),
                st.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            ) != 0
            {
                return Err(Error::last_os_error());
            }
            st.assume_init()
        };
        if (entry.st_dev as u64, entry.st_ino) != expected {
            return Err(Error::other("剪切的文件已经变化"));
        }
    }
    if root.join(&target) != src {
        publish(&from, old, &to, name)?
    }
    Ok(target)
}
#[derive(Clone, Copy)]
pub enum CopyNames {
    Chinese,
    English,
}
impl CopyNames {
    pub fn duplicate(self, root: &Path, item: &Path) -> io::Result<PathBuf> {
        let src = source(root, item)?;
        self.stage(root, &src, split(item)?.0, true)
    }
    pub fn paste(self, root: &Path, src: &Path, folder: &Path) -> io::Result<PathBuf> {
        // Resolve parent aliases supplied by Finder, but never follow the selected leaf.
        let (parent, name) = split(src)?;
        let normalized = parent.canonicalize()?.join(name);
        self.stage(root, &normalized, folder, false)
    }
    fn stage(self, root: &Path, src: &Path, folder: &Path, duplicate: bool) -> io::Result<PathBuf> {
        let meta = src.symlink_metadata()?;
        if !meta.is_dir() && !meta.is_file() {
            return Err(Error::other("请选择普通文件或目录"));
        }
        let (_, name) = split(src)?;
        component(name)?;
        let to = directory(root, folder)?;
        let dest = root.join(folder);
        validate_destination(src, &dest)?;
        let suffix = if meta.is_dir() {
            ""
        } else {
            src.extension()
                .and_then(|v| v.to_str())
                .filter(|s| !s.is_empty())
                .map_or("", |s| &name[name.len() - s.len() - 1..])
        };
        let stem = &name[..name.len() - suffix.len()];
        let stage = tempfile::Builder::new()
            .prefix(".workbench-copy-")
            .tempdir_in(&dest)?;
        let staged = stage.path().join("item");
        let a = CString::new(src.as_os_str().as_encoded_bytes())?;
        let b = CString::new(staged.as_os_str().as_encoded_bytes())?;
        // macOS copyfile preserves extended attributes. Never dereference links.
        let flags = libc::COPYFILE_ACL
            | libc::COPYFILE_STAT
            | libc::COPYFILE_XATTR
            | libc::COPYFILE_DATA
            | libc::COPYFILE_RECURSIVE
            | libc::COPYFILE_NOFOLLOW
            | libc::COPYFILE_EXCL;
        if unsafe { libc::copyfile(a.as_ptr(), b.as_ptr(), std::ptr::null_mut(), flags) } != 0 {
            return Err(Error::last_os_error());
        }
        let from = File::open(stage.path())?;
        let label = match self {
            Self::Chinese => "副本",
            Self::English => "copy",
        };
        for i in u64::from(duplicate).. {
            let candidate = match i {
                0 => name.to_owned(),
                1 => format!("{stem} {label}{suffix}"),
                _ => format!("{stem} {label} {i}{suffix}"),
            };
            match publish(&from, "item", &to, &candidate) {
                Ok(()) => return Ok(folder.join(candidate)),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
        unreachable!()
    }
}

#[cfg(test)]
fn duplicate(root: &Path, item: &Path) -> io::Result<PathBuf> {
    CopyNames::Chinese.duplicate(root, item)
}
#[cfg(test)]
fn copy_into(root: &Path, src: &Path, folder: &Path) -> io::Result<PathBuf> {
    CopyNames::Chinese.paste(root, src, folder)
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn confirmation_rejects_replacement_and_in_place_changes() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let file = Path::new("提示.txt");
        fs::write(root.join(file), "before")?;
        let entry = ReviewedEntry::capture(&root, file)?;
        fs::write(root.join(file), "after")?;
        assert!(entry.verify(&root, file).is_err());
        let entry = ReviewedEntry::capture(&root, file)?;
        fs::rename(root.join(file), root.join("backup"))?;
        fs::write(root.join(file), "after")?;
        assert!(entry.rename(&root, file, "other").is_err());
        assert!(entry.verify(&root, Path::new("backup")).is_err());
        assert_eq!(fs::read_to_string(root.join(file))?, "after");
        assert!(!root.join("other").exists());
        let fresh = ReviewedEntry::capture(&root, file)?;
        assert_eq!(fresh.rename(&root, file, "other")?, Path::new("other"));
        Ok(())
    }
    #[test]
    fn review_can_follow_only_the_confirmed_save_and_its_parent() -> io::Result<()> {
        use super::super::Document;
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let dir = Path::new("dir");
        let file = Path::new("dir/draft.md");
        let other = Path::new("dir/other");
        fs::create_dir(root.join(dir))?;
        fs::write(root.join(file), "old")?;
        fs::write(root.join(other), "first")?;
        let folder = ReviewedEntry::capture(&root, dir)?;
        let older = ReviewedEntry::capture(&root, file)?;
        let sibling = ReviewedEntry::capture(&root, other)?;
        let saved = Document::read(&root, file)?.save(&root, "new")?;
        assert_eq!(
            older
                .after_editor_save(&root, file, &saved)?
                .verify(&root, file)?,
            saved.identity()
        );
        folder
            .after_editor_save(&root, dir, &saved)?
            .verify(&root, dir)?;
        fs::write(root.join(other), "changed")?;
        assert!(sibling.after_editor_save(&root, other, &saved).is_err());
        fs::write(root.join(file), "outside")?;
        assert!(older.after_editor_save(&root, file, &saved).is_err());
        fs::rename(root.join(dir), root.join("moved"))?;
        fs::create_dir(root.join(dir))?;
        fs::hard_link(root.join("moved/draft.md"), root.join(file))?;
        fs::write(root.join(file), "new")?;
        assert!(folder.after_editor_save(&root, dir, &saved).is_err());
        Ok(())
    }
    #[test]
    fn finder_alias_keeps_leaf_and_uses_the_active_language() -> io::Result<()> {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let dir = Path::new("files");
        fs::create_dir(root.join(dir))?;
        symlink(root.join(dir), root.join("alias"))?;
        fs::write(root.join("files/data.tar.gz"), "source")?;
        symlink("missing", root.join("files/data.tar copy.gz"))?;
        let alias = root.join("alias/data.tar.gz");
        let names = CopyNames::English;
        let second = names.paste(&root, &alias, dir)?;
        assert_eq!(second, dir.join("data.tar copy 2.gz"));
        assert_eq!(fs::read_to_string(root.join(second))?, "source");
        assert_eq!(
            names.duplicate(&root, Path::new("files/data.tar.gz"))?,
            dir.join("data.tar copy 3.gz")
        );
        assert_eq!(
            fs::read_link(root.join("files/data.tar copy.gz"))?,
            Path::new("missing")
        );
        assert!(names.paste(&root, &root.join("alias"), dir).is_err());
        assert!(
            names
                .paste(&root, &root.join("alias/data.tar copy.gz"), dir)
                .is_err()
        );
        fs::create_dir(root.join("files/data.set"))?;
        assert_eq!(
            names.duplicate(&root, Path::new("files/data.set"))?,
            dir.join("data.set copy")
        );
        Ok(())
    }
    #[test]
    fn protected_and_exclusive() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let base = Path::new("");
        for name in ["", "..", "/tmp", "one/two", ".GiT", "a\0b", "  "] {
            assert!(create(&root, base, name, false).is_err())
        }
        let folder = create(&root, base, "中文", true)?;
        let a = create(&root, &folder, "a.txt", false)?;
        fs::write(root.join(&a), "原始")?;
        let b = create(&root, &folder, "b.txt", false)?;
        assert!(move_item(&root, &b, &folder, "a.txt").is_err());
        assert!(source(&root, base).is_err());
        assert!(copy_into(&root, &root.join(&folder), &folder).is_err());
        assert!(move_item(&root, &folder, &folder, "other").is_err());
        assert_eq!(duplicate(&root, &a)?, folder.join("a 副本.txt"));
        assert_eq!(duplicate(&root, &a)?, folder.join("a 副本 2.txt"));
        let target = move_item(&root, &b, base, "new.txt")?;
        assert!(root.join(target).is_file());
        let cloned = duplicate(&root, &folder)?;
        assert_eq!(fs::read_to_string(root.join(cloned).join("a.txt"))?, "原始");
        assert_eq!(fs::read_to_string(root.join(a))?, "原始");
        Ok(())
    }
}

#[cfg(test)]
mod transfer_tests {
    use super::*;
    use std::fs;
    fn projects() -> io::Result<(tempfile::TempDir, PathBuf, PathBuf)> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let (left, right) = (root.join("left"), root.join("right"));
        fs::create_dir(&left)?;
        fs::create_dir(&right)?;
        Ok((tmp, left, right))
    }
    #[test]
    fn case_and_collisions() -> io::Result<()> {
        let (_tmp, left, _) = projects()?;
        let folder = create(&left, Path::new(""), "docs", true)?;
        let original = create(&left, &folder, "readme.md", false)?;
        fs::write(left.join(&original), "original")?;
        let renamed = move_item(&left, &original, &folder, "README.md")?;
        assert_eq!(
            fs::read_dir(left.join(&folder))?
                .next()
                .unwrap()?
                .file_name(),
            "README.md"
        );
        let existing = create(&left, &folder, "existing.md", false)?;
        fs::write(left.join(&existing), "keep")?;
        assert!(move_item(&left, &renamed, &folder, "existing.md").is_err());
        assert!(create(&left, &folder, "existing.md", false).is_err());
        assert!(create(&left, Path::new(""), "docs", true).is_err());
        assert_eq!(fs::read(left.join(renamed))?, b"original");
        assert_eq!(fs::read(left.join(existing))?, b"keep");
        Ok(())
    }
    #[test]
    fn hidden_binary() -> io::Result<()> {
        let (_tmp, left, right) = projects()?;
        let data = [0, 150, 200, 0, 10];
        fs::write(left.join(".env"), data)?;
        fs::write(right.join(".env"), "keep")?;
        let pasted = copy_into(&right, &left.join(".env"), Path::new(""))?;
        assert_eq!(pasted, Path::new(".env 副本"));
        let dup = duplicate(&right, &pasted)?;
        assert_ne!(dup, pasted);
        for path in [right.join(dup), right.join(pasted), left.join(".env")] {
            assert_eq!(fs::read(path)?, data);
        }
        assert_eq!(fs::read(right.join(".env"))?, b"keep");
        Ok(())
    }
    #[test]
    fn partial_and_replacement() -> io::Result<()> {
        let (_tmp, left, right) = projects()?;
        fs::create_dir(left.join("docs"))?;
        fs::write(left.join("docs/setup.md"), "setup")?;
        fs::write(left.join("existing"), "move")?;
        fs::write(right.join("existing"), "keep")?;
        let transfer = |name: &str, id| {
            move_between(
                &left,
                Path::new(name),
                &right,
                Path::new(""),
                name,
                Some(id),
            )
        };
        let identity = |name: &str| {
            let m = left.join(name).metadata().unwrap();
            (m.dev(), m.ino())
        };
        transfer("docs", identity("docs"))?;
        let id = identity("existing");
        assert!(transfer("existing", id).is_err());
        assert!(!left.join("docs").exists());
        assert_eq!(fs::read(right.join("docs/setup.md"))?, b"setup");
        assert_eq!(fs::read(right.join("existing"))?, b"keep");
        fs::rename(right.join("existing"), right.join("saved"))?;
        fs::rename(left.join("existing"), left.join("saved"))?;
        fs::write(left.join("existing"), "new")?;
        assert!(transfer("existing", id).is_err());
        assert_eq!(fs::read(left.join("existing"))?, b"new");
        Ok(())
    }
    #[test]
    fn escapes_and_recursion() -> io::Result<()> {
        let (_tmp, left, right) = projects()?;
        let base = Path::new("");
        fs::create_dir_all(left.join("docs/nested"))?;
        std::os::unix::fs::symlink(&right, left.join("link"))?;
        assert!(create(&left, base, "../escape", false).is_err());
        assert!(create(&left, Path::new("link"), "escape", false).is_err());
        assert!(create(&left, base, ".git", false).is_err());
        assert!(move_item(&left, base, base, "moved").is_err());
        assert!(
            move_between(
                &left,
                Path::new("docs"),
                &left.join("docs/nested"),
                base,
                "docs",
                None
            )
            .is_err()
        );
        assert!(copy_into(&right, &left.join("link"), base).is_err());
        Ok(())
    }
}
