"""Run eight real Codex processes in a disposable, signed-out Release profile.

Only synthetic histories are provisioned. No PTY receives any input. Sample
the application, excluding CLI processes, and verify exact IDs and tab notes.
"""
import argparse
import fcntl
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import statistics
import subprocess
import tempfile
import threading
import time

from check_release import ROOT, binary_path, check_exited, check_window_log, verify
from cli_history import named_sessions


class Reject(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        self.server.posts += 1
        self.send_error(403)


def sample_sessions(home):
    shells = {int(path.name.split("-")[1]) for path in home.glob("login-*")}
    groups = {}
    # Process names only. Never collect command lines or terminal output.
    rows = subprocess.check_output(["/bin/ps", "-axo", "pid=,ppid=,tty=,comm="], text=True)
    for row in rows.splitlines():
        fields = row.split(None, 3)
        if len(fields) == 4 and int(fields[1]) in shells and Path(fields[3]).name == "codex":
            groups[int(fields[0])] = fields[2]
    return shells, groups


def check(app, driver, base, seconds, server):
    home = base / "profile"
    project = base / "多会话 😀"
    profile = base / "codex"
    project.mkdir()
    profile.mkdir()
    prefix = home / "Library/Application Support/dev.rustworkbench.app"
    prefix.mkdir(parents=True)
    state = prefix / "workspaces.json"
    settings = ("confirm-close-surface = false\nquit-after-last-window-closed = false\n"
                "window-save-state = never\nenv = BASIC_R_CODEX_PROBE=1\n")
    (prefix / "config.ghostty").write_text(settings)
    (profile / "config.toml").write_text(f"""
model_provider = "local_test"
model = "gpt-5"
check_for_update_on_startup = false
cli_auth_credentials_store = "file"
[analytics]
enabled = false
[projects.{json.dumps(str(project),ensure_ascii=False)}]
trust_level = "trusted"
[model_providers.local_test]
name = "Local Test"
base_url = "http://127.0.0.1:{server.server_port}/v1"
wire_api = "responses"
requires_openai_auth = false
""")
    (home / ".zshenv").write_text('export HOME="$ZDOTDIR"\n')
    (home / ".zshrc").write_text(
        '[[ -t 0 && -t 1 && -n "$BASIC_R_CODEX_PROBE" && "$HOME" -ef "$ZDOTDIR" ]] || return\n'
        '[[ "$CODEX_HOME" -ef "$HOME/../codex" ]] || exit 83\n'
        'print -r -- "$TTY" > "$HOME/login-$$"\n'
        'print -r -- "$$" > "$HOME/started"\n')
    env = dict(PATH="/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
               HOME=str(home), CFFIXED_USER_HOME=str(home), ZDOTDIR=str(home),
               LANG="en_US.UTF-8", SHELL="/bin/zsh", CODEX_HOME=str(profile),
               XDG_CONFIG_HOME=str(home / "config"), XDG_STATE_HOME=str(home / "state"),
               XDG_CACHE_HOME=str(home / "cache"), GIT_CONFIG_GLOBAL="/dev/null",
               GIT_CONFIG_NOSYSTEM="1", GIT_TEMPLATE_DIR="", GIT_ALLOW_PROTOCOL="file",
               GIT_TERMINAL_PROMPT="0", HTTP_PROXY="http://127.0.0.1:9",
               HTTPS_PROXY="http://127.0.0.1:9", NO_PROXY="127.0.0.1,localhost")
    ids = named_sessions(profile, project, env, count=8)
    tabs = [dict(id=i, directory=str(project), codex=True, session=session, note=f"备注{i}中文😀")
            for i, session in enumerate(ids)]
    state.write_text(json.dumps(dict(version=1, layouts={}, recent=[str(project)],
                                    browsers={str(project): dict(terminals=tabs, terminal=3)})))
    env.update(GHOSTTY_MAC_LAUNCH_SOURCE="app", RELEASE_DRIVER_SECONDS=str(seconds))
    seen = []
    start = time.monotonic()
    with tempfile.TemporaryFile() as log:
        with subprocess.Popen([driver, binary_path(app), project], env=env, cwd=home, stderr=log) as p:
            while p.poll() is None:
                elapsed = time.monotonic() - start
                shells, sessions = sample_sessions(home)
                if len(sessions) == 8 or (seen and elapsed < seconds - 1):
                    seen.append((elapsed, shells, sessions))
                    print(f"Codex elapsed={elapsed:.1f} shells={len(shells)} ttys={len(set(sessions.values()))} sessions={len(sessions)}", flush=True)
                time.sleep(.5 if not seen else min(5, seconds / 10))
        log.seek(0)
        data = log.read()
        print(data.decode(errors="replace"), flush=True)
    check_window_log(data)
    if p.returncode or server.posts:
        raise RuntimeError(f"Driver exit {p.returncode}, unexpected submissions {server.posts}")
    if (len(seen) < 2 or seen[-1][0] - seen[0][0] < seconds - 10 or
            any(len(shells) != 8 or len(terms) != 8 or len(set(terms.values())) != 8 or
                "??" in terms.values() or terms != seen[0][2] for _, shells, terms in seen)):
        raise RuntimeError("Could not verify eight stable, independent sessions")
    for pid in seen[0][1] | set(seen[0][2]):
        check_exited(pid)
    saved = json.loads(state.read_text())["browsers"][str(project)]
    actual = [{k: row.get(k) for k in tabs[0]} for row in saved["terminals"]]
    if tabs != actual or saved["terminal"] != 3:
        raise RuntimeError("Session identity, note, order or active tab was not preserved")
    samples = [tuple(map(float, fields)) for fields in re.findall(
        rb"Release sample elapsed=([\d.]+) rss=(\d+) footprint=(\d+) fds=(\d+) cpu_s=([\d.]+)", data)]
    steady = [row for row in samples if row[0] >= 10]
    if len(steady) < 2:
        raise RuntimeError("Insufficient steady-state samples")
    first, last = steady[0], steady[-1]
    cpu = 100 * (last[4] - first[4]) / (last[0] - first[0])
    print(f"Codex steady n={len(steady)} CPU={cpu:.3f}% median={statistics.median(r[2] for r in steady)/2**20:.2f} MiB "
          f"delta={(last[2]-first[2])/2**20:.2f} MiB fd_delta={last[3]-first[3]:g} "
          "notes=true clean_exit=true submissions=0", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    parser.add_argument("--seconds", type=int, default=300)
    args = parser.parse_args()
    if not 20 <= args.seconds <= 86400:
        parser.error("duration must be 20–86400 seconds")
    app = args.app.absolute()
    digest = verify(app)
    (ROOT / "target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="BASIC-R Codex ") as tmp, (ROOT / "target/.window-tests.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        base = Path(tmp).resolve()
        driver = base / "release-launch"
        subprocess.run(["/usr/bin/clang", "-fobjc-arc", "-Wall", "-Werror", "-framework", "AppKit",
                        str(ROOT / "scripts/release-launch.m"), "-o", driver], check=True)
        with ThreadingHTTPServer(("127.0.0.1", 0), Reject) as server:
            server.posts = 0
            worker = threading.Thread(target=server.serve_forever, daemon=True)
            worker.start()
            try:
                check(app, driver, base, args.seconds, server)
            finally:
                server.shutdown()
                worker.join()
        if verify(app) != digest:
            raise RuntimeError("Release changed during the test")


if __name__ == "__main__":
    main()
