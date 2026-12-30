//! A real task waits for the reader at two points, so a slow window cannot
//! turn an append into a single completed-output refresh.
use super::*;
use std::fs;

const SOURCE: &str = "// 记录😀\r\nconst item = 42;\r\n// 😀e\u{301} 中文\r\n";
const FILE: &str = "src/记录.ts";
const SWITCH_TASKS: &str = r#"{"tasks":[{"name":"Build A","command":"/bin/zsh -f switch.zsh"},{"name":"Build B","command":"echo TASK-B"}]}"#;
const SWITCH_WRITER: &str = r#"print "src/记录.ts:3:5 error: TASK-A"
for i in {1..400}; do
    if [[ -e .git/finish-a ]]; then
        print "LATE-A"
        exit 7
    fi
    /bin/sleep 0.05
done
exit 8
"#;
const COMMANDS: &str = r#"{"tasks":[{"name":"Frontend Test","command":"true"},{"name":"构建前检查 Café","command":"/bin/zsh -f 检查.zsh"}]}"#;
const WRITER: &str = r#"set -eu
wait_reader() {
    local n
    for n in {1..400}; do
        if [[ -e ".git/$1" ]]; then return 0; fi
        /bin/sleep 0.05
    done
    exit 8
}
print -r -- '编译 TypeScript · 检查应用'
printf '\033[33msrc/记录.ts:3:5\033[0m warning: 检查这一行\n'
for i in {1..310}; do
    if (( i == 29 )); then
        print -r -- '   29  [build]  compile src/components/选区😀/example.ts'
    else
        printf '%5d  [build]  compile src/components/第%d项/%0140d.ts\n' "$i" "$i" "$i"
    fi
done
print -r -- '第一批完成'
wait_reader log-next
printf '第二批 · 😀\n'
for i in {311..540}; do
    printf '%5d  [test]  校验第%d项\n' "$i" "$i"
done
print -r -- '第二批完成'
wait_reader log-finish
print -r -- '检查完成'
"#;

impl Workbench {
    pub(crate) fn task_log_timeout(&self, n: u32) {
        let t = &self.tools;
        t.view.fixture_task_log(-1);
        eprintln!(
            "Task reader timeout step={n} visible={} loading={} running={} output={} links={} selection={:?} scroll={} status={:?} error={:?} source={:?}",
            t.visible,
            t.loading,
            t.running(),
            t.shown.text.len(),
            t.shown.links.len(),
            t.view.selection_utf16(),
            t.view.scroll_offset(),
            t.completed.as_ref().map(|r| r.status),
            t.error,
            self.source.selection_utf16()
        );
    }

    pub(crate) fn task_log_probe(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let root = &self.session.root;
        let t = &self.tools;
        // Capture the freshly rendered selection even if the window is occluded.
        if matches!(n, 4 | 10 | 17) && !crate::fixture::snapshot_ax(w, "task", n) {
            return false;
        }
        if n == 17 && std::env::var_os("WB_AX_CHECK").is_some() {
            eprintln!("Task AX english={}", crate::language::english_enabled());
        }
        match n {
            1 => {
                fs::create_dir_all(root.join("src")).unwrap();
                fs::create_dir_all(root.join(".git")).unwrap();
                fs::write(root.join(FILE), SOURCE).unwrap();
                fs::write(root.join("检查.zsh"), WRITER).unwrap();
                fs::write(root.join("basic-workspace.json"), COMMANDS).unwrap();
                self.workspace_key(true, w, cx);
                ghostty_host::titles::fixture_activate_accessibility(w);
            }
            2 => {
                if !t.visible || t.loading || t.commands.tasks.len() != 2 {
                    return false;
                }
                self.act(Op::Task(Action::Select(1)), w, cx);
                self.act(Op::Task(Action::Run), w, cx);
            }
            3 => {
                if !t.running()
                    || w.window_title() != format!("{} …", tr("项目工具"))
                    || !t.shown.text.ends_with("第一批完成\n")
                    || t.shown.text.contains('\u{1b}')
                    || t.shown.links.len() != 1
                    || !t.view.fixture_task_log(0)
                {
                    return false;
                }
                eprintln!("Task live origin=true wrapped=false links=1");
                crate::request_fixture_frame(w, cx);
            }
            4 => self
                .engine
                .fixture_screenshot(&self.shells[0], c"task-live"),
            5 => {
                if !t.view.fixture_task_log(1) {
                    return false;
                }
                fs::write(root.join(".git/log-next"), "").unwrap();
            }
            6 => {
                if !t.running()
                    || !t.shown.text.ends_with("第二批完成\n")
                    || !t.view.fixture_task_log(2)
                {
                    return false;
                }
            }
            7 => self
                .engine
                .fixture_screenshot(&self.shells[0], c"task-scroll"),
            8 => fs::write(root.join(".git/log-finish"), "").unwrap(),
            9 => {
                if t.running()
                    || t.loading
                    || w.window_title() != format!("{} ✓", tr("项目工具"))
                    || !t.shown.text.ends_with("检查完成\n")
                    || !t.completed.as_ref().is_some_and(|r| r.status == Some(0))
                    || t.history.len() != 1
                    || !t.history[0].output.is_empty()
                    || !t.view.fixture_task_log(2)
                {
                    return false;
                }
                eprintln!("Task title running=true success=true");
                eprintln!("Task scroll running=true finished=true selection=true history=true");
                crate::request_fixture_frame(w, cx);
            }
            10 => self
                .engine
                .fixture_screenshot(&self.shells[0], c"task-finished"),
            11 => return t.view.fixture_task_log(3),
            12 => {
                // Column 5 lies in the surrogate pair, so the caret must snap
                // to the start of the emoji, after the two slashes and a space.
                // Both workbenches normalize an all-CRLF document to LF while
                // editing. The two preceding line breaks occupy one unit each.
                let editor = SOURCE.replace("\r\n", "\n");
                let at = editor.rfind('😀').unwrap();
                let offset = editor[..at].encode_utf16().count();
                if t.visible
                    || !self
                        .browser
                        .document
                        .as_ref()
                        .is_some_and(|d| d.path == std::path::Path::new(FILE))
                    || self.source.text().as_deref() != Some(editor.as_str())
                    || self.source.caret() != [3, 4]
                    || self.unsaved()
                    || self.source.selection_utf16() != Some((offset, offset))
                    || fs::read_to_string(root.join(FILE)).unwrap() != SOURCE
                {
                    return false;
                }
                eprintln!("Task link file=true caret=true saved=true");
            }
            13 => self
                .engine
                .fixture_screenshot(&self.shells[0], c"task-location"),
            14 => {
                fs::write(
                    root.join("basic-workspace.json"),
                    COMMANDS.replace('é', "e\u{301}"),
                )
                .unwrap();
                self.workspace_key(true, w, cx);
                self.act(Op::Task(Action::Reload), w, cx);
            }
            15 => {
                if !t.visible
                    || t.loading
                    || t.selected != 1
                    || t.history.len() != 1
                    || !t.commands.tasks[1].name.ends_with("e\u{301}")
                    || !t.history[0].task.name.ends_with('é')
                {
                    return false;
                }
                t.view.reveal(t.shown.text.encode_utf16().count(), 0);
                crate::fixture::control_at("run", Some(0), w, cx);
            }
            16 => {
                let end = t.shown.text.encode_utf16().count();
                if t.loading
                    || t.archive != Some(0)
                    || t.shown.text.len() > 16_384
                    || !t.shown.text.ends_with("检查完成\n")
                    || t.view.selection_utf16() != Some((end, end))
                    || !t.shown.links.is_empty()
                {
                    return false;
                }
                eprintln!("Task archived normalized=true clipped=true end={end}");
                crate::request_fixture_frame(w, cx);
            }
            17 => self
                .engine
                .fixture_screenshot(&self.shells[0], c"task-archive"),
            18 => {
                self.act(Op::Task(Action::Archive(0)), w, cx);
                if !self.tools.shown.text.contains("src/记录.ts:3:5") {
                    return false;
                }
                // A second genuine run clears the previous log before a
                // malformed config is reloaded to exercise selectable errors.
                fs::write(
                    self.session.root.join("basic-workspace.json"),
                    r#"{"tasks":[{"name":"检查","command":"true"}]}"#,
                )
                .unwrap();
                self.act(Op::Task(Action::Reload), w, cx);
            }
            19 => {
                if t.loading || t.commands.tasks.len() != 1 || t.selected != 0 || !t.empty_console()
                {
                    return false;
                }
                crate::fixture::control("run-task", w, cx);
            }
            20 => {
                if t.running()
                    || t.loading
                    || t.completed.as_ref().and_then(|r| r.status) != Some(0)
                    || !t.shown.text.is_empty()
                    || t.view.selection_utf16() != Some((0, 0))
                {
                    return false;
                }
                fs::write(root.join("basic-workspace.json"), "{").unwrap();
                self.act(Op::Task(Action::Reload), w, cx);
            }
            21 => {
                let Some(error) = t.error.as_ref() else {
                    return false;
                };
                if t.loading
                    || t.completed.is_some()
                    || t.failure().is_some()
                    || !t.commands.tasks.is_empty()
                    || !t.error_text.copied(error)
                    || !t.sample_text.copied(TASK_EXAMPLE)
                {
                    return false;
                }
                eprintln!("Task invalid cleared=true error_copy=true example_copy=true");
            }
            22 => self
                .engine
                .fixture_screenshot(&self.shells[0], c"task-invalid"),
            23 => {
                fs::write(root.join("basic-workspace.json"), SWITCH_TASKS).unwrap();
                fs::write(root.join("switch.zsh"), SWITCH_WRITER).unwrap();
                self.act(Op::Task(Action::Reload), w, cx);
            }
            24 => {
                if t.loading || t.commands.tasks.len() != 2 || t.selected != 0 {
                    return false;
                }
                crate::fixture::control("run-task", w, cx);
            }
            25 => {
                if !t.running() || !t.shown.text.contains("TASK-A") || t.shown.links.len() != 1 {
                    return false;
                }
                crate::fixture::control_at("task", Some(1), w, cx);
            }
            26 => {
                if !t.running() || t.selected != 1 || !t.empty_console() {
                    return false;
                }
                fs::write(root.join(".git/finish-a"), "").unwrap();
            }
            27 => {
                if t.running() || t.loading || !t.empty_console() || !t.log.text.contains("LATE-A")
                {
                    return false;
                }
                crate::fixture::control_at("task", Some(0), w, cx);
            }
            28 => {
                if !t.result().is_some_and(|r| r.status == Some(7))
                    || t.failure().is_none()
                    || !t.shown.text.contains("LATE-A")
                    || t.shown.links.len() != 1
                {
                    return false;
                }
                crate::fixture::control_at("task", Some(1), w, cx);
            }
            29 => {
                if t.selected != 1 || !t.empty_console() {
                    return false;
                }
                crate::fixture::control("run-task", w, cx);
            }
            30 => {
                if t.running()
                    || t.loading
                    || t.shown.text.trim() != "TASK-B"
                    || !t.result().is_some_and(|r| r.status == Some(0))
                {
                    return false;
                }
                crate::fixture::control_at("task", Some(0), w, cx);
            }
            31 => {
                if t.selected != 0 || !t.empty_console() {
                    return false;
                }
                let Some(i) = t.history.iter().position(|r| r.task.name == "Build A") else {
                    return false;
                };
                crate::fixture::control_at("run", Some(i), w, cx);
            }
            32 => {
                if t.loading
                    || t.archive.is_none()
                    || t.failure().is_none()
                    || !t.shown.text.contains("LATE-A")
                    || t.shown.text.contains("TASK-B")
                {
                    return false;
                }
                crate::fixture::control_at("task", Some(1), w, cx);
            }
            33 => {
                if t.selected != 1
                    || t.archive.is_some()
                    || t.failure().is_some()
                    || t.shown.text.trim() != "TASK-B"
                    || !t.shown.links.is_empty()
                {
                    return false;
                }
                eprintln!("Task switch isolated=true late_output=true failure=true archive=true");
            }
            _ => w.remove_window(),
        }
        true
    }
}

impl Tools {
    fn empty_console(&self) -> bool {
        *self.shown == Log::default()
            && self.view.text().as_deref() == Some("")
            && self.view.selection_utf16() == Some((0, 0))
            && self.selected_active().is_none()
            && self.result().is_none()
            && self.failure().is_none()
            && self.context_status.is_none()
            && self.error.is_none()
    }
}
