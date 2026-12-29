use super::*;

const CHILD: &str = "数据/2/E\u{301}cole.md";
const HIDDEN: &str = "数据/10/中文😀很长很长的文件名称需要保留末尾部分.json";
const OTHER: &str = "数据/2/other.txt";

fn prepare(root: &Path) {
    let git = |args: &[&str]| {
        let status = std::process::Command::new("/usr/bin/git")
            .current_dir(root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                "-c",
                "user.name=Tree",
                "-c",
                "user.email=tree@example.invalid",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["add", "--", "编辑.txt"]);
    git(&["commit", "-qm", "base"]);
    for (name, body) in [
        ("编辑.txt", "保存之前\n"),
        (CHILD, "# 中文组合字符"),
        (OTHER, "text"),
        (HIDDEN, "{}"),
    ] {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    git(&["add", "--", OTHER]);
}

impl Workbench {
    fn filter_tree_probe(&mut self, query: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.filter.set_query(tr("筛选文件"), Some(query));
        self.poll_filter(w, cx);
        assert_eq!(self.browser.filter, query);
    }
    pub(crate) fn tree_probe_pending(&mut self, n: u32, cx: &mut Context<Self>) -> bool {
        self.modal == Some(Modal::FileBusy)
            || self.editor.saving
            || matches!(
                n,
                7 | 19 | 26 | 35 | 40 | 43 | 46 | 50 | 54 | 67 | 70 | 74 | 78
            ) && (self.browser.loading || self.quick.loading || self.reload_pending_status(cx))
    }
    pub(crate) fn probe_tree(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) {
        let child = Path::new(CHILD);
        let hidden = Path::new(HIDDEN);
        let resize = |w: &mut Window, width: f32| w.resize(size(px(width), px(710.)));
        match n {
            1 => {
                resize(w, 1160.);
                prepare(&self.session.root);
                self.browser.expanded = ["数据", "数据/2", "数据/10"].map(PathBuf::from).into();
                self.refresh_tree(cx);
                self.refresh_quick(cx);
            }
            7 => {
                assert!(self.tree_available());
                self.files.selection.one(hidden.into());
                self.files.selection.items.insert(child.into());
                assert_eq!(self.tree_target(), (child.into(), false, 2));
                self.check_tree_actions(child, false, false, true);
                self.check_tree_actions(Path::new(OTHER), false, true, true);
                self.check_tree_actions(Path::new(""), true, false, false);
                self.act(Op::Filter, w, cx);
            }
            9 => {
                self.filter_tree_probe("ÉCOLE", w, cx);
                let paths = self
                    .browser
                    .visible
                    .iter()
                    .map(|&i| self.browser.rows[i].path.as_path())
                    .collect::<Vec<_>>();
                assert_eq!(paths, [Path::new("数据"), Path::new("数据/2"), child]);
                assert_eq!(self.tree_target(), (child.into(), false, 1));
                self.check_tree_actions(child, false, true, true);
            }
            12 => {
                self.tree_focus.focus(w, cx);
                self.tree_edit(Some(file_menu::Action::Copy), w, cx);
                let (_, paths) = self.engine.clipboard_files();
                assert_eq!(paths.len(), 1);
                assert_eq!(
                    paths[0].canonicalize().unwrap(),
                    self.session.root.join(child).canonicalize().unwrap()
                );
                assert!(self.files.selection.items.contains(hidden));
                self.act(Op::ClearTreeFilter, w, cx);
                assert!(self.browser.filter_open && self.browser.filter.is_empty());
                assert_eq!(self.tree_target(), (child.into(), false, 2));
                eprintln!("Tree visible_only=true preserved=true context=true clipboard=true");
            }
            15 => {
                assert!(self.filter.view.focus_handle(cx).is_focused(w));
                self.filter_tree_probe("查不到的项目", w, cx);
                assert!(self.browser.visible.is_empty());
                assert_eq!(self.tree_target(), (PathBuf::new(), true, 0));
            }
            19 => {
                self.filter_tree_probe("数据", w, cx);
                assert_eq!(self.browser.visible.len(), 6);
                self.tree_focus.focus(w, cx);
                self.tree_edit(None, w, cx);
                assert_eq!(self.tree_target(), ("数据".into(), false, 6));
                self.check_tree_actions(Path::new("数据/2"), true, false, true);
                self.tree_edit(Some(file_menu::Action::Copy), w, cx);
                let paths = self.engine.clipboard_files().1;
                assert_eq!(paths.len(), 1);
                assert!(paths[0].ends_with("数据"));
                self.files.selection.one("数据/2".into());
                assert_eq!(self.tree_target(), ("数据/2".into(), true, 1));
                self.act(Op::Filter, w, cx);
                self.read_file(hidden.into(), w, cx);
            }
            23 => {
                assert_eq!(self.browser.document.as_ref().unwrap().path, hidden);
                self.act(Op::Filter, w, cx);
                self.filter_tree_probe("不存在", w, cx);
                self.act(Op::Locate, w, cx);
            }
            26 => {
                assert!(self.tree_focus.is_focused(w));
                assert!(self.browser.filter_open && self.browser.filter.is_empty());
                assert_eq!(self.tree_target(), (hidden.into(), false, 1));
                self.act(Op::Filter, w, cx);
                assert_eq!(self.quick.marks.get(Path::new("编辑.txt")), Some(&'M'));
                assert_eq!(self.quick.marks.get(Path::new(OTHER)), Some(&'A'));
                assert_eq!(self.quick.tree_mark(hidden), Some('?'));
                assert_eq!(self.quick.tree_mark(child), Some('?'));
                assert_eq!(
                    self.quick.tree_mark(Path::new("数据/2/École.md")),
                    Some('?')
                );
                assert_eq!(mark(Path::new("x.e\u{301}色😀x")), "E\u{301}色😀");
            }
            29 => resize(w, 480.),
            32 => {
                assert_eq!(w.viewport_size().width, px(480.));
                resize(w, 1320.);
                let mut face = cx.global::<fonts::Typography>().0.clone();
                face.0[2].size = Some(22);
                assert!(self.engine.apply_style(&face, None));
                cx.global_mut::<fonts::Typography>().0 = face;
                self.act(Op::Filter, w, cx);
                self.filter_tree_probe("数据", w, cx);
            }
            35 => {
                assert_eq!(fonts::row_height(cx), 34.);
                assert_eq!(self.browser.visible.len(), 6);
                eprintln!(
                    "Tree cleared=true empty=true locate=true marks=true font=true narrow=true"
                );
            }
            37 => {
                self.file_action("数据/2".into(), true, file_menu::Action::New, w, cx);
                self.test_file_answer(Some("本地😀.txt"), Some(c"file-new"));
            }
            40 => {
                let path = PathBuf::from("数据/2/本地😀.txt");
                assert!(self.session.root.join(&path).is_file());
                assert_eq!(self.files.selection.anchor.as_ref(), Some(&path));
                assert_eq!(self.browser.filter, "数据");
                self.file_action(path, false, file_menu::Action::Rename, w, cx);
                self.test_file_answer(Some("新名字😀.txt"), Some(c"file-rename"));
            }
            43 => {
                assert!(self.session.root.join("数据/2/新名字😀.txt").is_file());
                assert!(!self.session.root.join("数据/2/本地😀.txt").exists());
                assert_eq!(self.browser.filter, "数据");
                self.file_action(PathBuf::new(), true, file_menu::Action::Folder, w, cx);
                self.test_file_answer(Some("新目录"), Some(c"file-folder"));
            }
            46 => {
                assert!(self.browser.filter.is_empty() && self.browser.filter_open);
                assert!(self.session.root.join("新目录").is_dir());
                self.files.selection.items.insert(hidden.into());
                self.file_action("新目录".into(), true, file_menu::Action::Trash, w, cx);
                self.test_file_answer(None, Some(c"file-multi"));
            }
            50 => {
                assert!(self.session.root.join("新目录").is_dir());
                assert!(self.session.root.join(hidden).is_file());
                assert_eq!(self.files.selection.items.len(), 2);
                self.act(Op::Filter, w, cx);
                self.read_file("编辑.txt".into(), w, cx);
                eprintln!(
                    "File prompts create=true rename=true filter=true folder=true multi_cancel=true"
                );
            }
            54 => {
                assert_eq!(
                    self.browser.document.as_ref().unwrap().path,
                    Path::new("编辑.txt")
                );
                self.source.load("保留😀草稿");
                self.files.selection.one("编辑.txt".into());
                self.file_action("编辑.txt".into(), false, file_menu::Action::Trash, w, cx);
                self.test_file_answer(Some(""), Some(c"file-trash"));
            }
            57 => {
                assert!(self.modal == Some(Modal::Unsaved));
                self.act(Op::Escape, w, cx);
                assert_eq!(self.source.text().as_deref(), Some("保留😀草稿"));
                assert_eq!(
                    std::fs::read_to_string(self.session.root.join("编辑.txt")).unwrap(),
                    "保存之前
"
                );
            }
            60 => {
                self.file_action("编辑.txt".into(), false, file_menu::Action::Trash, w, cx);
                self.test_file_answer(Some(""), None);
            }
            63 => {
                assert!(self.modal == Some(Modal::Unsaved));
                std::fs::write(self.session.root.join("编辑.txt"), "外部改动").unwrap();
                self.act(Op::Discard, w, cx);
                assert_eq!(self.source.text().as_deref(), Some("保留😀草稿"));
                assert_eq!(
                    self.browser.error.as_deref(),
                    Some(tr("所选文件已变化，请重新确认。"))
                );
                assert_eq!(
                    std::fs::read_to_string(self.session.root.join("编辑.txt")).unwrap(),
                    "外部改动"
                );
                eprintln!("File prompts cancel_draft=true stale_discard=true draft_preserved=true");
            }
            66 => {
                self.files.selection.one("编辑.txt".into());
                self.probe_zip_menu("编辑.txt", false, file_menu::Action::Compress, w, cx);
                assert_eq!(
                    self.browser.error.as_deref(),
                    Some(tr("所选文件有未保存的更改，请先保存再压缩。"))
                );
                assert!(!self.session.root.join("编辑.txt.zip").exists());
                self.browser.error = None;
            }
            67 => {
                self.files.selection.one("数据/2".into());
                self.files.selection.items.insert("数据/10".into());
                assert_eq!(self.tree_target().2, 2);
                self.probe_zip_menu("数据/2", true, file_menu::Action::Compress, w, cx);
            }
            70 => {
                let archive = PathBuf::from("数据").join(format!("{}.zip", tr("归档")));
                assert_eq!(
                    self.tree_target(),
                    (archive.clone(), false, 1),
                    "{:?}",
                    self.browser.error
                );
                assert!(self.session.root.join(archive).is_file());
            }
            71 | 75 => {
                let archive = format!("数据/{}.zip", tr("归档"));
                self.files.selection.one(archive.clone().into());
                self.probe_zip_menu(&archive, false, file_menu::Action::Extract, w, cx);
            }
            74 | 78 => {
                let mut name = tr("归档").to_owned();
                if n == 78 {
                    name.push_str(" 2");
                }
                let folder = PathBuf::from("数据").join(name);
                assert_eq!(
                    self.tree_target(),
                    (folder.clone(), true, 1),
                    "{:?}",
                    self.browser.error
                );
                for src in [child, hidden, Path::new(OTHER)] {
                    let copy = folder.join(src.strip_prefix("数据").unwrap());
                    assert_eq!(
                        std::fs::read(self.session.root.join(copy)).unwrap(),
                        std::fs::read(self.session.root.join(src)).unwrap()
                    );
                }
                assert_eq!(self.source.text().as_deref(), Some("保留😀草稿"));
                if n == 78 {
                    eprintln!(
                        "Tree ZIP menu=true multi=true extracted=true collision=true draft=true"
                    );
                }
            }
            79 => return w.remove_window(),
            _ => {}
        }
        cx.notify();
        crate::request_fixture_frame(w, cx);
        if let Some(label) = match n {
            11 => Some(c"tree-filter"),
            14 => Some(c"tree-cleared"),
            18 => Some(c"tree-empty"),
            28 => Some(c"tree-mark"),
            31 => Some(c"tree-narrow"),
            35 => Some(c"tree-large"),
            70 => Some(c"tree-compressed"),
            74 => Some(c"tree-extracted"),
            _ => None,
        } {
            self.engine.fixture_screenshot(&self.shells[0], label);
        }
    }
}
