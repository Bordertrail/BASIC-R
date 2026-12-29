//! The editing fixture populates an isolated workspace with two tasks and two services.
use super::*;
use crate::fixture::{control, control_at};
impl Workbench {
    pub(crate) fn check_task_controls(
        &mut self,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match step {
            447 => {
                let ok = self.tools.commands.tasks.len() == 2
                    && !self.tools.running()
                    && self.tools.history.is_empty()
                    && self.tools.running_services() == 0;
                control("show-tasks", w, cx);
                ok
            }
            448 => {
                let tasks = self.tools.tasks_visible && !self.tools.running();
                control("services-both", w, cx);
                tasks
            }
            449 => {
                let services = !self.tools.tasks_visible
                    && self.tools.role.is_none()
                    && self.tools.running_services() == 0;
                eprintln!("Sidebar tasks=true services={services}");
                services
            }
            451 => {
                control_at("task", Some(0), w, cx);
                true
            }
            452 => {
                let ok = self.tools.tasks_visible && self.tools.selected == 0;
                control("run-task", w, cx);
                ok
            }
            456 => {
                let ok = self
                    .tools
                    .completed
                    .as_ref()
                    .is_some_and(|r| r.status == Some(7))
                    && self
                        .tools
                        .artifacts
                        .items
                        .iter()
                        .any(|a| a.path == std::path::Path::new("dist"))
                    && self.tools.history.len() == 1
                    && self.tools.history[0].output.is_empty()
                    && self.tools.title().ends_with(" !")
                    && self.tools.shown.links.len() == 1
                    && self.check_artifact_copy(w, cx);
                self.act(Op::Task(tools::Action::Archive(0)), w, cx);
                let pending = self.tools.loading;
                self.act(Op::Task(tools::Action::Select(1)), w, cx);
                self.act(Op::Task(tools::Action::Select(0)), w, cx);
                ok && pending
            }
            458 => {
                let record = &self.tools.history[0];
                let ok = self.tools.archive.is_none()
                    && !self.tools.loading
                    && !ghostty_host::titles::run_date(record.date, true).is_empty()
                    && !ghostty_host::titles::run_date(record.date, false).is_empty();
                control_at("run", Some(0), w, cx);
                ok
            }
            460 => {
                self.act(Op::Task(tools::Action::Select(0)), w, cx);
                if self.tools.archive == Some(0) {
                    eprintln!("Tasks stale_archive=true retained=true dates=true");
                }
                assert!(
                    !self
                        .basket
                        .items
                        .draft("")
                        .is_some_and(|t| t.contains("检查 (exit 7)"))
                );
                control("task-context", w, cx);
                self.tools.archive == Some(0)
            }
            461 => {
                if self.tools.context_status != Some(true)
                    || !self.basket.items.draft("").is_some_and(|t| {
                        t.contains("检查 (exit 7)") && t.contains("合并.txt:2:2 error")
                    })
                {
                    return false;
                }
                control("task-draft", w, cx);
                true
            }
            462 => {
                self.modal == Some(Modal::Draft)
                    && self.draft.contains("exit 7")
                    && self.draft_target.is_none()
                    && self.tools.archive == Some(0)
            }
            463 => {
                self.act(Op::Escape, w, cx);
                self.act(Op::Task(tools::Action::Location(0)), w, cx);
                !self.tools.visible
            }
            468 => {
                let ok = self.source.caret() == [2, 2]
                    && self.tools.history.is_empty()
                    && self.tools.archive.is_none();
                self.workspace_key(true, w, cx);
                control_at("task", Some(1), w, cx);
                ok
            }
            469 => {
                control("run-task", w, cx);
                self.tools.selected == 1 && self.tools.tasks_visible
            }
            472 => {
                if !self.tools.running() || !self.tools.title().ends_with(" …") {
                    return false;
                }
                control("stop-task", w, cx);
                true
            }
            478 => {
                self.workspace_key(false, w, cx);
                if !self.tools.visible
                    && self.tools.completed.as_ref().is_some_and(|r| r.stopped)
                    && self.tools.history.len() == 2
                    && self.tools.title().ends_with(" ■")
                {
                    eprintln!(
                        "Tools passive=true artifacts=true exit=true log=true archive=true draft=true location=true stop=true"
                    );
                }
                self.workspace_key(true, w, cx);
                control("services-both", w, cx);
                self.tools.visible
            }
            479 | 480 => {
                if self.tools.tasks_visible || self.tools.role.is_some() {
                    return false;
                }
                control_at("sidebar-start", Some((step - 479) as usize), w, cx);
                true
            }
            482 => {
                let path = self.session.root.join("basic-workspace.json");
                std::fs::copy(&path, self.session.root.join(".git/original-workspace")).unwrap();
                std::fs::write(path,r#"{"frontend":"touch SHOULD_NOT_EXIST","tasks":[{"name":"Updated","command":"touch SHOULD_NOT_EXIST"}]}"#).unwrap();
                control("task-reload", w, cx);
                self.tools.running_services() == 2
            }
            485 => {
                let ok = self
                    .tools
                    .commands
                    .tasks
                    .first()
                    .is_some_and(|t| t.name == "Updated")
                    && self
                        .tools
                        .commands
                        .frontend
                        .as_ref()
                        .is_some_and(|s| s.contains("前端READY"))
                    && self.tools.running_services() == 2;
                std::fs::copy(
                    self.session.root.join(".git/original-workspace"),
                    self.session.root.join("basic-workspace.json"),
                )
                .unwrap();
                control("task-reload", w, cx);
                if ok {
                    eprintln!("Tasks reloaded=true services_preserved=true");
                }
                ok
            }
            488 => {
                let ok = self.tools.check_services();
                self.act(Op::Find, w, cx);
                ok && self.search_terminal == Some(true)
            }
            491 => {
                self.act(Op::Escape, w, cx);
                control_at("restart-service", Some(0), w, cx);
                true
            }
            509 => {
                let ok = self.tools.check_services()
                    && std::fs::read_to_string(self.session.root.join(".git/front-runs"))
                        .as_deref()
                        .ok()
                        == Some("F\nF\n");
                control_at("stop-service", Some(0), w, cx);
                ok
            }
            521 => {
                let ok = !self.tools.service_running(0) && self.tools.service_running(1);
                control_at("stop-service", Some(1), w, cx);
                ok
            }
            533 => {
                if !self.tools.service_running(0) && !self.tools.service_running(1) {
                    eprintln!("Services isolated=true restart=true search=true stop=true")
                }
                std::fs::write(
                    self.session.root.join("package.json"),
                    r#"{"scripts":{"build":"touch SHOULD_NOT_EXIST"}}"#,
                )
                .unwrap();
                control("config", w, cx);
                self.modal.is_none()
            }
            538 => {
                if !self.config_probe(cx) || !ghostty_host::titles::fixture_outside(w) {
                    eprintln!("Project config attachment failed");
                    return false;
                }
                self.poll_config(w, cx);
                let ok = self.modal.is_none() && self.tools.commands.tasks.len() == 2;
                control("config", w, cx);
                ok
            }
            543 => {
                if !self.config_probe(cx) {
                    return false;
                }
                eprintln!("Project configuration attached=true outside=true reopened=true");
                self.click_config("config-write", cx)
            }
            _ => true,
        }
    }
}
