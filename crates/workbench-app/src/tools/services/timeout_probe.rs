//! A real foreground process defers exactly one interrupt, with no port or network traffic.
use super::*;
use std::fs;

const SCRIPT: &str = r#"print -r -- $$ >> .timeout-pids
interrupt_count=0
trap '(( ++interrupt_count )); if (( interrupt_count > 1 )); then print -r -- "STOPPED" >> .timeout-events; exit 0; fi; print -r -- "DEFERRED 继续运行"; print -r -- "DEFERRED" >> .timeout-events' INT
print -r -- "等待中断 READY"
while true; do /bin/sleep 1; done
"#;
impl Workbench {
    pub(crate) fn service_deadline_probe(
        &mut self,
        n: u32,
        interrupt: &mut Option<(Instant, u64)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use Control::*;
        let root = &self.session.root;
        let tools = &self.tools;
        let service = &tools.services[0];
        let pane = tools.tree.get(0);
        let same_job = || {
            interrupt.is_some_and(|(_, pid)| {
                pane.is_some_and(|p| {
                    p.fixture_pid() == pid
                        && !p.exited()
                        && p.probe(c"DEFERRED 继续运行", c"ERROR", false)
                }) && fs::read_to_string(root.join(".timeout-pids"))
                    .is_ok_and(|s| s.lines().count() == 1)
            })
        };
        let capture = |name: &std::ffi::CStr, w: &mut Window, cx: &mut App| {
            crate::prepare_snapshot(w, cx);
            self.engine.fixture_window(w, name);
        };
        match n {
            1 => {
                fs::write(root.join("timeout.zsh"), SCRIPT).unwrap();
                fs::write(
                    root.join("basic-workspace.json"),
                    r#"{"frontend":"exec /bin/zsh -f ./timeout.zsh"}"#,
                )
                .unwrap();
                self.workspace_key(true, w, cx);
            }
            2 => {
                if !tools.visible || tools.loading || !tools.can_start(0) {
                    return false;
                }
                self.service_action(0, Start, w, cx);
            }
            3 => {
                let Some(pane) = pane.filter(|p| {
                    p.fixture_pid() != 0 && p.probe(c"等待中断 READY", c"ERROR", false)
                }) else {
                    return false;
                };
                let pid = pane.fixture_pid();
                let child: u64 = fs::read_to_string(root.join(".timeout-pids"))
                    .unwrap()
                    .trim()
                    .parse()
                    .unwrap();
                eprintln!("M0 pid={child}");
                self.service_action(0, Restart, w, cx);
                let (start, true) = self.tools.services[0].stopping.unwrap() else {
                    unreachable!()
                };
                *interrupt = Some((start, pid));
            }
            4 => {
                if !same_job()
                    || tools.can_start(0)
                    || tools.running_services() != 0
                    || tools.status_label(0) != tr("正在重启…")
                {
                    return false;
                }
                capture(c"service-waiting", w, cx);
            }
            5 => {
                // Repeated controls cannot reset the deadline or replace the PTY.
                self.service_action(0, Restart, w, cx);
                self.service_action(0, Start, w, cx);
                self.service_action(0, Stop, w, cx);
                assert_eq!(
                    self.tools.services[0].stopping,
                    Some((interrupt.unwrap().0, true))
                );
            }
            6 => {
                if service.stopping.is_some() {
                    return false;
                }
                let elapsed = interrupt.unwrap().0.elapsed();
                if elapsed < Duration::from_secs(30)
                    || !same_job()
                    || tools.can_start(0)
                    || tools.running_services() != 1
                    || tools.status_label(0) != tr("终端发出中断信号后，服务仍在运行。")
                {
                    eprintln!(
                        "Service deadline mismatch elapsed={} status={}",
                        elapsed.as_millis(),
                        tools.status_label(0)
                    );
                    cx.quit();
                    return false;
                }
                eprintln!(
                    "Service timeout elapsed_ms={} same_job=true ignored_duplicates=true",
                    elapsed.as_millis()
                );
                capture(c"service-timeout", w, cx);
            }
            7 => self.service_action(0, Stop, w, cx),
            8 => {
                if service.started.is_some()
                    || !pane.is_some_and(Pane::exited)
                    || !tools.can_start(0)
                    || tools.status_label(0) != tr("已停止")
                    || fs::read_to_string(root.join(".timeout-events"))
                        .as_deref()
                        .ok()
                        != Some("DEFERRED\nSTOPPED\n")
                    || fs::read_to_string(root.join(".timeout-pids"))
                        .unwrap()
                        .lines()
                        .count()
                        != 1
                {
                    return false;
                }
                eprintln!("Service timeout recovered=true stopped=true single_launch=true");
                w.remove_window();
            }
            _ => unreachable!(),
        }
        true
    }
}
