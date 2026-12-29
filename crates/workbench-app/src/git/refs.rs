use super::*;
use workbench_services::collation::Needle;
use workbench_services::git::{Tag, TagPush};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RefOp {
    New,
    Toggle,
    Tag,
    Actions,
    Rename,
    Delete,
    Merge,
    RemoveTag,
    Push(usize),
}
// Capture the objects shown when the form opens. List focus can move
// independently during an asynchronous refresh or a change of sorting.
struct RefForm {
    repo: Arc<Repository>,
    operation: RefOp,
    tag_target: Option<String>,
    branch: Option<workbench_services::git::Branch>,
}
struct Confirmation {
    generation: u64,
    repo: Arc<Repository>,
    operation: RefOp,
    tag: Option<Tag>,
    branch: Option<workbench_services::git::Branch>,
}
pub(super) struct TagReview {
    #[cfg(debug_assertions)]
    pub(super) laid_out: std::rc::Rc<std::cell::Cell<bool>>,
    repo: Arc<Repository>,
    tag: Tag,
    pub(super) remotes: Vec<String>,
    pub(super) preview: Option<TagPush>,
    pub(super) loading: bool,
    pub(super) error: Option<String>,
}
pub(crate) struct Refs {
    form: Option<RefForm>,
    confirmation: Option<Confirmation>,
    pub(super) scroll: ScrollHandle,
    reveal_selection: std::cell::Cell<bool>,
    pub tags: Vec<String>,
    pub selected: Option<String>,
    pub tag: Option<Tag>,
    pub(super) labels: [selectable::Label; 4],
    pub(super) tag_error: Option<String>,
    pub note: Pane,
    switch: bool,
    pub(super) review: Option<TagReview>,
    request: u64,
    pub(super) paths: Vec<String>,
    pub(super) path: Option<String>,
    branch: String,
    diff: String,
    truncated: bool,
}
impl Refs {
    pub(super) fn reset(&mut self) {
        self.form = None;
        self.confirmation = None;
        self.tags.clear();
        self.reveal_selection.set(false);
        self.selected = None;
        self.tag = None;
        self.labels = Default::default();
        self.tag_error = None;
        self.switch = false;
        self.review = None;
        self.request = self.request.wrapping_add(1);
        self.paths.clear();
        self.path = None;
        self.branch.clear();
        self.diff.clear();
    }
    pub fn new(note: Pane) -> Self {
        note.multiline(5);
        Self {
            scroll: Default::default(),
            reveal_selection: Default::default(),
            form: None,
            confirmation: None,
            tags: vec![],
            selected: None,
            tag: None,
            labels: Default::default(),
            tag_error: None,
            note,
            switch: false,
            review: None,
            request: 0,
            paths: vec![],
            path: None,
            branch: String::new(),
            diff: String::new(),
            truncated: false,
        }
    }
    pub fn context(&self) -> Option<(Option<&str>, &str)> {
        (!self.diff.is_empty()).then_some((self.path.as_deref(), self.diff.as_str()))
    }
}
impl Workbench {
    pub(super) fn choose_ref(&mut self, cx: &mut Context<Self>) {
        let r = &self.git.refs;
        let tag = r.selected.as_ref().filter(|s| r.tags.contains(s)).cloned();
        // Resolve the row only after the refreshed groups have been filtered.
        r.reveal_selection.set(true);
        self.inspect_ref(tag, None, cx)
    }
    pub(crate) fn inspect_ref(
        &mut self,
        tag: Option<String>,
        path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.git.writing || self.git.board.reviewing || self.git.page != Page::Refs {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        if tag.is_some() {
            self.git.board.selected = None;
        }
        let generation = self.git.begin();
        let branch = self.git.board.selected().cloned();
        let r = &mut self.git.refs;
        r.tag = None;
        if r.selected != tag {
            r.labels = Default::default();
        }
        r.tag_error = None;
        r.selected = tag.clone();
        r.path = path.clone();
        r.paths.clear();
        r.diff.clear();
        cx.notify();
        if branch.is_none() && tag.is_none() {
            self.git.loading = false;
            r.branch.clear();
            return;
        }
        let token = self.git.start_selection();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(name) = tag {
                        return repo
                            .tag_with(&name, Some(&token))
                            .map(|t| (Some(t), String::new(), vec![], Default::default()));
                    }
                    if let Some(b) = branch
                        && repo.status.oid.is_some()
                        && (b.remote || Some(&b.name) != repo.status.branch.as_ref())
                    {
                        let (paths, diff) =
                            repo.compare_branch_with(&b, path.as_deref(), Some(&token))?;
                        return Ok((None, b.name, paths, diff));
                    }
                    Ok((None, String::new(), vec![], Default::default()))
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.git.generation != generation {
                    return;
                }
                s.git.selection_read = None;
                s.git.loading = false;
                match result {
                    Ok((tag, branch, paths, diff)) => {
                        s.git.display(&diff.text);
                        let r = &mut s.git.refs;
                        r.tag = tag;
                        r.branch = branch;
                        r.path = r.path.take().filter(|name| paths.contains(name));
                        r.paths = paths;
                        r.diff = diff.text;
                        r.truncated = diff.truncated;
                    }
                    Err(e) if s.git.refs.selected.is_some() => {
                        s.git.refs.tag_error = Some(language::git_error(e))
                    }
                    Err(e) => s.git.error = Some(language::git_error(e)),
                }
                cx.notify()
            });
        })
        .detach();
    }
    pub(crate) fn ref_op(&mut self, op: RefOp, w: &mut Window, cx: &mut Context<Self>) {
        use RefOp::*;
        if self.git.writing || self.git.loading || self.git.board.reviewing {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let b = &self.git.board;
        match op {
            Actions => {
                self.branch_actions(None, w, cx);
                return;
            }
            Merge
                if repo.status.oid.is_none()
                    || b.selected().is_none_or(|br| {
                        !br.remote && Some(&br.name) == repo.status.branch.as_ref()
                    }) =>
            {
                return;
            }
            Toggle => {
                self.git.refs.switch = !self.git.refs.switch;
                cx.notify();
                return;
            }
            New | Tag | Rename => {
                if self.modal.is_some() {
                    return;
                }
                let tag_target = if op == Tag {
                    if self.git.page == Page::History {
                        self.git
                            .timeline
                            .current()
                            .filter(|r| r.stash.is_none())
                            .map(|r| r.id.clone())
                    } else {
                        repo.status.oid.clone()
                    }
                } else {
                    None
                };
                if op == Tag && tag_target.is_none()
                    || op == Rename && b.selected().is_none_or(|branch| branch.remote)
                {
                    return;
                }
                self.git.refs.form = Some(RefForm {
                    repo: repo.clone(),
                    operation: op,
                    tag_target,
                    branch: b.selected().cloned(),
                });
                self.git.refs.switch = false;
                let name = if op == Rename {
                    b.selected().map_or("", |b| &b.name)
                } else {
                    ""
                };
                b.field.set_query(tr("名称"), Some(name));
                self.git
                    .refs
                    .note
                    .set_query(tr("标签说明（可选）"), Some(""));
            }
            Merge | Delete | RemoveTag => {
                if self.git.page != Page::Refs || self.modal.is_some() {
                    return;
                }
                let tag = self.git.refs.tag.clone();
                let selected = b.selected().cloned();
                let (title, detail) = match op {
                    Merge => {
                        let Some(source) = selected.as_ref() else {
                            return;
                        };
                        let target = repo.status.branch.as_deref().unwrap_or(tr("分离的 HEAD"));
                        let branch = &source.name;
                        let title = if language::english_enabled() {
                            format!("Merge {branch} into {target}?")
                        } else {
                            format!("是否把分支 {branch} 合并到分支 {target}？")
                        };
                        (title, tr("将此分支合并到当前检出的分支。"))
                    }
                    Delete => {
                        let Some(source) = selected.as_ref() else {
                            return;
                        };
                        let branch = &source.name;
                        if source.remote || Some(branch) == repo.status.branch.as_ref() {
                            return;
                        }
                        let title = if language::english_enabled() {
                            format!("Delete local branch {branch}?")
                        } else {
                            format!("删除本地分支 {branch}？")
                        };
                        (title, tr("Git 会检查此分支是否已合并。"))
                    }
                    RemoveTag => {
                        let Some(t) = tag
                            .as_ref()
                            .filter(|t| Some(&t.name) == self.git.refs.selected.as_ref())
                        else {
                            return;
                        };
                        (
                            tr("删除本地标签 {}？").replace("{}", &t.name),
                            tr("从当前仓库移除此标签引用。"),
                        )
                    }
                    _ => unreachable!(),
                };
                if !self.begin_git_prompt(w, &title, detail, op != Merge, cx) {
                    return;
                }
                self.git.refs.confirmation = Some(Confirmation {
                    generation: self.git.generation,
                    repo,
                    operation: op,
                    tag,
                    branch: selected,
                });
            }
            Push(i) => {
                if self.modal.is_none() {
                    let Some(tag) = self.git.refs.tag.clone() else {
                        return;
                    };
                    if b.remotes.is_empty() {
                        return;
                    }
                    let selected = if i < b.remotes.len() { i } else { 0 };
                    self.git.refs.review = Some(TagReview {
                        #[cfg(debug_assertions)]
                        laid_out: Default::default(),
                        repo,
                        tag,
                        remotes: b.remotes.clone(),
                        preview: None,
                        loading: false,
                        error: None,
                    });
                    self.present_review(Modal::Ref(Push(selected)), w, cx);
                    if self.modal == Some(Modal::Ref(Push(selected))) {
                        self.preview_tag(selected, cx);
                    }
                } else if matches!(self.modal, Some(Modal::Ref(Push(_)))) {
                    self.preview_tag(i, cx);
                }
                return;
            }
        }
        self.open_modal(Modal::Ref(op), w, cx)
    }
    pub(super) fn clear_ref_form(&mut self) {
        self.git.refs.form = None;
    }
    pub(crate) fn clear_ref_prompt(&mut self) {
        self.git.refs.confirmation = None;
    }
    pub(crate) fn submit_ref(&mut self, op: RefOp, w: &mut Window, cx: &mut Context<Self>) {
        use RefOp::*;
        if self.git_prompt_open() {
            use ghostty_host::titles::{self, ClosePrompt};
            if titles::close_prompt(w, ClosePrompt::Poll) != Some(true) {
                return;
            }
            let valid = self.git.refs.confirmation.as_ref().is_some_and(|p| {
                p.operation == op
                    && self.git.generation == p.generation
                    && self.git.page == Page::Refs
                    && self.git.visible
                    && self
                        .git
                        .repo
                        .as_ref()
                        .is_some_and(|r| Arc::ptr_eq(r, &p.repo))
                    && self.git.refs.tag == p.tag
                    && self.git.board.selected() == p.branch.as_ref()
                    && !self.git.loading
                    && !self.git.writing
            });
            if !valid {
                self.act(Op::Escape, w, cx);
                self.stale_git_prompt(cx);
                return;
            }
        }
        if self.git.loading || self.git.writing || self.modal != Some(Modal::Ref(op)) {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let b = &self.git.board;
        let mut branch = b.selected().cloned();
        let mut tag_target = None;
        let mut repo = repo;
        let (name, note) = if matches!(op, New | Rename | Tag) {
            let Some(form) = self
                .git
                .refs
                .form
                .as_ref()
                .filter(|form| form.operation == op && form.repo.root == repo.root)
            else {
                self.act(Op::Escape, w, cx);
                self.stale_git_prompt(cx);
                return;
            };
            repo = form.repo.clone();
            branch = form.branch.clone();
            tag_target = form.tag_target.clone();
            let Some((value, note)) = self.form_values() else {
                return;
            };
            if value.is_empty() {
                return;
            }
            (value, note)
        } else {
            Default::default()
        };
        if op == New && self.git.refs.switch {
            self.act(Op::Escape, w, cx);
            self.review_destination(
                repo,
                workbench_services::git::Destination::NewAtHead(name),
                false,
                w,
                cx,
            );
            return;
        }
        if let Push(i) = op {
            return self.submit_tag(i, w, cx);
        }
        if matches!(op, Actions | Toggle) {
            return;
        }
        if op == Merge {
            let Some(source) = branch else { return };
            let into = b
                .branches
                .iter()
                .find(|br| !br.remote && Some(&br.name) == repo.status.branch.as_ref())
                .cloned();
            self.act(Op::Escape, w, cx);
            if let Some(target) = into {
                self.review_destination(
                    repo,
                    workbench_services::git::Destination::Merge(source, target),
                    false,
                    w,
                    cx,
                );
            } else if repo.status.branch.is_none() {
                self.merge_detached(repo, source, w, cx);
            } else {
                self.git.error = Some("分支已变化，请刷新后重试。".into());
                cx.notify();
            }
            return;
        }
        self.act(Op::Escape, w, cx);
        match op {
            New => self.git_mutation(cx, move || repo.new_branch(&name)),
            Tag => {
                let Some(id) = tag_target else { return };

                self.git_mutation(cx, move || repo.create_tag(&name, Some(&id), &note));
            }
            RemoveTag => {
                if let Some(tag) = self.git.refs.tag.clone() {
                    self.git_mutation(cx, move || repo.delete_tag(&tag));
                }
            }
            _ => {
                if let Some(branch) = branch {
                    match op {
                        Rename => self.git_mutation(cx, move || repo.rename_branch(&branch, &name)),
                        Delete => self.git_mutation(cx, move || repo.delete_branch(&branch)),
                        _ => {}
                    }
                }
            }
        }
    }
    pub(super) fn refs_page(
        &self,
        page: Div,
        repo: &Repository,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        use RefOp::*;
        let g = &self.git;
        let b = &g.board;
        let r = &g.refs;
        let current = |v: &workbench_services::git::Branch| {
            !v.remote && Some(&v.name) == repo.status.branch.as_ref()
        };
        b.filter
            .message_background(u32::from(theme::surface(PANEL)) >> 8);
        let ready = !g.loading && !g.writing && !b.reviewing;
        let mut left = Self::panel()
            .line_height(px(fonts::interface_height(cx)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .p(px(8.))
                    .child(self.git_control("new-ref", "新建分支", ready, Op::Ref(New), cx))
                    .child(div().flex_1())
                    .child(self.git_control(
                        "new-tag",
                        "创建标签",
                        ready && repo.status.oid.is_some(),
                        Op::Ref(Tag),
                        cx,
                    )),
            )
            .child(
                div()
                    .mx(px(8.))
                    .h(px(b.filter.field_height().max(28.)))
                    .child(b.filter.view.clone()),
            );
        let mut order = Vec::new();
        let mut highlighted = None;
        let mut headings = 0;
        let mut list = div()
            .id("refs-list")
            .git_scroll_area(tr("分支和标签"))
            .track_scroll(&r.scroll)
            .track_focus(&self.git_list_focus)
            .flex_1()
            .overflow_y_scroll()
            .p(px(8.));
        let needle = Needle::new(&b.query);
        let matches = |name: &str| needle.matches(name);
        let mut total = 0;
        for (group, title) in ["本地", "远程跟踪", "标签"].into_iter().enumerate() {
            let rows: Vec<_> = if group == 2 {
                r.tags
                    .iter()
                    .enumerate()
                    .filter(|(_, name)| matches(name))
                    .map(|(i, name)| (i, name, false))
                    .collect()
            } else {
                b.branches
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| usize::from(v.remote) == group && matches(&v.name))
                    .map(|(i, v)| (i, &v.name, current(v)))
                    .collect()
            };
            if rows.is_empty() {
                continue;
            }
            headings += 1;
            total += rows.len();
            list = list.child(
                div()
                    .text_color(theme::foreground(DIM))
                    .py(px(4.))
                    .mb(px(1.))
                    .child(format!("{}  {}", tr(title), rows.len())),
            );
            for (i, name, checked) in rows {
                let tag = (group == 2).then(|| name.clone());
                let identity = name.clone();
                let selected = if group == 2 {
                    r.selected == tag
                } else {
                    r.selected.is_none() && b.selected == Some(i)
                };
                if selected {
                    highlighted = Some(order.len())
                }
                order.push((order.len() + headings, i, group == 2));
                list = list.child(
                    div()
                        .id(("ref-row", if group == 2 { i + b.branches.len() } else { i }))
                        .git_scroll_row(name.clone(), selected)
                        .aria_description(tr(if checked { "当前分支" } else { title }))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .px(px(6.))
                        .py(px(4.))
                        .mb(px(1.))
                        .native_help(name.clone())
                        .when(selected, |d| d.bg(theme::foreground(INK).opacity(0.13)))
                        .when(checked, |d| {
                            d.child(div().text_color(theme::foreground(DIM)).child("✓"))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_ellipsis_middle()
                                .child(name.clone()),
                        )
                        .on_git_press(g, cx, move |s, w, cx| {
                            if s.git.writing || s.git.board.reviewing {
                                return;
                            }
                            if let Some(name) = &tag {
                                if s.git.refs.tags.get(i) != Some(name) {
                                    return;
                                }
                            } else {
                                if !s.git.board.branches.get(i).is_some_and(|v| {
                                    v.name == identity && usize::from(v.remote) == group
                                }) {
                                    return;
                                }
                                s.git.board.selected = Some(i);
                            }
                            s.focus_git_list(w, cx);
                            s.git.split.detail = true;
                            s.git.refs.reveal_selection.set(true);
                            s.inspect_ref(tag.clone(), None, cx)
                        }),
                );
            }
        }
        // Consume the request once so repainting cannot undo user scrolling.
        if r.reveal_selection.replace(false)
            && let Some(index) = highlighted
        {
            r.scroll.scroll_to_item(order[index].0);
        }
        if total == 0 {
            list = list.child(tr(if b.query.is_empty() {
                "暂无分支或标签"
            } else {
                "没有匹配的引用"
            }));
        }
        left = left.child(self.git_list_viewport(
            list.on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
                if !s.git_list_focus.is_focused(w)
                    || s.modal.is_some()
                    || s.git.writing
                    || s.git.board.reviewing
                {
                    return;
                }
                match navigate(e, order.len(), highlighted) {
                    Some(Navigation::Select(n)) => {
                        let (row, i, tag) = order[n];
                        s.git.refs.scroll.scroll_to_item(row);
                        if highlighted != Some(n) {
                            let name = if tag {
                                s.git.refs.tags.get(i).cloned()
                            } else {
                                s.git.board.selected = Some(i);
                                None
                            };
                            s.inspect_ref(name, None, cx)
                        }
                    }
                    Some(Navigation::Open) => s.git.split.detail = true,
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            })),
            w,
        ));
        let mut detail = Self::panel()
            .flex_1()
            .min_w_0()
            .line_height(px(fonts::interface_height(cx)));
        if let Some(name) = &r.selected {
            let width = g.split.width
                - if g.split.compact() {
                    0.
                } else {
                    g.split.left(Page::Refs) + PANE_SPACING
                };
            let busy = g.writing || g.loading;
            let muted = theme::foreground(DIM);
            let ink = theme::foreground(INK);
            let rule = || div().flex_none().h(px(1.)).bg(theme::rule());
            let review = div()
                .control_id("review-tag")
                .flex_none()
                .child(tr("检查标签推送…"));
            let can_review = !busy && r.tag.is_some() && !b.remotes.is_empty();
            detail = detail
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_none()
                        .p(px(8.))
                        .gap(px(10.))
                        .child(
                            div()
                                .id("tag-title")
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_ellipsis_middle()
                                .tooltip(finder::path_help(name.clone()))
                                .child(name.clone()),
                        )
                        .child(review.when(!can_review, |d| d.opacity(0.4)).when(
                            can_review,
                            |d| {
                                d.cursor_pointer()
                                    .hover(|d| d.text_color(theme::foreground(MINT)))
                                    .on_click(cx.listener(|s, _, w, cx| {
                                        s.act(Op::Ref(Push(s.git.board.remote)), w, cx)
                                    }))
                            },
                        )),
                )
                .child(rule());
            let mut body = div()
                .id("tag-detail")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p(px(9.))
                .flex()
                .flex_col()
                .gap(px(8.));
            let mut label = |i: usize, value: &str, color: Rgba| {
                let field = r.labels[i].mount(&self.engine, w, cx);
                selectable::text(
                    field,
                    value,
                    width - 18.,
                    color,
                    theme::surface(PANEL),
                    f32::MAX,
                )
            };
            if let Some(t) = &r.tag {
                let annotated = t.object != t.target;
                body = body.child(div().text_color(muted).child(tr(if annotated {
                    "附注标签"
                } else {
                    "轻量标签"
                })));
                for (i, value) in [&t.annotation, &t.subject].into_iter().enumerate() {
                    if !value.is_empty() {
                        body = body.child(label(i, value, ink));
                    }
                }
                body = body.child(label(
                    2,
                    &format!("{} · {} {}", tr("目标"), t.kind, t.target),
                    muted,
                ));
                if annotated {
                    body = body.child(label(
                        3,
                        &format!("{} · {}", tr("标签对象"), t.object),
                        muted,
                    ));
                }
                if b.remotes.is_empty() {
                    body = body.child(
                        div()
                            .text_color(muted)
                            .child(tr("要推送此标签，请先在同步面板添加远程仓库。")),
                    );
                }
                body = body.child(rule()).child(
                    div()
                        .control_id("remove-tag")
                        .flex_none()
                        .text_color(self.git_removed())
                        .child(tr("删除本地标签…"))
                        .when(busy, |d| d.opacity(0.4))
                        .when(!busy, |d| {
                            d.cursor_pointer().hover(|d| d.opacity(0.75)).on_click(
                                cx.listener(|s, _, w, cx| s.act(Op::Ref(RemoveTag), w, cx)),
                            )
                        }),
                );
            } else if let Some(error) = &r.tag_error {
                body = body.child(label(0, error, self.git_removed()));
            } else {
                body = body.child(tools::task_progress(cx.reduce_motion()));
            }
            detail = detail.child(body);
        } else if let Some(v) = b.selected() {
            let mut bar = div()
                .flex()
                .flex_none()
                .items_center()
                .p(px(8.))
                .gap(px(9.))
                .child(
                    div()
                        .id("branch-name")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_ellipsis_middle()
                        .tooltip(finder::path_help(v.name.clone()))
                        .child(v.name.clone()),
                );
            if !current(v) {
                bar = bar
                    .child(self.git_control(
                        "switch-ref",
                        if v.remote {
                            "跟踪并切换"
                        } else {
                            "切换"
                        },
                        ready,
                        Op::Branch(BranchOp::Switch),
                        cx,
                    ))
                    .child(self.git_control(
                        "merge-ref",
                        "合并",
                        ready && repo.status.oid.is_some(),
                        Op::Ref(Merge),
                        cx,
                    ));
            }
            if !v.remote {
                bar = bar.child(self.git_control(
                    "ref-actions",
                    "分支操作 ⌄",
                    ready,
                    Op::Ref(Actions),
                    cx,
                ));
            }
            detail = detail
                .child(bar)
                .child(div().flex_none().h(px(1.)).bg(theme::rule()));
            if !current(v) {
                detail = detail.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .p(px(8.))
                        .flex_none()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_ellipsis_middle()
                                        .text_color(theme::foreground(DIM))
                                        .child(format!("HEAD → {}", v.name)),
                                )
                                .child(self.git_control(
                                    "compare-branch",
                                    "比较提交…",
                                    repo.status.oid.is_some() && !g.loading && !g.writing,
                                    Op::Sync(SyncOp::Review(Review::Branch)),
                                    cx,
                                )),
                        )
                        .when(!r.paths.is_empty(), |d| {
                            d.child(
                                div()
                                    .flex()
                                    .child(self.git_picker(Pick::Diff, "差异文件", cx)),
                            )
                        }),
                );
                detail = self.revision_body(detail, &r.diff, r.truncated, cx);
            } else {
                // Like ProjectGitWorkbench.previewBody, the current branch
                // has no comparison with HEAD, even after leaving another ref.
                detail = self.revision_body(detail, "", false, cx);
            }
        } else {
            detail = detail.child(
                div()
                    .m_auto()
                    .text_color(theme::foreground(DIM))
                    .child(tr("请选择分支或标签")),
            );
        }
        self.git_split(
            page,
            left,
            detail,
            r.selected.is_some() || b.selected().is_some(),
            cx,
        )
    }
    pub(crate) fn close_tag_review(&mut self, cx: &mut Context<Self>) {
        self.git.reviews.close(cx);
        self.git.refs.review = None;
        self.git.refs.request = self.git.refs.request.wrapping_add(1);
    }

    fn preview_tag(&mut self, i: usize, cx: &mut Context<Self>) {
        let r = &mut self.git.refs;
        let Some(sheet) = &mut r.review else {
            return;
        };
        let Some(remote) = sheet.remotes.get(i).cloned() else {
            return;
        };
        let repo = sheet.repo.clone();
        let tag = sheet.tag.clone();
        self.modal = Some(Modal::Ref(RefOp::Push(i)));
        sheet.preview = None;
        sheet.error = None;
        sheet.loading = true;
        r.request = r.request.wrapping_add(1);
        let request = r.request;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.preview_tag_push(&tag, &remote) })
                .await;
            let _ = this.update(cx, |s, cx| {
                let r = &mut s.git.refs;
                if r.request != request || s.modal != Some(Modal::Ref(RefOp::Push(i))) {
                    return;
                }
                let Some(sheet) = &mut r.review else {
                    return;
                };
                sheet.loading = false;
                #[cfg(debug_assertions)]
                {
                    sheet.laid_out = Default::default();
                }
                match result {
                    Ok(p) => sheet.preview = Some(p),
                    Err(e) => sheet.error = Some(language::git_error(e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn can_push_tag(&self, i: usize) -> bool {
        let g = &self.git;
        !g.loading
            && !g.writing
            && self.modal == Some(Modal::Ref(RefOp::Push(i)))
            && g.refs.review.as_ref().is_some_and(|sheet| {
                !sheet.loading
                    && g.repo
                        .as_ref()
                        .is_some_and(|repo| Arc::ptr_eq(repo, &sheet.repo))
                    && g.refs.tag.as_ref() == Some(&sheet.tag)
                    && sheet.preview.as_ref().is_some_and(|p| {
                        p.existing.is_none()
                            && sheet.remotes.get(i) == Some(&p.remote)
                            && sheet.tag == p.tag
                    })
            })
    }
    fn submit_tag(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_push_tag(i) {
            return;
        }
        let Some(sheet) = &mut self.git.refs.review else {
            return;
        };
        let Some(preview) = sheet.preview.take() else {
            return;
        };
        let repo = sheet.repo.clone();
        self.git.writing = true;
        sheet.error = None;
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.push_tag(&preview) })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                s.git.writing = false;
                match result {
                    Ok(()) => {
                        s.act(Op::Escape, w, cx);
                        s.git.notice = Some(tr("完成").into());
                        s.refresh_git(cx);
                    }
                    Err(e) => {
                        if let Some(sheet) = &mut s.git.refs.review {
                            sheet.error = Some(language::git_error(e));
                            #[cfg(debug_assertions)]
                            {
                                sheet.laid_out = Default::default();
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn tag_push_sheet(&self, i: usize, cx: &Context<Self>) -> Div {
        let g = &self.git;
        let muted = theme::foreground(DIM);
        let error = self.git_removed();
        let rule = || div().h(px(1.)).bg(theme::rule());
        let (Some(sheet), Some(labels)) = (&g.refs.review, g.reviews.tag_labels()) else {
            return div();
        };
        let text = |field: &Pane, value: &str, color: Rgba| {
            selectable::text(field, value, 437., color, theme::surface(PANEL), f32::MAX)
        };
        let object = |id: &String, label: &'static str, field: &Pane| {
            field.query_help(id);
            text(field, &format!("{} · {:.12}", tr(label), id), muted)
        };
        let mut card = div()
            .flex()
            .flex_col()
            .p(px(14.))
            .gap(px(11.))
            .w(px(465.))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(tr("检查标签推送")),
            );
        {
            let t = &sheet.tag;
            card = card
                .child(
                    div()
                        .id("push-name")
                        .line_clamp(2)
                        .text_ellipsis_middle()
                        .tooltip(finder::path_help(t.name.clone()))
                        .child(t.name.clone()),
                )
                .child(object(&t.object, "本地对象", &labels[0]))
                .when(!t.annotation.is_empty(), |d| {
                    d.child(
                        div()
                            .id("push-note")
                            .line_clamp(2)
                            .tooltip(finder::path_help(t.annotation.clone()))
                            .child(t.annotation.clone()),
                    )
                })
                .when(!t.subject.is_empty(), |d| {
                    d.child(
                        div()
                            .line_clamp(2)
                            .text_color(muted)
                            .child(t.subject.clone()),
                    )
                });
        }
        card = card
            .child(rule())
            .child(self.git_picker(Pick::Tag(i), "远程仓库", cx));
        if sheet.loading || g.writing {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_color(muted)
                    .child(tools::task_progress(cx.reduce_motion()))
                    .child(tr(if g.writing {
                        "正在推送标签…"
                    } else {
                        "正在检查远程标签…"
                    })),
            );
        } else if let Some(e) = &sheet.error {
            card = card.child(text(&labels[2], e, error));
        } else if let Some(p) = &sheet.preview {
            card =
                match &p.existing {
                    None => card.child(
                        div()
                            .text_color(rgb(self.git_added()))
                            .child(tr("在 {} 上创建标签").replacen("{}", &p.remote, 1)),
                    ),
                    Some(id) if id == &p.tag.object => card.child(
                        div()
                            .text_color(muted)
                            .child(tr("{} 已有此标签。").replacen("{}", &p.remote, 1)),
                    ),
                    Some(id) => card
                        .child(div().text_color(error).child(
                            tr("{} 已有一个内容不同的同名标签。").replacen("{}", &p.remote, 1),
                        ))
                        .child(object(id, "远端对象", &labels[1])),
                };
            if p.destination_count() > 1 {
                card = card.child(div().text_color(muted).child(tr("{} 个推送目标").replacen(
                    "{}",
                    &p.destination_count().to_string(),
                    1,
                )));
            }
        }
        let action = |id, label, enabled: bool, op| {
            div()
                .control_id(id)
                .child(tr(label))
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .hover(|d| d.text_color(theme::foreground(MINT)))
                        .on_click(cx.listener(move |s, _, w, cx| s.act(op, w, cx)))
                })
                .when(!enabled, |d| d.opacity(0.4))
        };
        let footer = div()
            .flex()
            .gap(px(16.))
            .child(action(
                "tag-recheck",
                "刷新预览",
                !sheet.loading && !g.writing,
                Op::Ref(RefOp::Push(i)),
            ))
            .child(div().flex_1())
            .child(action("ref-cancel", "取消", !g.writing, Op::Escape))
            .child(action(
                "ref-confirm",
                "推送标签",
                self.can_push_tag(i),
                Op::Confirm,
            ));
        let card = card.child(rule()).child(footer);
        // The query may finish before AppKit has applied the height of the
        // result, especially if a second destination adds another line.
        #[cfg(debug_assertions)]
        let card = if !sheet.loading && !g.writing {
            let laid_out = sheet.laid_out.clone();
            card.on_children_prepainted(move |frames, w, _| {
                let height = w.viewport_size().height;
                laid_out.set(frames.last().is_some_and(|r| {
                    r.top() >= px(0.)
                        && r.bottom() <= height
                        && (r.bottom() + px(14.) - height).abs() < px(2.)
                }));
            })
        } else {
            card
        };
        card
    }
}

impl Workbench {
    pub(crate) fn branch_actions(
        &mut self,
        fixture: Option<RefOp>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use RefOp::*;
        if self.git.page != Page::Refs
            || self.modal.is_some()
            || self.git.loading
            || self.git.writing
            || self.git.board.reviewing
        {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        let Some(branch) = self.git.board.selected().filter(|v| !v.remote).cloned() else {
            return;
        };
        let generation = self.git.generation;
        let upstreams = self
            .git
            .board
            .branches
            .iter()
            .filter(|v| v.remote)
            .cloned()
            .collect::<Vec<_>>();
        let mut entries = vec![
            (tr("重命名").into(), 0),
            (
                tr("设置上游分支").into(),
                if upstreams.is_empty() { 10 } else { 2 },
            ),
        ];
        entries.extend(upstreams.iter().map(|br| (br.name.clone(), 0)));
        let delete = entries.len();
        let current = repo.status.branch.as_ref() == Some(&branch.name);
        entries.push((tr("删除").into(), 32 | 3 | if current { 8 } else { 0 }));
        let test = fixture.map(|op| match op {
            Rename => 0,
            Delete => delete,
            Actions if !upstreams.is_empty() => 2,
            _ => usize::MAX / 2,
        });
        let Some(menu) = ghostty_host::titles::ContextMenu::open(w, &entries, test) else {
            return;
        };
        let apply =
            move |s: &mut Self, choice: Option<usize>, w: &mut Window, cx: &mut Context<Self>| {
                if s.git.generation != generation
                    || s.git.page != Page::Refs
                    || s.git.loading
                    || s.git.writing
                    || s.git.board.reviewing
                    || s.modal.is_some()
                    || s.git.board.selected() != Some(&branch)
                    || !s.git.repo.as_ref().is_some_and(|r| Arc::ptr_eq(r, &repo))
                {
                    return;
                }
                match choice {
                    Some(0) => s.ref_op(Rename, w, cx),
                    Some(i) if i == delete && !current => s.ref_op(Delete, w, cx),
                    Some(i) if i >= 2 && i < delete => {
                        let upstream = upstreams[i - 2].clone();
                        s.git_mutation(cx, move || repo.set_upstream(&branch, &upstream));
                    }
                    _ => {}
                }
            };
        if let Some(choice) = menu.poll() {
            apply(self, choice, w, cx);
            return;
        }
        cx.spawn_in(w, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(35))
                    .await;
                if let Some(choice) = menu.poll() {
                    crate::sheet::update_origin(&this, cx, |s, w, cx| apply(s, choice, w, cx));
                    break;
                }
            }
        })
        .detach();
    }
}

impl Workbench {
    pub(super) fn action_form(
        &self,
        input: &Pane,
        note: Option<&Pane>,
        ready: bool,
        cx: &Context<Self>,
    ) -> Div {
        let (title, toggle) = match self.modal {
            Some(Modal::Ref(RefOp::New)) => (
                "新建分支",
                Some(("切换到新分支", self.git.refs.switch, Op::Ref(RefOp::Toggle))),
            ),
            Some(Modal::Ref(RefOp::Rename)) => ("重命名分支", None),
            Some(Modal::Ref(RefOp::Tag)) => ("创建标签", None),
            Some(Modal::Stash) => (
                "创建储藏",
                Some((
                    "包含未跟踪的文件",
                    self.git.timeline.untracked,
                    Op::IncludeUntracked,
                )),
            ),
            _ => return div(),
        };
        let field = |p: &Pane, h: f32| Git::message_box(p, p.field_height().max(h), 6.).flex_none();
        let mut body = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(345.))
            .p(px(16.))
            .gap(px(12.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(tr(title)))
            .child(field(input, 22.));
        if let Some(p) = note {
            body = body.child(field(p, p.field_height().max(42.)));
        }
        if let Some((label, checked, op)) = toggle {
            body = body.child(
                div()
                    .control_id("git-form-option")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .child(chrome::icon(
                        if checked {
                            "checkmark.square.fill"
                        } else {
                            "square"
                        },
                        if checked {
                            ghostty_host::system_accent()
                        } else {
                            chrome::muted()
                        },
                        14,
                    ))
                    .child(tr(label))
                    .on_click(cx.listener(move |s, _, w, cx| s.act(op, w, cx))),
            );
        }
        let mut footer = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_1())
            .child(self.button("ref-cancel", "取消", false, Op::Escape, cx));
        if ready && !self.git.writing && !self.git.loading {
            footer = footer.child(self.button("ref-confirm", "确认", true, Op::Confirm, cx));
        } else {
            footer = footer.child(
                div()
                    .control_id("ref-confirm")
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(5.))
                    .bg(theme::rule())
                    .opacity(0.42)
                    .child(tr("确认")),
            );
        }
        body.child(footer)
    }
}
