"""Run an unmodified BASIC-R release in a disposable profile on a Mac desktop."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

from install_local import NAME, binary_path, install, verify
from window_session import window_session

ROOT = Path(__file__).resolve().parents[1]


def check_window_log(data):
    # A successful process exit does not prove an input target survived
    # delivery. In particular, a popup may close from inside its own handler.
    error = re.search(rb"^ERROR\s+.*window not found[^\r\n]*", data, re.M)
    if error:
        raise RuntimeError(error.group().decode("utf-8", errors="replace"))


def check_exited(pid):
    for _ in range(100):
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return
        time.sleep(.05)
    raise RuntimeError(f"Test shell {pid} outlived the release")


SOAK_STARTUP = r"""
[[ -t 0 && -t 1 && -n "$ISOLATED_BASIC_R" && -n "$TTY" ]] || return
zmodload zsh/zselect || return
zmodload zsh/datetime || return
printf '%s\n' "$$" "$PWD" "$GHOSTTY_BIN_DIR" "$GHOSTTY_RESOURCES_DIR" \
    "$ISOLATED_BASIC_R" "$TTY" > "$ZDOTDIR/login-$$"
print -r -- "$$" > "$ZDOTDIR/started"
integer count=0 line
while true; do
    (( ++count ))
    before=$EPOCHREALTIME
    for (( line=1; line<=32; ++line )); do
        printf '终端 %s · %d / %02d · %s · e\u0301 😀\n' "$$" "$count" "$line" "$PWD"
    done
    print -r -- "$count $before $EPOCHREALTIME" >> "$ZDOTDIR/heartbeat-$$"
    zselect -t 100 || true
done
"""


def release_environment(fields, app):
    """AppKit may use /var and /private/var for the same bundle."""
    if len(fields) != 3 or fields[2] != "本机测试":
        return False
    try:
        for source, target in zip(fields[:2], (binary_path(app).parent, app / "Contents/Resources/ghostty")):
            path = Path(source)
            if (not path.is_absolute() or not target.is_dir()
                    or path.resolve(strict=True) != target.resolve(strict=True)):
                return False
    except (OSError, ValueError, RuntimeError):
        return False
    return True


def verify_terminals(home, app, folders, seconds):
    """Verify each restored PTY, not just the currently selected one."""
    expected = {str(folder) for folder in folders}
    ttys, pids, counts = set(), set(), []
    logs = sorted(home.glob("login-*"))
    interrupted = []
    for log in logs:
        lines = log.read_text().splitlines()
        pid = int(lines[0])
        if pid <= 1 or log.name != f"login-{pid}" or pid in pids:
            raise RuntimeError(f"Invalid shell record {log.name}")
        check_exited(pid)
        pids.add(pid)
        if (len(lines) != 6 or lines[1] not in expected
                or not release_environment(lines[2:5], app)
                or not lines[5].startswith("/dev/tty") or lines[5] in ttys):
            raise RuntimeError(f"Terminal identity or environment mismatch in {log.name}")
        ttys.add(lines[5])
        expected.remove(lines[1])
        heart = home / f"heartbeat-{pid}"
        samples = [line.split() for line in heart.read_text().splitlines()]
        beats = [int(number) for number, _, _ in samples]
        times = [(float(start), float(end)) for _, start, end in samples]
        if times:
            writes = [end-start for start, end in times]
            sleeps = [b[0]-a[1] for a, b in zip(times, times[1:])]
            print(f"Release PTY {pid} cycles={len(beats)} span={times[-1][1]-times[0][0]:.3f} "
                  f"max_write={max(writes):.3f} max_wait={max(sleeps, default=0):.3f} "
                  f"waits_over_1.5s={sum(s > 1.5 for s in sleeps)}", flush=True)
        if len(beats) < max(2, seconds * .8) or beats != list(range(1, len(beats) + 1)):
            interrupted.append(f"{log.name} after {len(beats)} cycles")
        counts.append(len(beats))
        log.unlink()
        heart.unlink()
    if expected or list(home.glob("heartbeat-*")):
        raise RuntimeError(f"Missing or unexpected Shell, unreported folders {sorted(expected)}")
    if interrupted:
        raise RuntimeError("Missing or interrupted shell output in " + ", ".join(interrupted))
    print(f"Release soak shells={len(pids)} ttys={len(ttys)} cycles={min(counts)}..{max(counts)} "
          f"lines={sum(counts)*32} remaining=0", flush=True)


def run(driver, app, home, project, kind, seconds=0, *, selected=0):
    binary = binary_path(app)
    prefix = home / "Library/Application Support/dev.rustworkbench.app"
    prefix.mkdir(parents=True, exist_ok=True)
    state = prefix / "workspaces.json"
    config = prefix / "config.ghostty"
    settings = ("confirm-close-surface = false\nquit-after-last-window-closed = false\n"
                "window-save-state = never\nenv = ISOLATED_BASIC_R=本机测试\n")
    if kind == "reopen":
        # Do not repair the very file whose survival we want to check.
        if config.read_bytes() != settings.encode():
            raise RuntimeError("Configuration changed before reopening the project")
    else:
        config.write_text(settings)
    marker = home / "started"
    # A project Shell is selected even after a desktop restart. Do not
    # provision Codex tabs or read the user's shell startup files.
    (home / ".zshenv").write_text('export HOME="$ZDOTDIR"\n')
    (home / ".zshrc").write_text(
        '[[ -t 0 && -t 1 && -n "$ISOLATED_BASIC_R" ]] || return\n'
        'printf "%s\\n" "$$" "$PWD" "$GHOSTTY_BIN_DIR" "$GHOSTTY_RESOURCES_DIR" '
        '"$ISOLATED_BASIC_R" > "$ZDOTDIR/started"\n')
    env = dict(PATH="/usr/bin:/bin:/usr/sbin:/sbin", HOME=str(home), ZDOTDIR=str(home),
               LANG="en_US.UTF-8", SHELL="/bin/zsh", CFFIXED_USER_HOME=str(home),
               CODEX_HOME=str(home / "codex"), XDG_CONFIG_HOME=str(home / "config"),
               XDG_STATE_HOME=str(home / "state"), XDG_CACHE_HOME=str(home / "cache"),
               GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1",
               GHOSTTY_RESOURCES_DIR=str(home / "foreign"), GHOSTTY_BIN_DIR=str(home / "wrong"))
    folders = [project]
    if seconds:
        if kind == "ordinary":
            raise ValueError("The soak scenario requires a project")
        for i in range(1, 8):
            folder = project / f"独立目录 {i} 😀"
            folder.mkdir(exist_ok=True)
            folders.append(folder)
        env["RELEASE_DRIVER_SECONDS"] = str(seconds)
        (home / ".zshrc").write_text(SOAK_STARTUP)
    if kind == "ordinary":
        args = ["--working-directory=" + str(project), "-e", "/bin/sh", "-c",
                'test -t 0 && test -t 1 && printf "%s\\n" "$$" "$PWD" "$GHOSTTY_BIN_DIR" '
                '"$GHOSTTY_RESOURCES_DIR" "$ISOLATED_BASIC_R" > "$1"; exec /bin/cat',
                "release", str(marker)]
    else:
        env["GHOSTTY_MAC_LAUNCH_SOURCE"] = "app"
        args = []
        if kind == "project":
            args = [str(project)]
            state.write_text(json.dumps(dict(version=1, layouts={}, recent=[str(project)],
                browsers={str(project): dict(opened="文档.md", recent=["文档.md"], terminal=selected,
                    terminals=[dict(id=i, directory=str(folder), codex=False)
                               for i, folder in enumerate(folders)])})))
    print(f"Launching {kind} in fresh child", flush=True)
    with tempfile.TemporaryFile() as log:
        try:
            p = subprocess.run([driver, binary, *args], cwd=home, env=env,
                               stderr=log, timeout=seconds+65)
        finally:
            log.seek(0)
            diagnostics = log.read()
            sys.stderr.buffer.write(diagnostics)
            sys.stderr.buffer.flush()
    if marker.is_file() and seconds:
        verify_terminals(home, app, folders, seconds)
        marker.unlink()
    elif marker.is_file():
        lines = marker.read_text().splitlines()
        check_exited(int(lines[0]))
        if len(lines) != 5 or lines[1] != str(project) or not release_environment(lines[2:], app):
            raise RuntimeError(f"Incorrect {kind} terminal environment: {lines[1:]}")
        marker.unlink()
    else:
        p.check_returncode()
        raise RuntimeError(f"{kind} shell failed to report a terminal")
    p.check_returncode()
    check_window_log(diagnostics)
    if config.read_text() != settings or (home / "codex").exists():
        raise RuntimeError("Unexpected configuration or Codex state change")
    if kind != "ordinary":
        current = json.loads(state.read_text())
        browser = current["browsers"][str(project)]
        if (current.get("open_projects") or current.get("at_quit") != [str(project)]
                or current.get("recent") != [str(project)] or browser.get("opened") != "文档.md"
                or [(tab["id"], tab["directory"], tab["codex"]) for tab in browser["terminals"]]
                != [(i, str(folder), False) for i, folder in enumerate(folders)]):
            raise RuntimeError(f"{kind} workspace failed to persist correctly")
    print(f"Release {kind} tty=true resources=true config=true clean_exit=true", flush=True)


def check_restored_state(state, project, selected, checkpoint=None):
    contents = state.read_bytes()
    active = json.loads(contents)["browsers"][str(project)]["terminal"]
    if active != selected:
        raise RuntimeError(f"Selected tab changed: {selected} -> {active}")
    if checkpoint is not None and (checkpoint.samefile(state) or checkpoint.read_bytes() != contents):
        raise RuntimeError("Candidate failed to preserve a separate workspace checkpoint")


def check_rollback(driver, project, previous, candidate):
    """Run both releases twice, reusing only the test workspace and the actual rollback."""
    sources = (previous, candidate)
    digests = tuple(map(verify, sources))
    if digests[0] == digests[1]:
        raise ValueError("A rollback needs two distinct releases")
    base = project.parent
    apps = base / "Applications"
    apps.mkdir()
    target = apps / NAME
    marker = apps / "BASIC.app" / "untouched"
    marker.parent.mkdir()
    marker.write_bytes(b"original")
    document = project / "文档.md"
    text = document.read_bytes()
    archive = base / "dist/rollback"
    home = base / "workspace"
    data = home / "Library/Application Support/dev.rustworkbench.app"
    state = data / "workspaces.json"
    checkpoint = data / "workspaces.last-good.json"

    def profile():
        return tuple(p.read_bytes() if p.exists() else None
                     for p in (state, checkpoint, data / "config.ghostty"))

    installed = backup = None
    selected = 5  # Defaulting to the first tab must not look like successful restoration.
    for step, index in enumerate((0, 1, 0, 1), 1):
        source = sources[index] if step <= 2 else backup
        before = profile()
        installed, backup = install(source, apps, archive, installed)
        if installed != digests[index] or verify(target) != installed or before != profile():
            raise RuntimeError(f"Unexpected build or profile change at install {step}")
        copies = list(archive.glob("build-*/" + NAME))
        if step == 1:
            if copies or backup is not None:
                raise RuntimeError("Unexpected backup on first installation")
        elif copies != [backup] or verify(backup) != digests[1 - index]:
            raise RuntimeError(f"Expected exactly one usable rollback at install {step}")
        run(driver, target, home, project, "project" if step == 1 else "reopen", 6, selected=selected)
        check_restored_state(state, project, selected, checkpoint if index == 1 else None)
        if (marker.read_bytes() != b"original" or document.read_bytes() != text
                or verify(target) != installed or any(data.glob("recovery-*"))):
            raise RuntimeError(f"Workspace, document or application changed at launch {step}")
        print(f"Rollback launch {step}: tabs=8 selected={selected} build={installed[:12]}", flush=True)
    if tuple(map(verify, sources)) != digests:
        raise RuntimeError("Source releases changed during rollback tests")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--soak", type=int, default=0, metavar="SECONDS",
                      help="exercise eight independent project PTYs and verify them again after relaunch")
    mode.add_argument("--rollback-from", type=Path, metavar="PREVIOUS",
                      help="install, upgrade, roll back and upgrade again in a temporary Applications folder")
    args = parser.parse_args()
    if args.soak and not 5 <= args.soak <= 86400:
        parser.error("--soak requires a duration from 5 to 86400 seconds")
    app = args.app.absolute()
    digest = verify(app)
    previous = args.rollback_from.absolute() if args.rollback_from else None
    related = (binary_path(previous),) if previous else ()
    # Wait for the desktop before allocating any staging files.
    with window_session(binary_path(app), related=related), tempfile.TemporaryDirectory(
            prefix="BASIC-R Release ") as tmp:
        base = Path(tmp).resolve()
        driver = base / "release-launch"
        subprocess.run(["/usr/bin/clang", "-fobjc-arc", "-Wall", "-Werror", "-framework", "AppKit",
                        str(ROOT / "scripts/release-launch.m"), "-o", driver], check=True)
        project = base / "测试 项目😀"
        project.mkdir()
        document = project / "文档.md"
        contents = "# 安装验证\n中文、组合 e\u0301 与 Emoji 🎉\n"
        document.write_text(contents)
        if previous:
            check_rollback(driver, project, previous, app)
            print("Release upgrade, rollback and second upgrade verified", flush=True)
            return
        for kind in ("ordinary", "project", "reopen"):
            if verify(app) != digest:
                raise RuntimeError("Release changed during test")
            duration = {"ordinary": 0, "project": args.soak, "reopen": min(8, args.soak)}[kind]
            run(driver, app, base / ("shell" if kind == "ordinary" else "workspace"), project, kind, duration)
        if verify(app) != digest:
            raise RuntimeError("Release changed at exit")
        if document.read_text() != contents:
            raise RuntimeError("Release changed the project")
        print(f"Release three launches verified SHA-256 {digest}", flush=True)


if __name__ == "__main__":
    main()
