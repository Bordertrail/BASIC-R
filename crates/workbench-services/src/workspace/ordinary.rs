//! Quit snapshots for ordinary terminals. No command, environment or scrollback.
use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub enum Tree {
    Shell {
        directory: PathBuf,
        title: String,
        focused: bool,
    },
    Pair {
        horizontal: bool,
        ratio: f32,
        children: Box<[Tree; 2]>,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Tab {
    pub tree: Tree,
    pub title: String,
    pub color: u8,
    pub zoom: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub tabs: Vec<Tab>,
    pub selected: usize,
    pub frame: [f32; 4],
    pub fullscreen: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fullscreen_mode: Option<FullscreenMode>,
}
#[repr(i32)]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum FullscreenMode {
    Native = 0,
    NonNative = 1,
    VisibleMenu = 2,
    PaddedNotch = 3,
}

/// The quick terminal is recreated on first use, separately from visible tabs.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct QuickTerminal {
    pub tab: Tab,
    pub screens: QuickScreens,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct QuickScreens(Vec<QuickScreen>);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct QuickScreen {
    uuid: [u8; 16],
    geometry: [f64; 3],
    size: [f64; 2],
    last_seen: u64,
}

impl QuickScreen {
    fn valid(&self) -> bool {
        self.uuid != [0; 16]
            && (0.25..=16.).contains(&self.geometry[2])
            && self.geometry[..2]
                .iter()
                .chain(&self.size)
                .all(|n| (1.0..=32768.).contains(n))
    }
}

impl QuickScreens {
    const LIMIT: usize = 10;
    const TTL: u64 = 14 * 24 * 60 * 60;

    /// Screen dimensions are points. Compensate for scale and resolution
    /// changes by letting the caller recalculate from quick-terminal-size.
    pub fn frame(
        &mut self,
        uuid: [u8; 16],
        geometry: [f64; 3],
        save: Option<[f64; 2]>,
        now: u64,
    ) -> Option<[f64; 2]> {
        self.0
            .retain(|item| now.saturating_sub(item.last_seen) < Self::TTL);
        let previous = self
            .0
            .iter()
            .position(|s| s.uuid == uuid)
            .map(|i| self.0.remove(i));
        let size = save.or_else(|| previous.filter(|s| s.geometry == geometry).map(|s| s.size))?;
        let entry = QuickScreen {
            uuid,
            geometry,
            size,
            last_seen: now,
        };
        if !entry.valid() {
            return None;
        }
        if self.0.len() >= Self::LIMIT {
            self.0.remove(0);
        }
        self.0.push(entry);
        Some(size)
    }
}

impl QuickTerminal {
    fn validate(&self) -> io::Result<()> {
        let mut active = 0;
        let mut left = 128;
        if self.screens.0.len() <= QuickScreens::LIMIT
            && self.screens.0.iter().all(QuickScreen::valid)
            && self.tab.color <= 9
            && valid_label(&self.tab.title)
            && self.tab.tree.check(0, &mut left, &mut active)
            && active == 1
        {
            Ok(())
        } else {
            Err(Error::new(ErrorKind::InvalidData, "快速终端记录无效"))
        }
    }
}
fn valid_label(value: &str) -> bool {
    value.len() <= 16384 && !value.chars().any(char::is_control)
}
impl Tree {
    pub fn first(&self) -> &Path {
        match self {
            Self::Shell { directory, .. } => directory,
            Self::Pair { children, .. } => children[0].first(),
        }
    }
    fn check(&self, depth: u8, left: &mut usize, active: &mut usize) -> bool {
        match self {
            Self::Shell {
                directory,
                title,
                focused,
            } => {
                if *left == 0 {
                    return false;
                }
                *left -= 1;
                *active += usize::from(*focused);
                valid_label(title)
                    && directory.is_absolute()
                    && directory.to_str().is_some_and(valid_label)
            }
            Self::Pair {
                ratio, children, ..
            } => {
                depth < 36
                    && *ratio > 0.
                    && *ratio < 1.
                    && children.iter().all(|t| t.check(depth + 1, left, active))
            }
        }
    }
    fn available(&self) -> bool {
        match self {
            Self::Shell { directory, .. } => directory
                .canonicalize()
                .is_ok_and(|p| p == *directory && p.is_dir()),
            Self::Pair { children, .. } => children.iter().all(Self::available),
        }
    }
}
fn validate(groups: &[Group]) -> io::Result<()> {
    let mut left = 128;
    if groups.iter().all(|g| {
        let [x, y, w, h] = g.frame;
        x.abs() <= 100000.
            && y.abs() <= 100000.
            && (1.0..=32768.).contains(&w)
            && (1.0..=32768.).contains(&h)
            && (g.fullscreen || g.fullscreen_mode.is_none())
            && g.selected < g.tabs.len()
            && g.tabs.iter().all(|t| {
                let mut active = 0;
                t.color <= 9
                    && valid_label(&t.title)
                    && t.tree.check(0, &mut left, &mut active)
                    && active == 1
            })
    }) {
        Ok(())
    } else {
        Err(Error::new(ErrorKind::InvalidData, "终端窗口布局无效"))
    }
}
impl Store {
    // Only the next launch inherits the Option-Q choice. Never modify
    // NSQuitAlwaysKeepsWindows or the user's Ghostty configuration.
    pub fn keep_windows_once(&self) -> io::Result<()> {
        self.write_terminal_state(self.0.join("keep-windows-once.json"), &true, false)
    }
    pub fn take_kept_windows(&self) -> io::Result<bool> {
        let path = self.0.join("keep-windows-once.json");
        let _lock = self.lock()?;
        let keep: bool = self.read_terminal_state(path.clone())?;
        if keep {
            fs::remove_file(path)?;
        }
        Ok(keep)
    }
    fn ordinary_path(&self) -> PathBuf {
        self.0.join("terminal-windows-v1.json")
    }
    pub fn save_windows(&self, groups: &[Group]) -> io::Result<()> {
        validate(groups)?;
        self.write_terminal_state(self.ordinary_path(), groups, groups.is_empty())
    }
    fn quick_path(&self) -> PathBuf {
        self.0.join("quick-terminal-v1.json")
    }
    pub fn save_quick_terminal(&self, quick: Option<&QuickTerminal>) -> io::Result<()> {
        if let Some(state) = quick {
            state.validate()?;
        }
        self.write_terminal_state(self.quick_path(), &quick, quick.is_none())
    }
    pub fn load_quick_terminal(&self) -> io::Result<Option<QuickTerminal>> {
        let state: Option<QuickTerminal> = self.read_terminal_state(self.quick_path())?;
        if let Some(quick) = &state {
            quick.validate()?;
        }
        Ok(state.filter(|q| q.tab.tree.available()))
    }
    fn write_terminal_state<T: Serialize + ?Sized>(
        &self,
        path: PathBuf,
        value: &T,
        empty: bool,
    ) -> io::Result<()> {
        let data = serde_json::to_vec(value)?;
        if data.len() as u64 > MAX_BYTES {
            return Err(Error::other("终端窗口记录过大"));
        }
        let _lock = self.lock()?;
        match fs::symlink_metadata(&path) {
            Ok(m) if !m.is_file() => return Err(Error::other("终端窗口记录不是普通文件")),
            Err(e) if e.kind() == ErrorKind::NotFound && empty => return Ok(()),
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => (),
        }
        let mut next = tempfile::NamedTempFile::new_in(&self.0)?;
        next.write_all(&data)?;
        next.as_file().sync_all()?;
        next.persist(path).map_err(|e| e.error)?;
        File::open(&self.0)?.sync_all()
    }
    fn read_terminal_state<T: serde::de::DeserializeOwned + Default>(
        &self,
        path: PathBuf,
    ) -> io::Result<T> {
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
        {
            Ok(f) if f.metadata()?.is_file() => f,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(T::default()),
            Err(e) => return Err(e),
            _ => return Err(Error::other("终端窗口记录不是普通文件")),
        };
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::other("终端窗口记录过大"));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }
    pub fn load_windows(&self) -> io::Result<Vec<Group>> {
        let mut groups: Vec<Group> = self.read_terminal_state(self.ordinary_path())?;
        validate(&groups)?;
        groups.retain_mut(|g| {
            let mut selected = g.selected;
            let mut i = 0;
            g.tabs.retain(|tab| {
                let keep = tab.tree.available();
                if !keep && i < g.selected {
                    selected -= 1;
                }
                i += 1;
                keep
            });
            g.selected = selected.min(g.tabs.len().saturating_sub(1));
            !g.tabs.is_empty()
        });
        Ok(groups)
    }
}
#[test]
fn restore_isolated_tabs_and_reject_invalid_state() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let store = Store::new(root.join("prefs"));
    let shell = |path| Tree::Shell {
        directory: path,
        title: "中文😀".into(),
        focused: true,
    };
    let tab = Tab {
        tree: shell(root.clone()),
        title: "测试".into(),
        color: 4,
        zoom: false,
    };
    let mut g = Group {
        tabs: vec![tab.clone()],
        selected: 0,
        frame: [-100., 0., 800., 500.],
        fullscreen: true,
        fullscreen_mode: Some(FullscreenMode::PaddedNotch),
    };
    store.record_at_quit(std::slice::from_ref(&root))?;
    let mut stale = g.clone();
    stale.tabs.insert(
        0,
        Tab {
            tree: shell(root.join("missing")),
            ..tab.clone()
        },
    );
    stale.selected = 1;
    store.save_windows(&[stale])?;
    assert_eq!(store.load_windows()?, [g.clone()]);
    g.tabs[0].tree = Tree::Pair {
        horizontal: true,
        ratio: 0.5,
        children: Box::new([tab.tree.clone(), tab.tree]),
    };
    assert!(store.save_windows(&[g]).is_err());
    assert_eq!(store.load_windows()?.len(), 1);
    store.save_windows(&[])?;
    assert!(store.load_windows()?.is_empty());
    assert_eq!(store.open_at_quit()?, [root]);
    fs::write(store.ordinary_path(), b"[{\"command\":\"bad\"}]")?;
    assert!(store.load_windows().is_err());
    Ok(())
}

#[test]
fn alternate_quit_is_consumed_once_and_never_follows_links() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::new(dir.path().join("prefs"));
    assert!(!store.take_kept_windows()?);
    store.keep_windows_once()?;
    assert!(store.take_kept_windows()?);
    assert!(!store.take_kept_windows()?);
    let external = dir.path().join("external");
    fs::write(&external, b"true")?;
    std::os::unix::fs::symlink(&external, store.0.join("keep-windows-once.json"))?;
    assert!(store.keep_windows_once().is_err());
    assert!(store.take_kept_windows().is_err());
    assert_eq!(fs::read(external)?, b"true");
    Ok(())
}
#[test]
fn disabled_window_history_preserves_unrelated_files() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::new(dir.path().join("prefs"));
    store.save_windows(&[])?;
    assert!(!store.ordinary_path().exists());
    let other = dir.path().join("external");
    fs::write(&other, b"original")?;
    std::os::unix::fs::symlink(&other, store.ordinary_path())?;
    assert!(store.save_windows(&[]).is_err());
    assert!(store.load_windows().is_err());
    assert!(store.ordinary_path().is_symlink());
    assert_eq!(fs::read(other)?, b"original");
    Ok(())
}

#[test]
fn quick_screens_expire_and_reject_changed_display_geometry() {
    let mut cache = QuickScreens::default();
    let geometry = [1440., 900., 2.];
    let size = [730., 408.];
    for id in 1..=11 {
        assert_eq!(
            cache.frame([id; 16], geometry, Some(size), id as u64),
            Some(size)
        );
    }
    assert_eq!(cache.0.len(), 10);
    assert_eq!(cache.frame([1; 16], geometry, None, 12), None);
    assert_eq!(cache.frame([2; 16], geometry, None, 12), Some(size));
    assert_eq!(cache.frame([2; 16], [1440., 900., 1.], None, 13), None);
    assert_eq!(cache.frame([2; 16], geometry, None, 14), None);
    assert_eq!(cache.frame([3; 16], [1600., 900., 2.], None, 14), None);
    assert_eq!(
        cache.frame([4; 16], geometry, None, QuickScreens::TTL + 4),
        None
    );
    assert_eq!(
        cache.frame([5; 16], geometry, None, QuickScreens::TTL + 4),
        Some(size)
    );
    assert_eq!(
        cache.frame([6; 16], geometry, Some([f64::NAN, 0.]), 0),
        None
    );
}

#[test]
fn quick_terminal_round_trip_separate_from_windows_and_no_command_replay() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let store = Store::new(root.join("prefs"));
    let module = root.join("前端 目录");
    fs::create_dir(&module)?;
    let shell = |directory, focused| Tree::Shell {
        directory,
        focused,
        title: "检查".into(),
    };
    let mut quick = QuickTerminal {
        tab: Tab {
            tree: Tree::Pair {
                horizontal: true,
                ratio: 0.37,
                children: Box::new([shell(root.clone(), false), shell(module.clone(), true)]),
            },
            title: "终端".into(),
            color: 0,
            zoom: true,
        },
        screens: QuickScreens::default(),
    };
    quick
        .screens
        .frame([9; 16], [1440., 900., 2.], Some([800., 600.]), 32);
    store.save_quick_terminal(Some(&quick))?;
    assert!(store.load_windows()?.is_empty());
    assert_eq!(store.load_quick_terminal()?.as_ref(), Some(&quick));
    let mut bad = serde_json::to_value(&quick)?;
    bad["command"] = "bad".into();
    fs::write(store.quick_path(), serde_json::to_vec(&bad)?)?;
    assert!(store.load_quick_terminal().is_err());
    store.save_quick_terminal(Some(&quick))?;
    fs::rename(&module, root.join("moved"))?;
    assert!(store.load_quick_terminal()?.is_none());
    store.save_quick_terminal(None)?;
    assert!(store.load_quick_terminal()?.is_none());
    let original = root.join("protected");
    fs::rename(store.quick_path(), &original)?;
    std::os::unix::fs::symlink(&original, store.quick_path())?;
    assert!(store.save_quick_terminal(Some(&quick)).is_err());
    assert!(store.load_quick_terminal().is_err());
    assert_eq!(fs::read(original)?, b"null");
    Ok(())
}
