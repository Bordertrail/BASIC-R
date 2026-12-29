//! Local clipboard history. The app opens a private database only after opt-in.
use crate::workspace::Store;
use rusqlite::{Connection, OpenFlags, params};
use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    time::{SystemTime, UNIX_EPOCH},
};
use unicode_segmentation::UnicodeSegmentation;

#[derive(serde::Serialize, serde::Deserialize, Default, Clone, Copy)]
pub struct Preferences {
    pub recording: Option<bool>,
    pub pinned: bool,
    #[serde(default)]
    pub shortcut: Option<u32>,
}
pub const DEFAULT_SHORTCUT: u32 = 0x709; // Control + Option + Command + ANSI V
pub fn valid_shortcut(combo: u32) -> bool {
    combo < 4096 && combo & 255 < 128 && combo & 0x700 != 0
}
pub const TEXT_LIMIT: usize = 64 * 1024;
pub const IMAGE_LIMIT: usize = 4 * 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Kind {
    Unavailable = 0,
    Text,
    Files,
    Png,
    Tiff,
}
impl TryFrom<i32> for Kind {
    type Error = io::Error;
    fn try_from(value: i32) -> io::Result<Self> {
        match value {
            0 => Ok(Self::Unavailable),
            1 => Ok(Self::Text),
            2 => Ok(Self::Files),
            3 => Ok(Self::Png),
            4 => Ok(Self::Tiff),
            _ => Err(io::Error::other("剪贴板记录类型无效")),
        }
    }
}
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: i64,
    pub timestamp: i64,
    pub kind: Kind,
    pub label: String,
}
#[derive(Debug)]
pub struct Payload {
    pub kind: Kind,
    pub data: Vec<u8>,
}
/// Oversized items keep a descriptive title, never their original contents.
pub enum Capture {
    Item(Payload),
    LargeFiles(usize, String),
    LargeImage,
}
impl Capture {
    pub fn file_summary(data: &[u8]) -> Option<Self> {
        let (count, name): (usize, String) = serde_json::from_slice(data).ok()?;
        (count > 0 && !name.contains('\0')).then_some(Self::LargeFiles(count, name))
    }
}
fn files_label(count: usize, first: &str, english: bool) -> String {
    if count == 1 {
        first.to_owned()
    } else if english {
        format!("{count} files · {first}")
    } else {
        format!("{count} 个文件 · {first}")
    }
}
fn text_label(text: &str, english: bool) -> String {
    let short = text.graphemes(true).take(180).collect::<String>();
    let short = short.split_whitespace().collect::<Vec<_>>().join(" ");
    if short.is_empty() {
        if english {
            "Whitespace"
        } else {
            "空白字符"
        }
        .to_owned()
    } else if short.len() > 512 {
        if english { "Text" } else { "文本" }.to_owned()
    } else {
        short.replace('\0', "�")
    }
}
impl Payload {
    pub fn files(&self) -> io::Result<Vec<String>> {
        let items: Vec<String> = serde_json::from_slice(&self.data)?;
        if items.is_empty()
            || items.len() > 512
            || items
                .iter()
                .any(|v| !v.starts_with('/') || v.contains('\0'))
        {
            return Err(io::Error::other("无效的文件引用"));
        }
        Ok(items)
    }
    pub fn preview(&self) -> io::Result<String> {
        match self.kind {
            Kind::Files => Ok(self.files()?.join("\n")),
            Kind::Text => String::from_utf8(self.data.clone()).map_err(io::Error::other),
            _ => Err(io::Error::other("记录没有文本内容")),
        }
    }
    fn label(&self, english: bool) -> io::Result<String> {
        let s = match self.kind {
            Kind::Text if self.data.len() > TEXT_LIMIT => {
                text_label(&String::from_utf8_lossy(&self.data[..=TEXT_LIMIT]), english)
            }
            Kind::Text => text_label(&self.preview()?, english),
            Kind::Files => {
                let files = self.files()?;
                let first = std::path::Path::new(&files[0])
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("/");
                files_label(files.len(), first, english)
            }
            Kind::Png | Kind::Tiff => if english { "Image" } else { "图片" }.into(),
            Kind::Unavailable => if english {
                "Unsupported clipboard format"
            } else {
                "不支持此剪贴板格式"
            }
            .into(),
        };
        Ok(s.chars().take(512).collect())
    }
    fn limit(&self) -> usize {
        match self.kind {
            Kind::Png | Kind::Tiff => IMAGE_LIMIT,
            _ => TEXT_LIMIT,
        }
    }
}
pub struct History(Connection);
fn db(e: rusqlite::Error) -> io::Error {
    io::Error::other(e)
}
impl History {
    pub fn open(store: &Store) -> io::Result<Self> {
        let root = store.0.join("ClipboardHistory");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&root)?;
        let info = root.symlink_metadata()?;
        if !info.is_dir() || info.mode() & 0o077 != 0 || info.uid() != unsafe { libc::geteuid() } {
            return Err(io::Error::other("剪贴板历史目录权限不安全"));
        }
        let path = root.canonicalize()?.join("history.sqlite3");
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)?;
        let info = file.metadata()?;
        if !info.is_file()
            || info.mode() & 0o077 != 0
            || info.nlink() != 1
            || info.uid() != unsafe { libc::geteuid() }
        {
            return Err(io::Error::other("剪贴板历史文件权限不安全"));
        }
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(db)?;
        conn.execute_batch(
            "PRAGMA secure_delete=ON; PRAGMA trusted_schema=OFF;
          CREATE TABLE IF NOT EXISTS entries(
            id INTEGER PRIMARY KEY AUTOINCREMENT,created INTEGER NOT NULL,
            kind INTEGER NOT NULL CHECK(kind BETWEEN 0 AND 4),
            label TEXT NOT NULL, data BLOB NOT NULL CHECK(length(data)<=4194304)
          );",
        )
        .map_err(db)?;
        Ok(Self(conn))
    }
    pub fn list(&self) -> io::Result<Vec<Entry>> {
        let mut q=self.0.prepare("SELECT id,created,kind,substr(label,1,512) FROM entries ORDER BY id DESC LIMIT 100").map_err(db)?;
        let mut rows = q.query([]).map_err(db)?;
        let mut entries = vec![];
        while let Some(row) = rows.next().map_err(db)? {
            entries.push(Entry {
                id: row.get(0).map_err(db)?,
                timestamp: row.get(1).map_err(db)?,
                kind: Kind::try_from(row.get::<_, i32>(2).map_err(db)?)?,
                label: row.get(3).map_err(db)?,
            });
        }
        Ok(entries)
    }
    pub fn push(&mut self, payload: Payload) -> io::Result<i64> {
        self.record(Capture::Item(payload), false)
    }
    pub fn record(&mut self, capture: Capture, english: bool) -> io::Result<i64> {
        let unavailable = Payload {
            kind: Kind::Unavailable,
            data: vec![],
        };
        let (mut payload, title, large) = match capture {
            Capture::Item(p) => {
                let title = p.label(english)?;
                let large = p.data.len() > p.limit();
                (p, title, large)
            }
            Capture::LargeFiles(count, name) => {
                (unavailable, files_label(count, &name, english), true)
            }
            Capture::LargeImage => (
                unavailable,
                if english { "Image" } else { "图片" }.to_owned(),
                true,
            ),
        };
        let label = if large {
            payload.kind = Kind::Unavailable;
            let prefix = if english {
                "Too large to save"
            } else {
                "内容太大，无法保存"
            };
            format!("{prefix} · {title}").chars().take(512).collect()
        } else {
            title
        };
        if payload.kind == Kind::Unavailable {
            payload.data.clear();
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let tx = self.0.transaction().map_err(db)?;
        tx.execute(
            "INSERT INTO entries(created,kind,label,data) VALUES(?1,?2,?3,?4)",
            params![now, payload.kind as i32, label, payload.data],
        )
        .map_err(db)?;
        let id = tx.last_insert_rowid();
        tx.execute("DELETE FROM entries WHERE id IN (SELECT id FROM entries ORDER BY id DESC LIMIT -1 OFFSET 100)",[]).map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(id)
    }
    pub fn read(&self, id: i64) -> io::Result<Payload> {
        let (k, data): (i32, Vec<u8>) = self
            .0
            .query_row(
                "SELECT kind,data FROM entries WHERE id=?1 AND kind!=0 AND length(data)<=4194304",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(db)?;
        let result = Payload {
            kind: Kind::try_from(k)?,
            data,
        };
        if result.data.len() > result.limit() {
            return Err(io::Error::other("剪贴板记录过大"));
        }
        if matches!(result.kind, Kind::Files | Kind::Text) {
            result.preview()?;
        }
        Ok(result)
    }
    pub fn clear(&mut self) -> io::Result<()> {
        self.0.execute("DELETE FROM entries", []).map_err(db)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_history_bounds_and_clear() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let store = Store::new(temp.path().into());
        let mut history = History::open(&store)?;
        for i in 0..102 {
            history.push(Payload {
                kind: Kind::Text,
                data: format!("测试\n{i} 😀").into_bytes(),
            })?;
        }
        let entries = history.list()?;
        assert_eq!(entries.len(), 100);
        assert_eq!(entries[0].label, "测试 101 😀");
        assert!(history.read(1).is_err());
        assert_eq!(
            History::open(&store)?.read(entries[0].id)?.preview()?,
            "测试\n101 😀"
        );
        history.clear()?;
        assert!(history.list()?.is_empty());
        assert!(history.read(entries[0].id).is_err());
        Ok(())
    }
    #[test]
    fn unavailable_entries_keep_only_bounded_localized_titles() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let mut db = History::open(&Store::new(temp.path().into()))?;
        for (capture, en, expected) in [
            (
                Capture::LargeImage,
                false,
                "内容太大，无法保存 · 图片".to_owned(),
            ),
            (
                Capture::LargeImage,
                true,
                "Too large to save · Image".to_owned(),
            ),
            (
                Capture::file_summary("[513,\"文档😀\"]".as_bytes()).unwrap(),
                false,
                "内容太大，无法保存 · 513 个文件 · 文档😀".to_owned(),
            ),
            (
                Capture::file_summary("[490,\"test.txt\"]".as_bytes()).unwrap(),
                true,
                "Too large to save · 490 files · test.txt".to_owned(),
            ),
            (
                Capture::Item(Payload {
                    kind: Kind::Unavailable,
                    data: vec![1, 2, 3],
                }),
                true,
                "Unsupported clipboard format".to_owned(),
            ),
            (
                Capture::Item(Payload {
                    kind: Kind::Text,
                    data: format!("大  文件\n{}", "a".repeat(65536)).into_bytes(),
                }),
                false,
                format!("内容太大，无法保存 · 大 文件 {}", "a".repeat(174)),
            ),
            (
                Capture::Item(Payload {
                    kind: Kind::Text,
                    data: vec![b' '; 65537],
                }),
                true,
                "Too large to save · Whitespace".to_owned(),
            ),
            (
                Capture::Item(Payload {
                    kind: Kind::Text,
                    data: "👩‍🔬".repeat(7000).into_bytes(),
                }),
                true,
                "Too large to save · Text".to_owned(),
            ),
        ] {
            let id = db.record(capture, en)?;
            let entry = db.list()?.remove(0);
            assert_eq!(entry.id, id);
            assert_eq!(entry.kind, Kind::Unavailable);
            assert_eq!(entry.label, expected);
            assert!(db.read(id).is_err());
        }
        assert_eq!(
            db.0.query_row("SELECT sum(length(data)) FROM entries", [], |row| row
                .get::<_, i64>(0))
                .map_err(super::db)?,
            0
        );
        assert!(Capture::file_summary(br#"[1,"bad\u0000name"]"#).is_none());
        assert!(Capture::file_summary(br#"[0,"test"]"#).is_none());
        Ok(())
    }
    #[test]
    fn literal_clipboard_titles_do_not_get_translated_or_split() -> io::Result<()> {
        let item = |s: &str| Payload {
            kind: Kind::Text,
            data: s.as_bytes().to_vec(),
        };
        assert_eq!(item("图片").label(true)?, "图片");
        assert_eq!(item("Image").label(false)?, "Image");
        assert_eq!(item(" \n\t ").label(true)?, "Whitespace");
        let text = format!("{}e\u{301}zz", "a".repeat(179));
        assert_eq!(
            item(&text).label(false)?,
            format!("{}e\u{301}", "a".repeat(179))
        );
        assert_eq!(item("a\0b").label(false)?, "a�b");
        let files = Payload {
            kind: Kind::Files,
            data: br#"["/tmp/folder/","/other"]"#.to_vec(),
        };
        assert_eq!(files.label(true)?, "2 files · folder");
        let files = Payload {
            kind: Kind::Files,
            data: br#"["/"]"#.to_vec(),
        };
        assert_eq!(files.label(false)?, "/");
        Ok(())
    }
    #[test]
    fn unavailable_images_files_and_links() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let store = Store::new(temp.path().into());
        let mut history = History::open(&store)?;
        for (kind, len) in [
            (Kind::Text, TEXT_LIMIT),
            (Kind::Png, IMAGE_LIMIT),
            (Kind::Tiff, IMAGE_LIMIT),
        ] {
            let id = history.push(Payload {
                kind,
                data: vec![b'A'; len + 1],
            })?;
            assert!(history.read(id).is_err());
            let id = history.push(Payload {
                kind,
                data: vec![b'A'; len],
            })?;
            assert_eq!(history.read(id)?.data.len(), len);
        }
        let files = |list: Vec<&str>| Payload {
            kind: Kind::Files,
            data: serde_json::to_vec(&list).unwrap(),
        };
        assert!(history.push(files(vec!["https://invalid"])).is_err());
        assert!(history.push(files(vec!["/tmp/file"; 513])).is_err());
        let id = history.push(files(vec!["/中文", "/tmp/a b"]))?;
        assert_eq!(history.read(id)?.preview()?, "/中文\n/tmp/a b");
        let other = tempfile::tempdir()?;
        std::os::unix::fs::symlink(
            temp.path().join("ClipboardHistory"),
            other.path().join("ClipboardHistory"),
        )?;
        assert!(History::open(&Store::new(other.path().into())).is_err());
        Ok(())
    }
}
