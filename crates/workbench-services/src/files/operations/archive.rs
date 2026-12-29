//! ZIP operations are staged next to the destination. Only publish complete
//! results, with the same exclusive rename used for Duplicate and Paste.
use super::{component, directory, publish, source, split};
use crate::files::selection::top_level;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Error, ErrorKind, Read},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const MAX_ENTRIES: usize = 100_000;
const MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_DEPTH: usize = 128;

pub fn is_zip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
}

fn check_path(name: &str) -> io::Result<()> {
    if name.contains(['\\', '\0', ':'])
        || name.split('/').count() > MAX_DEPTH
        || name
            .split('/')
            .any(|part| matches!(part, "" | "." | "..") || part.eq_ignore_ascii_case(".git"))
    {
        return Err(Error::other("ZIP 中包含不支持的路径或 Git 元数据"));
    }
    Ok(())
}

fn check_size(entries: usize, total: u64) -> io::Result<()> {
    if entries > MAX_ENTRIES || total > MAX_BYTES {
        return Err(Error::other(
            "ZIP 最多支持 10 万项，原始内容合计不能超过 8 GiB",
        ));
    }
    Ok(())
}

fn open_input(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(Error::other("请选择普通文件"));
    }
    Ok(file)
}

fn publish_result(
    from: &File,
    item: &str,
    target: &File,
    folder: &Path,
    stem: &str,
    suffix: &str,
) -> io::Result<PathBuf> {
    for index in 1_u64.. {
        let name = if index == 1 {
            format!("{stem}{suffix}")
        } else {
            format!("{stem} {index}{suffix}")
        };
        match publish(from, item, target, &name) {
            Ok(()) => return Ok(folder.join(name)),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    unreachable!()
}

fn options(meta: &fs::Metadata) -> SimpleFileOptions {
    let mut opts = SimpleFileOptions::default().unix_permissions(meta.mode() & 0o777);
    let secs = meta.mtime();
    let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: localtime_r writes one tm on success. ZIP timestamps use local time.
    if !unsafe { libc::localtime_r(&secs, local.as_mut_ptr()) }.is_null() {
        let t = unsafe { local.assume_init() };
        if let Ok(stamp) = zip::DateTime::from_date_and_time(
            (t.tm_year + 1900) as u16,
            (t.tm_mon + 1) as u8,
            t.tm_mday as u8,
            t.tm_hour as u8,
            t.tm_min as u8,
            t.tm_sec as u8,
        ) {
            opts = opts.last_modified_time(stamp);
        }
    }
    opts
}

struct Pack {
    writer: ZipWriter<File>,
    count: usize,
    bytes: u64,
}

impl Pack {
    fn add(&mut self, root: &Path, base: &Path, item: &Path) -> io::Result<()> {
        let relative = item.strip_prefix(base).map_err(Error::other)?;
        let name = relative
            .to_str()
            .ok_or_else(|| Error::other("ZIP 文件名必须是 UTF-8"))?;
        check_path(name)?;
        self.count += 1;
        check_size(self.count, self.bytes)?;
        let path = source(root, item)?;
        let meta = path.symlink_metadata()?;
        if meta.is_dir() {
            self.writer.add_directory(name, options(&meta))?;
            for entry in fs::read_dir(path)? {
                let leaf = entry?.file_name();
                if !leaf.eq_ignore_ascii_case(".git") {
                    self.add(root, base, &item.join(leaf))?;
                }
            }
        } else {
            let file = open_input(&path)?;
            let meta = file.metadata()?;
            self.bytes = self.bytes.saturating_add(meta.len());
            check_size(self.count, self.bytes)?;
            self.writer
                .start_file(name, options(&meta).large_file(meta.len() >= 0xffff_ffff))?;
            let copied = io::copy(&mut (&file).take(meta.len() + 1), &mut self.writer)?;
            let after = file.metadata()?;
            if copied != meta.len()
                || after.modified()? != meta.modified()?
                || after.len() != meta.len()
            {
                return Err(Error::other("压缩期间文件已变化，请重试"));
            }
        }
        Ok(())
    }
}

pub fn compress(root: &Path, items: &[PathBuf], group_name: &str) -> io::Result<PathBuf> {
    let items = top_level(items);
    let first = items
        .first()
        .ok_or_else(|| Error::other("请选择要压缩的文件"))?;
    let (parent, name) = split(first)?;
    // Keep paths relative to the closest shared directory. Two files with
    // the same name from different folders must not hide one another.
    let base = parent
        .ancestors()
        .find(|dir| items.iter().all(|item| item.starts_with(dir)))
        .ok_or_else(|| Error::other("所选文件没有共同的项目目录"))?;
    for item in &items {
        source(root, item)?;
    }
    let target = directory(root, base)?;
    let stage = tempfile::Builder::new()
        .prefix(".workbench-zip-")
        .tempdir_in(root.join(base))?;
    let mut pack = Pack {
        writer: ZipWriter::new(
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW_ANY)
                .open(stage.path().join("item"))?,
        ),
        count: 0,
        bytes: 0,
    };
    for item in &items {
        pack.add(root, base, item)?;
    }
    pack.writer.finish()?.sync_all()?;
    let stem = if items.len() == 1 { name } else { group_name };
    publish_result(
        &File::open(stage.path())?,
        "item",
        &target,
        base,
        stem,
        ".zip",
    )
}

// All extraction writes are relative to a private directory. Never follow
// links, reopen an existing file, or honor special permission bits.
fn make_dirs(root: &File, path: &Path) -> io::Result<File> {
    let mut dir = root.try_clone()?;
    for part in path {
        let name = component(
            part.to_str()
                .ok_or_else(|| Error::other("无效的 ZIP 路径"))?,
        )?;
        // SAFETY: dir and the checked single-component name stay live for both calls.
        if unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), 0o755) } != 0 {
            let err = Error::last_os_error();
            if err.kind() != ErrorKind::AlreadyExists {
                return Err(err);
            }
        }
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: ownership of the new fd transfers once.
        dir = unsafe { File::from_raw_fd(fd) };
    }
    Ok(dir)
}

fn restore_timestamp(output: &File, stamp: zip::DateTime) -> io::Result<()> {
    // ZIP stores local wall-clock time, with a two-second resolution.
    // SAFETY: a zeroed Darwin tm contains integer fields and a null zone.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = i32::from(stamp.year()) - 1900;
    tm.tm_mon = i32::from(stamp.month()) - 1;
    tm.tm_mday = i32::from(stamp.day());
    tm.tm_hour = i32::from(stamp.hour());
    tm.tm_min = i32::from(stamp.minute());
    tm.tm_sec = i32::from(stamp.second());
    tm.tm_isdst = -1;
    // SAFETY: tm is writable and mktime normalizes it in place.
    let secs = unsafe { libc::mktime(&mut tm) };
    if secs >= 0 {
        output.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs as u64))?;
    }
    Ok(())
}

fn unpack(file: File, dest: &File) -> io::Result<()> {
    let mut zip =
        ZipArchive::new(file).map_err(|_| Error::other("无法打开 ZIP，请检查压缩包是否完整"))?;
    check_size(zip.len(), 0)?;
    let mut total = 0_u64;
    for i in 0..zip.len() {
        let raw = zip.by_index_raw(i)?;
        if raw.encrypted() {
            return Err(Error::other("暂不支持加密 ZIP"));
        }
        let mode = raw.unix_mode().unwrap_or_default();
        if !matches!(mode & 0o170000, 0 | 0o100000 | 0o040000) {
            return Err(Error::other("不支持解压符号链接或特殊文件"));
        }
        // Some macOS ZIP writers emit UTF-8 names without setting bit 11.
        let name = std::str::from_utf8(raw.name_raw()).unwrap_or_else(|_| raw.name());
        let name = name.trim_start_matches("./");
        if name.is_empty() && raw.is_dir() && raw.size() == 0 {
            continue;
        }
        let name = name.strip_suffix('/').unwrap_or(name);
        check_path(name)?;
        let path = Path::new(name);
        let size = raw.size();
        total = total.saturating_add(size);
        check_size(i + 1, total)?;
        if raw.is_dir() {
            if size != 0 {
                return Err(Error::other("ZIP 目录项无效"));
            }
            make_dirs(dest, path)?;
            continue;
        }
        let (parent, leaf) = split(path)?;
        let dir = make_dirs(dest, parent)?;
        let leaf = component(leaf)?;
        drop(raw);
        let mut entry = zip.by_index(i)?;
        // Do not broaden access to owner-only files, or restore special bits.
        let permissions: libc::c_int = if mode == 0 {
            0o644
        } else {
            0o600 | (mode as i32 & 0o155)
        };
        // SAFETY: dir and leaf live through openat. O_EXCL rejects aliases
        // and duplicate names even on a case-insensitive destination.
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                leaf.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                permissions,
            )
        };
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: fd was just created and has no other owner.
        let mut output = unsafe { File::from_raw_fd(fd) };
        // Read through EOF for CRC validation, limiting actual output as well
        // as the declared sizes in the central directory.
        if io::copy(&mut entry.by_ref().take(size + 1), &mut output)? != size {
            return Err(Error::other("ZIP 文件大小校验失败"));
        }
        if let Some(stamp) = entry.last_modified() {
            restore_timestamp(&output, stamp)?;
        }
    }
    Ok(())
}

pub fn extract(root: &Path, item: &Path) -> io::Result<PathBuf> {
    let (parent, _) = split(item)?;
    let stem = item
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|_| is_zip(item))
        .ok_or_else(|| Error::other("请选择 ZIP 文件"))?;
    component(stem)?;
    let file = open_input(&source(root, item)?)?;
    let target = directory(root, parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".workbench-unzip-")
        .tempdir_in(root.join(parent))?;
    let from = File::open(stage.path())?;
    let dest = make_dirs(&from, Path::new("item"))?;
    unpack(file, &dest)?;
    // A ZIP made from a single folder already has its enclosing directory.
    let mut contents = fs::read_dir(stage.path().join("item"))?;
    if let Some(only) = contents.next().transpose()?
        && contents.next().transpose()?.is_none()
        && only.file_name() == stem
        && only.file_type()?.is_dir()
    {
        return publish_result(&dest, stem, &target, parent, stem, "");
    }
    publish_result(&from, "item", &target, parent, stem, "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        os::unix::fs::{PermissionsExt, symlink},
        process::Command,
    };

    #[test]
    fn folder_roundtrip_preserves_empty_dirs_and_executables() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        fs::create_dir_all(root.join("项目/空目录"))?;
        fs::create_dir_all(root.join("项目/.git"))?;
        fs::write(root.join("项目/.git/config"), "local")?;
        let script = root.join("项目/运行😀.sh");
        fs::write(&script, "你好")?;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;
        File::open(&script)?
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000))?;
        let inputs = ["项目".into(), "项目/运行😀.sh".into()];
        let first = compress(&root, &inputs, "归档")?;
        assert_eq!(first, Path::new("项目.zip"));
        assert_eq!(compress(&root, &inputs, "归档")?, Path::new("项目 2.zip"));
        let folder = extract(&root, &first)?;
        assert_eq!(folder, Path::new("项目 2"));
        assert!(root.join(&folder).join("空目录").is_dir());
        assert!(!root.join(&folder).join(".git").exists());
        let output = root.join(folder).join("运行😀.sh");
        assert_eq!(fs::read(&output)?, fs::read(script)?);
        assert_eq!(output.metadata()?.mode() & 0o777, 0o700);
        assert_eq!(output.metadata()?.mtime(), 1_700_000_000);
        assert_eq!(root.join(&first).metadata()?.mode() & 0o077, 0);
        assert_eq!(extract(&root, &first)?, Path::new("项目 3"));
        Ok(())
    }

    #[test]
    fn multiple_selection_preserves_relative_paths_and_originals() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        for dir in ["a", "b"] {
            fs::create_dir_all(root.join("src").join(dir))?;
            fs::write(root.join("src").join(dir).join("x.txt"), dir)?;
        }
        fs::write(root.join("src/归档.zip"), "old")?;
        let selected = ["src/a/x.txt".into(), "src/b/x.txt".into()];
        let out = compress(&root, &selected, "归档")?;
        assert_eq!(out, Path::new("src/归档 2.zip"));
        assert_eq!(fs::read_to_string(root.join("src/归档.zip"))?, "old");
        let dest = extract(&root, &out)?;
        for dir in ["a", "b"] {
            assert_eq!(
                fs::read_to_string(root.join(&dest).join(dir).join("x.txt"))?,
                dir
            );
        }
        Ok(())
    }

    #[test]
    fn macos_zip_interoperability() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let filename = "中文 空格😀.txt";
        fs::write(root.join(filename), b"hello")?;
        let zip = compress(&root, &[filename.into()], "Archive")?;
        assert_eq!(zip, Path::new("中文 空格😀.txt.zip"));
        let unpack = Command::new("/usr/bin/ditto")
            .current_dir(&root)
            .args(["-x", "-k"])
            .arg(&zip)
            .arg("system")
            .output()?;
        assert!(unpack.status.success(), "{unpack:?}");
        assert_eq!(fs::read(root.join("system").join(filename))?, b"hello");
        let archive = Command::new("/usr/bin/zip")
            .current_dir(&root)
            .env_remove("ZIPOPT")
            .args(["-q", "native.ZIP", filename])
            .output()?;
        assert!(archive.status.success(), "{archive:?}");
        let extracted = extract(&root, Path::new("native.ZIP"))?;
        assert_eq!(fs::read(root.join(extracted).join(filename))?, b"hello");
        Ok(())
    }

    #[test]
    fn invalid_archives_do_not_publish_partial_results() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let item = Path::new("broken.zip");
        let zip = root.join(item);
        fs::write(&zip, b"not a zip")?;
        assert!(extract(&root, item).is_err());
        for name in [
            "../outside",
            "/outside",
            "a/../b",
            "C:\\outside",
            "a/.GiT/config",
            "link",
            "damaged",
        ] {
            let mut w = ZipWriter::new(File::create(&zip)?);
            let options =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            w.start_file("before.txt", options)?;
            w.write_all(b"sample-data")?;
            if name == "link" {
                w.add_symlink(name, "../outside", options)?;
            } else {
                w.start_file(name, options)?;
                w.write_all(b"after")?;
            }
            w.finish()?;
            if name == "damaged" {
                let mut bytes = fs::read(&zip)?;
                let idx = bytes
                    .windows(11)
                    .position(|part| part == b"sample-data")
                    .unwrap();
                bytes[idx] ^= 1;
                fs::write(&zip, bytes)?;
            }
            assert!(extract(&root, item).is_err(), "{name}");
            assert_eq!(fs::read_dir(&root)?.count(), 1);
        }
        Ok(())
    }

    #[test]
    fn reject_links_and_limit_expansion() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        fs::create_dir(root.join("src"))?;
        fs::write(root.join("outside"), b"keep")?;
        symlink("../outside", root.join("src/link"))?;
        assert!(compress(&root, &["src".into()], "Archive").is_err());
        assert!(compress(&root, &[PathBuf::new()], "Archive").is_err());
        assert_eq!(fs::read_dir(&root)?.count(), 2);
        assert!(check_size(MAX_ENTRIES + 1, 0).is_err());
        assert!(check_size(1, MAX_BYTES + 1).is_err());
        assert!(check_path(&"a/".repeat(MAX_DEPTH)).is_err());
        Ok(())
    }
}
