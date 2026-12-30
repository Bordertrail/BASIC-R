use super::*;
use ghostty_host::titles::popover;
use std::time::Instant;
use std::{cell::Cell, rc::Rc};
use workbench_services::collation::Needle;
use workbench_services::git::{Branch, Destination, Refresh};
#[cfg(debug_assertions)]
mod foreground;
mod host;
mod panel;
#[cfg(debug_assertions)]
pub(crate) mod parents;
#[cfg(debug_assertions)]
mod probe;

pub(crate) struct Quick {
    reads: Option<Arc<Refresh>>,
    pub marks: std::collections::HashMap<PathBuf, char>,
    host: Option<host::Presentation>,
    anchor: Rc<Cell<Bounds<Pixels>>>,
    epoch: u64,
    pub repo: Option<Arc<Repository>>,
    pub branches: Vec<Branch>,
    pub loading: bool,
    pub matches: Vec<usize>,
    query: String,
    selected: Option<(bool, String)>,
    generation: u64,
    pending: Option<Instant>,
    error: Option<String>,
    switch_error: Option<String>,
    scroll: ListState,
}
impl Quick {
    pub fn new() -> Self {
        Self {
            reads: None,
            marks: Default::default(),
            host: None,
            anchor: Default::default(),
            epoch: 0,
            repo: None,
            branches: vec![],
            matches: vec![],
            loading: false,
            query: String::new(),
            selected: None,
            generation: 0,
            pending: Some(Instant::now()),
            error: None,
            switch_error: None,
            scroll: ListState::new(0, ListAlignment::Top, px(80.)),
        }
    }
    pub(crate) fn tree_mark(&self, path: &std::path::Path) -> Option<char> {
        self.marks.get(path).copied().or_else(|| {
            let name = path.to_str()?;
            if name.is_ascii() || self.marks.is_empty() {
                return None;
            }
            let key = workbench_services::collation::display_key(name);
            self.marks.get(std::path::Path::new(&key)).copied()
        })
    }
    pub(super) fn snapshot(
        &mut self,
        root: &std::path::Path,
        folder: &std::path::Path,
    ) -> Arc<Refresh> {
        if self
            .reads
            .as_ref()
            .is_some_and(|r| !r.matches(root, folder))
        {
            self.invalidate(true);
        }
        self.reads
            .get_or_insert_with(|| Arc::new(Refresh::new(root, folder)))
            .clone()
    }
    pub fn invalidate(&mut self, clear: bool) {
        if let Some(reads) = self.reads.take() {
            reads.discard();
        }
        self.pending = Some(Instant::now());
        if clear {
            self.generation += 1;
            self.loading = false;
            self.marks.clear();
            self.repo = None;
            self.branches.clear();
            self.matches.clear();
            self.scroll.reset(0);
            self.selected = None;
            self.switch_error = None;
        }
    }
    fn filter(&mut self) {
        let needle = Needle::new(&self.query);
        self.matches = self
            .branches
            .iter()
            .enumerate()
            .filter_map(|(i, b)| needle.matches(&b.name).then_some(i))
            .collect();
        self.scroll.reset(self.matches.len());
        if let Some(index) = self.selection() {
            self.scroll.scroll_to_reveal_item(index);
        }
    }
    fn branch(&self, index: usize) -> Option<&Branch> {
        self.matches.get(index).and_then(|&i| self.branches.get(i))
    }
    fn section(&self, index: usize) -> Option<&'static str> {
        let remote = self.branch(index)?.remote;
        if index != 0 && self.branch(index - 1)?.remote == remote {
            return None;
        }
        Some(if remote {
            "远程跟踪分支"
        } else {
            "本地分支"
        })
    }
    fn selection(&self) -> Option<usize> {
        let (remote, name) = self.selected.as_ref()?;
        self.matches.iter().position(|&i| {
            let b = &self.branches[i];
            b.remote == *remote && b.name == *name
        })
    }
    fn select(&mut self, index: usize) {
        if let Some(b) = self.branch(index) {
            self.selected = Some((b.remote, b.name.clone()));
            self.scroll.scroll_to_reveal_item(index);
        }
    }
    fn current(&self, b: &Branch) -> bool {
        !b.remote && self.repo.as_ref().and_then(|r| r.status.branch.as_ref()) == Some(&b.name)
    }
    fn error(&self) -> Option<&str> {
        self.switch_error.as_deref().or(self.error.as_deref())
    }
}
impl Workbench {
    pub(crate) fn open_quick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.git.writing
            || self.git.board.reviewing
            || self.tools.visible
            || self.editor.saving
            || self.source.composing()
        {
            return;
        }
        self.open_modal(Modal::Quick, w, cx);
        self.load_quick(true, cx);
    }
    pub(super) fn quick_error(&mut self, error: String, w: &mut Window, cx: &mut Context<Self>) {
        self.quick.invalidate(false);
        self.open_modal(Modal::Quick, w, cx);
        self.load_quick(true, cx);
        // FSEvents from the failed checkout may arrive just after the panel
        // reopens. Keep the warning visible until dismissal or manual refresh.
        self.quick.switch_error = Some(error);
    }
    pub(crate) fn refresh_quick(&mut self, cx: &mut Context<Self>) {
        self.quick.switch_error = None;
        self.quick.invalidate(false);
        self.load_quick(true, cx);
    }
    pub(crate) fn load_quick(&mut self, branches: bool, cx: &mut Context<Self>) {
        let root = self.session.root.clone();
        let folder = self.git.folder.clone();
        let q = &mut self.quick;
        let reads = q.snapshot(&root, &folder);
        q.generation += 1;
        let generation = q.generation;
        q.pending = None;
        q.loading = true;
        q.error = None;
        cx.spawn(async move |this, cx| {
            let worker = reads.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let repo = worker.status()?;
                    let items = if branches {
                        worker.branches()?.as_ref().clone()
                    } else {
                        vec![]
                    };
                    let mut marks = std::collections::HashMap::<PathBuf, char>::new();
                    if let Some(r) = &repo {
                        for change in &r.status.changes {
                            if worker.discarded() {
                                return Err(std::io::ErrorKind::Interrupted.into());
                            }
                            let Some(mark) = change.tree_mark() else {
                                continue;
                            };
                            let file = r.root.join(&change.path);
                            if let Some(relative) =
                                file.strip_prefix(&root).ok().and_then(|path| path.to_str())
                            {
                                marks.insert(
                                    workbench_services::collation::display_key(relative).into(),
                                    mark,
                                );
                            }
                        }
                    }
                    Ok::<_, std::io::Error>((repo, items, marks))
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                let q = &mut s.quick;
                if q.generation != generation {
                    return;
                }
                q.loading = false;
                if reads.discarded() {
                    if s.modal == Some(Modal::Quick) {
                        s.load_quick(true, cx)
                    }
                    return;
                }
                match result {
                    Ok((repo, items, marks)) => {
                        q.marks = marks;
                        q.repo = repo;
                        q.branches = items;
                        q.filter();
                    }
                    Err(e) => {
                        q.marks = Default::default();
                        q.repo = None;
                        q.branches.clear();
                        q.filter();
                        q.error.get_or_insert_with(|| language::git_error(e));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    // A second edit can change the diff while porcelain status stays " M".
    // Branch and tag edits can also leave status unchanged. Consume each new
    // shared read once, delaying it across modals and in-flight writes.
    pub(crate) fn apply_git_refresh(&mut self, cx: &mut Context<Self>) {
        let q = &self.quick;
        let g = &self.git;
        if !g.visible
            || self.top_hidden
            || self.tools.visible
            || self.pages.selected.is_some()
            || self.modal.is_some()
            || g.picker.is_some()
            || g.writing
            || g.loading
            || g.board.reviewing
            || q.loading
            || q.pending.is_some()
            || self.editor.saving
            || self.source.composing()
        {
            return;
        }
        let Some(reads) = q.reads.as_ref() else {
            return;
        };
        if !reads.matches(&self.session.root, &g.folder)
            || g.displayed.ptr_eq(&Arc::downgrade(reads))
        {
            return;
        }
        self.display_snapshot(reads.clone(), cx)
    }
    // The edit fixture drives this same debounced reload when filesystem
    // events invalidate an in-flight read. Do not apply the snapshot until ready.
    pub(crate) fn reload_pending_status(&mut self, cx: &mut Context<Self>) -> bool {
        if self.modal.is_some() || self.tools.visible || self.git.writing || self.quick.loading {
            return false;
        }
        let Some(t) = self.quick.pending else {
            return false;
        };
        if t.elapsed() >= Duration::from_millis(250) {
            self.load_quick(false, cx);
        }
        true
    }
    pub(crate) fn poll_quick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal != Some(Modal::Quick) {
            if self.mode == Mode::Interactive
                && w.is_window_active()
                && !self.reload_pending_status(cx)
            {
                self.apply_git_refresh(cx)
            }
            return;
        }
        if self.quick.dismissed(cx) {
            self.act(Op::Escape, w, cx);
            return;
        }
        if !self.quick.loading
            && self
                .quick
                .pending
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(250))
        {
            self.load_quick(true, cx);
        }
        let q = &mut self.quick;
        if let Some((query, cmd)) = q.host.as_ref().and_then(|f| f.field.query()) {
            if query != q.query {
                q.query = query;
                q.filter();
                cx.notify()
            }
            match cmd {
                3 => self.act(Op::Escape, w, cx),
                -1 | 1 | 4 => {
                    if cmd != 4 && !q.matches.is_empty() {
                        let last = q.matches.len() - 1;
                        let index = q.selection().map_or(if cmd < 0 { last } else { 0 }, |i| {
                            i.saturating_add_signed(cmd as isize).min(last)
                        });
                        q.select(index);
                    }
                    q.focus_list(cx);
                    cx.notify();
                }
                _ => {}
            }
        }
    }
    pub(crate) fn quick_switch(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal != Some(Modal::Quick)
            || self.git.writing
            || self.git.loading
            || self.git.board.reviewing
            || self.quick.loading
        {
            return;
        }
        let q = &self.quick;
        let Some(branch) = q.matches.get(index).and_then(|i| q.branches.get(*i)) else {
            return;
        };
        let Some(repo) = q.repo.clone() else { return };
        let target = branch.checkout(&q.branches);
        if q.current(&target) {
            return;
        }
        self.act(Op::Escape, w, cx);
        self.review_destination(repo, Destination::Existing(target), true, w, cx);
    }
}

#[::core::prelude::v1::test]
fn filter_groups_and_follows_a_ref_across_hiding_reordering_and_refresh() {
    let mut q = Quick::new();
    let item = |name: &str, remote| Branch {
        name: name.into(),
        remote,
        upstream: None,
        oid: "old".into(),
    };
    q.branches = vec![
        item("main", false),
        item("origin/Café😀", false),
        item("origin/Café😀", true),
    ];
    q.filter();
    assert_eq!(q.selection(), None);
    assert_eq!(q.section(0), Some("本地分支"));
    assert_eq!(q.section(1), None);
    assert_eq!(q.section(2), Some("远程跟踪分支"));
    q.select(2);
    q.query = "main".into();
    q.filter();
    assert_eq!(q.selection(), None);
    q.query = "cafe\u{301}".into();
    q.filter();
    assert_eq!(q.matches, vec![1, 2]);
    assert_eq!(q.selection(), Some(1));
    q.branches.remove(1);
    q.branches[1].oid = "new".into();
    q.filter();
    assert_eq!(q.selection(), Some(0));
    assert_eq!(q.section(0), Some("远程跟踪分支"));
    q.invalidate(true);
    assert!(q.matches.is_empty());
    assert_eq!(q.selected, None);
}
