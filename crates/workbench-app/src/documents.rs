use super::*;
use ghostty_host::titles;
use std::{io, os::unix::fs::MetadataExt, path::Path};
use url::Url;

#[derive(Debug, PartialEq)]
struct Target {
    path: PathBuf,
    directory: bool,
    identity: (u64, u64, i64, i64),
}
fn checked(path: &Path) -> io::Result<&str> {
    path.to_str().filter(|s| !s.chars().any(|c| c.is_control() || matches!(c, '\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{feff}')))
    .ok_or_else(||io::Error::other(tr("路径包含隐藏控制字符或无效文本。")))
}
fn resolve(raw: &str) -> io::Result<Target> {
    let invalid = || io::Error::other(tr("仅支持本机文件或文件夹。"));
    if raw.chars().any(char::is_control) {
        return Err(invalid());
    }
    let url = Url::parse(raw).map_err(|_| invalid())?;
    if url.scheme() != "file"
        || url.host().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    let path = url.to_file_path().map_err(|_| invalid())?;
    checked(&path)?;
    let path = path.canonicalize()?;
    checked(&path)?;
    let m = path.metadata()?;
    if !(m.is_dir() || m.is_file()) {
        return Err(invalid());
    }
    Ok(Target {
        path,
        directory: m.is_dir(),
        identity: (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()),
    })
}
fn approve(
    raw: &str,
    mut confirm: impl FnMut(&str) -> bool,
) -> io::Result<Option<(PathBuf, Option<String>)>> {
    let target = resolve(raw)?;
    if target.directory {
        return Ok(Some((target.path, None)));
    }
    let file = checked(&target.path)?;
    if !confirm(file) {
        return Ok(None);
    }
    if target != resolve(raw)? {
        return Err(io::Error::other(tr("文件已改变，请重新打开。")));
    }
    let input = format!("'{}'; exit\n", file.replace('\'', r#"'"'"'"#));
    Ok(Some((
        target.path.parent().unwrap().to_owned(),
        Some(input),
    )))
}
pub(super) enum Request {
    Document(String),
    Service { tab: bool, paths: Vec<PathBuf> },
}

fn service_dirs(paths: Vec<PathBuf>) -> io::Result<Vec<PathBuf>> {
    let mut seen = std::collections::HashSet::new();
    let mut dirs = Vec::new();
    for path in paths {
        if !path.is_absolute() {
            return Err(io::Error::other(tr("仅支持本机文件或文件夹。")));
        }
        checked(&path)?;
        let directory = if path.metadata()?.is_dir() {
            path
        } else {
            path.parent()
                .ok_or_else(|| io::Error::other(tr("无法打开文件")))?
                .to_owned()
        }
        .canonicalize()?;
        checked(&directory)?;
        if seen.insert(directory.clone()) {
            dirs.push(directory);
        }
    }
    Ok(dirs)
}

// No candidate opens a standalone window. A declined request must not open
// anything, even when another ordinary terminal could accept the tab.
pub(super) enum TabTarget {
    Native(Option<isize>),
    Project(WindowHandle<Workbench>),
}

pub(super) fn parent(cx: &mut App) -> Result<TabTarget, ()> {
    let preferred = titles::preferred_parent();
    let mut seen = std::collections::HashSet::new();
    let mut candidates = cx
        .active_window()
        .into_iter()
        .chain(cx.window_stack().unwrap_or_default())
        .filter_map(|w| w.downcast::<Workbench>())
        .chain(projects::all_windows(cx))
        .filter(|w| seen.insert(w.window_id()))
        .collect::<Vec<_>>();
    if let Some(number) = preferred
        && let Some(index) = candidates.iter().position(|h| {
            h.update(cx, |_, w, _| titles::parent(w) == Some(number))
                .unwrap_or(false)
        })
    {
        let first = candidates.remove(index);
        candidates.insert(0, first);
    }
    for h in candidates {
        let choice = h
            .update(cx, |s, w, _| {
                if titles::quick_host(w) || !titles::selected_terminal(w) {
                    return None;
                }
                let target = if s.mode == Mode::Ordinary {
                    TabTarget::Native(Some(titles::parent(w)?))
                } else if s.mode == Mode::Interactive
                    || (cfg!(debug_assertions) && s.mode == Mode::EditTest)
                {
                    TabTarget::Project(h)
                } else {
                    return None;
                };
                Some(ordinary::allow_tab(w).then_some(target).ok_or(()))
            })
            .ok()
            .flatten();
        if let Some(target) = choice {
            return target;
        }
    }
    Ok(TabTarget::Native(None))
}

pub(super) fn install(
    engine: ghostty_host::WeakEngine,
    tx: async_channel::Sender<Request>,
    rx: async_channel::Receiver<Request>,
    cx: &mut App,
) {
    ghostty_host::services::install(move |tab, paths| {
        tx.try_send(Request::Service { tab, paths }).is_ok()
    });
    cx.spawn(async move |cx| {
        while let Ok(request) = rx.recv().await {
            let Some(engine) = engine.upgrade() else {
                break;
            };
            let targets = match request {
                Request::Document(raw) => approve(&raw, |file| {
                    titles::document_alert(tr("允许 BASIC-R 执行此文件吗？"), file, true)
                })
                .map(|target| {
                    target
                        .into_iter()
                        .map(|(dir, input)| (dir, input, titles::drop_tab()))
                        .collect::<Vec<_>>()
                }),
                Request::Service { tab, paths } => {
                    cx.background_executor()
                        .spawn(async move {
                            service_dirs(paths)
                                .map(|dirs| dirs.into_iter().map(|dir| (dir, None, tab)).collect())
                        })
                        .await
                }
            };
            let targets = match targets {
                Ok(t) => t,
                Err(error) => {
                    titles::document_alert(tr("无法打开文件"), &error.to_string(), false);
                    continue;
                }
            };
            for (dir, input, tab) in targets {
                let session = match Session::open(Some(dir.clone()), dir, None) {
                    Ok(session) => session,
                    Err(error) => {
                        titles::document_alert(tr("无法打开文件"), &error.to_string(), false);
                        continue;
                    }
                };
                let shell = engine.for_directory(&session.root);
                let parent = if tab {
                    match cx.update(parent) {
                        Ok(TabTarget::Native(parent)) => parent,
                        Ok(TabTarget::Project(host)) => {
                            let _ = cx.update(|cx| {
                                host.update(cx, |s, w, cx| {
                                    s.open_document_page(&shell, input.as_deref(), w, cx);
                                })
                            });
                            continue;
                        }
                        Err(()) => break,
                    }
                } else {
                    None
                };
                let pending = cx.update(|cx| {
                    ordinary::open(
                        session,
                        input.map(ordinary::Initial::Input),
                        shell,
                        parent,
                        cx,
                    )
                });
                if let Err(error) = pending.await {
                    titles::document_alert(tr("无法打开文件"), &error.to_string(), false);
                }
            }
        }
    })
    .detach();
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn service_check(&self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        use std::{fs, os::unix::fs::PermissionsExt};
        let cwd_matches = |dir: &Path| {
            fs::read_to_string(dir.join("service-cwd"))
                .is_ok_and(|printed| Path::new(printed.trim_end_matches('\n')) == dir)
        };
        if matches!(step, 1 | 9 | 27) {
            let dir = self.session.root.join(format!("服务 {step}"));
            fs::create_dir(&dir).unwrap();
            let file = dir.join("selected.command");
            fs::write(&file, "#!/bin/sh\necho bad > unexpected\n").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
            if !ghostty_host::services::fixture(&dir, step != 1) {
                cx.quit();
            }
        } else if step == 21 {
            let peers = projects::all_windows(cx)
                .into_iter()
                .filter(|h| h.window_id() != w.window_handle().window_id())
                .collect::<Vec<_>>();
            let ok = peers.len() == 2
                && [1, 9].into_iter().all(|step| {
                    let dir = self.session.root.join(format!("服务 {step}"));
                    cwd_matches(&dir)
                        && !dir.join("unexpected").exists()
                        && peers.iter().any(|h| {
                            h.update(cx, |s, w, _| {
                                s.session.root == dir
                                    && ghostty_host::titles::tab_index(w)
                                        == if step == 1 { 1 } else { 2 }
                                    && s.shells[0].ready()
                            })
                            .unwrap_or(false)
                        })
                });
            eprintln!("Services window_tab={ok} dedup={ok} directory_only={ok}");
            for h in peers {
                let _ = h.update(cx, |_, w, _| w.remove_window());
            }
        } else if step >= 32 {
            let dir = self.session.root.join("服务 27");
            let valid = self.pages.extra.len() == 1
                && self.pages.current().is_some_and(|p| {
                    p.ready()
                        && cwd_matches(&dir)
                        && p.restore_directory().as_ref() == Some(&dir)
                        && p.directory().is_none_or(|p| p == dir)
                        && p.fixture_pid() != 0
                })
                && projects::all_windows(cx).len() == 1
                && !dir.join("unexpected").exists();
            if valid || step >= 58 {
                eprintln!(
                    "Services project_tab={valid} count={} physical_pwd={} restored={:?}",
                    self.pages.extra.len(),
                    cwd_matches(&dir),
                    self.pages.current().and_then(Pane::restore_directory)
                );
                projects::close_all(self, cx);
            }
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn document_check(&self, step: u32, w: &mut Window, cx: &mut Context<Self>) {
        use std::{fs, os::unix::fs::PermissionsExt};
        let dir = self.session.root.join("脚本 01");
        let script = dir.join("带 ' 空格.command");
        if step == 1 {
            fs::create_dir(&dir).unwrap();
            fs::write(
                &script,
                "#!/bin/sh\necho $PPID > shellpid\nprintf DOC-OK > result\nprintf DOC-DONE\n",
            )
            .unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
            let raw = Url::from_file_path(&script).unwrap();
            let (cwd, input) = approve(raw.as_str(), |file| file == script.to_str().unwrap())
                .unwrap()
                .unwrap();
            let session = Session::open(Some(cwd), dir, None).unwrap();
            let engine = self.engine.for_directory(&session.root);
            let pending = ordinary::open(
                session,
                input.map(ordinary::Initial::Input),
                engine,
                None,
                cx,
            );
            cx.spawn(async move |_, _| {
                pending.await.unwrap();
            })
            .detach();
        } else if step == 13 {
            let ok = projects::all_windows(cx)
                .into_iter()
                .filter(|h| h.window_id() != w.window_handle().window_id())
                .any(|h| {
                    h.update(cx, |s, _, _| {
                        s.session.root == dir
                            && s.shells[0].exited()
                            && s.shells[0].probe(c"DOC-DONE", c"not found", false)
                            && s.shells[0].dismiss_finished()
                    })
                    .unwrap_or(false)
                });
            if let Ok(pid) = fs::read_to_string(dir.join("shellpid")) {
                eprintln!("M0 pid={}", pid.trim());
            }
            let cwd = fs::read_to_string(dir.join("result")).is_ok_and(|s| s == "DOC-OK");
            let isolated = self.shells[0].probe(c"", c"DOC-DONE", false);
            eprintln!(
                "Document script={ok} cwd={cwd} waited={ok} isolated={isolated} tab={}",
                titles::drop_tab()
            );
        } else if step == 23 {
            if projects::all_windows(cx).len() == 1 {
                eprintln!("Document dismiss=true");
            }
            cx.quit();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Path, Url, approve};
    use std::fs;
    fn url(path: &Path) -> String {
        Url::from_file_path(path).unwrap().into()
    }
    #[test]
    fn directories_and_cancel_never_send_input() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("run.command");
        fs::write(&file, "").unwrap();
        assert_eq!(
            approve(&url(tmp.path()), |_| panic!()).unwrap(),
            Some((tmp.path().canonicalize().unwrap(), None))
        );
        assert_eq!(approve(&url(&file), |_| false).unwrap(), None);
    }
    #[test]
    fn changed_file_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("run.command");
        fs::write(&file, "").unwrap();
        assert!(
            approve(&url(&file), |_| {
                fs::rename(&file, tmp.path().join("old")).unwrap();
                fs::write(&file, "changed").unwrap();
                true
            })
            .is_err()
        );
    }
    #[test]
    fn quoted_path_is_one_shell_word() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("中文 ' $HOME; ! test.command");
        fs::write(&file, "").unwrap();
        let (dir, input) = approve(&url(&file), |s| {
            s == file.canonicalize().unwrap().to_str().unwrap()
        })
        .unwrap()
        .unwrap();
        let input = input.unwrap();
        let command = format!("printf %s {}", input.strip_suffix("; exit\n").unwrap());
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", &command])
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(
            out.stdout,
            file.canonicalize().unwrap().as_os_str().as_encoded_bytes()
        );
    }
    #[test]
    fn reject_remote_hidden_and_alias() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("bad\nname");
        fs::write(&file, "").unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        for raw in [
            url(&file),
            url(&link),
            "file://remote/private/tmp".into(),
            "https://example.org".into(),
        ] {
            assert!(approve(&raw, |_| panic!()).is_err());
        }
    }
}
