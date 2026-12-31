//! Private crash checkpoints for a single editable document. The project is
//! never a destination. Keep the original bytes and identity so restoring a
//! buffer cannot silently turn an external edit into the new save baseline.
use super::{Baseline, Document, MAX_TEXT, project_path};
use crate::workspace::Store;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Error, ErrorKind, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::Mutex,
};

const MAGIC: &[u8; 8] = b"WBEDIT01";
const HEADER: usize = MAGIC.len() + 8 + 8 + 4;
const CHECKSUM: usize = 32;
const MAX_RECORD: usize = HEADER + 2 * MAX_TEXT + CHECKSUM;

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidData, "编辑恢复记录不完整，已保留原件")
}

fn busy() -> Error {
    Error::other("其他窗口正在使用该文件的恢复记录")
}

/// The lock follows the open file description. A process exit automatically
/// makes the checkpoint recoverable. Multiple windows cannot claim it at once.
pub struct Slot {
    file: PathBuf,
    relative: PathBuf,
    key: [u8; 32],
    held: Mutex<Option<File>>,
}

pub struct Recovered {
    pub baseline: Document,
    pub text: String,
    pub conflict: bool,
}

impl Store {
    pub fn editor_slot(&self, root: &Path, relative: &Path) -> io::Result<Slot> {
        project_path(root, relative)?;
        if relative.as_os_str().is_empty() {
            return Err(invalid());
        }
        let digest = Sha256::new()
            .chain_update(root.as_os_str().as_encoded_bytes())
            .chain_update([0])
            .chain_update(relative.as_os_str().as_encoded_bytes())
            .finalize();
        let tag: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        let file = self.0.join("editor-recovery").join(format!("{tag}.draft"));
        Ok(Slot {
            file,
            relative: relative.to_owned(),
            key: digest.into(),
            held: Mutex::default(),
        })
    }
}

impl Slot {
    /// Relative to the workspace that owns this editor and slot.
    pub fn relative_path(&self) -> &Path {
        &self.relative
    }

    fn directory(&self, create: bool) -> io::Result<&Path> {
        let dir = self.file.parent().unwrap();
        if create {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)?;
        }
        let metadata = dir.symlink_metadata()?;
        if !metadata.is_dir()
            || metadata.mode() & 0o077 != 0
            || metadata.uid() != unsafe { libc::geteuid() }
        {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "编辑恢复目录权限不安全",
            ));
        }
        Ok(dir)
    }

    fn matches(&self, current: &File) -> io::Result<()> {
        let held = current.metadata()?;
        let disk = self.file.symlink_metadata()?;
        if !disk.is_file() || held.dev() != disk.dev() || held.ino() != disk.ino() {
            return Err(busy());
        }
        Ok(())
    }

    fn checksum(&self, record: &[u8]) -> [u8; CHECKSUM] {
        Sha256::new()
            .chain_update(self.key)
            .chain_update(record)
            .finalize()
            .into()
    }

    /// Called only on the serial persistence worker. The UI passes an Arc
    /// to immutable source bytes and one debounced copy of committed text.
    pub fn write(&self, original: &Baseline, text: &str) -> io::Result<()> {
        if original.path != self.relative
            || original.bytes.len() > MAX_TEXT
            || text.len() > MAX_TEXT
            || text.contains('\0')
        {
            return Err(Error::new(ErrorKind::InvalidInput, "编辑内容超出恢复范围"));
        }
        let mut held = self.held.lock().unwrap();
        let dir = self.directory(true)?;
        let mut next = tempfile::NamedTempFile::new_in(dir)?;
        let mut header = [0; HEADER];
        header[..8].copy_from_slice(MAGIC);
        header[8..16].copy_from_slice(&original.identity.0.to_le_bytes());
        header[16..24].copy_from_slice(&original.identity.1.to_le_bytes());
        header[24..].copy_from_slice(&(original.bytes.len() as u32).to_le_bytes());
        let mut digest = Sha256::new().chain_update(self.key);
        for bytes in [
            header.as_slice(),
            original.bytes.as_slice(),
            text.as_bytes(),
        ] {
            digest.update(bytes);
            next.write_all(bytes)?;
        }
        next.write_all(&digest.finalize())?;
        next.as_file().try_lock().map_err(Error::from)?;
        next.as_file().sync_data()?;
        *held = Some(if let Some(file) = held.as_ref() {
            self.matches(file)?;
            next.persist(&self.file).map_err(|e| e.error)?
        } else {
            next.persist_noclobber(&self.file).map_err(|e| {
                if e.error.kind() == ErrorKind::AlreadyExists {
                    busy()
                } else {
                    e.error
                }
            })?
        });
        File::open(dir)?.sync_all()
    }

    pub fn clear(&self) -> io::Result<()> {
        let mut held = self.held.lock().unwrap();
        let Some(file) = held.as_ref() else {
            return Ok(());
        };
        let dir = self.directory(false)?;
        self.matches(file)?;
        fs::remove_file(&self.file)?;
        *held = None;
        File::open(dir)?.sync_all()
    }

    /// If the file was saved immediately before a crash, a leftover checkpoint
    /// whose text already matches the disk is obsolete, even after inode swap.
    pub fn recover(&self, disk: &io::Result<Document>) -> io::Result<Option<Recovered>> {
        let mut held = self.held.lock().unwrap();
        if held.is_some() {
            return Err(busy());
        }
        let open = || -> io::Result<File> {
            self.directory(false)?;
            OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(&self.file)
        };
        let mut file = match open() {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let metadata = file.metadata()?;
        if !metadata.is_file()
            || metadata.mode() & 0o077 != 0
            || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.len() > MAX_RECORD as u64
        {
            return Err(invalid());
        }
        match file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Ok(None),
            Err(e) => return Err(e.into()),
        }
        self.matches(&file)?;
        let mut data = Vec::with_capacity(metadata.len() as usize);
        Read::by_ref(&mut file)
            .take(MAX_RECORD as u64 + 1)
            .read_to_end(&mut data)?;
        if data.len() != metadata.len() as usize
            || data.len() < HEADER + CHECKSUM
            || !data.starts_with(MAGIC)
        {
            return Err(invalid());
        }
        let (record, digest) = data.split_at(data.len() - CHECKSUM);
        if self.checksum(record) != digest {
            return Err(invalid());
        }
        let dev = u64::from_le_bytes(record[8..16].try_into().unwrap());
        let inode = u64::from_le_bytes(record[16..24].try_into().unwrap());
        let length = u32::from_le_bytes(record[24..HEADER].try_into().unwrap()) as usize;
        if length > MAX_TEXT
            || HEADER + length > record.len()
            || record.len() - HEADER - length > MAX_TEXT
        {
            return Err(invalid());
        }
        let (bytes, edited) = record[HEADER..].split_at(length);
        let text = std::str::from_utf8(edited).map_err(|_| invalid())?;
        if text.contains('\0') {
            return Err(invalid());
        }
        if disk
            .as_ref()
            .is_ok_and(|d| d.viewer.is_none() && d.text == text)
        {
            self.matches(&file)?;
            fs::remove_file(&self.file)?;
            return Ok(None);
        }
        let baseline =
            Document::from_snapshot(&self.relative, (dev, inode), bytes.to_vec().into())?;
        let conflict = !disk.as_ref().is_ok_and(|d| d.same_baseline(&baseline));
        *held = Some(file);
        Ok(Some(Recovered {
            baseline,
            text: text.to_owned(),
            conflict,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    const PATH: &str = "中文文档.txt";
    const DRAFT: &str = "未保存😀\ne\u{301}\n";
    const ORIGINAL: &str = "\u{feff}初始\r\n内容\r\n";

    fn fixture() -> io::Result<(tempfile::TempDir, PathBuf, Store, Document)> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?.join("project");
        fs::create_dir(&root)?;
        fs::write(root.join(PATH), ORIGINAL)?;
        let doc = Document::read(&root, Path::new(PATH))?;
        let store = Store::new(temp.path().join("profile"));
        Ok((temp, root, store, doc))
    }

    #[test]
    fn independent_windows_claim_once_and_preserve_original_encoding() -> io::Result<()> {
        let (_temp, root, store, doc) = fixture()?;
        let slot = store.editor_slot(&root, &doc.path)?;
        let other = store.editor_slot(&root, &doc.path)?;
        assert!(slot.recover(&Ok(doc.clone()))?.is_none());
        assert!(!store.0.exists());
        slot.write(&doc.baseline(), "older")?;
        slot.write(&doc.baseline(), DRAFT)?;
        assert_eq!(slot.file.metadata()?.mode() & 0o777, 0o600);
        assert_eq!(slot.directory(false)?.metadata()?.mode() & 0o777, 0o700);
        assert!(other.recover(&Ok(doc.clone()))?.is_none());
        assert!(other.write(&doc.baseline(), "not the owner").is_err());
        other.clear()?;
        drop(slot);
        let item = other.recover(&Ok(doc.clone()))?.unwrap();
        assert!(!item.conflict);
        assert_eq!(item.text, DRAFT);
        assert!(item.baseline.same_baseline(&doc));
        assert_eq!(fs::read_to_string(root.join(PATH))?, ORIGINAL);
        let saved = item.baseline.save(&root, &item.text)?;
        assert_eq!(saved.text, DRAFT);
        assert!(saved.bom && saved.crlf);
        drop(other);
        let after = store.editor_slot(&root, &doc.path)?;
        assert!(after.recover(&Ok(saved))?.is_none());
        assert!(!after.file.exists());
        Ok(())
    }

    #[test]
    fn missing_replaced_and_modified_originals_never_overwrite_or_recreate() -> io::Result<()> {
        for action in ["missing", "replaced", "changed"] {
            let (_temp, root, store, doc) = fixture()?;
            let target = root.join(PATH);
            store
                .editor_slot(&root, &doc.path)?
                .write(&doc.baseline(), DRAFT)?;
            match action {
                "missing" => fs::remove_file(&target)?,
                "replaced" => {
                    fs::rename(&target, root.join("old"))?;
                    fs::write(&target, ORIGINAL)?;
                }
                _ => fs::write(&target, "new disk content")?,
            }
            let before = fs::read(&target).ok();
            let slot = store.editor_slot(&root, &doc.path)?;
            let item = slot.recover(&Document::read(&root, &doc.path))?.unwrap();
            assert!(item.conflict);
            assert_eq!(item.text, DRAFT);
            assert!(item.baseline.save(&root, DRAFT).is_err());
            assert_eq!(fs::read(&target).ok(), before);
            slot.clear()?;
            assert!(!slot.file.exists());
        }
        Ok(())
    }

    #[test]
    fn corrupt_foreign_oversized_and_redirected_records_stay_untouched() -> io::Result<()> {
        let (_temp, root, store, doc) = fixture()?;
        let slot = store.editor_slot(&root, &doc.path)?;
        assert!(store.editor_slot(&root, Path::new("../escape")).is_err());
        assert!(
            slot.write(&doc.baseline(), &"x".repeat(MAX_TEXT + 1))
                .is_err()
        );
        slot.write(&doc.baseline(), DRAFT)?;
        let other = store.editor_slot(&root.join("second"), &doc.path)?;
        fs::copy(&slot.file, &other.file)?;
        assert!(other.recover(&Ok(doc.clone())).is_err());
        fs::write(&other.file, b"bad")?;
        assert!(other.recover(&Ok(doc.clone())).is_err());
        assert!(other.write(&doc.baseline(), DRAFT).is_err());
        assert_eq!(fs::read(&other.file)?, b"bad");
        fs::remove_file(&other.file)?;
        symlink(&slot.file, &other.file)?;
        assert!(other.recover(&Ok(doc.clone())).is_err());
        assert!(other.write(&doc.baseline(), DRAFT).is_err());
        assert!(other.file.is_symlink());
        fs::rename(&slot.file, root.join("moved"))?;
        fs::write(&slot.file, "replacement")?;
        assert!(slot.clear().is_err());
        assert!(slot.write(&doc.baseline(), DRAFT).is_err());
        assert_eq!(fs::read(&slot.file)?, b"replacement");
        Ok(())
    }
}
