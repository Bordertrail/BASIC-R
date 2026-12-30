use super::*;
use crate::workspace::Store;
use std::fs;
fn task(command: &str) -> Task {
    Task {
        name: "测试".into(),
        command: command.into(),
        directory: None,
        artifacts: None,
    }
}
#[test]
fn stdout_stderr_tail_status_and_history() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let task = task("printf '%0140000d' 0; echo 完成; echo error >&2; exit 7");
    let mut run = Execution::isolated(&root, &task).unwrap();
    let status = run.join().unwrap();
    assert_eq!(status.status, 7);
    let log = run.output().unwrap();
    assert_eq!(log.text.len(), MAX_OUTPUT);
    assert!(log.text.ends_with("完成\nerror\n"));
    let history = Store::new(root.join("support"));
    for i in 0..5 {
        let record = Record::new(task.clone(), Duration::from_secs(i), Ok(status), &log.text);
        assert!(record.output.len() <= 16384);
        history.record_task(&root, record).unwrap();
    }
    let saved = history.task_history(&root).unwrap();
    assert_eq!(saved.len(), 3);
    assert_eq!(saved[0].seconds, 4.);
    assert!(
        history
            .task_history(&root.join("other"))
            .unwrap()
            .is_empty()
    );
}
#[test]
fn multi_megabyte_output_keeps_utf8_tail_and_final_stderr_location() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    fs::write(root.join("示例.ts"), "const n = 1;")?;
    let mut bytes = "进度😀e\u{301} ".repeat(200_000).into_bytes();
    fs::write(root.join("stdout.log"), &bytes)?;
    let mut run = Execution::isolated(
        &root,
        &task(r#"/bin/cat stdout.log; printf '\n示例.ts:9:2\n' >&2"#),
    )?;
    bytes.extend_from_slice("\n示例.ts:9:2\n".as_bytes());
    assert_eq!(run.join()?.status, 0);
    let log = run.output().unwrap();
    assert_eq!(
        log.text,
        String::from_utf8_lossy(&bytes[bytes.len() - MAX_OUTPUT..])
    );
    assert_eq!(log.links.len(), 1);
    assert_eq!(log.links[0].line, 9);
    assert_eq!(log.links[0].column, 2);
    assert_eq!(log.links[0].range.end + 1, log.text.encode_utf16().count());
    Ok(())
}

#[test]
fn cancel_reaps_group_if_leader_exits_before_its_child() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    // The leader exits on TERM. The worker ignores it and owns no output
    // pipe, so neither a reaped leader nor EOF can prove the group is gone.
    let job = task(
        r#"trap 'exit 0' TERM; /bin/zsh -fc 'trap "" TERM HUP; print -r -- $$ > child.pid; exec /bin/sleep 12' >/dev/null 2>&1 & print -r -- $$ > leader.pid; wait"#,
    );
    let mut run = Execution::isolated(&root, &job)?;
    let read_pid = |name| {
        fs::read_to_string(root.join(name))
            .ok()?
            .trim()
            .parse::<i32>()
            .ok()
    };
    let start = Instant::now();
    let (leader, child) = loop {
        if let (Some(leader), Some(child)) = (read_pid("leader.pid"), read_pid("child.pid")) {
            break (leader, child);
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(20));
    };
    assert_ne!(leader, child);
    assert_eq!(unsafe { libc::getpgid(child) }, leader);
    run.cancel();
    let status = run.join()?;
    assert!(status.stopped);
    assert_eq!(status.status, 0);
    let reaping = Instant::now();
    for pid in [leader, child] {
        while unsafe { libc::kill(pid, 0) } == 0 {
            assert!(
                reaping.elapsed() < Duration::from_secs(2),
                "task process {pid} survived cancellation"
            );
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
    }
    Ok(())
}

#[test]
fn cancel_process_group() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let mut run = Execution::isolated(&root, &task("trap '' TERM; echo $$; sleep 20")).unwrap();
    let start = Instant::now();
    let pid = loop {
        if let Some(log) = run.output() {
            break log.text.trim().parse::<i32>().unwrap();
        }
        assert!(start.elapsed() < Duration::from_secs(4));
        thread::sleep(Duration::from_millis(20));
    };
    run.cancel();
    let status = run.join().unwrap();
    assert!(status.stopped);
    assert_eq!(status.status, 137);
    assert!(start.elapsed() < Duration::from_secs(6));
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
}
#[test]
fn diagnostic_links_and_composed_caret() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let dir = root.join("app");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("文本.ts"), "").unwrap();
    let log = Log::parse(
        "\x1b[31m[ERROR] 文本.ts:[2, 3]\x1b[0m\napp/文本.ts(2,4)\n文本.ts:2:5\n文本.ts (2:6)\n/etc/hosts.ts:2",
        &root,
        &dir,
    );
    assert_eq!(log.links.len(), 4);
    assert_eq!(log.links[0].caret("前\nA😀e\u{301}"), 3);
    assert_eq!(log.links[2].caret("前\nA😀e\u{301}"), 5);
    assert_eq!(log.links[3].caret("前\nA😀e\u{301}"), 7);
}

#[test]
fn passive_config_and_subdirectory_with_spaces() -> io::Result<()> {
    use crate::configuration::{Commands, FILENAME};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let config = root.join(FILENAME);
    fs::write(
        &config,
        r#"{"frontend":"npm run dev","backend":"mvn spring-boot:run"}"#,
    )?;
    let before = Commands::read(&root)?.unwrap();
    assert!(before.tasks.is_empty() && before.frontend.as_deref() == Some("npm run dev"));
    fs::write(
        &config,
        r#"{"tasks":[{"name":"Tests","command":"mvn test","directory":"service"}]}"#,
    )?;
    let after = Commands::read(&root)?.unwrap();
    assert!(after.frontend.is_none());
    let mut job = after.tasks[0].clone();
    assert_eq!(job.name, "Tests");
    assert!(job.directory_in(&root).is_err());
    fs::create_dir(root.join("service"))?;
    assert_eq!(job.directory_in(&root)?, root.join("service"));
    job.directory = Some("../escape".into());
    assert!(job.directory_in(&root).is_err());
    job.directory = Some("build scripts".into());
    fs::create_dir(root.join("build scripts"))?;
    job.command = r#"printf 'cwd=%s\n' "$PWD"; printf 'diagnostic\n' >&2; exit 7"#.into();
    let mut run = Execution::isolated(&root, &job)?;
    let end = run.join()?;
    assert!(end.status == 7 && !end.stopped);
    let output = run.output().unwrap().text;
    assert!(
        output.contains(&format!("cwd={}/build scripts", root.display()))
            && output.contains("diagnostic")
    );
    Ok(())
}
#[test]
fn task_refuses_redirected_project_root_and_replaced_working_directory() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let parent = tmp.path().canonicalize()?;
    let root = parent.join("项目");
    let dir = root.join("构建 ' 测试");
    fs::create_dir_all(&dir)?;
    let mut job = task("printf '%s' 成功 > result");
    job.directory = Some("构建 ' 测试".into());
    let folder = fs::File::open(&dir)?;
    let mut prepared = prepare_shell(&root, &job, &dir, &folder, true)?;
    let old = root.join("原目录");
    fs::rename(&dir, &old)?;
    fs::create_dir(&dir)?;
    let result = prepared.output()?;
    assert_eq!(result.status.code(), Some(125));
    assert!(String::from_utf8_lossy(&result.stderr).contains("任务目录已更改"));
    assert!(!old.join("result").exists() && !dir.join("result").exists());
    let mut run = Execution::isolated(&root, &job)?;
    assert_eq!(run.join()?.status, 0);
    assert_eq!(fs::read_to_string(dir.join("result"))?, "成功");
    let outside = parent.join("other");
    fs::rename(&root, &outside)?;
    std::os::unix::fs::symlink(&outside, &root)?;
    let mut run = Execution::isolated(&root, &task("touch unexpected"))?;
    assert!(run.join().is_err());
    assert!(!outside.join("unexpected").exists());
    Ok(())
}

#[test]
fn service_rechecks_cwd_after_login_and_chpwd() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().canonicalize()?;
    let dir = home.join("服务 '$project' 01");
    fs::create_dir(&dir)?;
    fs::write(home.join(".zprofile"), "export PROFILE_LOADED=yes\n")?;
    fs::write(
        home.join(".zshrc"),
        r#"builtin cd -- "$HOME"
chpwd() { export CHANGED_TO="$PWD"; }
"#,
    )?;
    let run = |script: &str| {
        let command = ManagedDirectory::capture(&dir)?.command(
            &dir,
            ManagedProgram::Service(script),
            false,
        )?;
        Command::new("/bin/bash")
            .args(["--noprofile", "--norc", "-c", &format!("exec -l {command}")])
            .env_clear()
            .env("HOME", &home)
            .env("ZDOTDIR", &home)
            .env("TERM", "dumb")
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "en_US.UTF-8")
            .current_dir(&dir)
            .output()
    };
    let result = run(
        r#"[[ "$PROFILE_LOADED" = yes && "$CHANGED_TO" = "$PWD" && $# = 0 ]] && printf '%s' "$PWD" > result"#,
    )?;
    assert!(result.status.success(), "{result:?}");
    assert!(!home.join("result").exists());
    assert_eq!(
        fs::read_to_string(dir.join("result"))?,
        dir.to_str().unwrap()
    );
    fs::write(
        home.join(".zshrc"),
        r#"chpwd() { builtin cd -q -- "$HOME"; }"#,
    )?;
    let result = run("touch unexpected")?;
    assert_eq!(result.status.code(), Some(125), "{result:?}");
    assert!(!home.join("unexpected").exists() && !dir.join("unexpected").exists());
    Ok(())
}

#[test]
fn service_rejects_replaced_directory_symlinks_and_multiline_commands() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().canonicalize()?;
    let dir = home.join("项目");
    let old = home.join("原目录");
    fs::create_dir(&dir)?;
    let selected = ManagedDirectory::capture(&dir)?;
    for invalid in [" ", "echo bad\nexit", "echo bad\u{2028}exit", "echo bad\0"] {
        assert!(
            selected
                .command(&dir, ManagedProgram::Service(invalid), true)
                .is_err()
        );
    }
    let command = selected.command(&dir, ManagedProgram::Service("touch unexpected"), true)?;
    fs::rename(&dir, &old)?;
    std::os::unix::fs::symlink(&old, &dir)?;
    assert!(
        selected
            .command(&dir, ManagedProgram::Service("touch unexpected"), true)
            .is_err()
    );
    fs::remove_file(&dir)?;
    fs::create_dir(&dir)?;
    for program in [
        ManagedProgram::Service("touch unexpected"),
        ManagedProgram::Codex("touch unexpected"),
    ] {
        assert!(selected.command(&dir, program, true).is_err());
    }
    let result = Command::new("/bin/sh")
        .args(["-c", &command])
        .current_dir(&home)
        .env_clear()
        .env("HOME", &home)
        .env("PATH", "/usr/bin:/bin")
        .output()?;
    assert_eq!(result.status.code(), Some(125), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("服务目录已更改"));
    for directory in [dir, old, home] {
        assert!(!directory.join("unexpected").exists());
    }
    Ok(())
}

#[test]
fn codex_keeps_logical_cwd_and_refuses_redirected_or_missing_targets() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().canonicalize()?;
    let actual = home.join("项目文件");
    let other = home.join("不同目录");
    let logical = home.join("别名 '$' 目录");
    fs::create_dir(&actual)?;
    fs::create_dir(&other)?;
    fs::write(home.join("file"), "text")?;
    assert!(ManagedDirectory::capture(Path::new("relative")).is_err());
    assert!(ManagedDirectory::capture(&home.join("file")).is_err());
    assert!(ManagedDirectory::capture(&logical).is_err());
    std::os::unix::fs::symlink(&actual, &logical)?;
    let target = ManagedDirectory::capture(&logical)?;
    let command = target.command(
        &logical,
        ManagedProgram::Codex(r#"printf '%s' "$PWD" > result"#),
        true,
    )?;
    let run = || {
        Command::new("/bin/bash")
            .args(["--noprofile", "--norc", "-c", &format!("exec -l {command}")])
            .env_clear()
            .env("HOME", &home)
            .env("ZDOTDIR", &home)
            .env("TERM", "dumb")
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "en_US.UTF-8")
            .current_dir(&home)
            .stdin(Stdio::null())
            .output()
    };
    let result = run()?;
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        fs::read_to_string(actual.join("result"))?,
        logical.to_str().unwrap()
    );
    fs::remove_file(actual.join("result"))?;
    fs::remove_file(&logical)?;
    assert!(
        target
            .command(&logical, ManagedProgram::Codex("true"), true)
            .is_err()
    );
    assert_eq!(run()?.status.code(), Some(125));
    std::os::unix::fs::symlink(&other, &logical)?;
    assert!(
        target
            .command(&logical, ManagedProgram::Codex("true"), true)
            .is_err()
    );
    let result = run()?;
    assert_eq!(result.status.code(), Some(125), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("Codex目录已更改"));
    for directory in [actual, other, home] {
        assert!(!directory.join("result").exists());
    }
    Ok(())
}

#[test]
fn interactive_login_restores_module_after_profile_and_preserves_chpwd() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let dir = root.join("应用 '$project' 01");
    fs::create_dir(&dir)?;
    fs::write(root.join(".zprofile"), "export PROFILE_LOADED=yes\n")?;
    fs::write(
        root.join(".zshrc"),
        r#"builtin cd -- "$HOME"
chpwd() { export CHANGED_TO="$PWD"; }
"#,
    )?;
    let job = task(
        r#"[[ "$PROFILE_LOADED" = yes && "$CHANGED_TO" = "$PWD" && $# = 0 ]] && print -r -- "$PWD" > result"#,
    );
    let folder = fs::File::open(&dir)?;
    let result = prepare_shell(&root, &job, &dir, &folder, false)?
        .env_clear()
        .env("HOME", &root)
        .env("ZDOTDIR", &root)
        .env("TERM", "dumb")
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "en_US.UTF-8")
        .current_dir(&dir)
        .output()?;
    assert!(result.status.success(), "{result:?}");
    assert!(!root.join("result").exists());
    assert_eq!(
        fs::read_to_string(dir.join("result"))?.trim(),
        dir.to_str().unwrap()
    );
    Ok(())
}
#[test]
fn history_reopens_three_per_task() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let store = Store::new(root.join("state"));
    for i in 0..6 {
        let mut job = task("echo build");
        job.name = if i == 5 { "Test" } else { "Build" }.into();
        let text = if i == 5 {
            "OK".into()
        } else {
            format!("Run {i}")
        };
        store.record_task(
            &root,
            Record::new(
                job,
                Duration::from_secs(1),
                Ok(Completion {
                    status: i32::from(i != 5),
                    stopped: false,
                }),
                &text,
            ),
        )?;
    }
    let saved = Store::new(root.join("state")).task_history(&root)?;
    assert_eq!(
        saved.iter().map(|r| r.output.as_str()).collect::<Vec<_>>(),
        ["OK", "Run 4", "Run 3", "Run 2"]
    );
    assert_eq!(
        saved.iter().map(|r| r.status.unwrap()).collect::<Vec<_>>(),
        [0, 1, 1, 1]
    );
    assert!(store.task_history(&root.join("other"))?.is_empty());
    Ok(())
}

#[test]
fn task_log_maven_vue_and_file_uri_link_ranges() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let dir = root.join("app");
    fs::create_dir(&dir)?;
    let java = dir.join("服务 Main.java");
    let vue = dir.join("Page.vue");
    for path in [java.clone(), vue.clone(), dir.join("main.ts")] {
        fs::write(path, "")?;
    }
    let url = url::Url::from_file_path(&java).unwrap();
    let fragments = [
        format!("{}:[8,12]", java.display()),
        "main.ts(3,5)".into(),
        "app/main.ts:4:6".into(),
        "Page.vue (5:4)".into(),
        format!("{}:6:7", vue.display()),
        format!("{url}:9:13"),
    ];
    let [a, b, c, d, e, f] = &fragments;
    let output = format!(
        "\x1b[31m[ERROR]\x1b[0m {a} cannot find symbol\n{b}: error TS2322\n{c} - error TS2322\n[plugin vite:vue] {d}: invalid syntax\nfile: {e}\ne: {f} error"
    );
    let log = Log::parse(&output, &root, &dir);
    assert!(!log.text.contains('\x1b'));
    let expected = [
        ("服务 Main.java", 8, 12),
        ("main.ts", 3, 5),
        ("main.ts", 4, 6),
        ("Page.vue", 5, 4),
        ("Page.vue", 6, 7),
        ("服务 Main.java", 9, 13),
    ];
    assert_eq!(log.links.len(), expected.len());
    let units = log.text.encode_utf16().collect::<Vec<_>>();
    for ((link, (path, line, column)), fragment) in log.links.iter().zip(expected).zip(fragments) {
        assert_eq!(link.path, Path::new("app").join(path));
        assert_eq!((link.line, link.column), (line, column));
        assert_eq!(
            String::from_utf16(&units[link.range.clone()]).unwrap(),
            fragment
        );
    }
    Ok(())
}
#[test]
fn task_log_excludes_missing_external_and_dependency_paths() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let parent = temp.path().canonicalize()?;
    let root = parent.join("workspace");
    fs::create_dir_all(root.join("node_modules"))?;
    let outside = parent.join("outside.ts");
    fs::write(&outside, "")?;
    fs::write(root.join("node_modules/dep.ts"), "")?;
    std::os::unix::fs::symlink(&outside, root.join("linked.ts"))?;
    let output = format!(
        "{}:4:2\n../outside.ts:2:3\nlinked.ts:1:3\nmissing.ts:1:4\nnode_modules/dep.ts:5:6\nhttps://example.com/remote.ts:7:8",
        outside.display()
    );
    let log = Log::parse(&output, &root, &root);
    assert!(log.links.is_empty());
    assert_eq!(log.text, output);
    Ok(())
}
#[test]
fn task_log_clamps_crlf_and_surrogate_offsets() {
    let text = "first\r\n中😀text\r\n";
    for (line, column, expected) in [
        (2, 1, 7),
        (2, 3, 8),
        (2, 99, 14),
        (3, 1, 16),
        (usize::MAX, 1, 16),
    ] {
        let pos = Location {
            path: "fixture.ts".into(),
            line,
            column,
            range: 0..0,
        };
        assert_eq!(pos.caret(text), expected);
    }
}

#[test]
fn progress_carriage_return_and_unicode_lines_preserve_diagnostic_ranges() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    fs::write(root.join("源.ts"), "")?;
    let source = "预览\r\n新行\r😀e\u{301}\u{85}第四行\u{2028}下行\u{2029}结束";
    let output = "进度😀 90%\r源.ts:3:2\r源.ts:3:4\r\n源.ts:4:1\u{85}源.ts:5:1\u{2028}源.ts:6:1\u{2029}源.ts:6:30";
    let log = Log::parse(output, &root, &root);
    assert_eq!(log.text, output);
    assert_eq!(log.links.len(), 6);
    let units = output.encode_utf16().collect::<Vec<_>>();
    for (link, expected) in log.links.iter().zip([7, 9, 12, 16, 19, 21]) {
        assert_eq!(link.caret(source), expected);
        assert_eq!(
            String::from_utf16(&units[link.range.clone()]).unwrap(),
            format!("源.ts:{}:{}", link.line, link.column)
        );
    }
    Ok(())
}

#[test]
fn diagnostic_position_limits_match_source_grapheme_rules() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let file = "src/记录.ts";
    fs::create_dir(root.join("src"))?;
    fs::write(root.join(file), "")?;
    for (suffix, n, col) in [
        (":1:1234567890", 11, 1),
        (":1234567890", 0, 0),
        (":7:٠٢", 14, 1),
        (":123456789０", 0, 0),
        (":2:123456789０", 11, 1),
        (" (2, 6)0", 0, 0),
        (" (2, 6)", 16, 6),
        (" (2, 6)é", 16, 6),
        (":2:3\u{301}", 14, 1),
        (":2:", 11, 1),
        (":1:3X", 13, 3),
        (":1:3１", 14, 1),
        (":2:10️⃣", 16, 1),
        (":2:三", 13, 1),
        (":2:2超", 13, 2),
        (":2:2😀", 13, 2),
        (":2:2\u{200d}", 14, 1),
        (":0", 0, 0),
        (":2:[3,6]", 11, 1),
        (": [2,\t6]", 17, 6),
        (": [2:6]", 0, 0),
    ] {
        let raw = format!("{file}{suffix}");
        let log = Log::parse(&raw, &root, &root);
        assert_eq!(log.links.len(), usize::from(n > 0), "{raw}");
        if n > 0 {
            assert_eq!(log.links[0].range, 0..n, "{raw}");
            assert_eq!(log.links[0].column, col, "{raw}");
        }
    }
    for (c, count) in [
        ('\u{b}', 0),
        ('\u{c}', 0),
        ('\u{200b}', 0),
        ('\t', 1),
        ('\u{a0}', 1),
        ('\u{2002}', 1),
        ('\u{202f}', 1),
    ] {
        let raw = format!("{c}{file}:1");
        assert_eq!(Log::parse(&raw, &root, &root).links.len(), count, "{raw:?}");
    }
    Ok(())
}

#[test]
fn streamed_diagnostics_match_complete_tail_and_recheck_on_finish() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let name = root.join("中文.ts");
    fs::write(&name, "")?;
    let mut parser = LogParser::new(&root, &root);
    let bytes = "😀\r\n\x1b[31m中文.ts:3:2\x1b[0m\r\n中文.ts:4:1\u{2028}中文.ts:1:2".as_bytes();
    for end in 1..=bytes.len() {
        let snap = String::from_utf8_lossy(&bytes[..end]);
        assert_eq!(parser.update(&snap), Log::parse(&snap, &root, &root));
    }
    for start in 1..=bytes.len() {
        let snap = String::from_utf8_lossy(&bytes[start..]);
        assert_eq!(parser.update(&snap), Log::parse(&snap, &root, &root));
    }
    let snap = String::from_utf8_lossy(bytes);
    assert_eq!(parser.update(&snap).links.len(), 3);
    fs::remove_file(name)?;
    assert!(parser.finish(&snap).links.is_empty());
    Ok(())
}

#[test]
fn streaming_log_recomputes_partial_osc_and_utf16_after_a_roll() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    fs::write(root.join("a.ts"), "")?;
    let mut parser = LogParser::new(&root, &root);
    let raw = "前缀😀\r\n\x1b[33ma.ts:3:1\x1b[0m\n\x1b]0;broken\na.ts:4:2\x07a.ts:8:1\r\n\0e\u{301}\na.ts:1:4";
    for end in 0..=raw.len() {
        let snap = String::from_utf8_lossy(&raw.as_bytes()[..end]);
        assert_eq!(parser.update(&snap), Log::parse(&snap, &root, &root));
    }
    for i in 0..200 {
        // A ring buffer can discard bytes in the middle of a UTF-8 scalar.
        let suffix = String::from_utf8_lossy(&raw.as_bytes()[i % raw.len()..]);
        let snap = format!("{suffix}\na.ts:{i}:3\n尾部😀");
        let parsed = parser.update(&snap);
        assert_eq!(parsed, Log::parse(&snap, &root, &root));
        let complete = parsed.text.strip_suffix("尾部😀").unwrap();
        assert_eq!(
            parsed.complete_lines(),
            (complete, complete.encode_utf16().count())
        );
    }
    Ok(())
}
