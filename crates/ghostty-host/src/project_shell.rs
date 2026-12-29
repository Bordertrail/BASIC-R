use std::{ffi::CString, path::Path};

fn command(path: &Path, original: Option<&str>) -> Option<CString> {
    let quote = |s: &str| format!("'{}'", s.replace(char::from(39), r#"'"'"'"#));
    let path = path.to_str()?;
    if !super::safe_line(path) || original.is_some_and(|v| v.chars().any(char::is_control)) {
        return None;
    }
    let restore = original
        .map(|v| format!("RUSTWORKBENCH_ORIGINAL_ZDOTDIR={} ", quote(v)))
        .unwrap_or_default();
    CString::new(format!(
        "/usr/bin/env -u RUSTWORKBENCH_ORIGINAL_ZDOTDIR {restore}ZDOTDIR={} /bin/zsh -il",
        quote(path)
    ))
    .ok()
}

pub(super) fn isolated() -> bool {
    #[cfg(debug_assertions)]
    return std::env::var_os("WB_MANUAL_CLI").is_some()
        || std::env::var_os("WB_PROJECT_EXIT").is_some();
    #[cfg(not(debug_assertions))]
    false
}
pub(super) fn bundled(_smoke: bool) -> Option<CString> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.parent()?.join("Resources/project-shell");
    if !dir.join(".zshenv").is_file() {
        return None;
    }
    let original = std::env::var_os("ZDOTDIR")
        .map(|s| s.into_string())
        .transpose()
        .ok()?;
    let result = command(&dir, original.as_deref())?;
    #[cfg(debug_assertions)]
    if _smoke && isolated() {
        let home = original.as_deref()?;
        // login(1) may reset HOME. Restore the isolated shell's HOME and
        // ZDOTDIR explicitly before zsh reads its interactive configuration.
        let literal = home.replace(char::from(39), r#"'"'"'"#);
        return CString::new(format!(
            "/usr/bin/env HOME='{literal}' {}",
            result.to_str().ok()?
        ))
        .ok();
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        process::{Command, Stdio},
    };
    #[test]
    fn color_only_for_codex() -> std::io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().canonicalize()?;
        let dir = home.join("project's shell");
        let original = home.join("用户 '配置");
        fs::create_dir(&dir)?;
        fs::create_dir(&original)?;
        fs::write(
            dir.join(".zshenv"),
            include_str!("../../../resources/project-shell/.zshenv"),
        )?;
        fs::write(
            original.join(".zshenv"),
            "print -r -- loaded >> \"$HOME/env-read\"\n",
        )?;
        let probe = home.join("codex");
        fs::write(
            &probe,
            r#"#!/bin/sh
printf '%s\n' "${NO_COLOR-unset}" "$TERM" "$COLORTERM" "$@" > "$HOME/received"
"#,
        )?;
        fs::set_permissions(&probe, fs::Permissions::from_mode(0o700))?;
        let script = command(&dir, original.to_str())
            .unwrap()
            .into_string()
            .unwrap();
        let run = |input: &str| -> std::io::Result<()> {
            use std::io::Write;
            let mut child = Command::new("/bin/sh")
                .args(["-c", &script])
                .env_clear()
                .env("HOME", &home)
                .env("PATH", format!("{}:/usr/bin:/bin", home.display()))
                .env("TERM", "dumb")
                .env("COLORTERM", "original")
                .env("NO_COLOR", "1")
                .stdin(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            child.stdin.take().unwrap().write_all(input.as_bytes())?;
            let out = child.wait_with_output()?;
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            Ok(())
        };
        fs::write(original.join(".zprofile"), "export PATH=\"$HOME:$PATH\"\n")?;
        run(r#"codex resume "two words"
printf '%s\n' "$NO_COLOR" "$TERM" "$COLORTERM" > "$HOME/after"
exit
"#)?;
        assert_eq!(
            fs::read_to_string(home.join("received"))?,
            "unset\nxterm-256color\ntruecolor\n-c\ntui.status_line=[\"session-id\",\"thread-name\",\"model-with-reasoning\"]\nresume\ntwo words\n"
        );
        assert_eq!(
            fs::read_to_string(home.join("after"))?,
            "1\ndumb\noriginal\n"
        );
        assert_eq!(fs::read_to_string(home.join("env-read"))?, "loaded\n");
        fs::write(
            original.join(".zshrc"),
            "function codex { print custom > \"$HOME/custom\"; }\n",
        )?;
        run("codex\nexit\n")?;
        assert_eq!(fs::read_to_string(home.join("custom"))?, "custom\n");
        Ok(())
    }
}
