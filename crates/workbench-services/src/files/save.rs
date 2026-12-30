//! macOS atomic exchange leaves the displaced inode available for verification.
mod staging;
use super::*;
use staging::Staged;
use std::{ffi::CString, fs::File, io::Write, os::fd::AsRawFd, os::unix::ffi::OsStrExt};

struct SaveLock<'a>(&'a File);

impl<'a> SaveLock<'a> {
    fn acquire(file: &'a File) -> io::Result<Self> {
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(std::fs::TryLockError::WouldBlock) => {
                Err(Error::new(ErrorKind::WouldBlock, "文件正在被其他进程写入"))
            }
            Err(std::fs::TryLockError::Error(error)) => Err(error),
        }
    }
}

impl Drop for SaveLock<'_> {
    fn drop(&mut self) {
        // A concurrent fork can keep a duplicate open until exec. Closing
        // our descriptor alone would leave a failed save locked meanwhile.
        let _ = self.0.unlock();
    }
}

/// The swap succeeded, but postconditions could not be proven. A second swap
/// could displace another writer, so leave both names untouched for review.
#[derive(Debug)]
pub struct SaveRecovery {
    pub target: PathBuf,
    pub backup: PathBuf,
    cause: Error,
}
impl std::fmt::Display for SaveRecovery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "已替换文件，但未能确认保存结果。请在再次保存前核对两个版本。\n当前路径：{}\n交换时保留的路径：{}\n原因：{}",
            self.target.display(),
            self.backup.display(),
            self.cause
        )
    }
}
impl std::error::Error for SaveRecovery {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}
fn changed() -> Error {
    Error::other("磁盘文件已变更，未保存。请比较或重新加载。")
}

#[derive(Clone, Copy, PartialEq)]
enum SaveStep {
    Write,
    SyncFile,
    Prepared,
    Exchange,
    SyncDirectory,
    Cleanup,
}

impl Document {
    pub fn same_baseline(&self, other: &Self) -> bool {
        self.identity == other.identity && self.bytes == other.bytes && self.path == other.path
    }

    pub(crate) fn encode(&self, text: &str) -> io::Result<Vec<u8>> {
        if self.viewer.is_some() {
            return Err(Error::other("只读预览不能保存到文件"));
        }
        if text.contains('\0') {
            return Err(Error::other("不能保存包含空字符的文本"));
        }
        if text.len() > MAX_TEXT {
            return Err(Error::other("文件超过 2 MiB"));
        }
        let mut data = Vec::with_capacity(text.len());
        if self.bom {
            data.extend_from_slice(b"\xef\xbb\xbf");
        }
        if self.crlf {
            data.extend_from_slice(text.replace("\r\n", "\n").replace('\n', "\r\n").as_bytes());
        } else {
            data.extend_from_slice(text.as_bytes());
        }
        if data.len() > MAX_TEXT {
            return Err(Error::other("编码后文件超过 2 MiB"));
        }
        Ok(data)
    }

    /// Export the current draft to a user-chosen, new file. This never
    /// changes the source baseline or grants permission to replace any name.
    pub fn save_copy(&self, destination: &Path, text: &str) -> io::Result<()> {
        if !destination.is_absolute()
            || destination
                .components()
                .any(|c| matches!(c, Component::ParentDir))
        {
            return Err(Error::new(ErrorKind::InvalidInput, "请选择完整的文件路径"));
        }
        let parent = destination.parent().ok_or_else(changed)?;
        let target = CString::new(destination.file_name().ok_or_else(changed)?.as_bytes())
            .map_err(|_| changed())?;
        let bytes = self.encode(text)?;
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY)
            .open(parent)?;
        let mut temp = Staged::new(&directory)?;
        temp.file.write_all(&bytes)?;
        temp.file.sync_all()?;
        let meta = temp.file.metadata()?;
        temp.confirm_data(&bytes)?;
        let current_parent = parent.symlink_metadata()?;
        let pinned = directory.metadata()?;
        if (current_parent.dev(), current_parent.ino()) != (pinned.dev(), pinned.ino()) {
            return Err(changed());
        }
        temp.verify(&meta)?;
        temp.publish_copy(&target)?;
        let verify = || -> io::Result<()> {
            directory.sync_all()?;
            let published = temp.file.metadata()?;
            let saved = Document::read(parent, Path::new(destination.file_name().unwrap()))?;
            if saved.identity != (meta.dev(), meta.ino()) || saved.bytes.as_slice() != bytes {
                return Err(changed());
            }
            staging::verify_name(&directory, &target, &published)
        };
        verify().map_err(|cause| {
            Error::other(format!(
                "已写入副本，但未能确认保存结果。请核对 {}。{cause}",
                temp.recovery_paths(destination).0.display()
            ))
        })
    }

    pub fn save(&self, root: &Path, text: &str) -> io::Result<Self> {
        self.save_with(root, text, |_, _| Ok(()))
    }

    fn save_with(
        &self,
        root: &Path,
        text: &str,
        checkpoint: impl Fn(SaveStep, &File) -> io::Result<()>,
    ) -> io::Result<Self> {
        let data = self.encode(text)?;
        let path = checked(root, &self.path)?;
        let parent = path.parent().ok_or_else(changed)?;
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY)
            .open(parent)?;
        let original = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
            .open(&path)?;
        let meta = original.metadata()?;
        if !meta.is_file() || (meta.dev(), meta.ino()) != self.identity {
            return Err(changed());
        }
        if meta.nlink() != 1 || meta.permissions().readonly() || meta.mode() & 0o6000 != 0 {
            return Err(Error::other("无法安全替换只读、硬链接或特殊权限文件"));
        }
        let _lock = SaveLock::acquire(&original)?;
        let mut temp = Staged::new(&directory)?;
        checkpoint(SaveStep::Write, &temp.file)?;
        temp.file.write_all(&data)?;
        // Copy file permissions, ACLs and extended attributes while both descriptors are live.
        let status = unsafe {
            libc::fcopyfile(
                original.as_raw_fd(),
                temp.file.as_raw_fd(),
                std::ptr::null_mut(),
                libc::COPYFILE_METADATA,
            )
        };
        if status != 0 {
            return Err(Error::last_os_error());
        }
        temp.file.set_modified(std::time::SystemTime::now())?;
        checkpoint(SaveStep::SyncFile, &temp.file)?;
        temp.file.sync_all()?;
        let new = temp.file.metadata()?;
        checkpoint(SaveStep::Prepared, &temp.file)?;
        if (new.uid(), new.gid(), new.mode()) != (meta.uid(), meta.gid(), meta.mode()) {
            return Err(Error::other("无法保留原始文件权限"));
        }
        let name = |p: &Path| {
            CString::new(p.file_name().ok_or_else(changed)?.as_bytes()).map_err(|_| changed())
        };
        let target = name(&path)?;
        temp.confirm_data(&data)?;
        let verified = Document::read(root, &self.path)?;
        let current = original.metadata()?;
        let current_parent = parent.symlink_metadata()?;
        let pinned = directory.metadata()?;
        if !self.same_baseline(&verified)
            || !staging::unchanged(&meta, &current)
            || (current_parent.dev(), current_parent.ino()) != (pinned.dev(), pinned.ino())
        {
            return Err(changed());
        }
        staging::verify_name(&directory, &target, &current)?;
        temp.verify(&new)?;
        checkpoint(SaveStep::Exchange, &temp.file)?;
        temp.publish(&target)?;
        let verify = || -> io::Result<Document> {
            checkpoint(SaveStep::SyncDirectory, &directory)?;
            directory.sync_all()?;
            let previous_version = original.metadata()?;
            let saved_version = temp.file.metadata()?;
            let displaced = Document::read(parent, Path::new(temp.name()))?;
            let next = Document::read(root, &self.path)?;
            if displaced.identity != self.identity
                || displaced.bytes != self.bytes
                || next.identity != (new.dev(), new.ino())
                || next.bytes.as_slice() != data
            {
                return Err(Error::other("交换期间检测到文件内容或身份变化"));
            }
            checkpoint(SaveStep::Cleanup, &original)?;
            staging::verify_name(&directory, &target, &saved_version)?;
            temp.remove_displaced(&previous_version, &original)?;
            Ok(next)
        };
        verify().map_err(|cause| {
            let (target, backup) = temp.recovery_paths(&path);
            Error::other(SaveRecovery {
                target,
                backup,
                cause,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    fn fixture() -> io::Result<(tempfile::TempDir, PathBuf, Document)> {
        let temp = tempfile::tempdir()?;
        fixture_in(temp)
    }

    fn fixture_in(temp: tempfile::TempDir) -> io::Result<(tempfile::TempDir, PathBuf, Document)> {
        let root = temp.path().canonicalize()?;
        let path = Path::new("示例.sh");
        fs::write(root.join(path), "\u{feff}echo 你好\r\n")?;
        fs::set_permissions(root.join(path), fs::Permissions::from_mode(0o750))?;
        let doc = Document::read(&root, path)?;
        Ok((temp, root, doc))
    }

    fn only_staging_file(dir: &Path) -> io::Result<PathBuf> {
        let mut entries = fs::read_dir(dir)?
            .filter_map(Result::ok)
            .filter(|e| e.file_name().as_bytes().starts_with(b".rustworkbench-"));
        let path = entries
            .next()
            .expect("expected one hidden recovery file")
            .path();
        assert!(entries.next().is_none());
        Ok(path)
    }

    #[test]
    fn exports_a_private_draft_without_replacing_existing_files_or_links() -> io::Result<()> {
        use std::os::unix::fs::symlink;
        let (_dir, root, doc) = fixture()?;
        let path = root.join(&doc.path);
        let destination = root.join("新目录");
        fs::create_dir(&destination)?;
        fs::write(&path, "external")?;
        let copy = destination.join("副本 🌿.sh");
        doc.save_copy(&copy, "草稿😀\n")?;
        assert_eq!(fs::read(&copy)?, doc.encode("草稿😀\n")?);
        assert_eq!(copy.metadata()?.mode() & 0o777, 0o600);
        assert_eq!(
            doc.save_copy(&copy, "different").unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        assert_eq!(
            doc.save_copy(&path, "new").unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        let link = destination.join("alias");
        symlink(&path, &link)?;
        assert!(doc.save_copy(&link, "other").is_err());
        symlink(&destination, root.join("linked"))?;
        assert!(doc.save_copy(&root.join("linked/file"), "new").is_err());
        assert!(doc.save_copy(Path::new("relative"), "draft").is_err());
        assert!(
            doc.save_copy(&destination.join("invalid"), "nul\0")
                .is_err()
        );
        assert_eq!(fs::read(&path)?, b"external");
        assert_eq!(fs::read(&copy)?, doc.encode("草稿😀\n")?);
        assert_eq!(fs::read_dir(&destination)?.count(), 2);
        Ok(())
    }

    #[test]
    fn staged_bytes_must_match_even_before_the_version_is_sampled() -> io::Result<()> {
        let (_dir, root, doc) = fixture()?;
        let result = doc.save_with(&root, "new", |step, _| {
            if step == SaveStep::SyncFile {
                fs::write(only_staging_file(&root)?, "\u{feff}OLD")?;
            }
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read(root.join(&doc.path))?, doc.bytes.as_slice());
        Ok(())
    }

    #[test]
    fn interrupted_disk_exchange() -> io::Result<()> {
        use std::{os::unix::process::ExitStatusExt, process::Command};
        const CHILD: &str = "WB_ISOLATED_SAVE_INTERRUPTION_STEP";
        const TEXT: &str = "新版 😀 e\u{301}\n";
        let points = [
            SaveStep::Write,
            SaveStep::SyncFile,
            SaveStep::Prepared,
            SaveStep::Exchange,
            SaveStep::SyncDirectory,
            SaveStep::Cleanup,
        ];
        if let Ok(raw) = std::env::var(CHILD) {
            let point = points[raw.parse::<usize>().unwrap()];
            let (_temp, root, doc) = fixture_in(tempfile::tempdir_in(std::env::current_dir()?)?)?;
            doc.save_with(&root, TEXT, |step, mut file| {
                if step == point {
                    if step == SaveStep::Write {
                        file.write_all(b"partial")?;
                    }
                    // An abrupt child-only exit: no unwinding, no destructors, no cleanup.
                    unsafe { libc::raise(libc::SIGKILL) };
                    unreachable!("child survived its own SIGKILL");
                }
                Ok(())
            })?;
            panic!("save returned before the selected checkpoint");
        }
        for (i, point) in points.into_iter().enumerate() {
            let sandbox = tempfile::tempdir()?;
            let output = Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "files::save::tests::interrupted_disk_exchange",
                    "--nocapture",
                ])
                .current_dir(sandbox.path())
                .env(CHILD, i.to_string())
                .output()?;
            assert_eq!(
                output.status.signal(),
                Some(libc::SIGKILL),
                "point={i} {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let root = fs::read_dir(sandbox.path())?
                .next()
                .unwrap()?
                .path()
                .canonicalize()?;
            let name = Path::new("示例.sh");
            let stage = only_staging_file(&root)?;
            let persisted = Document::read(&root, name)?;
            let before = "\u{feff}echo 你好\r\n".as_bytes();
            let after = "\u{feff}新版 😀 e\u{301}\r\n".as_bytes();
            let swapped = matches!(point, SaveStep::SyncDirectory | SaveStep::Cleanup);
            assert_eq!(
                persisted.bytes.as_slice(),
                if swapped { after } else { before }
            );
            assert_eq!(root.join(name).metadata()?.mode() & 0o777, 0o750);
            let retained = fs::read(&stage)?;
            assert_eq!(
                retained,
                if swapped {
                    before
                } else if point == SaveStep::Write {
                    b"partial"
                } else {
                    after
                }
            );
            if point == SaveStep::Write {
                assert_eq!(stage.metadata()?.mode() & 0o077, 0);
            }
            // A terminated owner must not retain a lock or prevent the next save.
            assert_eq!(persisted.save(&root, "下次保存\n")?.text, "下次保存\n");
            assert_eq!(fs::read(&stage)?, retained);
            assert_eq!(fs::read_dir(&root)?.count(), 2);
        }
        Ok(())
    }

    #[test]
    fn staging_name_reused_before_publish_keeps_the_other_file() -> io::Result<()> {
        for point in [SaveStep::Write, SaveStep::Prepared] {
            let (_temp, root, doc) = fixture()?;
            let result = doc.save_with(&root, "draft", |step, _| {
                if step == point {
                    let staging = only_staging_file(&root)?;
                    fs::rename(&staging, root.join("moved"))?;
                    fs::write(staging, b"third party")?;
                    if step == SaveStep::Write {
                        return Err(Error::from_raw_os_error(libc::ENOSPC));
                    }
                }
                Ok(())
            });
            assert!(result.is_err());
            assert_eq!(fs::read(only_staging_file(&root)?)?, b"third party");
            assert_eq!(fs::read(root.join(&doc.path))?, doc.bytes.as_slice());
        }
        Ok(())
    }

    #[test]
    fn late_writes_before_cleanup_keep_both_paths() -> io::Result<()> {
        for update_main in [false, true] {
            let (_temp, root, doc) = fixture()?;
            let target = root.join(&doc.path);
            let failure = doc
                .save_with(&root, "draft", |step, _| {
                    if step == SaveStep::Cleanup {
                        let path = if update_main {
                            target.clone()
                        } else {
                            only_staging_file(&root)?
                        };
                        fs::write(path, b"external change after verification")?;
                    }
                    Ok(())
                })
                .unwrap_err();
            let kept = failure
                .get_ref()
                .unwrap()
                .downcast_ref::<SaveRecovery>()
                .unwrap();
            assert_eq!(kept.target, target);
            if update_main {
                assert_eq!(fs::read(&kept.backup)?, doc.bytes.as_slice());
                assert_eq!(
                    fs::read(&kept.target)?,
                    b"external change after verification"
                );
            } else {
                assert_eq!(
                    fs::read(&kept.backup)?,
                    b"external change after verification"
                );
                assert_eq!(fs::read(&kept.target)?, doc.encode("draft")?);
            }
        }
        Ok(())
    }

    #[test]
    fn parent_moved_during_save_never_cleans_a_replacement_directory() -> io::Result<()> {
        for point in [SaveStep::Prepared, SaveStep::SyncDirectory] {
            let sandbox = tempfile::tempdir()?;
            let (_temp, root, doc) = fixture_in(tempfile::tempdir_in(sandbox.path())?)?;
            let moved = root.with_file_name("移动后");
            let result = doc
                .save_with(&root, "draft", |step, _| {
                    if step == point {
                        let stage = only_staging_file(&root)?;
                        fs::rename(&root, &moved)?;
                        fs::create_dir(&root)?;
                        fs::write(stage, b"replacement")?;
                        fs::write(root.join(&doc.path), b"original path reused")?;
                    }
                    Ok(())
                })
                .unwrap_err();
            assert_eq!(fs::read(only_staging_file(&root)?)?, b"replacement");
            assert_eq!(fs::read(root.join(&doc.path))?, b"original path reused");
            if point == SaveStep::Prepared {
                assert_eq!(fs::read(moved.join(&doc.path))?, doc.bytes.as_slice());
                assert_eq!(fs::read_dir(&moved)?.count(), 1);
            } else {
                let saved = result
                    .get_ref()
                    .unwrap()
                    .downcast_ref::<SaveRecovery>()
                    .unwrap();
                assert_eq!(saved.target, moved.join(&doc.path));
                assert_eq!(fs::read(&saved.target)?, doc.encode("draft")?);
                assert_eq!(fs::read(&saved.backup)?, doc.bytes.as_slice());
            }
        }
        Ok(())
    }

    #[test]
    fn saves_bom_crlf_permissions_and_refreshes_baseline() -> io::Result<()> {
        let (_temp, root, doc) = fixture()?;
        let next = doc.save(&root, "echo 中文😀\n")?;
        assert_eq!(next.bytes.as_slice(), "\u{feff}echo 中文😀\r\n".as_bytes());
        assert_eq!(root.join(&doc.path).metadata()?.mode() & 0o777, 0o750);
        assert_eq!(next.save(&root, "next\n")?.text, "next\n");
        assert_eq!(fs::read_dir(root)?.count(), 1);
        Ok(())
    }
    #[test]
    fn stale_bytes_and_identical_replacement_are_rejected() -> io::Result<()> {
        let (_temp, root, doc) = fixture()?;
        let file = root.join(&doc.path);
        fs::write(&file, "external")?;
        assert!(doc.save(&root, "draft").is_err());
        assert_eq!(fs::read(&file)?, b"external");
        fs::write(root.join("other"), doc.bytes.as_slice())?;
        fs::rename(root.join("other"), &file)?;
        assert!(doc.save(&root, "draft").is_err());
        assert_eq!(fs::read(&file)?, doc.bytes.as_slice());
        Ok(())
    }
    #[test]
    fn save_lock_releases_with_duplicate_open_and_respects_other_writer() -> io::Result<()> {
        let (_temp, root, doc) = fixture()?;
        let path = root.join(&doc.path);
        let before = fs::read(&path)?;
        let duplicate = {
            let file = OpenOptions::new().read(true).write(true).open(&path)?;
            let _lock = SaveLock::acquire(&file)?;
            let duplicate = file.try_clone()?;
            for _ in 0..2 {
                let refused = doc.save(&root, "不能写入").unwrap_err();
                assert_eq!(refused.kind(), ErrorKind::WouldBlock);
                assert_eq!(fs::read(&path)?, before);
            }
            duplicate
        };
        assert_eq!(doc.save(&root, "重试成功")?.text, "重试成功");
        drop(duplicate);
        Ok(())
    }

    #[test]
    fn partial_write_and_flush_failure_leave_original_retryable() -> io::Result<()> {
        for (point, errno) in [
            (SaveStep::Write, libc::ENOSPC),
            (SaveStep::SyncFile, libc::EIO),
            (SaveStep::Exchange, libc::EDQUOT),
        ] {
            let (_temp, root, doc) = fixture()?;
            let draft = "新稿😀\n";
            let failure = doc
                .save_with(&root, draft, |step, mut file| {
                    if step != point {
                        return Ok(());
                    }
                    if step == SaveStep::Write {
                        file.write_all(b"partial")?;
                    }
                    Err(Error::from_raw_os_error(errno))
                })
                .unwrap_err();
            assert_eq!(failure.raw_os_error(), Some(errno));
            assert_eq!(fs::read_dir(&root)?.count(), 1);
            assert!(doc.same_baseline(&Document::read(&root, &doc.path)?));
            assert_eq!(doc.save(&root, draft)?.text, draft);
        }
        Ok(())
    }

    #[test]
    fn failed_directory_sync_retains_backup_and_draft() -> io::Result<()> {
        let (_temp, root, doc) = fixture()?;
        let failure = doc
            .save_with(&root, "草稿", |step, _| {
                if step == SaveStep::SyncDirectory {
                    return Err(Error::from_raw_os_error(libc::EIO));
                }
                Ok(())
            })
            .unwrap_err();
        let recovery = failure
            .get_ref()
            .unwrap()
            .downcast_ref::<SaveRecovery>()
            .unwrap();
        assert_eq!(recovery.cause.raw_os_error(), Some(libc::EIO));
        assert_eq!(fs::read(&recovery.backup)?, doc.bytes.as_slice());
        assert_eq!(fs::read(&recovery.target)?, doc.encode("草稿")?);
        assert!(doc.save(&root, "重试").is_err());
        assert_eq!(fs::read_dir(&root)?.count(), 2);
        Ok(())
    }

    #[test]
    fn race_during_exchange_preserves_both_versions() -> io::Result<()> {
        let (_temp, root, doc) = fixture()?;
        let file = root.join(&doc.path);
        let result = doc.save_with(&root, "draft", |step, _| {
            if step == SaveStep::Exchange {
                fs::write(&file, "external")
            } else {
                Ok(())
            }
        });
        let failure = result.unwrap_err();
        let recovery = failure
            .get_ref()
            .unwrap()
            .downcast_ref::<SaveRecovery>()
            .unwrap();
        assert_eq!(recovery.target, file);
        assert_eq!(fs::read(&recovery.backup)?, b"external");
        let error = failure.to_string();
        assert!(!error.contains("未保存"));
        assert!(error.contains(".rustworkbench-"), "{error}");
        assert_eq!(fs::read(file)?, "\u{feff}draft".as_bytes());
        let saved = fs::read_dir(&root)?
            .flatten()
            .find(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".rustworkbench-")
            })
            .unwrap();
        assert_eq!(fs::read(saved.path())?, b"external");
        Ok(())
    }
    #[test]
    fn rejects_invalid_content_and_hardlinks() -> io::Result<()> {
        let (_temp, root, doc) = fixture()?;
        assert!(doc.save(&root, "a\0b").is_err());
        assert!(doc.save(&root, &"\n".repeat(MAX_TEXT)).is_err());
        fs::hard_link(root.join(&doc.path), root.join("alias"))?;
        assert!(doc.save(&root, "draft").is_err());
        assert_eq!(fs::read(root.join(&doc.path))?, doc.bytes.as_slice());
        Ok(())
    }
}
