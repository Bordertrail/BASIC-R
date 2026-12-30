pub(crate) mod config;
#[cfg(debug_assertions)]
mod controls;
mod history;
#[cfg(debug_assertions)]
mod log_probe;
mod services;
use super::*;
pub(crate) use services::Control;
use std::{sync::Arc, time::Instant};
use workbench_services::{
    configuration::{Commands, Task as Build, task_key},
    modules::{Artifacts, Suggestions},
    tasks::{Execution, Log, Record},
};
#[derive(Clone, Copy)]
pub(super) enum Action {
    Service(usize, Control),
    Configure,
    Module(usize),
    Pick(usize),
    Choice(usize, Option<usize>),
    Reload,
    Refresh,
    Toggle,
    Artifact(usize, u64, bool),
    ShowTasks,
    Select(usize),
    Run,
    Stop,
    Archive(usize),
    Location(usize),
    Failure(bool),
}
#[derive(Clone)]
pub(super) struct ArtifactDrag {
    root: PathBuf,
    relative: PathBuf,
    directory: bool,
}
impl ArtifactDrag {
    pub(super) fn path_in(&self, root: &std::path::Path) -> Option<PathBuf> {
        if self.root != root {
            return None;
        }
        let path =
            workbench_services::files::operations::source(&self.root, &self.relative).ok()?;
        let meta = path.symlink_metadata().ok()?;
        if meta.is_symlink() || meta.is_dir() != self.directory {
            return None;
        }
        Some(path)
    }
    fn payload(&self) -> Option<ExternalDragPayload> {
        let path = self.path_in(&self.root)?;
        Some(ExternalDragPayload::Files(FileDragPaths::new([(
            path,
            self.directory,
        )])))
    }
}
impl Render for ArtifactDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(theme::surface(PANEL))
            .rounded(px(5.))
            .p(px(6.))
            .child(projects::name(&self.relative))
    }
}
struct Active {
    task: Build,
    start: Instant,
    run: Execution,
    stopping: bool,
}
pub(super) struct Tools {
    config: Option<WindowHandle<config::ReviewWindow>>,
    config_error: Option<String>,
    pub config_pending: bool,
    revision: u64,
    services: [services::Service; 2],
    pub(super) tree: splits::Services,
    pub(super) role: Option<usize>,
    pub(super) tasks_visible: bool,
    pub visible: bool,
    pub view: Pane,
    error_text: selectable::Label,
    sample_text: selectable::Label,
    suggestions: Suggestions,
    pub artifacts: Artifacts,
    pub scanning: bool,
    scan_owner: Option<std::sync::Arc<()>>,
    scanned: bool,
    expanded: bool,
    generation: u64,
    pub commands: Commands,
    pub selected: usize,
    pub loading: bool,
    pub error: Option<String>,
    active: Option<Active>,
    pub completed: Option<Record>,
    pub history: Vec<Record>,
    pub archive: Option<usize>,
    history_epoch: u64,
    history_visible: bool,
    selection_revision: u64,
    context_status: Option<bool>,
    log: Arc<Log>,
    pub shown: Arc<Log>,
    loaded: bool,
}
impl Tools {
    pub(super) fn title(&self) -> String {
        let base = tr("项目工具");
        let suffix = if self.running() {
            "…"
        } else if let Some(run) = self.selected_completion() {
            if run.stopped {
                "■"
            } else if run.status == Some(0) {
                "✓"
            } else {
                "!"
            }
        } else {
            return base.into();
        };
        format!("{base} {suffix}")
    }
    pub fn new(view: Pane) -> Self {
        view.view.reserve_action::<Escape>();
        view.initial_task_output();
        Self {
            config: None,
            config_error: None,
            config_pending: false,
            revision: 0,
            services: Default::default(),
            tree: Default::default(),
            role: Some(0),
            tasks_visible: false,
            visible: false,
            view,
            error_text: Default::default(),
            sample_text: Default::default(),
            suggestions: Suggestions::default(),
            artifacts: Artifacts::default(),
            scanning: false,
            scan_owner: None,
            scanned: false,
            expanded: true,
            generation: 0,
            commands: Commands::default(),
            selected: 0,
            loading: false,
            error: None,
            active: None,
            completed: None,
            history: vec![],
            archive: None,
            history_epoch: 0,
            history_visible: false,
            selection_revision: 0,
            context_status: None,
            log: Default::default(),
            shown: Default::default(),
            loaded: false,
        }
    }
    pub(crate) fn can_move_window(&self) -> bool {
        !self.loading && !self.config_pending && self.config.is_none()
    }

    /// Move the task runner, logs, service roles and their live process handles.
    /// Text widgets belong to the GPUI window that allocated them.
    pub(crate) fn move_to(&mut self, destination: &mut Tools) -> bool {
        let scan = self.scanning;
        self.cancel_scan();
        self.history_epoch += 1;
        self.selection_revision += 1;
        self.error_text = Default::default();
        self.sample_text = Default::default();
        // Reset the old instance with newer counters so it ignores results
        // from work scheduled by its former owner before the move.
        destination.generation = self.generation;
        destination.history_epoch = self.history_epoch;
        destination.selection_revision = self.selection_revision;
        std::mem::swap(&mut self.view, &mut destination.view);
        std::mem::swap(self, destination);
        self.view.task_output("", &[]);
        let shown = std::mem::take(&mut destination.shown);
        destination.show(shown);
        destination.visible = false;
        scan
    }

    pub(super) fn close_sessions(&mut self) {
        self.tree = Default::default();
        self.services = Default::default();
        self.active = None;
        self.role = Some(0);
        self.loaded = false;
        self.generation += 1;
        self.loading = false;
        self.scanning = false;
    }
    fn cancel_scan(&mut self) {
        self.generation += 1;
        self.scan_owner = None;
        self.scanning = false;
    }
    pub fn running(&self) -> bool {
        self.active.is_some()
    }

    // A reload can reorder tasks or replace a command at the same index.
    // Match the run itself, not the row number or the most recent history entry.
    fn selected_task_matches(&self, task: &Build) -> bool {
        self.commands
            .tasks
            .get(self.selected)
            .is_some_and(|selected| {
                selected.command == task.command
                    && selected.directory == task.directory
                    && (selected.name == task.name
                        || task_key(&selected.name) == task_key(&task.name))
            })
    }
    fn selected_active(&self) -> Option<&Active> {
        self.active
            .as_ref()
            .filter(|a| self.selected_task_matches(&a.task))
    }
    fn selected_completion(&self) -> Option<&Record> {
        self.completed
            .as_ref()
            .filter(|r| self.selected_task_matches(&r.task))
    }
    fn show_selected_output(&mut self) {
        if self.selected_active().is_some() || self.selected_completion().is_some() {
            if !Arc::ptr_eq(&self.shown, &self.log) {
                self.show(self.log.clone());
            }
        } else {
            self.show(Default::default());
        }
    }

    fn show(&mut self, log: Arc<Log>) -> bool {
        if self.shown == log {
            self.shown = log;
            return false;
        }
        // Keep complete, unchanged lines in NSTextStorage. A partially
        // emitted escape or path can still change the last line's links.
        let (prefix, length) = self.shown.complete_lines();
        let mut keep = 0;
        let mut offset = 0;
        let mut bytes = 0;
        if !prefix.is_empty() && log.text.starts_with(prefix) {
            let first = log.links.partition_point(|loc| loc.range.start < length);
            let old = self
                .shown
                .links
                .partition_point(|loc| loc.range.start < length);
            if log.links[..first] == self.shown.links[..old] {
                (keep, offset, bytes) = (first, length, prefix.len());
            }
        }
        let pairs = log.links[keep..]
            .iter()
            .map(|v| [v.range.start - offset, v.range.len()])
            .collect::<Vec<_>>();
        self.view
            .update_task_output(offset, keep, &log.text[bytes..], &pairs);
        self.shown = log;
        true
    }
    fn result(&self) -> Option<&Record> {
        match self.archive {
            Some(i) => self.history.get(i),
            None => self.selected_completion(),
        }
    }
    fn failure(&self) -> Option<(&Record, &str)> {
        let record = self.result()?;
        if record.stopped || record.status == Some(0) {
            return None;
        }
        Some((
            record,
            record
                .error
                .as_deref()
                .unwrap_or_else(|| codex::failure_log(&self.shown.text)),
        ))
    }
}
impl Workbench {
    pub(super) fn restore_tools(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let saved = &self.session.browser;
        self.tools.role = saved.service;
        self.tools.tasks_visible = saved.tasks_visible;
        if self.session.start_services.is_some() {
            self.reload_tools(cx)
        } else if saved.tools_visible {
            self.show_tools(true, w, cx)
        }
    }
    pub(super) fn workspace_key(&mut self, tools: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Ordinary {
            return self.select_visible(usize::from(tools), w, cx);
        }
        if self.modal == Some(Modal::Finder)
            || !matches!(
                self.mode,
                Mode::Interactive | Mode::EditTest | Mode::Files | Mode::RestoreFiles
            )
        {
            self.act(Op::Tab(usize::from(tools)), w, cx);
        } else {
            self.select_visible(usize::from(tools), w, cx);
        }
    }
    fn history_store(&self) -> Option<Store> {
        match self.mode {
            Mode::Interactive | Mode::Secondary => self.session.settings.clone(),
            Mode::EditTest => Some(Store::new(self.session.root.join(".git/test-history"))),
            _ => None,
        }
    }
    pub(crate) fn refresh_artifacts(&mut self, cx: &mut Context<Self>) {
        let t = &mut self.tools;
        if t.running() || t.loading {
            return;
        }
        let owner = std::sync::Arc::new(());
        let lease = std::sync::Arc::downgrade(&owner);
        t.scan_owner = Some(owner);
        t.scanning = true;
        t.generation += 1;
        let generation = t.generation;
        let root = self.session.root.clone();
        let tasks = t.commands.tasks.clone();
        cx.spawn(async move |this, cx| {
            let result =
                cx.background_executor()
                    .spawn(async move {
                        Artifacts::scan_until(&root, &tasks, || lease.strong_count() == 0)
                    })
                    .await;
            let _ = this.update(cx, |s, cx| {
                if generation == s.tools.generation
                    && let Some(result) = result
                {
                    s.tools.scanned = true;
                    s.tools.scan_owner = None;
                    s.tools.artifacts = result;
                    s.tools.scanning = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(crate) fn apply_commands(&mut self, commands: Commands, cx: &mut Context<Self>) {
        self.session.start_services = None;
        let t = &mut self.tools;
        t.revision += 1;
        let selected = t
            .commands
            .tasks
            .get(t.selected)
            .map(|v| v.name.clone())
            .or_else(|| self.session.browser.selected_task.clone());
        t.reconcile_services(&commands);
        t.commands = commands;
        t.loaded = true;
        t.error = None;
        t.selected = t
            .commands
            .tasks
            .iter()
            .position(|v| {
                selected
                    .as_ref()
                    .is_some_and(|name| task_key(name) == task_key(&v.name))
            })
            .unwrap_or_default();
        t.clear_archive();
        self.remember_files();
        self.refresh_artifacts(cx);
        cx.notify();
    }
    pub(crate) fn reload_tools(&mut self, cx: &mut Context<Self>) {
        self.load_commands(false, cx);
    }
    fn load_commands(&mut self, tasks_only: bool, cx: &mut Context<Self>) {
        let revision = self.tools.revision;
        if self.tools.running()
            || (!tasks_only && self.tools.busy())
            || self.tools.loading
            || self.tools.config_pending
        {
            return;
        }
        self.tools.loading = true;
        self.tools.error = None;
        cx.notify();
        let root = self.session.root.clone();
        let store = self.history_store();
        cx.spawn(async move |this, cx| {
            let (name, commands, suggestions, detected) = cx
                .background_executor()
                .spawn(async move {
                    let (name, commands) = Commands::read_with_source(&root);
                    let detected = matches!(commands, Ok(None));
                    let suggestions = Suggestions::scan(&root);
                    let commands = commands.and_then(|c| match c {
                        Some(c) => Ok(c),
                        None => Commands::detected(&root, store.as_ref(), &suggestions),
                    });
                    (name, commands, suggestions, detected)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                let t = &mut s.tools;
                t.loading = false;
                if t.revision != revision {
                    s.refresh_artifacts(cx);
                    cx.notify();
                    return;
                }
                t.loaded = true;
                t.suggestions = suggestions;
                let selected = t
                    .commands
                    .tasks
                    .get(t.selected)
                    .map(|v| v.name.clone())
                    .or_else(|| s.session.browser.selected_task.clone());
                let next = match commands {
                    Ok(cmd) => cmd,
                    Err(e) => {
                        let message = crate::language::workspace_error(e);
                        t.error = Some(if detected {
                            message
                        } else {
                            format!("{name} · {message}")
                        });
                        t.completed = None;
                        t.context_status = None;
                        Commands::default()
                    }
                };
                if tasks_only {
                    t.commands.tasks = next.tasks;
                } else {
                    t.commands = next;
                }
                // The picker authorized only its displayed pair, not commands
                // injected by a subsequent project or preferences edit.
                if let Some(expected) = s.session.start_services.as_ref()
                    && (!detected
                        || t.suggestions.manual_start
                        || t.commands.pair() != expected.commands)
                {
                    s.session.start_services = None;
                    s.notice = tr("配置已更改，请重新选择项目").into();
                }
                t.selected = t
                    .commands
                    .tasks
                    .iter()
                    .position(|v| {
                        selected
                            .as_ref()
                            .is_some_and(|name| task_key(name) == task_key(&v.name))
                    })
                    .unwrap_or(0);
                t.clear_archive();
                s.remember_files();
                s.refresh_artifacts(cx);
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn show_tools(&mut self, visible: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.source.composing() || self.tools.visible == visible {
            return;
        }
        self.drag = None;
        self.tools.visible = visible;
        self.tools.sync_visibility();
        self.shells[self.active].show(!visible);
        if visible {
            if !self.tools.loaded {
                self.reload_tools(cx);
            }
            let target = self.tools.service_target(w, cx).unwrap_or(&self.tools.view);
            self.focus_page_target(target.view.focus_handle(cx), w, cx);
        } else if self.pages.selected.is_none() {
            self.focus_page_target(self.shells[self.active].view.focus_handle(cx), w, cx);
        }
        self.remember_files();
        cx.notify();
    }
    pub(super) fn poll_tools(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tools.loaded
            && !self.tools.loading
            && let Some(startup) = self.session.start_services.take()
            && startup.commands == self.tools.commands.pair()
            && !self.tools.busy()
        {
            if let Err(error) = startup.folder.verify(&self.session.root) {
                self.notice = crate::language::workspace_error(error);
                cx.notify();
                return;
            }
            for (i, command) in startup.commands.iter().enumerate() {
                if !command.is_empty() {
                    self.service_action(i, Control::Start, w, cx);
                }
            }
        }
        self.poll_services(w, cx);
        self.poll_task_history(w, cx);
        if self.tools.visible
            && self.tools.tasks_visible
            && self.modal.is_none()
            && let Some(i) = self.tools.view.take_link()
        {
            self.task_action(Action::Location(i), w, cx);
        }
        let t = &mut self.tools;
        let Some(active) = &t.active else { return };
        let done = active.run.finished();
        if let Some(log) = active.run.output() {
            t.log = Arc::new(log);
            // Continue collecting a background run for history without
            // writing its next batch into a different task's text view.
            if t.visible
                && t.tasks_visible
                && t.selected_active().is_some()
                && t.show(t.log.clone())
            {
                cx.notify();
            }
        }
        if !done {
            return;
        }
        let mut active = t.active.take().unwrap();
        let result = active.run.join();
        let record = Record::new(active.task, active.start.elapsed(), result, &t.log.text);
        t.completed = Some(record.clone());
        self.refresh_artifacts(cx);
        cx.notify();
        let Some(store) = self.history_store() else {
            return;
        };
        let root = self.session.root.clone();
        self.tools.loading = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { store.record_task(&root, record) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.tools.loading = false;
                match result {
                    Ok(history) => s.tools.replace_history(history),
                    Err(e) if s.tools.selected_completion().is_some() => {
                        s.tools.error = Some(format!("{} · {e}", tr("任务历史写入失败")));
                    }
                    Err(e) => s.notice = format!("{} · {e}", tr("任务历史写入失败")),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn task_action(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        use self::Action::*;
        if !self.tools.visible {
            return;
        }
        let t = &mut self.tools;
        match action {
            Service(i, a) if i < 2 => self.service_action(i, a, w, cx),
            Refresh if !t.scanning => self.refresh_artifacts(cx),
            Toggle => t.expanded = !t.expanded,
            Artifact(i, g, reveal) if g == t.generation && !t.scanning => {
                let Some(item) = t.artifacts.items.get(i) else {
                    return;
                };
                self.notice = match workbench_services::files::operations::source(
                    &self.session.root,
                    &item.path,
                ) {
                    Ok(path) if self.engine.file_list(std::slice::from_ref(&path), reveal) => {
                        tr(if reveal {
                            "已在 Finder 中显示"
                        } else {
                            "已复制构建产物"
                        })
                        .into()
                    }
                    Ok(_) => tr("无法操作构建产物").into(),
                    Err(e) => e.to_string(),
                }
            }
            Configure => self.prepare_config(w, cx),
            Reload => self.load_commands(true, cx),
            ShowTasks => {
                t.tasks_visible = true;
                t.sync_visibility();
                let focus = t.view.view.focus_handle(cx);
                self.focus_page_target(focus, w, cx);
            }
            Select(i) if i < t.commands.tasks.len() => {
                t.tasks_visible = true;
                if t.selected != i {
                    t.selected = i;
                    t.error = None;
                    t.context_status = None;
                    t.clear_archive();
                }
                t.sync_visibility();
                let focus = t.view.view.focus_handle(cx);
                self.focus_page_target(focus, w, cx);
            }
            Run if t.tasks_visible && !t.loading && !t.running() => {
                let Some(task) = t.commands.tasks.get(t.selected).cloned() else {
                    return;
                };
                t.error = None;
                t.completed = None;
                t.context_status = None;
                t.archive = None;
                t.log = Default::default();
                t.show(t.log.clone());
                let result = match self.mode {
                    Mode::Interactive => Execution::start(&self.session.root, &task),
                    Mode::EditTest => Execution::isolated(&self.session.root, &task),
                    _ => return,
                };
                match result {
                    Ok(run) => {
                        t.cancel_scan();
                        t.active = Some(Active {
                            task,
                            start: Instant::now(),
                            run,
                            stopping: false,
                        })
                    }
                    Err(e) => t.error = Some(e.to_string()),
                }
            }
            Stop if t.selected_active().is_some() => {
                if let Some(active) = &mut t.active {
                    active.stopping = true;
                    active.run.cancel();
                }
            }
            Archive(i) if !t.running() && !t.loading => {
                self.open_task_archive(i, cx);
            }
            Location(i) => {
                let Some(location) = t.shown.links.get(i).cloned() else {
                    return;
                };
                let hit = workbench_services::search::Hit::diagnostic(location);
                if self.pages.owner.is_some() {
                    self.in_project(cx, move |s, w, cx| {
                        s.git.hide();
                        s.open_hit(hit, w, cx);
                    });
                    return;
                }
                self.show_tools(false, w, cx);
                self.git.hide();
                self.open_hit(hit, w, cx);
            }
            Failure(draft) => {
                let Some((r, output)) = t.failure() else {
                    return;
                };
                if draft {
                    let text = codex::task_failure(&r.task.name, r.status, output);
                    let draft = move |s: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
                        s.draft = text;
                        s.notice.clear();
                        s.open_modal(Modal::Draft, w, cx);
                    };
                    if self.pages.owner.is_some() {
                        self.in_project(cx, draft);
                    } else {
                        draft(self, w, cx)
                    }
                } else {
                    let result = r.status.map(|v| format!(" (exit {v})")).unwrap_or_default();
                    let item = basket::Item::failure(&format!("{}{result}", r.task.name), output);
                    if self.pages.owner.is_some() {
                        let resolve = self.project_receiver();
                        let receiver = cx.weak_entity();
                        let revision = self.tools.selection_revision;
                        cx.defer(move |cx| {
                            let owner = resolve(cx);
                            let _ = receiver.update(cx, move |s, cx| {
                                if s.tools.selection_revision != revision {
                                    return;
                                }
                                let Some(owner) = owner else {
                                    s.tools.context_status = Some(false);
                                    cx.notify();
                                    return;
                                };
                                s.pages.owner = Some(owner);
                                s.tools.context_status = Some(
                                    owner
                                        .update(cx, |parent, _, cx| {
                                            s.session.root == parent.session.root
                                                && parent.collect_item(item, cx)
                                        })
                                        .unwrap_or(false),
                                );
                                cx.notify();
                            });
                        });
                    } else {
                        self.tools.context_status = Some(self.collect_item(item, cx));
                    }
                }
            }
            _ => {}
        }
        if matches!(
            action,
            ShowTasks | Select(_) | Service(_, Control::Choose | Control::Both)
        ) {
            self.remember_files()
        }
        cx.notify();
    }
    pub(super) fn tools_page(&self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        use self::Action::*;
        let t = &self.tools;
        let button = |id, label, action| {
            self.button(id, label, false, Op::Task(action), cx)
                .role(Role::Button)
                .aria_label(tr(label))
        };
        let accent = rgb(terminals::project_accent());
        let added = self.git_added();
        let removed = self.git_color(0);
        let configure = !t.config_pending && !t.loading;
        // The task log already renders its own selectable error. Also show
        // failed configuration loads when the service panel is selected.
        let config_error = t.config_error.as_ref().or_else(|| {
            t.error
                .as_ref()
                .filter(|_| !t.tasks_visible && t.commands.tasks.is_empty())
        });
        let reload = !t.running() && configure;
        let row_line = fonts::interface_height(cx);
        let mut list = div()
            .id("build-list")
            .line_height(px(row_line))
            .flex_1()
            .overflow_y_scroll()
            .p(px(8.))
            .child(self.service_list(cx))
            .child(div().m(px(12.)).mx(px(8.)).h(px(1.)).bg(theme::rule()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .p(px(8.))
                    .gap(px(8.))
                    .mb(px(4.))
                    .child(
                        div()
                            .control_id("show-tasks")
                            .role(Role::Button)
                            .aria_label(tr("构建任务"))
                            .cursor_pointer()
                            .child(tr("构建任务"))
                            .on_click(cx.listener(|s, _, w, cx| s.task_action(ShowTasks, w, cx))),
                    )
                    .child(count_badge(t.commands.tasks.len(), cx))
                    .child(div().flex_1())
                    .child(
                        div()
                            .control_id("task-reload")
                            .role(gpui::Role::Button)
                            .aria_label(tr("重新加载"))
                            .tooltip(finder::help("重新加载"))
                            .child(
                                chrome::icon(
                                    "arrow.clockwise",
                                    u32::from(theme::foreground(INK)) >> 8,
                                    12,
                                )
                                .size(px(14.)),
                            )
                            .when(!reload, |d| d.opacity(0.4))
                            .when(reload, |d| {
                                d.cursor_pointer().on_click(
                                    cx.listener(|s, _, w, cx| s.task_action(Reload, w, cx)),
                                )
                            }),
                    ),
            );
        // Task identity follows Swift canonical string equality. Keep this
        // linear when all 64 tasks and the entire history are visible.
        let mut latest = std::collections::HashMap::new();
        for r in &t.history {
            latest.entry(task_key(&r.task.name)).or_insert(r);
        }
        let active_id = t.active.as_ref().map(|v| task_key(&v.task.name));
        for (i, task) in t.commands.tasks.iter().enumerate() {
            let name = task_key(&task.name);
            let last = latest.get(&name);
            let running = active_id.as_ref() == Some(&name);
            let selected = t.tasks_visible && i == t.selected;
            let (glyph, color) = task_icon(&task.name, &task.command, added);
            let status = if running {
                Some(("clock", 0xff9500))
            } else {
                last.map(|r| {
                    if r.stopped {
                        ("stop.circle", chrome::muted())
                    } else if r.status == Some(0) {
                        ("checkmark.circle", added)
                    } else {
                        ("exclamationmark.circle", removed)
                    }
                })
            };
            let caption = if running {
                tr("运行中").to_string()
            } else if let Some(r) = last {
                let time = ghostty_host::titles::run_date(r.date, false);
                format!("{:.1} s  ·  {time}", r.seconds)
            } else {
                task.command.clone()
            };
            list = list.child(
                div()
                    .control_row("task", i)
                    .aria_selected(selected)
                    .role(gpui::Role::Button)
                    .aria_label(task.name.clone())
                    .aria_description(task.command.clone())
                    .relative()
                    .tooltip(finder::path_help(task.command.clone()))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .p(px(10.))
                    .mb(px(4.))
                    .rounded(px(7.))
                    .when(selected, |d| {
                        d.bg(accent.opacity(0.14))
                            .text_color(accent)
                            .child(selection_bar(accent))
                    })
                    .child(
                        div()
                            .w(px(18.))
                            .flex_none()
                            .child(chrome::icon(glyph, color, 14)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .font_family(ghostty_host::system_monospace())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(12.))
                                    .line_height(px(15.))
                                    .line_clamp(2)
                                    .child(task.name.clone()),
                            )
                            .child(
                                fonts::caption(div(), cx)
                                    .line_height(px((row_line - 2.).max(10.)))
                                    .text_color(theme::foreground(DIM))
                                    .truncate()
                                    .child(caption),
                            ),
                    )
                    .when_some(status, |d, (glyph, color)| {
                        d.child(chrome::icon(glyph, color, 13))
                    })
                    .on_click(cx.listener(move |s, _, w, cx| s.task_action(Select(i), w, cx))),
            );
        }
        let mut console = Self::panel().flex_1().gap(px(8.)).p(px(12.));
        let selected = t.commands.tasks.get(t.selected);
        if let Some(task) = selected {
            console = console
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_none()
                        .gap(px(8.))
                        .id("task-command")
                        .tooltip(finder::path_help(task.command.clone()))
                        .child(chrome::icon("chevron.right", added, 13))
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_ellipsis_middle()
                                .child(task.command.clone()),
                        )
                        .child(
                            div()
                                .text_color(theme::foreground(DIM))
                                .truncate()
                                .child(task.name.clone()),
                        ),
                )
                .child(div().h(px(1.)).flex_none().bg(theme::rule()));
        }
        let mut controls = div()
            .id("task-controls")
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(30.))
            .overflow_x_scroll();
        let disabled = |label| div().flex_none().px(px(8.)).opacity(0.45).child(tr(label));
        if let Some(task) = selected {
            controls = if t.running() || t.loading {
                controls.child(
                    disabled("运行")
                        .id("run-task")
                        .tooltip(finder::path_help(task.command.clone())),
                )
            } else {
                controls.child(
                    button("run-task", "运行", Run)
                        .tooltip(finder::path_help(task.command.clone())),
                )
            };
        }
        if let Some(active) = t.selected_active() {
            controls = if active.stopping {
                controls.child(disabled("正在停止…"))
            } else {
                controls.child(button("stop-task", "停止", Stop))
            };
            controls = controls.child(task_progress(cx.reduce_motion()));
        } else if t.loading {
            controls = controls.child(tr("正在读取…"));
        }
        if let Some(r) = t
            .result()
            .filter(|r| t.archive.is_some() || r.status.is_some())
        {
            let muted = |label: String| {
                div()
                    .flex_none()
                    .text_color(theme::foreground(DIM))
                    .child(label)
            };
            controls = controls
                .child(muted(r.task.name.clone()))
                .child(result_label(r))
                .child(muted(elapsed(r.seconds)));
        }
        if t.failure().is_some() {
            controls = controls.child(div().flex_1().min_w_0());
            if let Some(added) = t.context_status {
                controls = controls.child(
                    div()
                        .flex_none()
                        .text_color(theme::foreground(DIM))
                        .child(tr(if added {
                            "已加入上下文"
                        } else {
                            "上下文篮子不可用或已满"
                        })),
                );
            }
            controls = controls
                .child(button(
                    "task-context",
                    "将报错加入 Codex 上下文",
                    Failure(false),
                ))
                .child(button("task-draft", "将报错填入 Codex", Failure(true)));
        }
        console = console.child(controls);
        // AppKit draws this read-only scroll view transparently through
        // GPUI's native view opening. Use the panel color behind it.
        if t.tasks_visible {
            t.view.view.set_background(theme::surface(PANEL), cx);
        }
        let text_width = f32::from(w.viewport_size().width) - 218. - 7. * 3. - 12. * 2.;
        if t.tasks_visible
            && let Some(error) = t
                .error
                .as_ref()
                .filter(|_| t.archive.is_none())
                .or_else(|| t.result().and_then(|r| r.error.as_ref()))
        {
            console = console.child(selectable::text(
                t.error_text.mount(&self.engine, w, cx),
                error,
                text_width,
                rgb(removed),
                theme::surface(PANEL),
                128.,
            ));
        }
        let mut runs = div()
            .id("recent-runs")
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(28.))
            .overflow_x_scroll()
            .flex_1()
            .min_w_0();
        let mut count = 0;
        let selected_key = selected.map(|task| task_key(&task.name));
        for (i, r) in t.history.iter().enumerate().filter(|(_, r)| {
            selected_key
                .as_ref()
                .is_some_and(|v| *v == task_key(&r.task.name))
        }) {
            let date = ghostty_host::titles::run_date(r.date, true);
            count += 1;
            let label = format!("{date} · {}", result_label(r));
            runs = runs.child(
                div()
                    .control_row("run", i)
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .aria_selected(t.archive == Some(i))
                    .flex_none()
                    .px(px(6.))
                    .py(px(4.))
                    .bg(theme::foreground(INK).opacity(if t.archive == Some(i) {
                        0.16
                    } else {
                        0.05
                    }))
                    .child(label)
                    .when(!t.running() && !t.loading, |d| {
                        d.cursor_pointer().on_click(
                            cx.listener(move |s, _, w, cx| s.task_action(Archive(i), w, cx)),
                        )
                    }),
            );
        }
        if count > 0 {
            console = console.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(t.running() || t.loading, |d| d.opacity(0.45))
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme::foreground(DIM))
                            .child(tr("最近运行记录")),
                    )
                    .child(runs),
            );
        }
        if t.tasks_visible && selected.is_none() && !t.loading && t.shown.text.is_empty() {
            console = console
                .child(div().text_color(theme::foreground(DIM)).child(tr(
                    "请在 basic-workspace.json 中添加 tasks 数组，并填写 name 和 command。",
                )))
                .child(selectable::text(
                    t.sample_text.mount(&self.engine, w, cx),
                    TASK_EXAMPLE,
                    text_width,
                    theme::foreground(INK),
                    theme::surface(PANEL),
                    100.,
                ));
        }
        console = console.child(div().flex_1().min_h_0().child(t.view.view.clone()));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(7.))
                    .p(px(7.))
                    .child(
                        Self::panel()
                            .w(px(218.))
                            .min_w(px(184.))
                            .child(list)
                            .child(div().h(px(1.)).bg(theme::rule()))
                            .child(
                                div()
                                    .control_id("config")
                                    .role(Role::Button)
                                    .aria_label(tr("生成工作区配置…"))
                                    .flex()
                                    .gap(px(8.))
                                    .items_center()
                                    .px(px(14.))
                                    .pt(px(8.))
                                    .pb(px(10.))
                                    .line_height(px((row_line - 2.).max(10.)))
                                    .map(|d| fonts::caption(d, cx))
                                    .child(
                                        chrome::icon(
                                            "slider.horizontal.3",
                                            u32::from(theme::foreground(INK)) >> 8,
                                            11,
                                        )
                                        .size(px(14.)),
                                    )
                                    .child(tr("生成工作区配置…"))
                                    .when(!configure, |d| d.opacity(0.4))
                                    .when(configure, |d| {
                                        d.cursor_pointer().on_click(cx.listener(|s, _, w, cx| {
                                            s.task_action(Configure, w, cx)
                                        }))
                                    }),
                            )
                            .map(chrome::pane_corners),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(7.))
                            .when_some(config_error, |d, error| {
                                d.child(
                                    fonts::caption(Self::panel(), cx)
                                        .flex_none()
                                        .text_color(rgb(removed))
                                        .p(px(8.))
                                        .child(error.clone()),
                                )
                            })
                            .child(chrome::pane_corners(if t.tasks_visible {
                                console
                            } else {
                                self.service_console(cx)
                            }))
                            .child(chrome::pane_corners(self.artifact_panel(cx))),
                    ),
            )
            .child(
                fonts::caption(div(), cx)
                    .flex()
                    .items_center()
                    .flex_none()
                    .bg(theme::surface(0x242831))
                    .h(px(28.))
                    .pr(px(15.))
                    .text_color(theme::foreground(DIM))
                    .child(self.service_summary())
                    .child(div().flex_1().truncate().child(self.notice.clone()))
                    .child(div().truncate().child(projects::name(&self.session.root))),
            )
    }

    fn artifact_panel(&self, cx: &Context<Self>) -> Div {
        use self::Action::*;
        let t = &self.tools;
        let n = t.artifacts.items.len();
        let muted = chrome::muted();
        let ink = u32::from(theme::foreground(INK)) >> 8;
        let enabled = !t.running() && !t.loading && !t.scanning;
        let mut panel = Self::panel()
            .line_height(px(fonts::interface_height(cx)))
            .flex_none()
            .gap(px(8.))
            .p(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .control_id("toggle-artifacts")
                            .min_h(px(17.))
                            .role(Role::Button)
                            .aria_label(tr("构建产物"))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(chrome::icon(
                                if t.expanded {
                                    "chevron.down"
                                } else {
                                    "chevron.right"
                                },
                                ink,
                                11,
                            ))
                            .child(chrome::icon("shippingbox", 0xff9f0a, 13).size(px(16.)))
                            .child(if t.scanned {
                                tr("构建产物（{}）").replace("{}", &n.to_string())
                            } else {
                                tr("构建产物").to_owned()
                            })
                            .on_click(cx.listener(|s, _, w, cx| s.task_action(Toggle, w, cx))),
                    )
                    .when(t.artifacts.limited, |d| {
                        d.child(
                            div()
                                .text_color(theme::foreground(DIM))
                                .child(tr("已达到扫描上限")),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .control_id("artifact-refresh")
                            .role(Role::Button)
                            .aria_label(tr("刷新"))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(chrome::icon("arrow.clockwise", ink, 12).size(px(14.)))
                            .child(tr("刷新"))
                            .when(!enabled, |d| d.opacity(0.4))
                            .when(enabled, |d| {
                                d.cursor_pointer().on_click(
                                    cx.listener(|s, _, w, cx| s.task_action(Refresh, w, cx)),
                                )
                            }),
                    ),
            );
        if !t.expanded {
            return panel;
        }
        panel = panel.child(div().h(px(1.)).bg(theme::rule()));
        if t.running() {
            panel = panel.child(
                div()
                    .text_color(theme::foreground(DIM))
                    .child(tr("任务结束后自动刷新产物。")),
            );
        }
        if !t.scanned {
            return panel.when(!t.running() && (t.scanning || t.loading), |d| {
                d.child(task_progress(cx.reduce_motion()))
            });
        }
        if n == 0 {
            return panel.child(
                div()
                    .text_color(theme::foreground(DIM))
                    .child(tr("未找到构建产物。")),
            );
        }
        let mut list = div()
            .id("artifacts")
            .overflow_y_scroll()
            .h(px(48. * n.min(3) as f32));
        for (i, item) in t.artifacts.items.iter().enumerate() {
            let path = &item.path;
            let generation = t.generation;
            let drag = ArtifactDrag {
                root: self.session.root.clone(),
                relative: path.clone(),
                directory: item.directory,
            };
            let mut row = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(47.))
                .mb(px(1.))
                .px(px(6.))
                .rounded(px(5.))
                .bg(theme::foreground(INK).opacity(0.035))
                .child(
                    div()
                        .control_row("artifact-drag", i)
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(22.))
                        .h(px(24.))
                        .cursor(CursorStyle::OpenHand)
                        .child(chrome::icon("line.3.horizontal", muted, 12))
                        .tooltip(finder::help("拖拽复制"))
                        .on_drag(drag, |file, _, _, cx| cx.new(|_| file.clone()))
                        .external_drag_payload(|file: &ArtifactDrag, _, _| file.payload()),
                )
                .child(if item.directory {
                    chrome::icon("folder", 0x0a84ff, 13)
                } else {
                    chrome::icon("shippingbox", 0xff9f0a, 12)
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .id(("artifact-name", i))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .tooltip(finder::path_help(path.display().to_string()))
                        .child(
                            div().truncate().text_ellipsis_middle().child(
                                path.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                            ),
                        )
                        .child(
                            fonts::caption(div(), cx)
                                .line_height(px((fonts::interface_height(cx) - 2.).max(10.)))
                                .truncate()
                                .text_ellipsis_middle()
                                .text_color(theme::foreground(DIM))
                                .child(path.parent().unwrap_or(path).display().to_string()),
                        ),
                );
            if let Some(date) = item
                .modified
                .and_then(|v| v.duration_since(std::time::UNIX_EPOCH).ok())
            {
                row = row.child(
                    fonts::caption(div(), cx)
                        .text_color(theme::foreground(DIM))
                        .child(ghostty_host::titles::run_date(
                            date.as_millis() as u64,
                            false,
                        )),
                );
            }
            for (id, label, reveal) in [
                ("copy-artifact", "复制", false),
                ("show-artifact", "在访达中显示", true),
            ] {
                row = row.child(
                    div()
                        .id((id, i))
                        .role(gpui::Role::Button)
                        .aria_label(tr(label))
                        .cursor_pointer()
                        .hover(|d| d.text_color(theme::foreground(MINT)))
                        .child(chrome::icon(
                            if reveal { "folder" } else { "doc.on.doc" },
                            ink,
                            13,
                        ))
                        .tooltip(finder::help(label))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.task_action(Artifact(i, generation, reveal), w, cx)
                        })),
                );
            }
            list = list.child(row);
        }
        panel.child(list)
    }
}

impl Workbench {
    #[cfg(debug_assertions)]
    pub(super) fn check_artifact_copy(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(index) = self
            .tools
            .artifacts
            .items
            .iter()
            .position(|item| item.directory && item.path == std::path::Path::new("dist"))
        else {
            return false;
        };
        let generation = self.tools.generation;
        self.task_action(Action::Artifact(index, generation, false), w, cx);
        let (before, paths) = self.engine.clipboard_files();
        self.task_action(
            Action::Artifact(index, generation.wrapping_sub(1), false),
            w,
            cx,
        );
        let valid =
            paths == [self.session.root.join("dist")] && self.engine.clipboard_version() == before;
        eprintln!("Artifact copied={valid} stale_refused={valid}");
        valid
    }
}

#[cfg(test)]
mod artifact_tests {
    use super::{ArtifactDrag, ExternalDragPayload};
    use std::{fs, os::unix::fs::symlink};
    #[test]
    fn outgoing_artifact_revalidates_path_and_kind() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let dir = base.join("产物");
        let file = dir.join("app.jar");
        fs::create_dir(&dir).unwrap();
        fs::write(&file, "data").unwrap();
        let folder = ArtifactDrag {
            root: base.clone(),
            relative: "产物".into(),
            directory: true,
        };
        let jar = ArtifactDrag {
            root: base,
            relative: "产物/app.jar".into(),
            directory: false,
        };
        assert!(jar.path_in(&dir).is_none());
        for (drag, path) in [(&folder, dir.clone()), (&jar, file.clone())] {
            let ExternalDragPayload::Files(p) = drag.payload().unwrap();
            assert_eq!(p.entries(), &[(path, drag.directory)]);
        }
        fs::remove_file(&file).unwrap();
        assert!(jar.payload().is_none());
        fs::create_dir(&file).unwrap();
        assert!(jar.payload().is_none());
        fs::rename(&dir, root.path().join("old")).unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("app.jar"), "outside").unwrap();
        symlink(outside.path(), &dir).unwrap();
        assert!(folder.payload().is_none());
        assert!(jar.payload().is_none());
    }
}

const TASK_EXAMPLE: &str = r#"{"tasks":[{"name":"Maven package","command":"mvn package"}]}"#;
fn selection_bar(accent: Rgba) -> Div {
    div()
        .absolute()
        .left_0()
        .top(px(3.))
        .bottom(px(3.))
        .w(px(2.))
        .bg(accent)
}
fn count_badge(n: usize, cx: &App) -> Div {
    fonts::caption(div(), cx)
        .line_height(px((fonts::interface_height(cx) - 2.).max(10.)))
        .text_color(theme::foreground(DIM))
        .px(px(6.))
        .py(px(2.))
        .bg(theme::foreground(INK).opacity(0.08))
        .rounded(px(5.))
        .child(n.to_string())
}
fn task_icon(name: &str, command: &str, added: u32) -> (&'static str, u32) {
    let lower = name.to_lowercase();
    if lower.contains("test") {
        ("testtube.2", added)
    } else if lower.contains("frontend") || command.contains("npm ") {
        ("terminal", 0xc6a3f8)
    } else {
        ("shippingbox", 0xff9500)
    }
}
#[::core::prelude::v1::test]
fn task_icons_match_workspace_rules() {
    assert_eq!(
        task_icon("Frontend Test", "npm test", 0x123456),
        ("testtube.2", 0x123456)
    );
    assert_eq!(
        task_icon("构建", "npm run build", 0),
        ("terminal", 0xc6a3f8)
    );
    assert_eq!(task_icon("FRONTEND", "vite", 0).0, "terminal");
    assert_eq!(task_icon("打包", "cargo build", 0).0, "shippingbox");
}

fn result_label(r: &Record) -> String {
    if r.stopped {
        tr("已停止").into()
    } else if let Some(status) = r.status {
        format!("{} {status}", tr("退出码"))
    } else {
        tr("运行失败").into()
    }
}
fn elapsed(seconds: f64) -> String {
    let tenths = (seconds * 10.).round() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}
pub(super) fn task_progress(reduced: bool) -> impl IntoElement {
    use gpui::{Animation, AnimationExt};
    let ring = div().relative().size(px(16.)).flex_none();
    let draw = |mut d: Div, fraction: f32| {
        for i in 0..8 {
            let angle = std::f32::consts::TAU * i as f32 / 8.;
            let opacity = 1. - ((8 + (fraction * 8.) as usize - i) % 8) as f32 * 0.105;
            d = d.child(
                div()
                    .absolute()
                    .left(px(6.75 + angle.sin() * 6.))
                    .top(px(6.75 - angle.cos() * 6.))
                    .size(px(2.5))
                    .rounded_full()
                    .bg(theme::foreground(INK).opacity(opacity)),
            );
        }
        d
    };
    if reduced {
        draw(ring, 0.).into_any_element()
    } else {
        ring.with_animation(
            "task-progress",
            Animation::new(std::time::Duration::from_millis(800)).repeat(),
            draw,
        )
        .into_any_element()
    }
}
#[::core::prelude::v1::test]
fn task_duration_rounds_across_minutes() {
    assert_eq!(elapsed(59.97), "1:00.0");
    assert_eq!(elapsed(3600.31), "60:00.3");
}
