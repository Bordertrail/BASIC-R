use super::*;
#[cfg(debug_assertions)]
mod catalog_probe;
mod close;
pub(super) use close::ProjectClose;
pub(crate) mod quit;
#[cfg(debug_assertions)]
mod quit_probe;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub(crate) fn window_find_probe(mode: Mode) -> bool {
    cfg!(debug_assertions)
        && matches!(mode, Mode::Windows | Mode::Secondary)
        && matches!(
            std::env::var("WB_CATALOG_TEST").as_deref(),
            Ok("window-find" | "source-pinyin")
        )
}

pub(crate) fn monitor_probe(mode: Mode) -> bool {
    cfg!(debug_assertions)
        && matches!(mode, Mode::Windows | Mode::Secondary)
        && std::env::var("WB_CATALOG_TEST").as_deref() == Ok("monitor")
}

#[derive(Default)]
struct Opening(BTreeSet<PathBuf>);
impl Global for Opening {}

pub(super) struct Choice {
    path: PathBuf,
    label: String,
    window: Option<WindowId>,
}

pub(super) fn store() -> Option<Store> {
    let support = ghostty_host::application_support()?;
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::home_dir().map(|p| p.join(".config")))?;
    Some(Store::standard(support, config))
}

pub(super) fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub(super) fn windows(cx: &App) -> Vec<WindowHandle<Workbench>> {
    all_windows(cx)
        .into_iter()
        .filter(|h| {
            !h.read(cx)
                .is_ok_and(|v| v.mode == Mode::Ordinary || v.pages.owner.is_some())
        })
        .collect()
}
pub(super) fn all_windows(cx: &App) -> Vec<WindowHandle<Workbench>> {
    cx.windows()
        .iter()
        .filter_map(|h| h.downcast::<Workbench>())
        .collect()
}

struct WorkspaceCatalog(workbench_services::workspace::catalog::Catalog);
impl Global for WorkspaceCatalog {}

pub(super) fn install_catalog(storage: &Store, cx: &mut App) {
    match workbench_services::workspace::catalog::Catalog::new(storage.clone()) {
        Ok(catalog) => cx.set_global(WorkspaceCatalog(catalog)),
        Err(error) => {
            log::warn!("无法打开最近项目记录 {error}");
            return;
        }
    }
    cx.on_window_closed(|cx, id| {
        cx.global_mut::<WorkspaceCatalog>().0.closed(id.as_u64());
    })
    .detach();
    cx.on_app_quit(|cx| {
        finish_catalog(None, cx);
        async {}
    })
    .detach();
}
pub(super) fn restoring(active: bool, cx: &mut App) {
    if cx.has_global::<WorkspaceCatalog>() {
        let catalog = &mut cx.global_mut::<WorkspaceCatalog>().0;
        if active {
            catalog.begin_restore();
        } else {
            catalog.end_restore();
        }
    }
}
fn finish_catalog(front: Option<&Path>, cx: &mut App) {
    if cx.has_global::<WorkspaceCatalog>()
        && let Err(e) = cx.global_mut::<WorkspaceCatalog>().0.finish(front)
    {
        log::warn!("无法保存退出前打开的项目 {e}");
    }
}
pub(super) fn register(view: &Workbench, w: &Window, cx: &mut App) {
    if view.mode == Mode::Ordinary {
        return;
    }
    if cx.has_global::<WorkspaceCatalog>() {
        cx.global_mut::<WorkspaceCatalog>()
            .0
            .opened(w.window_handle().window_id().as_u64(), &view.session.root);
    } else {
        view.session.record_opened();
    }
}
pub(super) fn activated(w: &Window, cx: &mut App) {
    if cx.has_global::<WorkspaceCatalog>() {
        cx.global_mut::<WorkspaceCatalog>()
            .0
            .activated(w.window_handle().window_id().as_u64());
    }
}
pub(super) fn catalog_error(cx: &App) -> Option<String> {
    cx.try_global::<WorkspaceCatalog>()?
        .0
        .error()
        .map(|reason| format!("工作区记录未保存：{reason}"))
}
pub(super) fn close_all(view: &Workbench, cx: &mut App) {
    let front = (view.mode != Mode::Ordinary).then_some(view.session.root.as_path());
    finish_catalog(front, cx);
    // Let GPUI shut down the whole application in one pass. Closing each
    // NSWindow separately can reactivate another window already being removed.
    ordinary::restore::quit(cx);
}

fn choices(live: BTreeMap<PathBuf, WindowId>, recent: Vec<PathBuf>) -> Vec<Choice> {
    let mut all: BTreeSet<_> = live.keys().cloned().collect();
    all.extend(recent);
    let mut paths = all.into_iter().collect::<Vec<_>>();
    paths.sort_by_cached_key(|p| workbench_services::collation::Name::leaf(p));
    paths
        .iter()
        .map(|path| {
            let short = name(path);
            let label = if paths
                .iter()
                .any(|other| other != path && name(other) == short)
            {
                path.display().to_string()
            } else {
                short
            };
            Choice {
                path: path.clone(),
                label,
                window: live.get(path).copied(),
            }
        })
        .collect()
}

impl Workbench {
    pub(super) fn close_authorized(&self, w: &mut Window, cx: &mut App) {
        w.disable_focus(cx);
        if !ghostty_host::titles::close_host_window(w) {
            w.remove_window();
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn check_windows(&mut self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        let first = c"first-window";
        let second = c"second-window";
        let other = self.session.root.join("子项目");
        if self.mode == Mode::RestoreWindows {
            if step == 5 {
                let peer = windows(cx)
                    .iter()
                    .any(|h| h.read(cx).is_ok_and(|v| v.session.root == other));
                let front = cx
                    .window_stack()
                    .is_some_and(|stack| stack.first() == Some(&w.window_handle()));
                let active = cx.active_window();
                let focused = self.shells[0].ready();
                eprintln!(
                    "Restore windows={} secondary={peer} first={front} key={:?} active={} focused={focused}",
                    windows(cx).len(),
                    active.map(|h| h.window_id()),
                    w.is_window_active()
                );
                if windows(cx).len() == 2
                    && peer
                    && front
                    && focused
                    && w.is_window_active()
                    && active == Some(w.window_handle())
                {
                    eprintln!("Windows restored=2 ordered=true responder=true");
                }
                if w.is_window_active() && active == Some(w.window_handle()) {
                    eprintln!("Windows macOS active=true");
                }
                close_all(self, cx);
            }
            return;
        }
        let pass = match step {
            2 => self.shells[0].probe(first, second, true),
            3 => {
                self.switch(Some(other.clone()), w, cx);
                self.switch(Some(other.join(".")), w, cx);
                true
            }
            6 => {
                self.choose_project([10., 32., 148.], w, cx);
                let ok =
                    self.projects.len() == 2 && self.projects.iter().all(|p| p.window.is_some());
                #[cfg(debug_assertions)]
                {
                    let index = self
                        .projects
                        .iter()
                        .position(|p| p.path == self.session.root)
                        .unwrap();
                    assert!(ghostty_host::titles::project_fixture(w, index, -1));
                    self.poll_project(w, cx);
                    assert!(self.modal.is_none());
                    let live = self
                        .projects
                        .iter()
                        .map(|p| (p.path.clone(), p.window.unwrap()))
                        .collect();
                    self.projects = choices(live, vec![self.session.root.join("未打开/子项目")]);
                    assert!(self.popup_projects([10., 32., 148.], w));
                    let index = self
                        .projects
                        .iter()
                        .position(|p| p.path == self.session.root)
                        .unwrap();
                    let parked = self
                        .projects
                        .iter()
                        .position(|p| p.window.is_none())
                        .unwrap();
                    assert!(ghostty_host::titles::project_fixture(
                        w,
                        index,
                        parked as isize
                    ));
                    assert_eq!(ghostty_host::titles::project_choice(w), 4 + parked as isize);
                    eprintln!("Projects native=true checked=true parked_only=true cancel=true");
                }
                ok
            }
            7 => {
                self.select_page(1, w, cx);
                w.activate_window();
                let mut peers = windows(cx)
                    .into_iter()
                    .filter(|h| h.window_id() != w.window_handle().window_id());
                peers.next().is_some_and(|h| {
                    h.update(cx, |v, _, _| {
                        v.session.root == other && v.shells[0].probe(second, first, true)
                    })
                    .unwrap_or(false)
                })
            }
            8 => {
                #[cfg(debug_assertions)]
                {
                    self.choose_project([10., 32., 148.], w, cx);
                    let index = self
                        .projects
                        .iter()
                        .position(|p| p.path == self.session.root)
                        .unwrap();
                    assert!(ghostty_host::titles::project_fixture(w, index, -2));
                    self.poll_project(w, cx);
                    if self.modal.is_none() && windows(cx).len() == 2 {
                        eprintln!("Projects selected=true reused=true duplicate_paths=true");
                    }
                }
                true
            }
            #[cfg(debug_assertions)]
            9 => {
                assert_eq!(self.active_page_slot(), 1);
                let peer = windows(cx)
                    .into_iter()
                    .find(|h| h.window_id() != w.window_handle().window_id())
                    .unwrap();
                // The return trip must run after the origin window's update.
                cx.defer(move |cx| {
                    peer.update(cx, |s, win, cx| {
                        assert!(win.is_window_active());
                        assert_eq!(s.session.root, other);
                        assert_eq!(s.active_page_slot(), 0);
                        s.choose_project([10., 32., 148.], win, cx);
                        let index = s.projects.iter().position(|p| p.path == other).unwrap();
                        assert!(ghostty_host::titles::project_fixture(win, index, -2));
                        s.poll_project(win, cx);
                        assert!(s.modal.is_none());
                    })
                    .unwrap();
                });
                true
            }
            10 => {
                assert!(w.is_window_active());
                assert_eq!(self.active_page_slot(), 1);
                assert_eq!(self.pages.visible_slots(), [0, 1]);
                assert_eq!(windows(cx).len(), 2);
                eprintln!("Projects roundtrip=true tools_preserved=true tabs_preserved=true");
                self.select_page(0, w, cx);
                true
            }
            11 => {
                let peers: Vec<_> = windows(cx)
                    .into_iter()
                    .filter(|h| h.window_id() != w.window_handle().window_id())
                    .collect();
                let ok = peers.len() == 1
                    && peers[0]
                        .update(cx, |v, other, cx| {
                            let ok = v.shells[0].probe(second, first, false);
                            v.file_action(
                                "保存.txt".into(),
                                false,
                                file_menu::Action::Cut,
                                other,
                                cx,
                            );
                            ok
                        })
                        .unwrap_or(false);
                #[cfg(debug_assertions)]
                if ok {
                    self.probe_project_close(false, w, cx);
                }
                ok
            }
            #[cfg(debug_assertions)]
            12 => self.modal.is_none() && !ghostty_host::titles::attached_sheet(w),
            13 => {
                w.activate_window();
                true
            }
            17 => {
                windows(cx).len() == 1
                    && self.shells[0].probe(first, second, false)
                    && self.shells[0].probe(c"survived", second, true)
            }
            20 => {
                if self.shells[0].probe(c"survived", second, false) {
                    eprintln!("Windows isolated=true duplicate_reused=true survivor=true");
                }
                self.switch(Some(other), w, cx);
                true
            }
            24 | 36 | 45 => {
                let name = match step {
                    24 => "保存.txt",
                    36 => "放弃.txt",
                    _ => "替换.txt",
                };
                let peer = windows(cx)
                    .into_iter()
                    .find(|h| h.window_id() != w.window_handle().window_id())
                    .unwrap();
                peer.update(cx, |v, win, cx| v.visit(name.into(), None, win, cx))
                    .is_ok()
            }
            27 | 39 | 48 => {
                let name = match step {
                    27 => "保存.txt",
                    39 => "放弃.txt",
                    _ => "替换.txt",
                };
                let peer = windows(cx)
                    .into_iter()
                    .find(|h| h.window_id() != w.window_handle().window_id())
                    .unwrap();
                let ok = peer
                    .update(cx, |v, win, cx| {
                        if !v
                            .browser
                            .document
                            .as_ref()
                            .is_some_and(|doc| doc.path == Path::new(name))
                        {
                            return false;
                        }
                        v.source.load("更新后的草稿");
                        if step != 27 {
                            v.files.selection.items.clear();
                            v.file_action(name.into(), false, file_menu::Action::Cut, win, cx);
                        }
                        v.unsaved() && v.engine.clipboard_files().1 == [other.join(name)]
                    })
                    .unwrap_or(false);
                if ok {
                    self.file_action(PathBuf::new(), true, file_menu::Action::Paste, w, cx);
                }
                ok
            }
            28 | 31 | 40 | 49 => {
                let peer = windows(cx)
                    .into_iter()
                    .find(|h| h.window_id() != w.window_handle().window_id())
                    .unwrap();
                peer.update(cx, |v, win, cx| {
                    if v.modal != Some(Modal::Unsaved) {
                        return false;
                    }
                    if step == 49 && !v.engine.file_list(&[other.join("existing")], false) {
                        return false;
                    }
                    v.act(
                        match step {
                            28 => Op::Escape,
                            31 => Op::SaveAndContinue,
                            _ => Op::Discard,
                        },
                        win,
                        cx,
                    );
                    step != 28 || v.unsaved()
                })
                .unwrap_or(false)
            }
            30 => {
                let ok =
                    other.join("保存.txt").exists() && !self.session.root.join("保存.txt").exists();
                self.file_action(PathBuf::new(), true, file_menu::Action::Paste, w, cx);
                ok
            }
            35 | 44 => {
                let (name, expected) = if step == 35 {
                    ("保存.txt", "更新后的草稿")
                } else {
                    ("放弃.txt", "disk")
                };
                let path = self.session.root.join(name);
                !other.join(name).exists()
                    && std::fs::read_to_string(path).is_ok_and(|t| t == expected)
            }
            53 => {
                let ok = other.join("替换.txt").is_file()
                    && !self.session.root.join("替换.txt").exists()
                    && self.engine.clipboard_files().1 == [other.join("existing")];
                if ok {
                    eprintln!(
                        "Cut reopened=true cancel=true saved=true discarded=true replaced=true"
                    );
                }
                ok
            }
            54 => {
                let cut = windows(cx)
                    .into_iter()
                    .find(|h| h.window_id() != w.window_handle().window_id())
                    .is_some_and(|h| {
                        h.update(cx, |s, win, cx| {
                            if s.session.root != other {
                                return false;
                            }
                            let Ok(rows) =
                                workbench_services::files::tree(&other, &Default::default())
                            else {
                                return false;
                            };
                            s.browser.visible = (0..rows.len()).collect();
                            s.browser.rows = rows.into();
                            s.files.selection.items =
                                BTreeSet::from(["docs".into(), "existing".into()]);
                            s.file_action("docs".into(), true, file_menu::Action::Cut, win, cx);
                            s.engine.clipboard_files().1.len() == 2
                        })
                        .unwrap_or(false)
                    });
                if cut {
                    self.file_action(PathBuf::new(), true, file_menu::Action::Paste, w, cx);
                }
                cut
            }
            57 => {
                let root = &self.session.root;
                let ok = !other.join("docs").exists()
                    && root.join("docs/setup.md").is_file()
                    && std::fs::read(root.join("existing")).is_ok_and(|b| b == b"keep")
                    && self.engine.clipboard_files().1 == [other.join("existing")];
                if ok {
                    self.file_action("重试".into(), true, file_menu::Action::Paste, w, cx);
                }
                ok
            }
            59 => {
                let dest = self.session.root.join("重试/existing");
                let ok = !other.join("existing").exists()
                    && std::fs::read(&dest).is_ok_and(|b| b == b"move")
                    && self.engine.clipboard_files().1 == [dest];
                if ok {
                    eprintln!("Windows cut=true partial=true retry=true clipboard=true");
                }
                ok
            }
            #[cfg(debug_assertions)]
            60 => {
                w.activate_window();
                self.visit("保存.txt".into(), None, w, cx);
                true
            }
            #[cfg(debug_assertions)]
            64 => {
                assert_eq!(
                    self.browser.document.as_ref().unwrap().path,
                    Path::new("保存.txt")
                );
                self.source.load("关闭项目时的草稿");
                self.probe_project_close(true, w, cx);
                self.modal == Some(Modal::Unsaved)
            }
            #[cfg(debug_assertions)]
            68 => {
                use ghostty_host::titles::{self, ClosePrompt};
                assert!(self.modal == Some(Modal::Unsaved));
                assert!(titles::attached_sheet(w));
                titles::close_prompt(w, ClosePrompt::TestCancel);
                true
            }
            #[cfg(debug_assertions)]
            71 => {
                assert!(self.modal.is_none() && self.unsaved());
                assert_eq!(self.source.text().as_deref(), Some("关闭项目时的草稿"));
                let original = self.browser.document.as_ref().unwrap().text.clone();
                self.source.load(&original);
                let ok = !self.unsaved()
                    && windows(cx).len() == 2
                    && self.shells[0].probe(c"survived", second, false);
                if ok {
                    eprintln!(
                        "Projects hold_close=true no_confirmation=true close_peer=true current_cancelled=true draft_preserved=true survivor=true"
                    );
                }
                ok
            }
            73 => {
                self.act(Op::Quit, w, cx);
                if self.modal == Some(Modal::Quit) {
                    self.act(Op::Confirm, w, cx);
                }
                return;
            }
            _ => true,
        };
        if !pass {
            eprintln!("Windows failed step={step}");
            close_all(self, cx);
        }
    }

    #[cfg(debug_assertions)]
    fn probe_project_close(&mut self, current: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.choose_project([10., 32., 148.], w, cx);
        let index = self
            .projects
            .iter()
            .position(|p| p.path == self.session.root)
            .unwrap();
        assert!(ghostty_host::titles::project_fixture(
            w,
            index,
            if current { -4 } else { -3 }
        ));
        self.poll_project(w, cx);
    }

    pub(super) fn choose_project(
        &mut self,
        anchor: [f32; 3],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut live = BTreeMap::new();
        for handle in windows(cx) {
            if let Ok(view) = handle.read(cx) {
                live.insert(view.session.root.clone(), handle.window_id());
            }
        }
        let owner = self
            .pages
            .owner
            .map_or(w.window_handle().window_id(), |h| h.window_id());
        live.insert(self.session.root.clone(), owner);
        let recent = if let Some(catalog) = cx.try_global::<WorkspaceCatalog>() {
            catalog.0.recent().to_vec()
        } else {
            (self.mode == Mode::Interactive)
                .then(store)
                .flatten()
                .map(|s| s.recent())
                .transpose()
                .unwrap_or_else(|error| {
                    self.notice = format!("无法读取最近项目：{error}");
                    None
                })
                .unwrap_or_default()
        };
        self.projects = choices(live, recent);
        if self.popup_projects(anchor, w) {
            self.open_modal(Modal::Projects, w, cx);
        }
    }
    fn popup_projects(&self, anchor: [f32; 3], w: &Window) -> bool {
        let Some(current) = self
            .projects
            .iter()
            .position(|p| p.path == self.session.root)
        else {
            return false;
        };
        let labels = self
            .projects
            .iter()
            .map(|p| (p.label.as_str(), p.path.as_path(), p.window.is_some()))
            .collect::<Vec<_>>();
        ghostty_host::titles::project_menu(w, &labels, current, anchor)
    }
    pub(super) fn poll_project(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal != Some(Modal::Projects) {
            return;
        }
        let choice = ghostty_host::titles::project_choice(w);
        if choice == 0 {
            return;
        }
        let n = self.projects.len();
        let index = (choice - 1) as usize;
        if let Some(choice) = self.projects.get(index) {
            let path = choice.path.clone();
            if path == self.session.root {
                self.act(Op::Escape, w, cx);
                return;
            }
            if let Some(peer) = windows(cx)
                .into_iter()
                .find(|h| h.read(cx).is_ok_and(|v| v.session.root == path))
            {
                self.act(Op::Escape, w, cx);
                // Switching to a live workspace only brings its window forward.
                // Even a deliberately closed workspace tab must stay closed.
                if peer
                    .update(cx, |_, w, _| ghostty_host::titles::focus_project(w))
                    .is_ok()
                {
                    return;
                }
            }
            self.switch(Some(path), w, cx);
        } else if index == n * 2 {
            self.switch(None, w, cx);
        } else if index > n * 2 {
            // Closing uses the original menu index, including any skipped recent projects.
            let target = self
                .projects
                .get(index - (2 * n + 1))
                .and_then(|p| Some((p.window?, p.path.clone())));
            self.act(Op::Escape, w, cx);
            if let Some((id, root)) = target {
                self.close_selected_project(id, root, w, cx);
            }
        } else if let Some(choice) = self.projects.get(index - n).filter(|p| p.window.is_none()) {
            self.forget(choice.path.clone(), w, cx);
        } else {
            self.act(Op::Escape, w, cx);
        }
    }

    pub(super) fn switch(&mut self, path: Option<PathBuf>, w: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.modal == Some(Modal::Projects);
        self.act(Op::Escape, w, cx);
        if path.is_none()
            && matches!(
                self.mode,
                Mode::Ordinary | Mode::Interactive | Mode::EditTest
            )
        {
            launcher::open(
                self.engine.clone(),
                (self.mode == Mode::EditTest).then(|| self.session.root.clone()),
                cx,
            );
            return;
        }
        let prompt = path.is_none().then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                directories: true,
                files: false,
                multiple: false,
                prompt: Some("打开项目工作区".into()),
            })
        });
        let engine = self.engine.clone();
        let mode = if self.mode == Mode::Interactive {
            Mode::Interactive
        } else {
            Mode::Secondary
        };
        let state = (mode == Mode::Interactive).then(store).flatten();
        #[cfg(debug_assertions)]
        let state = if self.mode == Mode::Windows
            && std::env::var_os("WB_CATALOG_TEST").as_deref()
                == Some(std::ffi::OsStr::new("checkpoint"))
        {
            std::env::var_os("WB_TEST_STATE").map(|dir| Store::new(dir.into()))
        } else {
            state
        };
        let from_menu = path.clone().filter(|_| mode == Mode::Interactive && chosen);
        cx.spawn_in(w, async move |this, cx| {
            let validate = from_menu.is_some();
            let result: Result<(), String> = async {
                let path = if let Some(prompt) = prompt {
                    let selected = prompt
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?;
                    let Some(path) = selected.and_then(|mut paths| paths.pop()) else {
                        return Ok(());
                    };
                    path
                } else {
                    path.unwrap()
                };
                let session = cx
                    .background_executor()
                    .spawn(async move {
                        if validate {
                            workbench_services::configuration::Commands::read(&path)?;
                        }
                        Session::open(Some(path), PathBuf::new(), state)
                            .map(|s| s.prepare(mode == Mode::Interactive, None))
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                launch(session, engine, mode, cx).await?;
                Ok(())
            }
            .await;
            if let Err(error) = result {
                crate::sheet::update_origin(&this, cx, |s, w, cx| {
                    if let Some(path) = from_menu {
                        drop(w.prompt(
                            PromptLevel::Warning,
                            tr("无法打开工作区。"),
                            Some(&path.display().to_string()),
                            &[tr("确定")],
                            cx,
                        ));
                    }
                    s.notice = format!("{} {error}", tr("无法打开工作区。"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn focus_project(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.pages.closed[0] {
            self.select_page(0, w, cx)
        }
        ghostty_host::titles::focus_project(w);
    }
    fn forget(&mut self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        self.act(Op::Escape, w, cx);
        if (self.mode != Mode::Interactive && !cx.has_global::<WorkspaceCatalog>())
            || path == self.session.root
            || windows(cx)
                .iter()
                .any(|h| h.read(cx).is_ok_and(|v| v.session.root == path))
        {
            return;
        }
        if cx.has_global::<WorkspaceCatalog>() {
            cx.global_mut::<WorkspaceCatalog>().0.forget(&path);
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { store().map(|s| s.forget(&path)).transpose() })
                .await;
            if let Err(error) = result {
                let _ = this.update(cx, |s, cx| {
                    s.notice = format!("无法移除最近项目：{error}");
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

pub(super) async fn launch(
    session: Session,
    engine: Engine,
    mode: Mode,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    let key = session.root.clone();
    let pending = cx.update(|cx| {
        for handle in windows(cx) {
            if handle
                .read(cx)
                .is_ok_and(|v| v.session.root == session.root)
            {
                return handle
                    .update(cx, |s, w, cx| s.focus_project(w, cx))
                    .map(|_| None)
                    .map_err(|e| e.to_string());
            }
        }
        if !cx.default_global::<Opening>().0.insert(key.clone()) {
            return Ok(None);
        }
        let engine = engine.for_directory(&session.root);
        Ok(Some(open_project_window(session, engine, mode, cx)))
    })?;
    if let Some(pending) = pending {
        let result = pending.await;
        cx.update(|cx| cx.default_global::<Opening>().0.remove(&key));
        result?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{BTreeMap, PathBuf, WindowId, choices};
    #[test]
    fn duplicates_use_path_and_live_windows_cannot_be_forgotten() {
        let a = PathBuf::from("/one/app");
        let b = PathBuf::from("/two/app");
        let list = choices(BTreeMap::from([(a.clone(), WindowId::from(1))]), vec![a, b]);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].window, Some(WindowId::from(1)));
        assert!(list[1].window.is_none());
        assert_eq!(list[1].label, "/two/app");
    }
}
