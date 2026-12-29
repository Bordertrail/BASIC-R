//! One-shot LaunchServices project requests. Consume before GPUI creates
//! background workers and before Ghostty or a command can inherit them.
use super::*;
use std::path::{Component, Path};

const VARIABLES: [&str; 3] = [
    "GHOSTTY_PROJECT_WORKSPACE",
    "GHOSTTY_PROJECT_TOOLS",
    "GHOSTTY_PROJECT_FILE",
];

#[derive(Default)]
pub(super) struct Request {
    pub root: Option<PathBuf>,
    git: Option<bool>,
    file: Option<PathBuf>,
}

impl Request {
    pub(super) fn take_at_entry() -> Self {
        // A nested launch may come from another quick terminal or a shell
        // left behind by Codex. Only a new surface may set these markers.
        for key in [
            "GHOSTTY_QUICK_TERMINAL",
            "WORKBENCH_CLI",
            "WORKBENCH_PROJECT",
        ] {
            // SAFETY: main calls this before loading frameworks or workers.
            unsafe { std::env::remove_var(key) };
        }
        let [root, pane, file] = VARIABLES.map(|key| {
            let value = std::env::var_os(key)?;
            // SAFETY: only called at entry, before any worker, framework or
            // subprocess initialization, never during application operation.
            unsafe { std::env::remove_var(key) };
            (!value.is_empty()).then_some(value)
        });
        let root = root.map(PathBuf::from).map(|path| {
            if let Ok(tail) = path.strip_prefix("~")
                && let Some(home) = std::env::home_dir()
            {
                return home.join(tail);
            }
            path
        });
        Self {
            root,
            git: match pane.as_deref().and_then(|s| s.to_str()) {
                Some("git") => Some(true),
                Some("files") => Some(false),
                _ => None,
            },
            file: file.map(PathBuf::from),
        }
    }
    pub(super) fn select(&self, session: &mut Session) {
        if self.git.is_none() && self.file.is_none() {
            return;
        }
        session.browser.tools_visible = false;
        session.browser.git_visible = self.git == Some(true) && self.file.is_none();
        session.state.collapsed = false;
        let Some(file) = &self.file else { return };
        if !file
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
            || file.to_str().is_none()
        {
            session.notice = "无法打开文件，请指定项目内的相对路径".into();
            return;
        }
        let file: PathBuf = file
            .components()
            .filter(|c| matches!(c, Component::Normal(_)))
            .collect();
        if file.as_os_str().is_empty() {
            return;
        }
        let state = &mut session.browser;
        if state.opened.as_ref() != Some(&file) {
            state.set_editor_position(None);
        }
        for parent in file.ancestors().skip(1).filter(|p| *p != Path::new("")) {
            if !state.expanded.iter().any(|p| p == parent) {
                state.expanded.push(parent.to_owned());
            }
        }
        state.opened = Some(file);
    }
}

#[cfg(debug_assertions)]
pub(super) fn check(view: &Workbench, n: u32, w: &mut Window) -> bool {
    let Ok(test) = std::env::var("WB_PROJECT_REQUEST") else {
        return false;
    };
    if n < 8 {
        return true;
    }
    let valid = view.shells.len() == 1
        && VARIABLES.iter().all(|key| std::env::var_os(key).is_none())
        && view.session.root.ends_with("项目 01")
        && !view.tools.visible
        && match test.as_str() {
            "git" => view.git.visible,
            "file" => {
                !view.git.visible
                    && view.browser.document.as_ref().is_some_and(|d| {
                        d.path == Path::new("源代码/例子.txt") && d.text == "前😀\n终端后"
                    })
                    && view.browser.expanded.contains(Path::new("源代码"))
            }
            _ => false,
        };
    if valid || n >= 45 {
        eprintln!("Project request {test} valid={valid}");
        w.remove_window();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn explicit_file_wins_and_parent_escape_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let mut session = Session::open(Some(tmp.path().to_owned()), PathBuf::new(), None).unwrap();
        session.browser.tools_visible = true;
        session.browser.git_visible = true;
        session.state.collapsed = true;
        session.browser.start = Some(31);
        let mut req = Request {
            root: None,
            git: Some(true),
            file: Some("./源代码/例子.txt".into()),
        };
        req.select(&mut session);
        assert!(
            !session.browser.tools_visible
                && !session.browser.git_visible
                && !session.state.collapsed
        );
        assert_eq!(session.browser.start, None);
        assert_eq!(session.browser.expanded, vec![PathBuf::from("源代码")]);
        for bad in ["../other", "/other", "src/../../other"] {
            req.file = Some(bad.into());
            req.select(&mut session);
            assert_eq!(
                session.browser.opened.as_deref(),
                Some(Path::new("源代码/例子.txt"))
            );
            assert!(session.notice.contains("相对路径"));
        }
    }
}
