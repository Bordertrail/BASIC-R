use super::*;
use workbench_services::collation::{Needle, trim};
use workbench_services::git::{Branch, Destination, Preparation, Switch};

pub(crate) struct SwitchRequest {
    repo: Arc<Repository>,
    target: Target,
    generation: u64,
    quick: bool,
}

enum Target {
    Switch(Destination),
    Detached(Branch),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BranchOp {
    New,
    From,
    Merge,
    Review,
    Switch,
    Submit,
    Stash,
    Commit,
    Fetch,
    Clear,
}
pub(crate) struct Board {
    pub branches: Vec<Branch>,
    columns: [ListState; 2],
    visible: [Vec<usize>; 2],
    pub(super) tracking: std::collections::HashMap<String, usize>,
    pub(super) remotes: Vec<String>,
    pub(super) remote: usize,
    pub selected: Option<usize>,
    pub(super) target: Option<usize>,
    pub(super) source: Option<usize>,
    has_name: bool,
    pub field: Pane,
    form: Option<host::Session>,
    serial: u64,
    commit_height: f32,
    pub(super) has_commit: bool,
    pub filter: Pane,
    pub(crate) query: String,
    refs_filter: String,
    refs_branch: Option<String>,
    pub(super) board_choice: Option<String>,
    pub pending: Option<Switch>,
    pub reviewing: bool,
    pub(super) confirming: bool,
    pub(super) last_fetch: std::collections::HashMap<String, String>,
}
impl Board {
    pub(super) fn reset(&mut self, page: Page) {
        self.branches.clear();
        self.board_choice = None;
        self.refs_branch = None;
        self.refs_filter.clear();
        self.choose(None);
        self.remotes.clear();
        self.remote = 0;
        self.selected = None;
        self.target = None;
        self.source = None;
        self.has_name = false;
        self.query.clear();
        self.set_filter(page, "");
        self.pending = None;
        self.confirming = false;
        self.last_fetch.clear();
    }
    #[cfg(debug_assertions)]
    pub(super) fn switch_views(&self) -> (&Pane, &Pane) {
        let f = self.form.as_ref().unwrap();
        (f.files.as_ref().unwrap(), &f.input)
    }
    pub fn new(filter: Pane, field: Pane) -> Self {
        filter.plain_field();
        filter.set_query(tr("筛选本地与远程分支"), Some(""));
        Self {
            branches: vec![],
            columns: std::array::from_fn(|_| ListState::new(0, ListAlignment::Top, px(140.))),
            visible: Default::default(),
            tracking: Default::default(),
            remotes: vec![],
            remote: 0,
            selected: None,
            target: None,
            source: None,
            has_name: false,
            field,
            form: None,
            serial: 0,
            commit_height: 42.,
            has_commit: false,
            filter,
            query: String::new(),
            refs_filter: String::new(),
            refs_branch: None,
            board_choice: None,
            pending: None,
            reviewing: false,
            confirming: false,
            last_fetch: Default::default(),
        }
    }
    pub(super) fn replace_remotes(&mut self, names: Vec<String>, upstream: Option<&str>) {
        self.remote = preferred_remote(
            &names,
            self.remotes.get(self.remote).map(String::as_str),
            upstream,
        );
        self.remotes = names;
    }
    pub(crate) fn selected(&self) -> Option<&Branch> {
        self.branches.get(self.selected?)
    }
    pub(super) fn source(&self) -> Option<&Branch> {
        self.branches.get(self.source?)
    }
    fn merge_pair(&self) -> Option<(&Branch, &Branch)> {
        let from = self.source()?;
        let into = self.branches.get(self.target?)?;
        (!into.remote && self.source != self.target).then_some((from, into))
    }
    fn set_filter(&self, page: Page, text: &str) {
        self.filter.set_query(
            if page == Page::Refs {
                tr("筛选分支和标签")
            } else {
                tr("筛选本地与远程分支")
            },
            Some(text),
        )
    }
    pub(super) fn switch_page(&mut self, from: Page, to: Page) {
        // The board owns a local query and a suggested branch. The inspector
        // remembers its own explicit selection even if a filter hides the row.
        if from == Page::Refs {
            self.refs_filter = self
                .filter
                .query()
                .map_or_else(|| self.query.clone(), |(s, _)| s);
            self.refs_branch = self.selected().map(Branch::reference);
        }
        self.selected = None;
        self.board_choice = None;
        if to == Page::Refs {
            self.query.clone_from(&self.refs_filter);
            self.selected = self.refs_branch.as_ref().and_then(|reference| {
                self.branches
                    .iter()
                    .position(|b| &b.reference() == reference)
            });
        } else {
            self.query.clear();
        }
        self.set_filter(to, &self.query);
    }
    fn choose(&mut self, current: Option<&str>) {
        let needle = Needle::new(&self.query);
        let visible = |b: &Branch| needle.matches(&b.name);
        let mut rows: [Vec<usize>; 2] = Default::default();
        self.tracking.clear();
        for (i, branch) in self.branches.iter().enumerate() {
            if visible(branch) {
                rows[usize::from(branch.remote)].push(i);
            }
            if !branch.remote
                && let Some(reference) = &branch.upstream
            {
                let entry = self.tracking.entry(reference.clone()).or_insert(i);
                if Some(branch.name.as_str()) == current {
                    *entry = i;
                }
            }
        }
        for (i, items) in rows.iter().enumerate() {
            if *items != self.visible[i] {
                self.columns[i].reset(items.len());
            } else {
                self.columns[i].remeasure();
            }
        }
        self.visible = rows;
        self.selected = board_index(
            &self.branches,
            current,
            self.board_choice.as_deref(),
            &needle,
        );
    }
}
fn preferred_remote(names: &[String], current: Option<&str>, upstream: Option<&str>) -> usize {
    [current, upstream]
        .into_iter()
        .flatten()
        .find_map(|candidate| names.iter().position(|name| name == candidate))
        .unwrap_or(0)
}

#[::core::prelude::v1::test]
fn preferred_remote_keeps_explicit_choice_then_uses_upstream_then_first() {
    let names = ["alpha".to_owned(), "beta".to_owned(), "zulu".to_owned()];
    assert_eq!(preferred_remote(&names, Some("beta"), Some("zulu")), 1);
    assert_eq!(preferred_remote(&names, Some("removed"), Some("zulu")), 2);
    assert_eq!(preferred_remote(&names, None, Some("zulu")), 2);
    assert_eq!(preferred_remote(&names, Some("removed"), Some(".")), 0);
    assert_eq!(preferred_remote(&[], None, None), 0);
}
fn board_index(
    branches: &[Branch],
    current: Option<&str>,
    selected: Option<&str>,
    needle: &Needle,
) -> Option<usize> {
    branches
        .iter()
        .enumerate()
        .filter(|(_, branch)| needle.matches(&branch.name))
        .min_by_key(|(_, branch)| {
            if selected.is_some_and(|s| s == branch.reference()) {
                0
            } else if !branch.remote && Some(branch.name.as_str()) == current {
                1
            } else {
                2
            }
        })
        .map(|(i, _)| i)
}
impl Workbench {
    pub(crate) fn poll_board(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal == Some(Modal::GitPages) {
            self.poll_git_pages(w, cx);
            return;
        }
        if self.git_action_form() {
            let b = &mut self.git.board;
            if let Some(f) = &b.form
                && let Some((v, cmd)) = f.input.query()
            {
                let escape = f
                    .note
                    .as_ref()
                    .is_some_and(|p| matches!(p.query(), Some((_, 3))));
                let height = f.note.as_ref().map_or(42., |p| p.field_height().max(42.));
                let ready = !trim(&v).is_empty();
                if b.has_name != ready || b.commit_height != height {
                    b.commit_height = height;
                    b.has_name = ready;
                    cx.notify();
                }
                if cmd == 3 || escape {
                    self.act(Op::Escape, w, cx)
                } else if cmd == 2 && ready {
                    self.act(Op::Confirm, w, cx)
                }
            }
            return;
        }
        if matches!(self.modal, Some(Modal::Ref(_))) {
            return;
        }
        self.poll_branch_menu(cx);
        let b = &mut self.git.board;
        if self.modal == Some(Modal::Switch) {
            if let Some(input) = b.form.as_ref().map(|f| &f.input)
                && let Some((message, cmd)) = input.query()
            {
                if cmd == 3 {
                    self.act(Op::Escape, w, cx);
                    return;
                }
                let height = input.field_height().max(42.);
                let nonempty = b.pending.as_ref().is_some_and(|p| p.can_commit())
                    && !workbench_services::collation::trim(&message).is_empty();
                if b.has_commit != nonempty || b.commit_height != height {
                    b.commit_height = height;
                    b.has_commit = nonempty;
                    cx.notify();
                }
            }
            return;
        }
        if matches!(self.modal, Some(Modal::Branch(_))) {
            if let Some((value, cmd)) = b.form.as_ref().and_then(|f| f.input.query()) {
                if cmd == 3 {
                    self.act(Op::Escape, w, cx);
                } else if self.modal == Some(Modal::Branch(false))
                    && b.has_name == trim(&value).is_empty()
                {
                    b.has_name = !trim(&value).is_empty();
                    cx.notify();
                }
            }
            return;
        }
        if !self.git.visible || !matches!(self.git.page, Page::Board | Page::Refs) {
            return;
        }
        if self.modal.is_none()
            && !b.reviewing
            && let Some((query, cmd)) = b.filter.query()
        {
            if cmd == 3 {
                b.set_filter(self.git.page, "");
                return;
            }

            if query != b.query && !self.git.writing {
                b.query = query;
                if self.git.page == Page::Board {
                    b.choose(
                        self.git
                            .repo
                            .as_ref()
                            .and_then(|r| r.status.branch.as_deref()),
                    );
                }
                cx.notify();
            }
        }
    }
    pub(super) fn load_board(
        &mut self,
        reads: Arc<workbench_services::git::Refresh>,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let refs = self.git.page == Page::Refs;
        let generation = self.git.begin();
        cx.spawn(async move |this, cx| {
            let worker = reads.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    Ok::<_, std::io::Error>((
                        worker.branches()?.as_ref().clone(),
                        worker.remotes()?,
                        if refs { worker.tags()? } else { vec![] },
                        if refs {
                            None
                        } else {
                            worker.upstream()?.map(|u| u.remote)
                        },
                        repo.status.branch.clone(),
                    ))
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.git.generation != generation {
                    return;
                }
                s.git.loading = false;
                if reads.discarded() {
                    if s.git.visible && !s.git.writing {
                        s.refresh_git(cx)
                    }
                    return;
                }
                let b = &mut s.git.board;
                match result {
                    Ok((branches, remotes, tags, upstream, current)) => {
                        b.replace_remotes(remotes, upstream.as_deref());
                        let previous = b.selected().map(Branch::reference);
                        b.branches = branches;
                        b.selected = b
                            .branches
                            .iter()
                            .position(|b| Some(b.reference()) == previous);
                        if refs {
                            s.git.refs.tags = tags;
                            s.choose_ref(cx);
                        } else {
                            b.choose(current.as_deref());
                        }
                    }
                    Err(e) => {
                        b.branches.clear();
                        b.choose(None);
                        s.git.refs.tags.clear();
                        s.git.refs.tag = None;
                        b.remotes.clear();
                        b.selected = None;
                        s.git.error = Some(language::git_error(e));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn branch_op(&mut self, op: BranchOp, w: &mut Window, cx: &mut Context<Self>) {
        use BranchOp::*;
        if self.git.writing || self.git.loading || self.git.board.reviewing {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        if repo.active_operation().is_some() && self.git.page == Page::Board && op != Clear {
            return;
        }
        let b = &mut self.git.board;
        let dest = match op {
            Clear => {
                b.filter.set_query(tr("筛选本地与远程分支"), Some(""));
                return;
            }
            Fetch => {
                let Some(remote) = b.remotes.get(b.remote).cloned() else {
                    return;
                };
                self.git.notice = None;
                self.git.error = None;
                self.git.writing = true;
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { repo.fetch(&remote).map(|_| remote) })
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        s.git.writing = false;
                        match result {
                            Ok(remote) => {
                                s.git.notice = Some(tr("完成").into());
                                s.git
                                    .board
                                    .last_fetch
                                    .insert(remote, ghostty_host::titles::fetch_time());
                                s.refresh_git(cx);
                            }
                            Err(e) => s.git.error = Some(language::git_error(e)),
                        }
                        cx.notify();
                    });
                })
                .detach();
                return;
            }
            New | From | Merge => {
                b.source = if op == New {
                    b.branches
                        .iter()
                        .position(|r| !r.remote && Some(&r.name) == repo.status.branch.as_ref())
                        .or(b.selected)
                } else {
                    b.selected
                };
                if b.source().is_none() {
                    return;
                }
                b.has_name = false;
                b.field.set_query(tr("名称"), Some(""));
                b.confirming = false;
                b.target = b
                    .branches
                    .iter()
                    .enumerate()
                    .filter(|(i, r)| !r.remote && Some(*i) != b.source)
                    .min_by_key(|(_, r)| Some(&r.name) != repo.status.branch.as_ref())
                    .map(|(i, _)| i);
                self.open_modal(Modal::Branch(op == Merge), w, cx);
                return;
            }
            Review => {
                if self.modal != Some(Modal::Branch(true)) || b.merge_pair().is_none() {
                    return;
                }
                b.confirming = true;
                cx.notify();
                return;
            }
            Switch => {
                let Some(branch) = b.selected() else { return };
                Destination::Existing(branch.checkout(&b.branches))
            }
            Submit => {
                if self.modal == Some(Modal::Branch(true)) {
                    if !b.confirming {
                        return;
                    }
                    let Some((from, into)) = b.merge_pair() else {
                        return;
                    };
                    Destination::Merge(from.clone(), into.clone())
                } else {
                    let base = match self.modal {
                        Some(Modal::Branch(false)) => b.source(),
                        _ => None,
                    };
                    let Some(base) = base.cloned() else {
                        return;
                    };
                    let Some((value, _)) = b.form.as_ref().map_or(&b.field, |f| &f.input).query()
                    else {
                        return;
                    };
                    if trim(&value).is_empty() {
                        return;
                    }
                    Destination::New(trim(&value).into(), base)
                }
            }
            Stash | Commit => {
                if self.modal != Some(Modal::Switch) {
                    return;
                }
                let Some((message, cmd)) = b.form.as_ref().and_then(|f| f.input.query()) else {
                    return;
                };
                if cmd == 3 {
                    self.act(Op::Escape, w, cx);
                    return;
                }
                let preparation = if op == Commit {
                    let message = workbench_services::collation::trim(&message);
                    if message.is_empty() || !b.pending.as_ref().is_some_and(|p| p.can_commit()) {
                        return;
                    }
                    Preparation::Commit(message.into())
                } else {
                    if !b.pending.as_ref().is_some_and(|p| p.can_stash()) {
                        return;
                    }
                    Preparation::Stash
                };
                if self.unsaved() {
                    return;
                }
                let Some(review) = self.git.board.pending.take() else {
                    return;
                };
                self.act(Op::Escape, w, cx);
                self.git.board.selected = None;
                self.switch_and_offer(repo, review, preparation, w, cx);
                return;
            }
        };
        if self.modal.is_some() {
            self.act(Op::Escape, w, cx);
        }
        self.review_destination(repo, dest, false, w, cx);
    }
    pub(super) fn review_destination(
        &mut self,
        repo: Arc<Repository>,
        dest: Destination,
        quick: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_switch(repo, Target::Switch(dest), quick, w, cx);
    }
    pub(super) fn merge_detached(
        &mut self,
        repo: Arc<Repository>,
        branch: Branch,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_switch(repo, Target::Detached(branch), false, w, cx);
    }
    fn request_switch(
        &mut self,
        repo: Arc<Repository>,
        target: Target,
        quick: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let plan = Arc::new(SwitchRequest {
            repo,
            target,
            generation: self.git.generation,
            quick,
        });
        if !self.guard_edit(Intent::SwitchBranch(plan.clone()), w, cx) {
            self.resume_switch(plan, w, cx);
        }
    }
    pub(crate) fn resume_switch(
        &mut self,
        plan: Arc<SwitchRequest>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let quick = plan.quick;
        let repo = plan.repo.clone();
        if self.modal.is_some()
            || self.git.board.reviewing
            || self.git.writing
            || self.git.loading
            || self.unsaved()
            || self.git.generation != plan.generation
            || !quick
                && (!self.git.visible || self.git.repo.as_ref().is_none_or(|r| r.root != repo.root))
        {
            let error = tr("Git 操作状态已改变。请刷新 Git 后重试。").to_string();
            if quick {
                self.notice = error;
            } else {
                self.git.error = Some(error);
            }
            cx.notify();
            return;
        }
        if quick {
            self.repository_changed(Some(&repo.root));
            self.git.repo = Some(repo.clone());
        }
        let dest = match &plan.target {
            Target::Switch(dest) => dest.clone(),
            Target::Detached(branch) => {
                let source = branch.clone();
                self.git_mutation(cx, move || repo.merge_detached(&source));
                return;
            }
        };
        self.git.board.reviewing = true;
        let generation = self.git.generation;
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.review_switch(dest).map(|v| (repo, v)) })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                s.git.board.reviewing = false;
                if generation != s.git.generation
                    || (!quick && !s.git.visible)
                    || s.modal.is_some()
                    || s.unsaved()
                {
                    cx.notify();
                    return;
                }
                match result {
                    Err(e) if quick => s.quick_error(language::git_error(e), w, cx),
                    Err(e) => s.git.error = Some(language::git_error(e)),
                    Ok((repo, review)) if review.status.is_clean() => {
                        s.git.board.selected = None;
                        s.switch_and_offer(repo, review, Preparation::Clean, w, cx);
                    }
                    Ok((_, review)) => {
                        s.git.board.pending = Some(review);
                        s.open_modal(Modal::Switch, w, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
#[path = "branch_host.rs"]
mod host;
#[cfg(debug_assertions)]
#[path = "board_probe.rs"]
mod probe;
#[path = "board_view.rs"]
mod view;
impl Workbench {
    pub(crate) fn branch_sheet(&self, cx: &Context<Self>) -> Div {
        let b = &self.git.board;
        let Some(form) = &b.form else {
            return div();
        };
        if self.git_action_form() {
            return self.action_form(&form.input, form.note.as_ref(), b.has_name, cx);
        }
        let mut card = Self::panel()
            .flex_none()
            .p(px(16.))
            .gap(px(10.))
            .w(px(535.));
        let button = |id, label, op| self.button(id, label, true, Op::Branch(op), cx);
        let mut footer = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().flex_1())
            .child(self.button("dismiss-branch", "取消", false, Op::Escape, cx));
        match self.modal {
            Some(Modal::Branch(merging)) => {
                let ready = !self.git.loading && !self.git.writing && !b.reviewing;
                card = card.w(px(580.)).p(px(20.)).gap(px(14.)).child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(tr(if merging { "合并" } else { "新建分支" })),
                );
                if !b.confirming {
                    let row = div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(self.git_picker(
                            Pick::From,
                            if merging {
                                "来源分支"
                            } else {
                                "基于分支"
                            },
                            cx,
                        ))
                        .when(merging, |d| {
                            d.child(chrome::icon("arrow.right", terminals::project_accent(), 12))
                                .child(self.git_picker(Pick::Into, "目标本地分支", cx))
                        });
                    card = card.child(row);
                }
                let (label, op, enabled) = if merging {
                    if let Some((source, to)) =
                        b.source().zip(b.target.and_then(|i| b.branches.get(i)))
                    {
                        let question = if language::english_enabled() {
                            format!("Merge {} into {}?", source.name, to.name)
                        } else {
                            format!("是否把分支 {} 合并到分支 {}？", source.name, to.name)
                        };
                        card = card.child(question).when(
                            !self
                                .git
                                .repo
                                .as_ref()
                                .is_some_and(|r| r.status.branch.as_ref() == Some(&to.name)),
                            |d| {
                                d.child(div().text_color(theme::foreground(DIM)).child(tr(
                                    "将先切换到目标分支，合并后停留在该分支，不会推送。",
                                )))
                            },
                        );
                    }
                    if b.confirming {
                        ("合并", BranchOp::Submit, b.merge_pair().is_some())
                    } else {
                        ("检查合并方向", BranchOp::Review, b.merge_pair().is_some())
                    }
                } else {
                    form.input
                        .message_background(u32::from(theme::surface(PANEL)) >> 8);
                    card = card.child(
                        div()
                            .h(px(form.input.field_height()))
                            .child(form.input.view.clone()),
                    );
                    (
                        "创建并切换",
                        BranchOp::Submit,
                        b.has_name && b.source().is_some(),
                    )
                };
                footer = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1())
                    .child(self.button("dismiss-branch", "取消", false, Op::Escape, cx))
                    .when(ready && enabled, |d| {
                        d.child(button("branch-submit", label, op))
                    })
                    .when(!(ready && enabled), |d| {
                        d.child(
                            div()
                                .px(px(8.))
                                .py(px(4.))
                                .rounded(px(5.))
                                .bg(theme::rule())
                                .opacity(0.42)
                                .child(tr(label)),
                        )
                    });
            }
            Some(Modal::Switch) => {
                if let Some(review) = &b.pending {
                    let status = &review.status;
                    let target = &review.destination;
                    let merging = matches!(target, Destination::Merge(..));
                    let origin = if let Destination::Merge(source, _) = target {
                        &source.name
                    } else {
                        status.branch.as_deref().unwrap_or(tr("分离的 HEAD"))
                    };
                    let root = self
                        .git
                        .repo
                        .as_ref()
                        .map_or_else(String::new, |r| r.root.display().to_string());
                    let changes = &status.changes;
                    let files = form.files.as_ref().unwrap();
                    let bg = theme::surface(PANEL).blend(theme::foreground(INK).opacity(0.06));
                    files.message_background(u32::from(bg) >> 8);
                    files.label_color(u32::from(theme::foreground(INK)) >> 8);
                    let [staged, modified, untracked, _] = status.counts();
                    let counts = if language::english_enabled() {
                        format!("Staged {staged} · Modified {modified} · Untracked {untracked}")
                    } else {
                        format!("已暂存 {staged} · 已修改 {modified} · 未跟踪 {untracked}")
                    };
                    let muted = || div().text_color(theme::foreground(DIM));
                    card = card
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tr(if merging {
                                    "合并"
                                } else {
                                    "切换 Git 分支"
                                })),
                        )
                        .child(
                            div()
                                .line_clamp(2)
                                .text_ellipsis_middle()
                                .child(format!("{origin} → {}", target.name())),
                        )
                        .when_some(status.branch.as_ref().filter(|_| merging), |d, name| {
                            d.child(tr("分支 {} 上的本地改动").replace("{}", name))
                        })
                        .child(
                            muted()
                                .id("switch-root")
                                .truncate()
                                .text_ellipsis_start()
                                .tooltip(finder::path_help(root.clone()))
                                .child(root),
                        )
                        .child(muted().child(counts))
                        .child(
                            div()
                                .h(px((changes.len() as f32 * 22.).clamp(40., 174.)))
                                .bg(bg)
                                .child(files.view.clone()),
                        )
                        .when(review.can_commit(), |d| {
                            d.child(Git::message_box(&form.input, b.commit_height, 8.))
                        })
                        .child(muted().child(tr(if review.can_commit() {
                            "提交会包含列表中的所有文件，包括未跟踪文件。"
                        } else {
                            "部分路径无法显示，可用储藏一起保留这些改动。"
                        })))
                        .child(muted().child(tr(if review.can_stash() {
                            "储藏会包含未跟踪文件，并保留条目供你恢复。"
                        } else {
                            "创建第一个提交后即可使用储藏。"
                        })));
                    for (id, label, op, enabled) in [
                        (
                            "switch-stash",
                            if merging {
                                "储藏后继续"
                            } else {
                                "储藏后切换"
                            },
                            BranchOp::Stash,
                            review.can_stash(),
                        ),
                        (
                            "switch-commit",
                            if merging {
                                "提交后继续"
                            } else {
                                "提交后切换"
                            },
                            BranchOp::Commit,
                            b.has_commit && review.can_commit(),
                        ),
                    ] {
                        footer = if enabled {
                            footer.child(button(id, label, op))
                        } else {
                            footer.child(div().opacity(0.42).child(tr(label)))
                        };
                    }
                }
            }
            _ => {}
        }
        card.child(footer)
    }
}
