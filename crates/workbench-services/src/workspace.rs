//! Versioned, per-user workspace metadata. No project files or terminal contents.
pub mod catalog;
pub mod ordinary;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Error, ErrorKind, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
};
use workbench_core::{Layout, navigation::Position};

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const RECENT_LIMIT: usize = 8;

// Keep lock-held serialization bounded even if one terminal history or a
// large project's expanded paths would overflow the shared state file.
// An over-limit file is never published. Continue counting without writing
// so diagnostics can report the exact total without including user content.
fn write_counted(output: impl Write, value: &impl Serialize) -> io::Result<u64> {
    struct Counted<W>(W, u64);
    impl<W: Write> Write for Counted<W> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.1 += bytes.len() as u64;
            if self.1 <= MAX_BYTES {
                self.0.write_all(bytes)?;
            }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }
    let mut writer = io::BufWriter::with_capacity(32 * 1024, Counted(output, 0));
    serde_json::to_writer(&mut writer, value)?;
    writer.flush()?;
    Ok(writer.get_ref().1)
}

#[derive(Debug, Copy, Clone, Default, PartialEq)]
pub struct ViewState {
    pub layout: Layout,
    pub collapsed: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, default)]
pub struct TerminalTab {
    pub id: usize,
    pub directory: PathBuf,
    pub codex: bool,
    pub session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, default)]
pub struct BrowserState {
    pub git_visible: bool,
    pub tools_visible: bool,
    pub tasks_visible: bool,
    pub selected_task: Option<String>,
    pub service: Option<usize>,
    pub terminals: Vec<TerminalTab>,
    pub terminal: usize,
    pub pinned: Vec<PathBuf>,
    pub expanded: Vec<PathBuf>,
    pub recent: Vec<PathBuf>,
    pub opened: Option<PathBuf>,
    // Keep the version-1 field names and numeric values. Older readers
    // default missing fields to zero, but reject new keys and nulls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_y: Option<f64>,
}
impl BrowserState {
    pub fn editor_position(&self) -> Option<Position> {
        // Older builds always wrote all three zeroes, even in preview.
        // Preserve their default mode for this ambiguous legacy case.
        if self.start == Some(0) && self.end == Some(0) && self.scroll_y == Some(0.) {
            return None;
        }
        Some(Position {
            start: self.start?,
            end: self.end?,
            scroll_y: self.scroll_y.unwrap_or_default(),
        })
    }

    pub fn set_editor_position(&mut self, position: Option<Position>) {
        self.start = position.map(|p| p.start);
        self.end = position.map(|p| p.end);
        self.scroll_y = position.map(|p| p.scroll_y).filter(|&y| y != 0.);
    }

    fn valid(&self) -> bool {
        self.service.is_none_or(|i| i < 2)
            && self
                .selected_task
                .as_ref()
                .is_none_or(|s| !s.chars().any(char::is_control))
            && self.terminals.iter().all(|tab| {
                tab.id < usize::MAX - 1
                    && tab
                        .session
                        .as_ref()
                        .is_none_or(|id| tab.codex && crate::codex::normalize(id).is_some())
                    && tab.directory.is_absolute()
                    && !tab
                        .directory
                        .to_string_lossy()
                        .chars()
                        .any(char::is_control)
            })
            && self.expanded.len() <= 256
            && self.pinned.len() <= 32
            && self.recent.len() <= 20
            && self.scroll_y.is_none_or(|y| y.is_finite() && y >= 0.)
            && match (self.start, self.end) {
                (Some(start), Some(end)) => start <= end,
                (None, None) => self.scroll_y.is_none(),
                _ => false,
            }
            && self
                .expanded
                .iter()
                .chain(&self.pinned)
                .chain(&self.recent)
                .chain(&self.opened)
                .all(|p| {
                    !p.as_os_str().is_empty()
                        && !p.as_os_str().as_encoded_bytes().contains(&0)
                        && p.components().all(|c| matches!(c, Component::Normal(_)))
                })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Split {
    sidebar: f32,
    top: f32,
    collapsed: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    #[serde(default)]
    clipboard: crate::clipboard::Preferences,
    #[serde(default)]
    commands: BTreeMap<PathBuf, [String; 2]>,
    #[serde(default)]
    background: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    background_custom: bool,
    #[serde(default)]
    fonts: crate::appearance::Fonts,
    #[serde(default)]
    colors: crate::appearance::Colors,
    version: u32,
    recent: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at_quit: Option<Vec<PathBuf>>,
    // Written in the same transaction as the foreground order. Never
    // serialize terminal input or unsaved document contents in this list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open_projects: Option<Vec<PathBuf>>,
    layouts: BTreeMap<PathBuf, Split>,
    #[serde(default)]
    browsers: BTreeMap<PathBuf, BrowserState>,
    #[serde(default)]
    restored_stashes: BTreeMap<PathBuf, Vec<String>>,
}

/// One coherent read for selecting a recent project and restoring its view.
pub struct Snapshot(Index);
impl Snapshot {
    pub fn last_available(&self) -> Option<PathBuf> {
        self.0
            .recent
            .iter()
            .rev()
            .find(|p| p.is_dir() && p.canonicalize().is_ok_and(|real| real == **p))
            .cloned()
    }
    pub fn state(&self, root: &Path) -> ViewState {
        self.0
            .layouts
            .get(root)
            .map(|s| ViewState {
                layout: Layout::restored(s.sidebar, s.top),
                collapsed: s.collapsed,
            })
            .unwrap_or_default()
    }
    pub fn take_project(mut self, root: &Path) -> (ViewState, Option<BrowserState>, bool) {
        let browser = self.0.browsers.remove(root).filter(BrowserState::valid);
        let known = browser.is_some() || self.0.recent.iter().any(|p| p == root);
        (self.state(root), browser, known)
    }
}

#[derive(Clone)]
pub struct Store(pub(crate) PathBuf, Option<PathBuf>);

#[derive(Debug)]
pub struct LaunchRecovery {
    pub quarantined: PathBuf,
    pub restored: bool,
}

impl Store {
    pub fn new(directory: PathBuf) -> Self {
        Self(directory, None)
    }

    /// The two roots used by the macOS Zig configuration loader. Explicit
    /// stores used by isolated projects and tests never consult either root.
    pub fn standard(support: PathBuf, config: PathBuf) -> Self {
        Self(
            support.join("dev.rustworkbench.app"),
            Some(config.join("basic-r")),
        )
    }

    pub fn uses_default_files(&self) -> bool {
        self.1.is_some()
    }

    fn path(&self) -> PathBuf {
        self.0.join("workspaces.json")
    }

    fn checkpoint(&self) -> PathBuf {
        self.0.join("workspaces.last-good.json")
    }

    fn read(&self) -> io::Result<Index> {
        Self::read_at(&self.path(), true)
    }

    fn read_at(path: &Path, allow_missing: bool) -> io::Result<Index> {
        let mut bytes = Vec::new();
        match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
        {
            Ok(file) if file.metadata()?.is_file() => {
                file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?
            }
            Ok(_) => return Err(Error::other("工作区记录不是普通文件")),
            Err(e) if allow_missing && e.kind() == ErrorKind::NotFound => {
                return Ok(Index {
                    version: 1,
                    clipboard: Default::default(),
                    commands: Default::default(),
                    background: None,
                    background_custom: false,
                    fonts: Default::default(),
                    colors: Default::default(),
                    recent: Vec::new(),
                    at_quit: None,
                    open_projects: None,
                    layouts: BTreeMap::new(),
                    browsers: BTreeMap::new(),
                    restored_stashes: BTreeMap::new(),
                });
            }
            Err(e) => return Err(e),
        };
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::other("工作区记录超过大小限制"));
        }
        #[derive(Deserialize)]
        struct Header {
            version: u64,
        }
        let unsupported =
            |v: u64| Error::new(ErrorKind::Unsupported, format!("不支持工作区记录版本 {v}"));
        let mut index: Index = match serde_json::from_slice::<Index>(&bytes) {
            Ok(data) if data.version != 1 => return Err(unsupported(data.version.into())),
            Ok(data) => data,
            Err(e) => {
                // A newer schema may remove even the current required fields.
                if let Ok(header) = serde_json::from_slice::<Header>(&bytes)
                    && header.version != 1
                {
                    return Err(unsupported(header.version));
                }
                return Err(Error::new(ErrorKind::InvalidData, e));
            }
        };
        if index.recent.len() > RECENT_LIMIT
            || index
                .recent
                .iter()
                .chain(index.layouts.keys())
                .chain(index.at_quit.iter().flatten())
                .chain(index.open_projects.iter().flatten())
                .any(|p| !p.is_absolute() || p.as_os_str().as_encoded_bytes().contains(&0))
        {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "工作区记录版本或路径无效",
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        index.recent.retain(|root| seen.insert(root.clone()));
        Ok(index)
    }

    // Serialize updates across independently launched instances. Always reread
    // inside the lock so a resize cannot undo a more recent project switch.
    fn lock(&self) -> io::Result<File> {
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&self.0)?;
        let lock = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.0.join("workspaces.lock"))?;
        if !lock.metadata()?.is_file() {
            return Err(Error::other("工作区锁不是普通文件"));
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(lock)
    }

    /// Only launch may quarantine corrupt state. Normal saves always fail
    /// closed. Keep the original bytes, even if writing defaults later fails.
    pub fn prepare_launch(&self) -> io::Result<Option<LaunchRecovery>> {
        let _lock = self.lock()?;
        match self.read() {
            Ok(_) => return Ok(None),
            Err(e) if e.kind() == ErrorKind::InvalidData => {}
            Err(e) => return Err(e),
        }
        let checkpoint = self.checkpoint();
        let (next, corrupt_copy) = match Self::read_at(&checkpoint, false) {
            Ok(good) => (Some(self.stage_index(&good)?), false),
            Err(e) if e.kind() == ErrorKind::NotFound => (None, false),
            Err(e) if e.kind() == ErrorKind::InvalidData => (None, true),
            Err(e) => return Err(e),
        };
        let directory = tempfile::Builder::new()
            .prefix("recovery-")
            .permissions(
                <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700),
            )
            .tempdir_in(&self.0)?
            .keep();
        let backup = directory.join("workspaces.json");
        if corrupt_copy {
            fs::rename(&checkpoint, directory.join("workspaces.last-good.json"))?;
        }
        let restored = next.is_some();
        if let Some(next) = next {
            // Keep the damaged bytes reachable even across a power loss
            // between saving the evidence and replacing the primary file.
            fs::hard_link(self.path(), &backup)?;
            File::open(&directory)?.sync_all()?;
            next.persist(self.path()).map_err(|e| e.error)?;
        } else {
            fs::rename(self.path(), &backup)?;
        }
        File::open(&directory)?.sync_all()?;
        File::open(&self.0)?.sync_all()?;
        Ok(Some(LaunchRecovery {
            quarantined: backup,
            restored,
        }))
    }

    fn update(&self, edit: impl FnOnce(&mut Index)) -> io::Result<()> {
        let _lock = self.lock()?;
        let mut index = self.read()?;
        edit(&mut index);
        let mut next = self.stage_index(&index)?;
        // Never hard-link the two live copies: an in-place truncation of the
        // primary must not also truncate the last known good configuration.
        // Publish the backup only after the primary commit has succeeded.
        let backup = (|| -> io::Result<_> {
            use std::io::Seek;
            if let Ok(meta) = fs::symlink_metadata(self.checkpoint())
                && !meta.is_file()
            {
                return Err(Error::other("工作区备份不是普通文件"));
            }
            let mut copy = tempfile::NamedTempFile::new_in(&self.0)?;
            next.as_file_mut().rewind()?;
            io::copy(next.as_file_mut(), copy.as_file_mut())?;
            copy.as_file().sync_data()?;
            Ok(copy)
        })();
        next.persist(self.path()).map_err(|e| e.error)?;
        if let Err(error) =
            backup.and_then(|copy| copy.persist(self.checkpoint()).map_err(|e| e.error))
        {
            eprintln!("Workspace checkpoint unavailable: {error}");
        }
        File::open(&self.0)?.sync_all()
    }

    fn stage_index(&self, index: &Index) -> io::Result<tempfile::NamedTempFile> {
        let mut next = tempfile::NamedTempFile::new_in(&self.0)?;
        let total = write_counted(&mut next, index)?;
        if total > MAX_BYTES {
            let layouts = write_counted(io::sink(), &index.layouts)?;
            let browsers = write_counted(io::sink(), &index.browsers)?;
            let commands = write_counted(io::sink(), &index.commands)?;
            let other = total - layouts - browsers - commands;
            return Err(Error::other(format!(
                "工作区记录超过大小限制（共 {total} 字节，布局 {layouts}，浏览和终端 {browsers}，命令 {commands}，其他 {other}），已保留原始记录"
            )));
        }
        next.as_file().sync_all()?;
        Ok(next)
    }

    pub fn project_commands(&self, root: &Path) -> io::Result<Option<[String; 2]>> {
        self.read()?
            .commands
            .get(root)
            .map(crate::configuration::validate_pair)
            .transpose()
    }
    pub fn save_project_commands(
        &self,
        root: &Path,
        pair: [String; 2],
        defaults: [String; 2],
    ) -> io::Result<()> {
        let pair = crate::configuration::validate_pair(&pair)?;
        if !root.is_dir() || !root.is_absolute() {
            return Err(Error::other("项目目录已不可用"));
        }
        self.update(|index| {
            if pair == defaults {
                index.commands.remove(root);
            } else {
                index.commands.insert(root.into(), pair);
            }
        })
    }
    pub fn background(&self) -> io::Result<Option<u32>> {
        Ok(self.background_choice()?.rgb)
    }
    pub fn background_choice(&self) -> io::Result<crate::appearance::WindowColor> {
        let index = self.read()?;
        let rgb = index.background.filter(|&c| c <= 0xffffff);
        if let Some(c) = rgb
            && index.background_custom
        {
            Ok(crate::appearance::WindowColor::hex(c))
        } else {
            Ok(rgb.into())
        }
    }
    pub fn save_background(&self, color: Option<u32>) -> io::Result<()> {
        self.save_background_choice(color.into())
    }
    pub fn save_background_choice(&self, color: crate::appearance::WindowColor) -> io::Result<()> {
        if color.rgb.is_some_and(|c| c > 0xffffff) || (color.custom && color.rgb.is_none()) {
            return Err(io::Error::other("窗口背景色无效"));
        }
        self.update(|index| {
            index.background = color.rgb;
            index.background_custom = color.custom;
        })
    }
    pub fn clipboard(&self) -> io::Result<crate::clipboard::Preferences> {
        Ok(self.read()?.clipboard)
    }
    pub fn save_clipboard(&self, prefs: crate::clipboard::Preferences) -> io::Result<()> {
        self.update(|index| index.clipboard = prefs)
    }
    pub fn fonts(&self) -> io::Result<crate::appearance::Fonts> {
        let fonts = self.read()?.fonts;
        fonts.validate()?;
        Ok(fonts)
    }
    pub fn save_fonts(&self, fonts: crate::appearance::Fonts) -> io::Result<()> {
        fonts.validate()?;
        self.update(|index| index.fonts = fonts)
    }
    pub fn colors(&self) -> io::Result<crate::appearance::Colors> {
        let colors = self.read()?.colors;
        colors.validate()?;
        Ok(colors)
    }
    pub fn save_colors(&self, colors: crate::appearance::Colors) -> io::Result<()> {
        colors.validate()?;
        self.update(|index| index.colors = colors)
    }
    pub fn recent(&self) -> io::Result<Vec<PathBuf>> {
        Ok(self.read()?.recent)
    }

    pub fn record_at_quit(&self, paths: &[PathBuf]) -> io::Result<()> {
        if paths
            .iter()
            .any(|p| !p.is_absolute() || p.as_os_str().as_encoded_bytes().contains(&0))
        {
            return Err(Error::new(ErrorKind::InvalidInput, "工作区路径无效"));
        }
        self.update(|index| {
            let mut open = Vec::new();
            for path in paths {
                open.retain(|p| p != path);
                open.push(path.clone());
            }
            index.at_quit = Some(open);
            index.open_projects = None;
        })
    }

    pub fn open_at_quit(&self) -> io::Result<Vec<PathBuf>> {
        Ok(Self::available(self.read()?.at_quit.unwrap_or_default()))
    }

    /// Explicit open requests restore the previous window set but must
    /// not add a merely recent directory on first launch.
    pub fn previous_windows(&self) -> io::Result<Vec<PathBuf>> {
        let index = self.read()?;
        Ok(Self::available(
            index.open_projects.or(index.at_quit).unwrap_or_default(),
        ))
    }

    fn available(paths: Vec<PathBuf>) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        for path in paths {
            if path.is_dir()
                && path.canonicalize().is_ok_and(|p| p == path)
                && !roots.contains(&path)
            {
                roots.push(path);
            }
        }
        roots
    }

    pub fn restore(&self) -> io::Result<Vec<PathBuf>> {
        let index = self.read()?;
        // A known empty set means the launcher, even with recent projects.
        // Never silently substitute an unrelated project for an offline one.
        if let Some(paths) = index.open_projects.or(index.at_quit) {
            return Ok(Self::available(paths));
        }
        Ok(Self::available(index.recent)
            .into_iter()
            .rev()
            .take(1)
            .collect())
    }

    pub fn snapshot(&self) -> io::Result<Snapshot> {
        self.read().map(Snapshot)
    }
    pub fn last_available(&self) -> io::Result<Option<PathBuf>> {
        Ok(self.snapshot()?.last_available())
    }

    pub fn restored_stashes(&self, root: &Path) -> io::Result<Vec<String>> {
        Ok(self
            .read()?
            .restored_stashes
            .remove(root)
            .unwrap_or_default())
    }
    pub fn record_stash(&self, root: &Path, oid: String) -> io::Result<()> {
        if !root.is_absolute()
            || !matches!(oid.len(), 40 | 64)
            || !oid.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(Error::other("无效的 Stash 记录"));
        }
        self.update(|index| {
            let ids = index.restored_stashes.entry(root.into()).or_default();
            ids.retain(|id| id != &oid);
            ids.push(oid);
            ids.drain(..ids.len().saturating_sub(128));
        })
    }
    pub fn browser(&self, root: &Path) -> io::Result<BrowserState> {
        Ok(self.saved_browser(root)?.unwrap_or_default())
    }

    /// A saved workspace without terminals still participates in Codex resume.
    pub fn saved_browser(&self, root: &Path) -> io::Result<Option<BrowserState>> {
        Ok(self
            .read()?
            .browsers
            .remove(root)
            .filter(BrowserState::valid))
    }

    pub fn save_browser(&self, root: &Path, state: BrowserState) -> io::Result<()> {
        self.save_session(root, None, Some(state), false)
    }

    pub fn state(&self, root: &Path) -> io::Result<ViewState> {
        Ok(self.snapshot()?.state(root))
    }

    pub fn record(&self, root: &Path) -> io::Result<()> {
        self.save_session(root, None, None, true)
    }

    pub fn forget(&self, root: &Path) -> io::Result<()> {
        self.update(|index| {
            index.recent.retain(|p| p != root);
            for paths in [&mut index.at_quit, &mut index.open_projects]
                .into_iter()
                .flatten()
            {
                paths.retain(|p| p != root);
            }
        })
    }

    pub fn save(&self, root: &Path, state: ViewState) -> io::Result<()> {
        self.save_session(root, Some(state), None, false)
    }
    /// Merge a batch with the latest on-disk state while holding a single lock.
    /// Other projects and fields omitted by this window remain untouched.
    pub fn save_session(
        &self,
        root: &Path,
        layout: Option<ViewState>,
        browser: Option<BrowserState>,
        opened: bool,
    ) -> io::Result<()> {
        if layout.is_some_and(|state| {
            !root.is_absolute()
                || !state.layout.sidebar.is_finite()
                || !state.layout.top.is_finite()
        }) {
            return Err(Error::new(ErrorKind::InvalidInput, "无效的工作区布局"));
        }
        if browser
            .as_ref()
            .is_some_and(|state| !root.is_absolute() || !state.valid())
        {
            return Err(Error::new(ErrorKind::InvalidInput, "无效的文件浏览记录"));
        }
        // A directory can disappear after the open event was enqueued.
        // That must not discard a valid checkpoint coalesced with that event.
        let recent = opened
            .then(|| {
                let path = root.canonicalize()?;
                if !path.is_dir() {
                    return Err(Error::new(ErrorKind::NotADirectory, "项目目录不可用"));
                }
                Ok(path)
            })
            .transpose();
        let (recent, outcome) = match recent {
            Ok(path) => (path, Ok(())),
            Err(error) => (None, Err(error)),
        };
        if layout.is_none() && browser.is_none() && recent.is_none() {
            return outcome;
        }
        self.update(|index| {
            if let Some(state) = layout {
                index.layouts.insert(
                    root.to_owned(),
                    Split {
                        sidebar: state.layout.sidebar,
                        top: state.layout.top,
                        collapsed: state.collapsed,
                    },
                );
            }
            if let Some(state) = browser {
                index.browsers.insert(root.to_owned(), state);
            }
            if let Some(path) = recent {
                index.recent.retain(|p| p != &path);
                index.recent.push(path);
                if index.recent.len() > RECENT_LIMIT {
                    index.recent.remove(0);
                }
            }
        })?;
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn recent_aliases_missing_and_forget() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let base = temp.path().canonicalize()?;
        let store = Store::new(base.join("state"));
        for n in 0..9 {
            let p = base.join(format!("项目 {n}"));
            fs::create_dir(&p)?;
            store.record(&p)?;
        }
        let first = base.join("项目 1");
        let alias = base.join("link");
        symlink(&first, &alias)?;
        store.record(&alias)?;
        assert_eq!(store.recent()?.len(), 8);
        assert_eq!(store.recent()?[0], base.join("项目 2"));
        assert_eq!(store.last_available()?, Some(first.clone()));
        fs::rename(&first, base.join("moved"))?;
        assert_eq!(store.last_available()?, Some(base.join("项目 8")));
        store.forget(&first)?;
        assert_eq!(store.recent()?.len(), 7);
        assert!(base.join("moved").is_dir());
        Ok(())
    }

    #[test]
    fn quit_snapshot_keeps_active_last_and_skips_retargeted_paths() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let base = temp.path().canonicalize()?;
        let store = Store::new(base.join("state"));
        let a = base.join("项目一");
        let b = base.join("项目二");
        let c = base.join("项目三");
        for p in [&a, &b, &c] {
            fs::create_dir(p)?;
            store.record(p)?;
        }
        store.record_at_quit(&[a.clone(), b.clone(), a.clone()])?;
        assert_eq!(store.restore()?, vec![b.clone(), a.clone()]);
        fs::rename(&b, base.join("old"))?;
        symlink(&c, &b)?;
        assert_eq!(store.restore()?, vec![a.clone()]);
        store.forget(&a)?;
        assert!(store.restore()?.is_empty());
        assert_eq!(store.last_available()?, Some(c));
        Ok(())
    }

    #[test]
    fn missing_snapshot_and_explicitly_empty_snapshot_are_distinct() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let base = dir.path().canonicalize()?;
        let store = Store::new(base.join("state"));
        store.record(&base)?;
        assert_eq!(store.restore()?, std::slice::from_ref(&base));
        assert!(store.open_at_quit()?.is_empty());
        store.record_at_quit(&[])?;
        assert!(store.restore()?.is_empty());
        assert_eq!(store.recent()?, std::slice::from_ref(&base));
        store.record_at_quit(&[base.join("offline")])?;
        assert!(store.restore()?.is_empty());
        store.record_at_quit(std::slice::from_ref(&base))?;
        assert_eq!(store.restore()?, [base]);
        Ok(())
    }

    #[test]
    fn catalog_reader_sees_switch_close_and_duplicates() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let (a, b) = (root.join("alpha"), root.join("beta"));
        fs::create_dir(&a)?;
        fs::create_dir(&b)?;
        let store = Store::new(root.join("state"));
        let reader = Store::new(root.join("state"));
        store.record(&a)?;
        store.record(&b)?;
        assert_eq!(reader.recent()?, [a.clone(), b.clone()]);
        store.record(&a)?;
        assert_eq!(reader.recent()?, [b.clone(), a.clone()]);
        store.forget(&a)?;
        assert_eq!(reader.recent()?, std::slice::from_ref(&b));
        store.update(|index| index.recent = vec![b.clone(), a.clone(), b.clone()])?;
        assert_eq!(reader.recent()?, [b.clone(), a.clone()]);
        let state = BrowserState {
            tools_visible: true,
            tasks_visible: true,
            selected_task: Some("Build".into()),
            ..Default::default()
        };
        store.save_browser(&a, state.clone())?;
        assert_eq!(reader.browser(&a)?, state);
        let older: BrowserState = serde_json::from_str(r#"{"tools_visible":true}"#)?;
        assert!(older.tools_visible && !older.tasks_visible && older.selected_task.is_none());
        Ok(())
    }
    #[test]
    fn restored_folder_state_is_scoped() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let dir = root.join("project");
        let docs = dir.join("docs");
        fs::create_dir_all(&docs)?;
        fs::write(docs.join("guide.md"), "")?;
        let store = Store::new(root.join("store"));
        let state = BrowserState {
            git_visible: true,
            tools_visible: true,
            opened: Some("docs/guide.md".into()),
            expanded: vec!["docs".into()],
            pinned: vec!["docs/guide.md".into()],
            ..Default::default()
        };
        let view = ViewState {
            layout: Layout::restored(0.32, 0.52),
            collapsed: false,
        };
        store.save_browser(&dir, state.clone())?;
        store.save(&dir, view)?;
        assert_eq!(store.state(&dir)?, view);
        assert_eq!(store.browser(&dir)?, state);
        assert_eq!(store.browser(&docs)?, BrowserState::default());
        let rows = crate::files::tree(&dir, &store.browser(&dir)?.expanded.into_iter().collect())?;
        assert_eq!(
            rows.iter().map(|r| r.path.clone()).collect::<Vec<_>>(),
            ["docs", "docs/guide.md"].map(PathBuf::from)
        );
        Ok(())
    }
    #[test]
    fn editor_state_belongs_to_one_workspace() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let store = Store::new(root.join("state"));
        let state = BrowserState {
            opened: Some("src/service.ts".into()),
            start: Some(42),
            end: Some(42),
            scroll_y: Some(175.),
            recent: vec!["src/service.ts".into(), "README.md".into()],
            ..Default::default()
        };
        store.save_browser(&root.join("one"), state.clone())?;
        let restored = Store::new(root.join("state"));
        assert_eq!(restored.browser(&root.join("one"))?, state);
        assert_eq!(
            restored.browser(&root.join("two"))?,
            BrowserState::default()
        );
        Ok(())
    }

    #[test]
    fn preview_and_source_origin_roundtrip_in_v1() -> io::Result<()> {
        let mut state: BrowserState =
            serde_json::from_str(r#"{"opened":"说明.md","start":0,"end":0,"scroll_y":0.0}"#)?;
        assert!(state.editor_position().is_none());
        for position in [
            None,
            Some(Position::default()),
            Some(Position {
                start: 4,
                end: 6,
                scroll_y: 0.,
            }),
            Some(Position {
                start: 0,
                end: 0,
                scroll_y: 127.5,
            }),
        ] {
            state.set_editor_position(position);
            let data = serde_json::to_vec(&state)?;
            let saved: BrowserState = serde_json::from_slice(&data)?;
            assert!(saved.valid());
            assert_eq!(saved.editor_position(), position);
            let json: serde_json::Value = serde_json::from_slice(&data)?;
            for field in ["start", "end", "scroll_y"] {
                assert!(json.get(field).is_none_or(serde_json::Value::is_number));
            }
        }
        Ok(())
    }

    #[test]
    fn invalid_positions_do_not_replace_prior_checkpoints() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let store = Store::new(root.join("state"));
        let mut state = BrowserState {
            opened: Some("doc.html".into()),
            ..Default::default()
        };
        state.set_editor_position(Some(Position::default()));
        store.save_browser(&root, state.clone())?;
        for (start, end, y) in [
            (Some(5), Some(3), None),
            (Some(0), None, None),
            (None, Some(0), None),
            (None, None, Some(2.)),
            (Some(0), Some(3), Some(-1.)),
            (Some(0), Some(3), Some(f64::NAN)),
        ] {
            let bad = BrowserState {
                start,
                end,
                scroll_y: y,
                ..state.clone()
            };
            assert_eq!(
                store.save_browser(&root, bad).unwrap_err().kind(),
                ErrorKind::InvalidInput
            );
            assert_eq!(store.browser(&root)?, state);
        }
        Ok(())
    }

    #[test]
    fn rejects_external_document_paths() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let store = Store::new(root.join("state"));
        let mut state = BrowserState {
            opened: Some("src/中文.txt".into()),
            start: Some(4),
            end: Some(6),
            ..Default::default()
        };
        store.save_browser(&root, state.clone())?;
        assert_eq!(store.browser(&root)?, state);
        for path in ["../bad", "/other", "a/../../b", ""] {
            state.opened = Some(path.into());
            assert!(store.save_browser(&root, state.clone()).is_err());
        }
        assert_eq!(store.browser(&root)?.start, Some(4));
        Ok(())
    }

    #[test]
    fn missing_recent_keeps_the_rest_of_the_checkpoint() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let base = temp.path().canonicalize()?;
        let root = base.join("moved");
        let store = Store::new(base.join("state"));
        let layout = ViewState {
            collapsed: true,
            ..Default::default()
        };
        let browser = BrowserState {
            git_visible: true,
            ..Default::default()
        };
        let error = store
            .save_session(&root, Some(layout), Some(browser.clone()), true)
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound);
        assert_eq!(store.state(&root)?, layout);
        assert_eq!(store.browser(&root)?, browser);
        assert!(store.recent()?.is_empty());
        Ok(())
    }

    #[test]
    fn oversized_state_diagnoses_fields_but_does_not_replace_the_checkpoint() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let store = Store::new(root.join("state"));
        store.record(&root)?;
        let previous = fs::read(store.path())?;
        let value = "PRIVATE".repeat(MAX_BYTES as usize / 7 + 1);
        let mut output = Vec::new();
        assert_eq!(write_counted(&mut output, &value)?, value.len() as u64 + 2);
        assert!(output.len() as u64 <= MAX_BYTES);
        let error = store
            .update(|index| {
                index.commands.insert(root, [value, String::new()]);
            })
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("浏览和终端") && error.contains("命令") && !error.contains("PRIVATE")
        );
        assert_eq!(fs::read(store.path())?, previous);
        Ok(())
    }

    #[test]
    fn parallel_windows_preserve_layouts() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let base = temp.path().canonicalize()?;
        let store = Store::new(base.join("state"));
        std::thread::scope(|scope| {
            for n in 1..=8 {
                let root = base.join(n.to_string());
                let store = store.clone();
                scope.spawn(move || {
                    fs::create_dir(&root).unwrap();
                    store.record(&root).unwrap();
                    store
                        .save(
                            &root,
                            ViewState {
                                layout: Layout::restored(n as f32 / 10., 0.6),
                                collapsed: n % 2 == 0,
                            },
                        )
                        .unwrap();
                });
            }
        });
        assert_eq!(store.recent()?.len(), 8);
        for n in 1..=8 {
            let root = base.join(n.to_string());
            let view = store.state(&root)?;
            assert_eq!(view.layout.sidebar, n as f32 / 10.);
            assert_eq!(view.collapsed, n % 2 == 0);
            assert_eq!(fs::read_dir(&root)?.count(), 0);
        }
        Ok(())
    }

    #[test]
    fn launch_isolates_corruption_once_but_never_moves_future_state_or_links() -> io::Result<()> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = tempfile::tempdir()?;
        let store = Store::new(root.path().to_owned());
        let bad = b"{\"version\":1,";
        fs::write(store.path(), bad)?;
        let recovered = store.prepare_launch()?.expect("missing recovery copy");
        assert!(!recovered.restored);
        let backup = recovered.quarantined;
        assert_eq!(fs::read(&backup)?, bad);
        assert_eq!(
            backup.parent().unwrap().metadata()?.permissions().mode() & 0o777,
            0o700
        );
        assert!(store.prepare_launch()?.is_none());
        store.record(root.path())?;
        assert_eq!(store.restore()?, [root.path().canonicalize()?]);
        let future = br#"{"version":42,"changed":[1,2,3]}"#;
        fs::write(store.path(), future)?;
        assert_eq!(
            store.prepare_launch().unwrap_err().kind(),
            ErrorKind::Unsupported
        );
        assert!(store.record(root.path()).is_err());
        assert_eq!(fs::read(store.path())?, future);
        fs::remove_file(store.path())?;
        symlink(&backup, store.path())?;
        assert!(store.prepare_launch().is_err());
        assert!(store.record(root.path()).is_err());
        assert_eq!(fs::read(backup)?, bad);
        assert!(store.path().is_symlink());
        Ok(())
    }

    #[test]
    fn recovery_restores_latest_tab_session_note_layout_and_selection() -> io::Result<()> {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let store = Store::new(root.join("state"));
        let mut browser = BrowserState {
            terminals: vec![TerminalTab {
                directory: root.clone(),
                codex: true,
                session: Some("01234567-89ab-cdef-0123-456789abcdef".to_owned()),
                note: Some("中文任务 😀".to_owned()),
                ..Default::default()
            }],
            opened: Some("文件.txt".into()),
            recent: vec!["文件.txt".into()],
            ..Default::default()
        };
        browser.set_editor_position(Some(Position {
            start: 4,
            end: 8,
            scroll_y: 1.25,
        }));
        let layout = ViewState {
            layout: Layout::restored(0.37, 0.61),
            collapsed: false,
        };
        store.save_session(&root, Some(layout), Some(browser.clone()), true)?;
        store.record_at_quit(std::slice::from_ref(&root))?;
        let good = fs::read(store.path())?;
        assert_eq!(fs::read(store.checkpoint())?, good);
        assert_ne!(
            store.path().metadata()?.ino(),
            store.checkpoint().metadata()?.ino()
        );
        assert_eq!(
            store.checkpoint().metadata()?.permissions().mode() & 0o777,
            0o600
        );
        fs::write(store.path(), b"truncated")?;
        assert!(store.record(&root).is_err());
        let result = store.prepare_launch()?.unwrap();
        assert!(result.restored);
        assert_eq!(fs::read(result.quarantined)?, b"truncated");
        assert_eq!(store.state(&root)?, layout);
        assert_eq!(store.saved_browser(&root)?, Some(browser));
        assert_eq!(store.open_at_quit()?, [root]);
        assert!(store.prepare_launch()?.is_none());
        fs::remove_file(store.path())?;
        assert!(store.prepare_launch()?.is_none());
        assert!(store.recent()?.is_empty());
        Ok(())
    }

    #[test]
    fn corrupt_copies_are_quarantined_together_and_links_never_followed() -> io::Result<()> {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir()?;
        let store = Store::new(temp.path().to_owned());
        fs::write(store.path(), b"bad")?;
        let other = temp.path().join("other");
        fs::write(&other, b"unrelated")?;
        symlink(&other, store.checkpoint())?;
        assert!(store.prepare_launch().is_err());
        assert_eq!(fs::read(&other)?, b"unrelated");
        assert_eq!(fs::read(store.path())?, b"bad");
        fs::remove_file(store.checkpoint())?;
        fs::write(store.checkpoint(), b"also bad")?;
        let result = store.prepare_launch()?.unwrap();
        assert!(!result.restored);
        assert_eq!(fs::read(&result.quarantined)?, b"bad");
        assert_eq!(
            fs::read(
                result
                    .quarantined
                    .with_file_name("workspaces.last-good.json")
            )?,
            b"also bad"
        );
        assert!(store.prepare_launch()?.is_none());
        Ok(())
    }

    #[test]
    fn invalid_or_future_state_is_never_overwritten() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let store = Store::new(temp.path().to_owned());
        for data in [
            "{",
            r#"{"version":2,"recent":[],"layouts":{}}"#,
            r#"{"version":1,"recent":["relative"],"layouts":{}}"#,
        ] {
            fs::write(store.path(), data)?;
            assert!(store.record(temp.path()).is_err());
            assert_eq!(fs::read_to_string(store.path())?, data);
        }
        Ok(())
    }
}

impl Store {
    /// Check every file Zig may load, including earlier layers that the
    /// final one overrides. Prefer the last nonempty file for "Open Config".
    pub fn terminal_config(&self) -> io::Result<PathBuf> {
        let path = self.0.join("config.ghostty");
        if let Some(xdg) = &self.1 {
            let mut preferred = None;
            let mut empty = None;
            for root in [xdg, &self.0] {
                if root.is_symlink() {
                    return Err(Error::other("终端配置目录不能是符号链接"));
                }
                for file in ["config", "config.ghostty"] {
                    let candidate = root.join(file);
                    match check_terminal_file(&candidate) {
                        Ok(true) => preferred = Some(candidate),
                        Ok(false) => empty = Some(candidate),
                        Err(e) if e.kind() == ErrorKind::NotFound => {}
                        Err(e) => return Err(e),
                    }
                }
            }
            if let Some(existing) = preferred.or(empty) {
                return Ok(existing);
            }
        }
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.0)?;
        if !path.try_exists()? {
            let mut staged = tempfile::NamedTempFile::new_in(&self.0)?;
            staged.write_all(include_bytes!("../../../resources/terminal.conf"))?;
            staged.as_file().sync_all()?;
            if let Err(e) = staged.persist_noclobber(&path)
                && e.error.kind() != ErrorKind::AlreadyExists
            {
                return Err(e.error);
            }
        }
        check_terminal_file(&path)?;
        Ok(path)
    }
}
fn check_terminal_file(path: &Path) -> io::Result<bool> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(Error::other("终端配置必须是 4 MiB 以内的普通文件"));
    }
    File::open(path)?;
    Ok(meta.len() != 0)
}

#[test]
fn standard_config_selects_last_nonempty_and_checks_every_layer() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let support = temp.path().join("Application Support");
    let xdg = temp.path().join("中文");
    let profile = Store::standard(support.clone(), xdg.clone());
    let mut first = None;
    for directory in [xdg.join("basic-r"), support.join("dev.rustworkbench.app")] {
        fs::create_dir_all(&directory)?;
        for file in ["config", "config.ghostty"] {
            let path = directory.join(file);
            assert!(!path.exists());
            fs::write(&path, "")?;
            assert_eq!(
                profile.terminal_config()?,
                first.as_ref().unwrap_or(&path).clone()
            );
            fs::write(&path, "font-size = 15")?;
            assert_eq!(profile.terminal_config()?, path);
            first = Some(path);
        }
    }
    let low = xdg.join("basic-r/config");
    File::create(&low)?.set_len(MAX_BYTES + 1)?;
    assert!(profile.terminal_config().is_err());
    fs::remove_file(&low)?;
    std::os::unix::fs::symlink(first.unwrap(), &low)?;
    assert!(profile.terminal_config().is_err());
    Ok(())
}

#[test]
fn independent_terminal_configuration() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = Store::new(tmp.path().join("独立设置"));
    let file = profile.terminal_config().unwrap();
    assert!(
        fs::read_to_string(&file)
            .unwrap()
            .contains("font-size = 13")
    );
    fs::write(&file, "font-size = 19").unwrap();
    assert_eq!(
        fs::read_to_string(profile.terminal_config().unwrap()).unwrap(),
        "font-size = 19"
    );
    let other = Store::new(tmp.path().join("其他设置"));
    fs::create_dir_all(&other.0).unwrap();
    std::os::unix::fs::symlink(&file, other.0.join("config.ghostty")).unwrap();
    assert!(other.terminal_config().is_err());
}
