//! Exercise window event routing and PTY ownership on the service page.
use super::*;
use crate::tools::{Action, Control};
use std::fs;

const SETUP: &str = r#"{"frontend":"exec /bin/zsh -f ./service.zsh frontend","backend":"exec /bin/zsh -f ./service.zsh backend"}"#;
const RUN: &str = r#"set -eu
print -r -- $$ >> ".$1-pids"
if [[ "$1" == frontend ]]; then
    print -r -- 'FRONT 正在运行'
else
    print -r -- 'BACK 正在运行'
fi
exec /bin/cat
"#;
fn prepare_artifact(root: &std::path::Path) {
    fs::create_dir_all(root.join("target")).unwrap();
    fs::write(root.join("pom.xml"), "<project/>").unwrap();
    fs::write(root.join("target/交付 01.jar"), b"PK\x03\x04").unwrap();
}

impl Workbench {
    pub(crate) fn probe_owns_find(&self, pane: &Pane, needle: &std::ffi::CStr, cx: &App) -> bool {
        let focus = pane.view.focus_handle(cx);
        let field = if self.search_origin.as_ref() == Some(&focus) {
            &self.search
        } else if let Some(other) = self.split_finds.iter().find(|f| f.origin == focus) {
            &other.field
        } else {
            return false;
        };
        field.fixture_needle(needle) && field.search_counts()[1] > 0
    }

    pub(crate) fn group_probe(
        &mut self,
        n: u32,
        project: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let root = self.session.root.clone();
        let file = |name: &str| root.join(name);
        let pids = |name: &str| {
            fs::read_to_string(file(name))
                .unwrap()
                .lines()
                .map(|s| s.parse::<u64>().unwrap())
                .collect::<Vec<_>>()
        };
        let services = |t: &tools::Tools| {
            [0, 1].map(|i| t.tree.get(i).map(Pane::fixture_pid).unwrap_or_default())
        };
        let primary = self.shells[0].fixture_pid();
        let peers = || {
            projects::all_windows(cx)
                .into_iter()
                .filter(|h| h.window_id() != w.window_handle().window_id())
                .collect::<Vec<_>>()
        };
        match n {
            1 => {
                let pane = &self.shells[0];
                if primary == 0 || (self.search_terminal.is_none() && !pane.ready()) {
                    return false;
                }
                if !file(".primary-query").exists() {
                    if pane.probe(c"主页查询", c"", true) {
                        fs::write(file(".primary-query"), "").unwrap();
                    }
                    return false;
                }
                if self.search_terminal.is_none() {
                    if !pane.probe(c"主页查询", c"", false) {
                        return false;
                    }
                    self.open_search_with(true, "主页查询", w, cx);
                    return false;
                }
                if !self.probe_owns_find(pane, c"主页查询", cx) {
                    return false;
                }
                pane.view.focus_handle(cx).focus(w, cx);
                prepare_artifact(&root);
                fs::create_dir_all(file(".git")).unwrap();
                fs::write(file("service.zsh"), RUN).unwrap();
                fs::write(file("诊断.ts"), "first\nconst log=2;\n").unwrap();
                fs::write(
                    file("task.zsh"),
                    r#"set -eu
echo $$ >> .runs
echo '诊断.ts:2:3'
echo 正在拆窗
for i in {1..500}; do
  if [[ -e .continue ]]; then echo 任务完成; exit 0; fi
  /bin/sleep 0.05
done
exit 7
"#,
                )
                .unwrap();
                let mut setup = SETUP.to_owned();
                setup.pop();
                setup.push_str(
                    r#","tasks":[{"name":"任务","command":"exec /bin/zsh -f ./task.zsh"}]}"#,
                );
                fs::write(file("basic-workspace.json"), setup).unwrap();
                fs::write(file(".primary-pids"), primary.to_string()).unwrap();
                self.workspace_key(true, w, cx);
            }
            2..=7 => return self.service_probe(n, w, cx),
            8 => {
                assert_eq!(self.tools.commands.tasks.len(), 1);
                self.task_action(Action::Select(0), w, cx);
                self.task_action(Action::Run, w, cx);
            }
            9 => {
                if !self.tools.running() || !self.tools.shown.text.contains("正在拆窗") {
                    return false;
                }
                if self.search_terminal.is_none() {
                    self.task_action(Action::Service(0, Control::Both), w, cx);
                    self.open_search_with(true, "正在运行", w, cx);
                    return false;
                }
                if !self.probe_owns_find(self.deck().unwrap(), c"正在运行", cx) {
                    return false;
                }
                fs::write(
                    file(".focused-pids"),
                    self.deck().unwrap().fixture_pid().to_string(),
                )
                .unwrap();
                self.open_page(false, w, cx);
            }
            10 => {
                let p = &self.pages.extra[0];
                if !file(".extra-pids").exists() {
                    if !p.ready() || p.fixture_pid() == 0 || !p.probe(c"附页查询", c"", true) {
                        return false;
                    }
                    fs::write(file(".extra-pids"), p.fixture_pid().to_string()).unwrap();
                    return false;
                }
                if self.search_terminal.is_none() {
                    if !p.probe(c"附页查询", c"", false) {
                        return false;
                    }
                    self.open_search_with(true, "附页查询", w, cx);
                    return false;
                }
                if !self.probe_owns_find(p, c"附页查询", cx) {
                    return false;
                }
                self.select_page(usize::from(!project), w, cx);
            }
            11 | 12 => {
                // Exercise a reversible move before the permanent tear-off.
                // The source owns the editor even for a fullscreen tools tab.
                if n == 11 && !file(".returned").exists() {
                    let handles = peers();
                    if self.modal.is_some() {
                        return false;
                    }
                    if !file(".entering").exists() {
                        if self.deck().is_none_or(|d| d.focus_id(w, cx).is_none()) {
                            return false;
                        }
                        assert!(handles.is_empty());
                        let order = format!("{:?}", self.pages.visible_slots());
                        self.toggle_page_fullscreen("toggle_fullscreen:visible-menu", w, cx);
                        assert!(self.modal == Some(Modal::Moving));
                        fs::write(file(".entering"), order).unwrap();
                        return false;
                    }
                    if !file(".leaving").exists() {
                        if handles.len() != 1 {
                            return false;
                        }
                        let full = ghostty_host::fullscreen::blocks_tabs(w);
                        let ready = handles[0]
                            .update(cx, |s, d, c| {
                                if s.modal.is_some()
                                    || s.pages.reunion.is_none()
                                    || full != project
                                    || ghostty_host::fullscreen::blocks_tabs(d) == project
                                {
                                    return false;
                                }
                                assert_eq!(pids(".active-pids"), services(&s.tools));
                                assert_eq!(s.tools.running_services(), 2);
                                assert!(s.tools.running());
                                assert_eq!(
                                    s.pages.visible_slots(),
                                    if project { vec![1, 2] } else { vec![1] }
                                );
                                if !project {
                                    s.toggle_page_fullscreen(
                                        "toggle_fullscreen:visible-menu",
                                        d,
                                        c,
                                    );
                                }
                                true
                            })
                            .unwrap();
                        if !ready {
                            return false;
                        }
                        if project {
                            self.toggle_page_fullscreen("toggle_fullscreen:visible-menu", w, cx);
                        }
                        fs::write(file(".leaving"), "").unwrap();
                        return false;
                    }
                    if !handles.is_empty() || ghostty_host::fullscreen::blocks_tabs(w) {
                        return false;
                    }
                    assert_eq!(
                        format!("{:?}", self.pages.visible_slots()),
                        fs::read_to_string(file(".entering")).unwrap()
                    );
                    assert_eq!(self.active_page_slot(), usize::from(!project));
                    assert_eq!(pids(".runs").len(), 1);
                    assert_eq!(services(&self.tools).as_slice(), pids(".active-pids"));
                    if !self.probe_owns_find(&self.shells[0], c"主页查询", cx)
                        || !self.probe_owns_find(&self.pages.extra[0], c"附页查询", cx)
                        || !self
                            .tools
                            .service_panes()
                            .any(|pane| self.probe_owns_find(pane, c"正在运行", cx))
                    {
                        return false;
                    }
                    fs::write(file(".returned"), "").unwrap();
                    eprintln!("Fullscreen rejoined project={project} services=2 queries=3 task=1");
                }
                if !peers().is_empty()
                    || !self
                        .deck()
                        .is_some_and(|d| d.ready() && d.focus_id(w, cx).is_some())
                {
                    return false;
                }
                assert_eq!(pids(".primary-pids"), [primary]);
                assert_eq!(pids(".active-pids"), services(&self.tools));
                assert_eq!(pids(".extra-pids"), [self.pages.extra[0].fixture_pid()]);
                assert!(self.tools.running() && self.tools.running_services() == 2);
                let service = self
                    .tools
                    .service_panes()
                    .find(|p| [p.fixture_pid()] == pids(".focused-pids")[..])
                    .unwrap();
                eprintln!(
                    "Page queries before{n}={} extra={} primary={}",
                    self.probe_owns_find(service, c"正在运行", cx),
                    self.probe_owns_find(&self.pages.extra[0], c"附页查询", cx),
                    self.probe_owns_find(&self.shells[0], c"主页查询", cx)
                );
                if n == 11 {
                    fs::write(file(".reject-destination"), "").unwrap();
                } else {
                    assert_eq!(self.notice, tr("无法移动终端标签页"));
                    fs::remove_file(file(".reject-destination")).unwrap();
                    eprintln!("Page group refused=true retained=true");
                }
                assert!(self.host_binding("move_tab_to_new_window", w, cx));
                assert!(self.modal == Some(Modal::Moving));
            }
            13..=16 => {
                let handles = peers();
                if handles.len() != 1 {
                    return false;
                }
                assert_eq!(
                    self.pages.visible_slots(),
                    if project { vec![0] } else { vec![0, 2] }
                );
                assert_eq!(pids(".primary-pids"), [primary]);
                assert!(!self.tools.running() && self.tools.running_services() == 0);
                if !project {
                    assert_eq!(pids(".extra-pids"), [self.pages.extra[0].fixture_pid()]);
                }
                let primary_here = self.probe_owns_find(&self.shells[0], c"主页查询", cx);
                let extra_here = self
                    .pages
                    .extra
                    .first()
                    .is_some_and(|p| self.probe_owns_find(p, c"附页查询", cx));
                let peer = handles[0];
                return peer
                    .update(cx, |s, w, cx| {
                        request_fixture_frame(w, cx);
                        if s.modal.is_some() {
                            return false;
                        }
                        assert_eq!(
                            s.pages.visible_slots(),
                            if project { vec![1, 2] } else { vec![1] }
                        );
                        assert!(s.pages.owner.is_some() && s.shells[0].needs_launch());
                        if project {
                            assert_eq!(pids(".extra-pids"), [s.pages.extra[0].fixture_pid()]);
                        }
                        assert_eq!(pids(".active-pids"), services(&s.tools));
                        assert_eq!(pids(".runs").len(), 1);
                        assert_eq!(s.tools.running_services(), 2);
                        if n == 13 {
                            if !s.tools.visible {
                                s.select_page(1, w, cx);
                                return false;
                            }
                            let Some(d) = s.deck() else {
                                return false;
                            };
                            if !d.leaves().all(Pane::fixture_attached)
                                || d.focus_id(w, cx).is_none()
                            {
                                return false;
                            }
                            assert!((d.tree.layout().dividers[0].ratio - 0.60).abs() < 0.01);
                            assert!(s.tools.running() && s.tools.shown.text.contains("正在拆窗"));
                            let Some(p) = d
                                .focused_pane(w, cx)
                                .filter(|p| p.fixture_local_responder())
                            else {
                                return false;
                            };
                            assert_eq!(pids(".focused-pids"), [p.fixture_pid()]);
                            let extra_there = s
                                .pages
                                .extra
                                .first()
                                .is_some_and(|q| s.probe_owns_find(q, c"附页查询", cx));
                            eprintln!(
                                "Page queries service={} shell={} isolated={} primary={primary_here}",
                                s.probe_owns_find(p, c"正在运行", cx)
                                    && s.search_origin == Some(p.view.focus_handle(cx)),
                                if project { extra_there } else { extra_here },
                                if project { !extra_here } else { !extra_there }
                            );
                            assert!(p.probe(c"拆窗后😀", c"IGNORE", true));
                        } else if n == 14 {
                            let Some(p) = s.deck().and_then(|d| d.focused_pane(w, cx)) else {
                                return false;
                            };
                            if !p.probe(c"拆窗后😀", c"IGNORE", false) {
                                return false;
                            }
                            assert_eq!(pids(".focused-pids"), [p.fixture_pid()]);
                            assert!(
                                s.tools
                                    .service_panes()
                                    .filter(|other| other.fixture_pid() != p.fixture_pid())
                                    .all(|other| other.probe(c"正在运行", c"拆窗后😀", false))
                            );
                            s.task_action(Action::ShowTasks, w, cx);
                        } else if n == 15 {
                            if !s.tools.view.text().is_some_and(|v| v.contains("正在拆窗")) {
                                return false;
                            }
                            fs::write(file(".continue"), "").unwrap();
                        } else {
                            if s.tools.running()
                                || s.tools.loading
                                || !s.tools.shown.text.contains("任务完成")
                            {
                                return false;
                            }
                            assert_eq!(s.tools.completed.as_ref().unwrap().status, Some(0));
                            assert_eq!(s.tools.shown.links.len(), 1);
                            s.task_action(Action::Location(0), w, cx);
                        }
                        true
                    })
                    .unwrap_or(false);
            }
            17 => {
                if self.active_page_slot() != 0
                    || self
                        .browser
                        .document
                        .as_ref()
                        .is_none_or(|d| d.path != std::path::Path::new("诊断.ts"))
                {
                    return false;
                }
                let handles = peers();
                assert_eq!(handles.len(), 1);
                let rejected = cx.global::<group::RejectedWindow>().0;
                assert!(rejected.read(cx).is_err());
                handles[0]
                    .update(cx, |s, w, cx| {
                        s.pages.owner = Some(rejected);
                        assert!(!s.current_codex() && s.terminal_snapshot().0.is_empty());
                        s.select_workspace_pane(true, w, cx);
                    })
                    .unwrap();
            }
            18 => {
                if !self.git.visible || self.git.loading {
                    return false;
                }
                let owner = w.window_handle().window_id();
                peers()[0]
                    .update(cx, |s, w, cx| {
                        assert_eq!(s.pages.owner.unwrap().window_id(), owner);
                        s.open_finder("诊断".into(), w, cx);
                    })
                    .unwrap();
            }
            19 => {
                if self.modal != Some(Modal::Finder) {
                    return false;
                }
                peers()[0]
                    .update(cx, |s, w, cx| s.select_workspace_pane(false, w, cx))
                    .unwrap();
            }
            20 => {
                assert!(self.modal == Some(Modal::Finder) && self.git.visible);
                self.act(Op::Escape, w, cx);
            }
            21 => {
                if self.modal.is_some() {
                    return false;
                }
                peers()[0]
                    .update(cx, |s, w, cx| s.select_workspace_pane(false, w, cx))
                    .unwrap();
            }
            22 => {
                if self.git.visible {
                    return false;
                }
                let h = peers()[0];
                h.update(cx, |s, w, cx| {
                    assert_eq!(pids(".active-pids"), services(&s.tools));
                    assert!(s.tools.visible && s.modal.is_none());
                    s.close_authorized(w, cx);
                })
                .unwrap();
                eprintln!("Page group rebound=true git=true search=true modal_guard=true");
            }
            23 => {
                if !peers().is_empty() {
                    return false;
                }
                eprintln!(
                    "Page group primary={project} service=true extra=true moved=true ratio=true task=true input=true source=true"
                );
                self.close_authorized(w, cx);
            }
            _ => return false,
        }
        true
    }
    pub(crate) fn service_probe_timeout(&self, step: u32, w: &Window, cx: &App) {
        let t = &self.tools;
        eprintln!(
            "Service tree timeout step={step} visible={} tasks={} requested={:?} filtered={:?} services={} error={:?} modal={} search={:?} key={}",
            t.visible,
            t.tasks_visible,
            t.role,
            t.displayed_role(),
            t.running_services(),
            t.error,
            self.modal.is_some(),
            self.search_terminal,
            w.is_window_active()
        );
        if let Some(deck) = self.deck() {
            eprintln!(
                "Service tree layout={:?} focus={:?} active={} zoom={} bounds={:?}",
                deck.tree,
                deck.focus_id(w, cx),
                deck.active,
                deck.zoom,
                deck.frame.get()
            );
            for name in ["frontend", "backend", "active", "extra"] {
                let v = fs::read_to_string(self.session.root.join(format!(".{name}-pids")))
                    .unwrap_or_default();
                eprintln!("Service list {name} count={}", v.lines().count());
            }
            for (id, p) in &deck.panes {
                eprintln!(
                    "Service leaf={id} role={:?} attached={} ready={} exited={} rows={:?} responder={} exit={:?}",
                    t.tree.role_of(*id),
                    p.fixture_attached(),
                    p.ready(),
                    p.exited(),
                    p.metrics(),
                    p.fixture_key_target_ready(),
                    p.status().exit
                );
            }
        }
    }

    pub(crate) fn service_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) -> bool {
        use Control::*;
        let t = &self.tools;
        let deck = self.deck();
        let root = &self.session.root;
        let pids = |name: &str| -> Vec<u64> {
            fs::read_to_string(root.join(format!(".{name}-pids")))
                .unwrap_or_default()
                .lines()
                .filter_map(|s| s.parse().ok())
                .collect()
        };
        let original = self.shells[0].fixture_pid();
        let ratio = || {
            deck.and_then(|d| d.tree.layout().dividers.first().map(|d| d.ratio))
                .unwrap_or(0.)
        };
        let resized = || (ratio() - 0.60).abs() < 0.01;
        let all_visible =
            || deck.is_some_and(|d| d.panes.len() == 3 && d.leaves().all(Pane::fixture_attached));
        let live = || {
            t.running_services() == 2
                && t.tree
                    .get(0)
                    .is_some_and(|p| p.probe(c"FRONT 正在运行", c"BACK 正在运行", false))
                && t.tree
                    .get(1)
                    .is_some_and(|p| p.probe(c"BACK 正在运行", c"FRONT 正在运行", false))
        };
        let extra = || {
            deck.and_then(|d| {
                d.panes
                    .iter()
                    .find(|(id, _)| t.tree.role_of(**id).is_none())
                    .map(|(_, p)| p)
            })
        };
        let capture = |label: &std::ffi::CStr, w: &mut Window, cx: &mut App| {
            crate::prepare_snapshot(w, cx);
            self.engine.fixture_window(w, label);
        };
        let run = |i, action| Op::Task(Action::Service(i, action));
        // Keep the foreground regression strict. This separate layout run
        // can validate the per-window responder even while another app is key.
        let layout_only = std::env::var_os("WB_SERVICE_SPLITS").as_deref()
            == Some(std::ffi::OsStr::new("layout"));
        let target: fn(&Pane) -> bool = if layout_only {
            Pane::fixture_local_responder
        } else {
            Pane::fixture_key_target_ready
        };
        if n == 1 && layout_only {
            eprintln!("Service layout local_responder=true foreground_test=false");
        }
        let scenario = std::env::var("WB_SERVICE_SPLITS").unwrap_or_default();
        let history = matches!(scenario.as_str(), "history" | "undo" | "vacant");
        if scenario == "vacant" && n >= 16 {
            return self.vacant_tools_probe(n, w, cx);
        }
        if matches!(scenario.as_str(), "undo" | "vacant") && n >= 5 {
            return self.service_undo_probe(n, w, cx);
        }
        if history && n >= 5 {
            let retained = || {
                extra().is_some_and(|p| {
                    pids("extra") == [p.fixture_pid()]
                        && p.probe(c"独立分屏😀", c"FRONT", false)
                        && p.probe(c"独立分屏😀", c"BACK", false)
                })
            };
            let front_only = || {
                t.tree.get(1).is_none()
                    && !t.service_running(1)
                    && t.service_running(0)
                    && t.tree.get(0).is_some_and(|p| {
                        p.fixture_pid() > 0 && p.probe(c"FRONT 正在运行", c"BACK", false)
                    })
            };
            let finish_extra = || {
                let Some(pane) = extra() else { return false };
                let Some([_, sec, micros]) =
                    pane.observed_process(std::path::Path::new("/bin/cat"))
                else {
                    return false;
                };
                // Darwin keeps a terminal open for exits within 250 ms, even
                // with status 0. Exercise ordinary EOF, leaving that guard on.
                use std::time::{Duration, SystemTime, UNIX_EPOCH};
                let start = UNIX_EPOCH + Duration::from_secs(sec) + Duration::from_micros(micros);
                let age = SystemTime::now().duration_since(start).unwrap_or_default();
                if age < Duration::from_millis(350) {
                    return false;
                }
                eprintln!("Service EOF step={n} age_ms={}", age.as_millis());
                pane.fixture_binding(c"text:\\x04")
            };
            match n {
                5 => {
                    // Inherit the command so EOF closes the split without a prompt.
                    self.surface_config("command = /bin/cat\n", cx);
                    self.act(run(1, Choose), w, cx);
                }
                6 => {
                    if t.tree.focused(w, cx) != t.tree.id(1) {
                        return false;
                    }
                    self.split(Operation::Add(Side::Right), w, cx);
                }
                7 => {
                    let Some(p) = extra().filter(|p| p.ready() && p.fixture_pid() != 0) else {
                        return false;
                    };
                    fs::write(root.join(".extra-pids"), p.fixture_pid().to_string()).unwrap();
                    if !p.probe(c"独立分屏😀", c"BACK", true) {
                        return false;
                    }
                }
                8 => {
                    if !retained() || !self.undo_move(false, w, cx) {
                        return false;
                    }
                    self.act(run(0, Both), w, cx);
                    self.act(run(0, Start), w, cx);
                }
                9 => {
                    if !live() || extra().is_some() || t.service_panes().count() != 2 {
                        return false;
                    }
                    let ids = [0, 1].map(|i| t.tree.get(i).unwrap().fixture_pid());
                    if ids.contains(&0) {
                        return false;
                    }
                    fs::write(
                        root.join(".active-pids"),
                        format!("{}\n{}\n", ids[0], ids[1]),
                    )
                    .unwrap();
                    if !self.undo_move(true, w, cx) {
                        return false;
                    }
                }
                10 => {
                    if !live()
                        || !retained()
                        || !all_visible()
                        || pids("active") != [0, 1].map(|i| t.tree.get(i).unwrap().fixture_pid())
                    {
                        return false;
                    }
                    capture(c"service-history-added", w, cx);
                }
                11 => {
                    self.act(run(1, Choose), w, cx);
                    self.act(run(1, Stop), w, cx);
                }
                12 => {
                    if t.service_running(1)
                        || !t.tree.get(1).is_some_and(Pane::exited)
                        || t.tree.focused(w, cx) != t.tree.id(1)
                        || !self.close_service(true, w, cx)
                    {
                        return false;
                    }
                    self.act(run(0, Both), w, cx);
                }
                13 => {
                    if !front_only()
                        || !retained()
                        || t.tree.get(0).unwrap().fixture_pid() != pids("active")[0]
                        || !self.undo_move(false, w, cx)
                    {
                        return false;
                    }
                }
                14 => {
                    if !front_only() || extra().is_some() || t.service_panes().count() != 1 {
                        return false;
                    }
                    self.act(run(0, Restart), w, cx);
                }
                15 => {
                    if !front_only()
                        || pids("frontend").len() != 2
                        || t.tree.get(0).unwrap().fixture_pid() == pids("active")[0]
                        || !self.undo_move(true, w, cx)
                    {
                        return false;
                    }
                }
                16 => {
                    let front = pids("frontend");
                    if !front_only()
                        || front.len() != 2
                        || front[0] == front[1]
                        || pids("backend").len() != 1
                        || !retained()
                        || !t.service_panes().all(Pane::fixture_attached)
                        || t.tree.get(0).unwrap().fixture_pid() == pids("active")[0]
                    {
                        return false;
                    }
                    for pid in front
                        .into_iter()
                        .chain(pids("backend"))
                        .chain(pids("extra"))
                        .chain(pids("active"))
                    {
                        eprintln!("M0 pid={pid}");
                    }
                    capture(c"service-history-restored", w, cx);
                }
                17 => self.act(run(0, Stop), w, cx),
                18 => {
                    if t.running_services() != 0
                        || t.service_running(0)
                        || !t.tree.get(0).is_some_and(Pane::exited)
                        || t.tree.get(1).is_some()
                        || !retained()
                    {
                        return false;
                    }
                    eprintln!(
                        "Service history inserted=true removed=true restarted=true undo=true redo=true process=true"
                    );
                    extra().unwrap().view.focus_handle(cx).focus(w, cx);
                }
                19 => {
                    if !extra().is_some_and(Pane::ready) {
                        return false;
                    }
                    self.open_search_with(true, "独立分屏", w, cx);
                }
                20 => {
                    if self.search.search_counts()[1] != 2
                        || !self.search.fixture_attached()
                        || self.search_origin != extra().map(|p| p.view.focus_handle(cx))
                    {
                        return false;
                    }
                    extra().unwrap().view.focus_handle(cx).focus(w, cx);
                }
                21 => {
                    if !extra().is_some_and(Pane::ready) {
                        return false;
                    }
                    return self.close_service(true, w, cx);
                }
                22 => {
                    let Some(d) = deck else { return false };
                    let Some(closed) = d.moves.parked.values().next() else {
                        return false;
                    };
                    if extra().is_some()
                        || self.search_terminal.is_some()
                        || self.parked_counts(closed, false, cx) != Some([-1, 2])
                        || pids("extra") != [closed.fixture_pid()]
                    {
                        return false;
                    }
                    return self.undo_move(false, w, cx);
                }
                23 => {
                    if !retained()
                        || !extra().is_some_and(Pane::ready)
                        || self.search_origin != extra().map(|p| p.view.focus_handle(cx))
                        || !self.search.fixture_attached()
                        || self.search.search_counts() != [-1, 2]
                    {
                        return false;
                    }
                    self.act(Op::Match(false), w, cx);
                }
                24 => {
                    if !retained() || self.search.search_counts() != [0, 2] {
                        return false;
                    }
                    eprintln!("Service history search_hidden=true search_restored=true next=true");
                    extra().unwrap().view.focus_handle(cx).focus(w, cx);
                    w.dispatch_action(Box::new(menu::ZoomSplit), cx);
                }
                25 => {
                    if !deck.is_some_and(|d| d.zoom)
                        || !retained()
                        || !extra().is_some_and(Pane::fixture_local_responder)
                        || t.tree.get(0).unwrap().fixture_attached()
                        || ratio() != 0.5
                    {
                        return false;
                    }
                    w.dispatch_action(Box::new(menu::ResizeUp), cx);
                }
                26 => {
                    let unchanged = deck.is_some_and(|d| d.zoom)
                        && !t.tree.get(0).unwrap().fixture_attached()
                        && ratio() == 0.5
                        && retained();
                    eprintln!("Service resize missing_axis_preserved={unchanged}");
                    w.dispatch_action(Box::new(menu::ResizeLeft), cx);
                }
                27 => {
                    if !deck.is_some_and(|d| !d.zoom)
                        || !t.tree.get(0).unwrap().fixture_attached()
                        || !retained()
                        || !(0.1..0.5).contains(&ratio())
                    {
                        return false;
                    }
                    eprintln!("Service resize valid_axis_expanded=true");
                    w.dispatch_action(Box::new(menu::ZoomSplit), cx);
                }
                28 => {
                    if !deck.is_some_and(|d| d.zoom)
                        || !extra().is_some_and(Pane::fixture_local_responder)
                        || self.search_origin != extra().map(|p| p.view.focus_handle(cx))
                        || self.search.search_counts()[1] != 2
                    {
                        return false;
                    }
                    self.act(Op::Find, w, cx);
                }
                29 => {
                    if !self.search.view.focus_handle(cx).is_focused(w)
                        || !self.search.fixture_attached()
                    {
                        return false;
                    }
                    self.act(run(1, Start), w, cx);
                }
                30 => {
                    let back = pids("backend");
                    let Some(pane) = t.tree.get(1) else {
                        return false;
                    };
                    if back.len() != 2
                        || pane.fixture_pid() == 0
                        || !pane.probe(c"BACK 正在运行", c"FRONT", false)
                        || !retained()
                        || self.search.search_counts()[1] != 2
                    {
                        return false;
                    }
                    // A child can write to the PTY before AppKit lays out
                    // the new view. Check focus only after all three attach.
                    let expanded = deck.is_some_and(|d| !d.zoom);
                    if !expanded || !all_visible() {
                        return false;
                    }
                    let search = self.search_origin == extra().map(|p| p.view.focus_handle(cx))
                        && self.search.view.focus_handle(cx).is_focused(w)
                        && self.search.fixture_attached();
                    let new = back[0] != back[1] && pane.fixture_pid() != pids("active")[1];
                    for pid in [back[1], pane.fixture_pid()] {
                        eprintln!("M0 pid={pid}");
                    }
                    eprintln!("Service insert expanded={expanded} search={search} new={new}");
                    extra().unwrap().view.focus_handle(cx).focus(w, cx);
                }
                31 => {
                    if !all_visible() || !extra().is_some_and(Pane::fixture_local_responder) {
                        return false;
                    }
                    w.dispatch_action(Box::new(menu::ZoomSplit), cx);
                }
                32 => {
                    if !deck.is_some_and(|d| d.zoom)
                        || !retained()
                        || !self.search.fixture_attached()
                    {
                        return false;
                    }
                    self.act(Op::Close, w, cx);
                    assert!(matches!(self.modal, Some(Modal::CloseSplit(_))));
                    self.act(Op::Confirm, w, cx);
                }
                33 | 35 => {
                    if extra().is_some()
                        || !deck.is_some_and(|d| !d.zoom && d.panes.len() == 2)
                        || self.search_terminal.is_some()
                    {
                        return false;
                    }
                    return self.undo_move(false, w, cx);
                }
                34 | 36 => {
                    if !retained()
                        || !extra().is_some_and(Pane::fixture_local_responder)
                        || self.search_origin != extra().map(|p| p.view.focus_handle(cx))
                        || !self.search.fixture_attached()
                        || self.search.search_counts()[1] != 2
                    {
                        return false;
                    }
                    let zoomed = deck.is_some_and(|d| d.zoom)
                        && !t.tree.get(0).unwrap().fixture_attached()
                        && !t.tree.get(1).unwrap().fixture_attached();
                    eprintln!("Service restore step={n} zoom={zoomed} query=true process=true");
                    if !zoomed {
                        return false;
                    }
                    if n == 34 {
                        return self.undo_move(true, w, cx);
                    }
                    w.dispatch_action(Box::new(menu::ZoomSplit), cx);
                }
                37 => {
                    if !all_visible() {
                        return false;
                    }
                    let order = deck.unwrap().tree.layout().panes;
                    assert_eq!(order[0].0, t.tree.id(0).unwrap());
                    assert_eq!(order[1].0, t.tree.id(1).unwrap());
                    let front = t.tree.get(0).unwrap();
                    assert!(front.exited());
                    front.view.focus_handle(cx).focus(w, cx);
                }
                38 => {
                    if t.tree.focused(w, cx) != t.tree.id(0) {
                        return false;
                    }
                    self.act(Op::Close, w, cx);
                }
                39 => {
                    if t.tree.get(0).is_some() || !retained() || !t.service_running(1) {
                        return false;
                    }
                    let next = t.tree.focused(w, cx) == t.tree.id(1)
                        && t.tree.get(1).is_some_and(Pane::fixture_local_responder);
                    eprintln!("Service close first_to_next={next}");
                    self.act(Op::Find, w, cx);
                }
                40 => {
                    if !self.search.view.focus_handle(cx).is_focused(w) {
                        return false;
                    }
                    let routed =
                        self.search_origin == t.tree.get(1).map(|p| p.view.focus_handle(cx));
                    eprintln!("Service close find_next={routed}");
                    self.act(run(0, Choose), w, cx);
                }
                41 => {
                    if t.role != Some(0) || t.displayed_role().is_some() {
                        return false;
                    }
                    if !retained() {
                        // Opening Find on the adjacent terminal can resize
                        // both PTYs. Check the same PID and isolation before
                        // looking for the original two lines in scrollback.
                        if let Some(p) = extra()
                            && pids("extra") == [p.fixture_pid()]
                            && p.probe(c"", c"FRONT", false)
                            && p.probe(c"", c"BACK", false)
                            && !p.probe(c"独立分屏😀", c"", false)
                        {
                            eprintln!(
                                "Service history scrollback={}",
                                p.fixture_binding(c"scroll_to_top")
                            );
                        }
                        return false;
                    }
                    t.tree.get(1).unwrap().view.focus_handle(cx).focus(w, cx);
                }
                42 => {
                    if !t.tree.get(1).is_some_and(Pane::fixture_local_responder) {
                        return false;
                    }
                    self.open_search_with(true, "BACK", w, cx);
                }
                43 => {
                    if !self.search.view.focus_handle(cx).is_focused(w)
                        || !self.probe_owns_find(t.tree.get(1).unwrap(), c"BACK", cx)
                        || !finish_extra()
                    {
                        return false;
                    }
                }
                44 => {
                    if t.displayed_role() != Some(0) || t.tree.get(1).unwrap().fixture_attached() {
                        return false;
                    }
                    let empty = deck.is_none() && t.view.view.focus_handle(cx).is_focused(w);
                    let released = self.search_terminal.is_none() && self.search_origin.is_none();
                    let parked = self.probe_owns_find(t.tree.get(1).unwrap(), c"BACK", cx);
                    eprintln!("Service EOF empty={empty} released={released} parked={parked}");
                    self.act(run(1, Choose), w, cx);
                }
                45 => {
                    if !t.tree.get(1).is_some_and(Pane::fixture_local_responder) {
                        return false;
                    }
                    let restored = self.search_origin
                        == t.tree.get(1).map(|p| p.view.focus_handle(cx))
                        && self.search.fixture_attached()
                        && self.search.fixture_needle(c"BACK");
                    eprintln!("Service EOF restored={restored}");
                    self.act(run(0, Choose), w, cx);
                    self.act(run(0, Shell), w, cx);
                }
                46 | 51 => {
                    if !t.tree.get(0).is_some_and(Pane::fixture_local_responder) {
                        return false;
                    }
                    self.split(Operation::Add(Side::Right), w, cx);
                }
                47 | 52 => {
                    if !all_visible() || !extra().is_some_and(Pane::ready) {
                        return false;
                    }
                    let role = usize::from(n == 47);
                    t.tree.get(role).unwrap().view.focus_handle(cx).focus(w, cx);
                }
                48 => {
                    if !t.tree.get(1).is_some_and(Pane::fixture_local_responder) || !finish_extra()
                    {
                        return false;
                    }
                }
                49 => {
                    let front = t.tree.get(0).unwrap();
                    if t.displayed_role() != Some(0)
                        || !front.fixture_local_responder()
                        || t.tree.focused(w, cx) != t.tree.id(0)
                        || self.search_terminal.is_some()
                    {
                        return false;
                    }
                    return front.probe(c"前端接收😀", c"BACK", true);
                }
                50 => {
                    if !t.tree.get(0).unwrap().probe(c"前端接收😀", c"BACK", false) {
                        return false;
                    }
                    eprintln!("Service EOF visible_input=true");
                }
                53 => {
                    if !t.tree.get(0).is_some_and(Pane::fixture_local_responder) {
                        return false;
                    }
                    self.open_search_with(true, "前端接收", w, cx);
                }
                54 => {
                    if !self.search.view.focus_handle(cx).is_focused(w)
                        || !self.probe_owns_find(t.tree.get(0).unwrap(), c"前端接收", cx)
                        || !finish_extra()
                    {
                        return false;
                    }
                }
                55 => {
                    if t.displayed_role() != Some(0) || t.tree.get(1).unwrap().fixture_attached() {
                        return false;
                    }
                    let kept = self.search.view.focus_handle(cx).is_focused(w)
                        && self.search.fixture_needle(c"前端接收")
                        && self.probe_owns_find(t.tree.get(1).unwrap(), c"BACK", cx);
                    eprintln!("Service EOF visible_find={kept}");
                    w.remove_window();
                }
                _ => unreachable!(),
            }
            return true;
        }
        match n {
            1 => {
                if original == 0 {
                    return false;
                }
                fs::write(root.join("service.zsh"), RUN).unwrap();
                if !history {
                    prepare_artifact(root);
                }
                fs::write(root.join("basic-workspace.json"), SETUP).unwrap();
                fs::write(root.join(".primary-pids"), original.to_string()).unwrap();
                self.workspace_key(true, w, cx);
            }
            2 => {
                if !t.visible
                    || t.loading
                    || t.commands.backend.is_none()
                    || t.commands.frontend.is_none()
                    || t.displayed_role() != Some(0)
                    || deck.is_some()
                {
                    return false;
                }
                if !history {
                    capture(c"service-empty", w, cx);
                } else {
                    self.act(Op::Find, w, cx);
                    self.act(Op::Match(false), w, cx);
                    self.open_search(true, w, cx);
                    assert!(self.search_origin.is_none() && self.search_terminal.is_none());
                    self.act(Op::Task(Action::ShowTasks), w, cx);
                    self.act(Op::Find, w, cx);
                    assert_eq!(self.search_terminal, Some(false));
                    assert!(self.search_origin == Some(self.tools.view.view.focus_handle(cx)));
                    self.act(Op::Escape, w, cx);
                    self.act(run(0, Choose), w, cx);
                }
            }
            3 => {
                self.act(run(0, Both), w, cx);
                self.act(run(1, Start), w, cx);
            }
            4 => {
                if !t
                    .tree
                    .get(1)
                    .is_some_and(|p| p.probe(c"BACK 正在运行", c"FRONT", false))
                {
                    return false;
                }
                if !history {
                    capture(c"service-one", w, cx);
                    w.defer(cx, |w, cx| {
                        w.dispatch_keystroke(gpui::Keystroke::parse("cmd-f").unwrap(), cx);
                    });
                } else {
                    self.act(run(0, Choose), w, cx);
                    self.act(Op::Find, w, cx);
                    self.act(Op::Match(true), w, cx);
                    self.open_search(true, w, cx);
                    assert!(self.search_origin.is_none() && self.search_terminal.is_none());
                    self.act(run(1, Choose), w, cx);
                    self.act(Op::Find, w, cx);
                    assert!(
                        self.search_origin
                            == self.tools.tree.get(1).map(|p| p.view.focus_handle(cx))
                    );
                    assert_eq!(self.search_terminal, Some(true));
                    self.act(Op::Escape, w, cx);
                    eprintln!("Service find empty=true tasks=true hidden=true active=true");
                }
            }
            5 => {
                if self.search_terminal != Some(true)
                    || self.search_origin != t.tree.get(1).map(|pane| pane.view.focus_handle(cx))
                    || !self.search.view.focus_handle(cx).is_focused(w)
                {
                    return false;
                }
                eprintln!("Service first_start key_find=true target=true focused=true");
                self.act(Op::Escape, w, cx);
                self.act(run(0, Start), w, cx);
            }
            6 => {
                if !live() || ratio() != 0.5 {
                    return false;
                }
                let d = deck.unwrap();
                let frame = d.frame.get();
                if frame.size.height < px(200.)
                    || d.tree.layout().panes[0].0 != t.tree.id(0).unwrap()
                {
                    return false;
                }
                let ids = [0, 1].map(|i| t.tree.get(i).unwrap().fixture_pid());
                if ids.contains(&0) {
                    return false;
                }
                fs::write(
                    root.join(".active-pids"),
                    format!("{}\n{}\n", ids[0], ids[1]),
                )
                .unwrap();
                let at =
                    |r: f32| frame.origin + point(frame.size.width * 0.45, frame.size.height * r);
                Self::drag_fixture(at(0.5), at(0.60), None, w, cx);
            }
            7 => {
                if !resized() || !live() {
                    return false;
                }
                if t.scanning || t.artifacts.items.is_empty() {
                    return false;
                }
                capture(c"service-resized", w, cx);
                let frame = deck.unwrap().frame.get();
                let dest = frame.origin + point(frame.size.width * 0.5, frame.size.height * 0.86);
                crate::fixture::control_gesture("artifact-drag", Some(0), 1, Some(dest), w, cx);
            }
            8 => {
                if !t
                    .tree
                    .get(1)
                    .is_some_and(|p| p.probe(c"交付\\ 01.jar", c"FRONT", false))
                    || !t
                        .tree
                        .get(0)
                        .is_some_and(|p| p.probe(c"FRONT", c"01.jar", false))
                {
                    return false;
                }
                capture(c"service-artifact", w, cx);
                eprintln!("Service artifact drop=true escaped=true isolated=true");
            }
            9 => {
                // Let the window snapshot finish before hiding its drop target.
                if t.role.is_none() {
                    self.act(run(0, Choose), w, cx);
                    return false;
                }
                if !resized()
                    || !t.tree.get(0).is_some_and(target)
                    || t.tree.get(1).is_none_or(Pane::fixture_attached)
                {
                    return false;
                }
                capture(c"service-front", w, cx);
            }
            10 => {
                eprintln!("Service tree first=frontend reverse=true resized=true filtered=true");
                w.dispatch_action(Box::new(menu::SplitRight), cx);
            }
            11 => {
                let Some(shell) = extra().filter(|p| target(p)) else {
                    return false;
                };
                if !all_visible() || !resized() || !live() || shell.fixture_pid() == 0 {
                    return false;
                }
                fs::write(root.join(".extra-pids"), shell.fixture_pid().to_string()).unwrap();
                if !shell.probe(c"独立分屏😀", c"FRONT", true) {
                    return false;
                }
            }
            12 => {
                if !extra().is_some_and(|p| p.probe(c"独立分屏😀", c"BACK", false)) {
                    return false;
                }
                capture(c"service-nested", w, cx);
            }
            13 => {
                self.act(run(1, Choose), w, cx);
            }
            14 => {
                if !all_visible()
                    || !t.tree.get(1).is_some_and(target)
                    || t.displayed_role().is_some()
                {
                    return false;
                }
                self.open_search_with(true, "BACK 正在运行", w, cx);
            }
            15 => {
                if !self.search.view.focus_handle(cx).is_focused(w)
                    || self.search.search_counts()[1] < 1
                {
                    return false;
                }
                t.tree.get(0).unwrap().view.focus_handle(cx).focus(w, cx);
            }
            16 => {
                if !t.tree.get(0).is_some_and(target) {
                    return false;
                }
                self.open_search_with(true, "FRONT 正在运行", w, cx);
            }
            17 => {
                if !self.search.view.focus_handle(cx).is_focused(w)
                    || self.search.search_counts()[1] < 1
                {
                    return false;
                }
                t.tree.get(1).unwrap().view.focus_handle(cx).focus(w, cx);
            }
            18 => {
                if !t.tree.get(1).is_some_and(target) {
                    return false;
                }
                self.sync_split(w, cx);
                let retained =
                    self.search_terminal == Some(true) && self.search.search_counts()[1] > 0;
                eprintln!("Service tree retained_backend={retained}");
                if !retained {
                    w.remove_window();
                    return true;
                }
                self.act(Op::Find, w, cx);
            }
            19 => {
                if self.search_origin != t.tree.get(1).map(|p| p.view.focus_handle(cx))
                    || !self.search.view.focus_handle(cx).is_focused(w)
                {
                    return false;
                }
                if !self.search.fixture_attached()
                    || self.search.search_counts()[1] < 1
                    || self.split_finds.len() != 1
                    || !self.split_finds.iter().all(|f| {
                        f.origin == t.tree.get(0).unwrap().view.focus_handle(cx)
                            && f.field.fixture_attached()
                            && f.field.search_counts()[1] > 0
                    })
                {
                    return false;
                }
                eprintln!("Service tree simultaneous=true attached=true matches=true");
                fixture::control_at("term-next", Some(0), w, cx);
            }
            20 => {
                if self.search_origin != t.tree.get(0).map(|p| p.view.focus_handle(cx))
                    || !self.search.view.focus_handle(cx).is_focused(w)
                    || self.search.search_counts()[1] < 1
                    || self.split_finds.len() != 1
                {
                    return false;
                }
                fixture::control_at("term-prev", Some(0), w, cx);
            }
            21 => {
                if self.search_origin != t.tree.get(1).map(|p| p.view.focus_handle(cx))
                    || !self.search.view.focus_handle(cx).is_focused(w)
                    || self.search.search_counts()[1] < 1
                    || self.split_finds.len() != 1
                {
                    return false;
                }
                fixture::control_at("term-close", Some(0), w, cx);
            }
            22 => {
                if !t.tree.get(0).is_some_and(target)
                    || self.search_origin.is_some()
                    || self.split_finds.len() != 1
                    || !self.split_finds[0].field.fixture_attached()
                    || self.split_finds[0].field.search_counts()[1] < 1
                {
                    return false;
                }
                eprintln!("Service tree pointer_next=true pointer_prev=true close_other=true");
                self.open_search_with(true, "FRONT 正在运行", w, cx);
            }
            23 => {
                if self.search.search_counts()[1] < 1 || self.split_finds.len() != 1 {
                    return false;
                }
                self.split_finds[0].field.view.focus_handle(cx).focus(w, cx);
            }
            24 => {
                if self.search_origin != t.tree.get(1).map(|p| p.view.focus_handle(cx))
                    || !self.search.view.focus_handle(cx).is_focused(w)
                    || self.search.search_counts()[1] < 1
                    || self.split_finds.len() != 1
                {
                    return false;
                }
                // A direct action skips mouse-down on the console. Exercise
                // the real button while the other service owns Find.
                fixture::control_at("restart-service", Some(0), w, cx);
            }
            25 => {
                let front = pids("frontend");
                let back = pids("backend");
                let extra = extra().unwrap();
                let initial = pids("active");
                let current = [0, 1].map(|i| t.tree.get(i).unwrap().fixture_pid());
                if front.len() == 2 {
                    eprintln!(
                        "Service retained group={} replaced={} script_count={} extra={} contents={} search_origin={} field={}",
                        current[1] == initial[1],
                        current[0] != initial[0] && current[0] > 0,
                        back.len(),
                        pids("extra") == [extra.fixture_pid()],
                        extra.probe(c"独立分屏😀", c"FRONT", false),
                        self.search_origin == t.tree.get(1).map(|p| p.view.focus_handle(cx)),
                        self.search.view.focus_handle(cx).is_focused(w)
                    );
                }
                if !live()
                    || !resized()
                    || !all_visible()
                    || front.len() != 2
                    || back.len() != 1
                    || front[0] == front[1]
                    || current[0] == 0
                    || current[0] == initial[0]
                    || current[1] != initial[1]
                    || pids("extra") != [extra.fixture_pid()]
                    || !extra.probe(c"独立分屏😀", c"FRONT", false)
                    || self.search_origin != t.tree.get(1).map(|p| p.view.focus_handle(cx))
                    || !self.search.view.focus_handle(cx).is_focused(w)
                {
                    return false;
                }
                for pid in front.into_iter().chain(back).chain(initial).chain(current) {
                    eprintln!("M0 pid={pid}");
                }
                if !self.split_finds.is_empty()
                    || self.search.search_counts()[1] < 1
                    || !self.search.fixture_attached()
                {
                    return false;
                }
                eprintln!("Service tree stale_released=true retained_match=true");
                capture(c"service-restarted", w, cx);
            }
            26 => {
                eprintln!(
                    "Service tree extra=true isolated=true restart=true geometry=true search=true"
                );
                self.act(Op::Escape, w, cx);
            }
            27 => {
                if !t.tree.get(1).is_some_and(target) {
                    return false;
                }
                w.dispatch_action(Box::new(menu::ZoomSplit), cx);
            }
            28 => {
                if !deck.is_some_and(|d| d.zoom && d.fixture_pid() == pids("active")[1])
                    || !t.tree.get(1).unwrap().fixture_attached()
                    || extra().unwrap().fixture_attached()
                {
                    return false;
                }
                capture(c"service-zoom", w, cx);
            }
            29 => {
                self.open_search_with(true, "BACK 正在运行", w, cx);
            }
            30 => {
                if !deck.is_some_and(|d| d.zoom)
                    || self.search_origin != t.tree.get(1).map(|p| p.view.focus_handle(cx))
                    || !self.search.view.focus_handle(cx).is_focused(w)
                    || self.search.search_counts()[1] < 1
                {
                    return false;
                }
                fs::write(
                    root.join(".zoom-pids"),
                    t.tree.get(0).unwrap().fixture_pid().to_string(),
                )
                .unwrap();
                // Restart the owner of Find through the same pointer path.
                fixture::control_at("restart-service", Some(1), w, cx);
            }
            31 => {
                let back = pids("backend");
                let pane = t.tree.get(1).unwrap();
                if !live() || back.len() != 2 || pane.fixture_pid() == 0 || !target(pane) {
                    return false;
                }
                let zoom = deck.is_some_and(|d| d.zoom && d.active == t.tree.id(1).unwrap());
                let isolated = !extra().unwrap().fixture_attached()
                    && !t.tree.get(0).unwrap().fixture_attached()
                    && pids("zoom") == [t.tree.get(0).unwrap().fixture_pid()]
                    && pids("extra") == [extra().unwrap().fixture_pid()];
                let released = self.search_origin.is_none()
                    && self.split_finds.is_empty()
                    && !self.search.fixture_attached();
                let replaced = back[0] != back[1] && pane.fixture_pid() != pids("active")[1];
                for pid in [back[1], pane.fixture_pid()] {
                    eprintln!("M0 pid={pid}");
                }
                eprintln!(
                    "Service restart zoom={zoom} isolated={isolated} released={released} replaced={replaced} responder=true"
                );
                assert!(zoom && isolated && released && replaced && resized());
            }
            32 => {
                w.dispatch_action(Box::new(menu::ZoomSplit), cx);
            }
            33 => {
                if !all_visible() {
                    return false;
                }
                self.act(Op::Task(Action::ShowTasks), w, cx);
            }
            34 => {
                if deck.is_some()
                    || !t.tasks_visible
                    || t.service_panes().any(Pane::fixture_attached)
                {
                    return false;
                }
                self.act(run(0, Choose), w, cx);
            }
            35 => {
                if !all_visible() || !live() || !resized() || !t.tree.get(0).is_some_and(target) {
                    return false;
                }
                self.split(Operation::Move(Side::Right), w, cx);
            }
            36 => {
                if !extra().is_some_and(target) {
                    return false;
                }
                self.act(Op::Close, w, cx);
            }
            37 => {
                if !matches!(self.modal, Some(Modal::CloseSplit(_))) {
                    return false;
                }
                self.act(Op::Escape, w, cx);
            }
            38 => {
                if !all_visible() || !extra().is_some_and(target) {
                    return false;
                }
                self.act(Op::Close, w, cx);
                self.act(Op::Confirm, w, cx);
            }
            39 => {
                if !t.visible
                    || t.displayed_role() != Some(0)
                    || extra().is_some()
                    || !resized()
                    || !t.tree.get(0).is_some_and(target)
                    || t.tree.get(1).unwrap().fixture_attached()
                {
                    return false;
                }
                if !self.undo_move(false, w, cx) {
                    return false;
                }
            }
            40 => {
                if !all_visible()
                    || !extra().is_some_and(|p| {
                        p.probe(c"独立分屏😀", c"FRONT", false)
                            && pids("extra") == [p.fixture_pid()]
                    })
                {
                    return false;
                }
                eprintln!(
                    "Service tree zoom=true tasks=true navigation=true cancel=true close=true undo=true"
                );
                if !self.undo_move(true, w, cx) {
                    return false;
                }
            }
            41 => {
                if extra().is_some() || t.displayed_role() != Some(0) || !resized() {
                    return false;
                }
                self.act(run(0, Both), w, cx);
            }
            42 => {
                if !live() || !resized() {
                    return false;
                }
                let frame = deck.unwrap().frame.get();
                let mid =
                    frame.origin + point(frame.size.width * 0.65, frame.size.height * ratio());
                fixture::click(mid, 2, w, cx);
            }
            43 => {
                if ratio() != 0.5 || !live() {
                    return false;
                }
                self.act(run(1, Choose), w, cx);
                self.act(Op::Close, w, cx);
            }
            44 => {
                if !matches!(self.modal, Some(Modal::CloseSplit(_))) {
                    return false;
                }
                self.act(Op::Confirm, w, cx);
            }
            45 => {
                if !t.visible
                    || t.tree.get(1).is_some()
                    || t.service_panes().count() != 1
                    || deck.is_some()
                    || !t.service_running(0)
                {
                    return false;
                }
                self.act(run(0, Both), w, cx);
            }
            46 => {
                if !t
                    .tree
                    .get(0)
                    .is_some_and(|p| p.probe(c"FRONT 正在运行", c"BACK", false))
                {
                    return false;
                }
                capture(c"service-remaining", w, cx);
            }
            47 => {
                self.act(run(0, Stop), w, cx);
            }
            48 => {
                if t.running_services() != 0
                    || t.service_running(0)
                    || !t.tree.get(0).is_some_and(Pane::exited)
                {
                    return false;
                }
                self.act(Op::Close, w, cx);
            }
            49 => {
                if !t.visible || t.service_panes().next().is_some() {
                    return false;
                }
                self.workspace_key(false, w, cx);
            }
            50 => {
                if t.visible
                    || pids("primary") != [original]
                    || self.shells[0].multiple()
                    || self.active != 0
                {
                    return false;
                }
                eprintln!("Service tree redo=true equal=true removed=true isolated_workspace=true");
                w.remove_window();
            }
            _ => unreachable!(),
        }
        true
    }
}

struct UndoShell {
    pid: u64,
    field: FocusHandle,
    original: ghostty_host::transfer::ViewIdentity,
    query: ghostty_host::transfer::ViewIdentity,
    new_backend: u64,
}
impl Global for UndoShell {}

impl Workbench {
    fn service_undo_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) -> bool {
        use Control::*;
        let t = &self.tools;
        let run = |i, action| Op::Task(Action::Service(i, action));
        let extra = t.service_panes().find(|p| {
            t.tree
                .get(1)
                .is_none_or(|back| back.view.focus_handle(cx) != p.view.focus_handle(cx))
        });
        let empty = || {
            t.deck().is_none()
                && t.view.view.focus_handle(cx).is_focused(w)
                && self.search_terminal.is_none()
                && !t.tasks_visible
        };
        let restored = |check_viewport: bool| {
            extra.is_some_and(|p| {
                let expected = cx.global::<UndoShell>();
                let local = p.fixture_local_responder();
                let rendered = p.view.focus_handle(cx).is_rendered(w);
                if local && !rendered {
                    eprintln!("Service undo waiting for GPUI dispatch tree step={n}");
                }
                local
                    && rendered
                    && p.view.focus_handle(cx).is_focused(w)
                    && p.fixture_pid() == expected.pid
                    && self.search.view.focus_handle(cx) == expected.field
                    && self.search.fixture_attached()
                    && self.search_origin == Some(p.view.focus_handle(cx))
                    && self.probe_owns_find(p, c"还原甲", cx)
                    && (!check_viewport || p.probe(c"还原甲", c"BACK", false))
            })
        };
        match n {
            5 => {
                self.surface_config("undo-timeout = 5s\n", cx);
                self.act(run(1, Choose), w, cx);
                self.split(Operation::Add(Side::Right), w, cx);
            }
            6 if extra.is_some_and(Pane::ready) => {
                return extra.unwrap().probe(c"还原甲", c"", true);
            }
            7 if extra.is_some_and(|p| p.probe(c"还原甲", c"BACK", false)) => {
                self.act(run(0, Choose), w, cx);
                self.open_search_with(true, "还原甲", w, cx);
            }
            8 if extra.is_some_and(|p| self.probe_owns_find(p, c"还原甲", cx)) => {
                let p = extra.unwrap();
                let pid = p.fixture_pid();
                assert!(pid > 1);
                cx.set_global(UndoShell {
                    pid,
                    field: self.search.view.focus_handle(cx),
                    original: p.view_identity(),
                    query: self.search.view_identity(),
                    new_backend: 0,
                });
                p.view.focus_handle(cx).focus(w, cx);
            }
            9 if restored(true) => {
                self.act(Op::Close, w, cx);
                assert!(matches!(self.modal, Some(Modal::CloseSplit(_))));
                self.act(Op::Confirm, w, cx);
            }
            10 | 12 if empty() && t.service_running(1) => {
                assert_eq!(t.displayed_role(), Some(0));
                eprintln!("Service undo empty step={n} backend=true");
                w.defer(cx, move |w, cx| {
                    let key = if n == 10 { "cmd-z" } else { "cmd-shift-t" };
                    w.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
                });
            }
            11 if restored(true) => w.defer(cx, |w, cx| {
                w.dispatch_keystroke(gpui::Keystroke::parse("cmd-shift-z").unwrap(), cx);
            }),
            13 if restored(true) => {
                eprintln!("Service undo filtered=true redo=true");
                self.act(run(1, Choose), w, cx);
                self.act(run(1, Stop), w, cx);
            }
            14 if !t.service_running(1) && t.tree.get(1).is_some_and(Pane::exited) => {
                self.act(Op::Close, w, cx);
            }
            15 if t.tree.get(1).is_none() && restored(true) => {
                if std::env::var("WB_SERVICE_SPLITS").as_deref() == Ok("vacant") {
                    self.surface_config("undo-timeout = 20s\n", cx);
                }
                self.act(Op::Close, w, cx);
                assert!(matches!(self.modal, Some(Modal::CloseSplit(_))));
                self.act(Op::Confirm, w, cx);
            }
            16 if empty() && t.service_panes().next().is_none() => {
                eprintln!("Service undo empty step={n} backend=false");
                w.dispatch_action(Box::new(menu::UndoEdit), cx);
            }
            17 if restored(true) && t.service_panes().count() == 1 => {
                eprintln!(
                    "Service undo last=true query=true redo_available={}",
                    t.deck().unwrap().undo_timestamp(true).is_some()
                );
                w.dispatch_action(Box::new(menu::RedoEdit), cx);
            }
            18 if empty() && t.service_panes().next().is_none() => {
                assert!(
                    self.split_finds
                        .iter()
                        .any(|f| f.field.view.focus_handle(cx) == cx.global::<UndoShell>().field)
                );
                self.act(run(1, Start), w, cx);
            }
            19 if t.service_running(1)
                && t.tree.get(1).is_some_and(|p| {
                    p.fixture_pid() > 1 && p.probe(c"BACK 正在运行", c"还原甲", false)
                }) =>
            {
                assert!(extra.is_none());
                let pid = t.tree.get(1).unwrap().fixture_pid();
                eprintln!("M0 pid={pid}");
                cx.global_mut::<UndoShell>().new_backend = pid;
                self.act(run(1, Choose), w, cx);
            }
            20 if t.tree.get(1).is_some_and(Pane::fixture_local_responder) => {
                w.dispatch_action(Box::new(menu::UndoEdit), cx);
            }
            21 if restored(false)
                && t.service_panes().count() == 2
                && self.search.search_counts() == [-1, 2] =>
            {
                // Vertical insertion can push the original text into scrollback.
                // Navigate once and require the original match back in view.
                self.act(Op::Match(false), w, cx);
            }
            22 if restored(true) && self.search.search_counts() == [0, 2] => {
                assert_eq!(
                    t.tree.get(1).unwrap().fixture_pid(),
                    cx.global::<UndoShell>().new_backend
                );
                eprintln!("Service undo first_match=true viewport=true");
                w.dispatch_action(Box::new(menu::RedoEdit), cx);
            }
            23 if t.service_panes().count() == 1
                && t.tree.get(1).is_some_and(Pane::fixture_local_responder) =>
            {
                assert_eq!(
                    t.tree.get(1).unwrap().fixture_pid(),
                    cx.global::<UndoShell>().new_backend
                );
                self.act(run(1, Stop), w, cx);
            }
            24 if !t.service_running(1) && t.tree.get(1).is_some_and(Pane::exited) => {
                self.act(Op::Close, w, cx);
            }
            25 if empty() && t.service_panes().next().is_none() => {
                w.dispatch_action(Box::new(menu::UndoEdit), cx);
            }
            26 if restored(true) && t.service_panes().count() == 1 => {
                eprintln!("Service undo inserted=true removed=true isolated=true");
                self.surface_config("undo-timeout = 1s\n", cx);
                w.dispatch_action(Box::new(menu::RedoEdit), cx);
            }
            27 if empty() && t.service_panes().next().is_none() => {
                assert_eq!(t.tree.vacant.parked.len(), 1);
                assert_eq!(self.split_finds.len(), 1);
            }
            28 if empty() && self.split_finds.is_empty() => {
                assert!(t.tree.vacant.parked.is_empty());
                assert!(!self.undo_move(false, w, cx));
                eprintln!("Service undo expired=true");
                w.remove_window();
            }
            _ => return false,
        }
        true
    }
}

impl Workbench {
    fn vacant_tools_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let peer = projects::all_windows(cx)
            .into_iter()
            .find(|h| h.window_id() != w.window_handle().window_id());
        let rejected = self.session.root.join(".reject-destination");
        let parked = |s: &Self, cx: &App| {
            let expected = cx.global::<UndoShell>();
            s.tools.service_panes().next().is_none()
                && s.tools.tree.find_owners().any(|p| {
                    expected.original.matches(p)
                        && p.fixture_pid() == expected.pid
                        && !p.fixture_attached()
                        && s.parked_counts(p, false, cx) == Some([-1, 2])
                })
                && s.split_finds
                    .iter()
                    .any(|f| expected.query.matches(&f.field))
        };
        match n {
            16 if parked(self, cx) => self.select_page(0, w, cx),
            17 | 18 if peer.is_none() && self.shells[0].ready() && self.modal.is_none() => {
                assert!(parked(self, cx));
                if n == 17 {
                    fs::write(&rejected, "").unwrap();
                } else {
                    assert_eq!(self.notice, tr("无法移动终端标签页"));
                    assert!(cx.global::<group::RejectedWindow>().0.read(cx).is_err());
                    fs::remove_file(&rejected).unwrap();
                    eprintln!("Vacant tools rejected=true kept=true");
                }
                assert!(self.host_binding("move_tab_to_new_window", w, cx));
                assert!(self.modal == Some(Modal::Moving));
            }
            19..=23 => {
                let Some(peer) = peer else { return false };
                assert_eq!(self.pages.visible_slots(), [0]);
                assert!(
                    self.tools.tree.find_owners().next().is_none() && self.split_finds.is_empty()
                );
                return peer
                    .update(cx, |s, w, cx| {
                        request_fixture_frame(w, cx);
                        if s.modal.is_some() || !s.tools.visible {
                            return false;
                        }
                        let console = s.tools.view.view.focus_handle(cx);
                        let empty =
                            || console.is_focused(w) && console.is_rendered(w) && parked(s, cx);
                        let restored = || {
                            s.deck().is_some_and(|p| {
                                let expected = cx.global::<UndoShell>();
                                expected.original.matches(p)
                                    && expected.query.matches(&s.search)
                                    && p.fixture_pid() == expected.pid
                                    && p.ready()
                                    && p.view.focus_handle(cx).is_focused(w)
                                    && p.view.focus_handle(cx).is_rendered(w)
                                    && s.search_origin == Some(p.view.focus_handle(cx))
                                    && s.search.fixture_attached()
                                    && s.probe_owns_find(p, c"还原甲", cx)
                            })
                        };
                        match n {
                            19 if empty() => {
                                assert_eq!(s.pages.visible_slots(), [1]);
                                eprintln!("Vacant tools transferred=true focus=true");
                                w.defer(cx, |w, cx| {
                                    w.dispatch_keystroke(
                                        gpui::Keystroke::parse("cmd-z").unwrap(),
                                        cx,
                                    );
                                });
                            }
                            20 if restored() => {
                                assert!(s.deck().unwrap().probe(c"跨窗输入😀", c"BACK", true));
                            }
                            21 if restored()
                                && s.deck().unwrap().probe(c"跨窗输入😀", c"BACK", false) =>
                            {
                                eprintln!("Vacant tools query=true pid=true input=true");
                                w.dispatch_action(Box::new(menu::RedoEdit), cx);
                            }
                            22 if empty() => w.dispatch_action(Box::new(menu::UndoEdit), cx),
                            23 if restored() => {
                                assert!(s.deck().unwrap().probe(c"跨窗输入😀", c"BACK", false));
                                s.close_authorized(w, cx);
                            }
                            _ => return false,
                        }
                        true
                    })
                    .unwrap();
            }
            24 if peer.is_none() && self.shells[0].ready() => {
                assert!(self.shells[0].probe(c"", c"跨窗输入😀", false));
                assert!(!self.undo_move(false, w, cx));
                eprintln!("Vacant tools redo=true isolated=true");
                self.close_authorized(w, cx);
            }
            _ => return false,
        }
        true
    }
}

// Exercise native search fields on live PTYs without requiring a key window.
// Foreground responder and system shortcuts are covered by the window probes.
impl Workbench {
    pub(crate) fn find_routing_probe(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use Control::*;
        let root = &self.session.root;
        let p = &self.shells[0];
        let run = |i, action| Op::Task(Action::Service(i, action));
        let owns = |pane: &Pane| {
            self.search_terminal == Some(true)
                && self.search_origin == Some(pane.view.focus_handle(cx))
                && self.search.fixture_attached()
                && self.search.search_counts()[1] > 0
        };
        let parked = |pane: &Pane| {
            self.parked_counts(pane, false, cx)
                .is_some_and(|v| v[1] > 0)
        };
        match n {
            1 => {
                fs::write(root.join("service.zsh"), RUN).unwrap();
                fs::write(root.join("basic-workspace.json"), SETUP).unwrap();
                p.view.focus_handle(cx).focus(w, cx);
            }
            2 if p.ready() => return p.probe(c"切页保留", c"", true),
            3 if p.probe(c"切页保留", c"", false) => {
                self.open_search_with(true, "切页保留", w, cx)
            }
            4 if owns(p) => {
                eprintln!("Routing initial={:?}", self.search.search_counts());
                self.act(Op::Finder, w, cx);
            }
            5 if self.modal == Some(Modal::Finder) => {
                eprintln!("Routing finder={}", owns(p));
                self.act(Op::Escape, w, cx);
            }
            6 if self.modal.is_none() => {
                p.view.focus_handle(cx).focus(w, cx);
            }
            7 if owns(p) => self.toggle_git(w, cx),
            8 if self.git.visible => {
                eprintln!(
                    "Routing git={}",
                    self.search_terminal.is_none()
                        && self.parked_counts(p, true, cx) == Some([-1, 2])
                );
                p.view.focus_handle(cx).focus(w, cx);
            }
            9 if owns(p) => self.switch_page(git::Page::Changes, w, cx),
            10 if self.git.page == git::Page::Changes => {
                eprintln!(
                    "Routing changes={}",
                    self.search_terminal.is_none()
                        && self.parked_counts(p, true, cx) == Some([-1, 2])
                );
                self.toggle_git(w, cx);
                self.shells[0].view.focus_handle(cx).focus(w, cx);
            }
            11 if owns(p) => self.new_page(w, cx),
            12 if self.pages.selected.is_some() && self.deck().is_some_and(|d| d.ready()) => {
                eprintln!(
                    "Routing shell={}",
                    parked(p) && self.search_terminal.is_none()
                );
                self.select_page(1, w, cx);
            }
            13 if self.tools.visible
                && !self.tools.loading
                && self.tools.commands.backend.is_some() =>
            {
                self.act(run(1, Choose), w, cx);
                self.act(run(1, Start), w, cx);
            }
            14 if self
                .deck()
                .is_some_and(|d| d.probe(c"BACK 正在运行", c"切页保留", false)) =>
            {
                self.open_search_with(true, "BACK 正在运行", w, cx);
            }
            15 if self.deck().is_some_and(|d| owns(d)) => {
                self.act(Op::Task(Action::ShowTasks), w, cx)
            }
            16 if self.tools.tasks_visible
                && !self.tools.service_panes().any(Pane::fixture_attached)
                && self.search_terminal.is_none()
                && parked(self.tools.tree.get(1).unwrap()) =>
            {
                self.act(Op::Find, w, cx);
                eprintln!(
                    "Routing tasks={}",
                    self.search_terminal == Some(false)
                        && self.search_origin == Some(self.tools.view.view.focus_handle(cx))
                );
                self.act(run(0, Choose), w, cx);
            }
            17 if self.deck().is_none() => {
                self.act(Op::Find, w, cx);
                eprintln!("Routing empty={}", self.search_terminal.is_none());
                self.act(run(1, Choose), w, cx);
            }
            18 if self.deck().is_some_and(|d| d.ready()) => {
                eprintln!("Routing service={}", owns(self.deck().unwrap()));
                self.select_page(0, w, cx);
            }
            19 if p.ready() => {
                eprintln!(
                    "Routing restored={}",
                    owns(p) && parked(self.tools.tree.get(1).unwrap())
                );
                self.act(Op::Match(false), w, cx);
            }
            20 if owns(p) && self.search.search_counts()[0] == 0 => {
                eprintln!("Routing next=true");
                let plan = self.pages.plan(2, page_close::Scope::Single).unwrap();
                self.finish_pages(plan, w, cx);
            }
            21 if self.pages.extra.is_empty() && p.ready() => {
                eprintln!(
                    "Routing close_other={}",
                    owns(p) && self.search.search_counts() == [0, 2]
                );
                self.select_page(1, w, cx);
            }
            22 if self.deck().is_some_and(|d| owns(d)) => {
                let plan = self.pages.plan(0, page_close::Scope::Single).unwrap();
                self.finish_pages(plan, w, cx);
            }
            23 if self.pages.closed[0]
                && self.split_finds.is_empty()
                && self.deck().is_some_and(|d| owns(d)) =>
            {
                eprintln!("Routing closed_released=true");
                w.remove_window();
            }
            _ => return false,
        }
        true
    }
}
