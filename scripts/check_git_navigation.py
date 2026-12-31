"""Open a disposable Git workspace for manual keyboard and accessibility checks.

The test does not send events. Quit the test instance after inspecting the UI.
A clean exit alone only verifies repository integrity and window diagnostics.
"""
import json
from pathlib import Path
import subprocess
import tempfile

import scratch
from check_release import ROOT, check_window_log
from install_local import APPLICATIONS, NAME, binary_path, verify


def fixture(home):
    project = home / "Git 导航验收"
    project.mkdir()
    profile = home / "Library/Application Support/dev.rustworkbench.app"
    profile.mkdir(parents=True)
    (profile / "config.ghostty").write_text(
        "confirm-close-surface = false\nquit-after-last-window-closed = true\n"
        "window-save-state = never\nenv = ISOLATED_BASIC_R=导航验收\n")
    (home / ".zshenv").write_text('export HOME="$ZDOTDIR"\n')
    (home / ".zshrc").write_text(
        '[[ "$ISOLATED_BASIC_R" == 导航验收 ]] || exit 1\nHISTFILE=/dev/null\nPS1="Git 验收 > "\n')
    env = dict(PATH="/usr/bin:/bin:/usr/sbin:/sbin", HOME=str(home), ZDOTDIR=str(home),
               LANG="en_US.UTF-8", SHELL="/bin/zsh", CFFIXED_USER_HOME=str(home),
               CODEX_HOME=str(home / "codex"), XDG_CONFIG_HOME=str(home / "config"),
               XDG_STATE_HOME=str(home / "state"), XDG_CACHE_HOME=str(home / "cache"),
               GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1",
               GIT_ALLOW_PROTOCOL="file", GHOSTTY_MAC_LAUNCH_SOURCE="app")
    file = project / "用例.txt"
    browser = dict(git_visible=True, opened=file.name, recent=[file.name],
                   terminals=[dict(id=0, directory=str(project), codex=False)])
    (profile / "workspaces.json").write_text(json.dumps(dict(
        version=1, layouts={}, recent=[str(project)], browsers={str(project): browser})))

    def git(*args):
        return subprocess.check_output(["/usr/bin/git", *args], cwd=project, env=env)

    git("init", "-qb", "main")
    git("config", "user.name", "BASIC-R Test")
    git("config", "user.email", "fixture@example.invalid")
    for i in range(3):
        file.write_text(f"记录 {i} 😀\n")
        git("add", "--", file.name)
        git("commit", "-qm", f"第 {i + 1} 次提交")
    git("branch", "验收分支", "HEAD~1")
    git("tag", "v1", "HEAD~2")
    file.write_text("临时内容\n")
    git("stash", "push", "-q", "-m", "本地草稿")
    file.write_text("已暂存\n")
    git("add", "--", file.name)
    file.write_text("未暂存\n")
    (project / "A {} 选择 😀.txt").write_text("保留完整路径\n")
    (project / "B.txt").write_text("第二个文件\n")

    def snapshot():
        return (git("rev-parse", "HEAD"), git("show-ref"), git("ls-files", "--stage", "-z"),
                git("status", "--porcelain=v1", "-z", "--untracked-files=all"),
                {p.name: p.read_bytes() for p in project.iterdir() if p.is_file()})

    return project, env, snapshot


def main():
    app = APPLICATIONS / NAME
    digest = verify(app)
    if subprocess.run(["/usr/bin/pgrep", "-x", NAME.removesuffix(".app")],
                      stdout=subprocess.DEVNULL).returncode != 1:
        raise SystemExit("Close BASIC-R before starting the isolated desktop check")
    run_check(ROOT, binary_path(app), digest)


def run_check(root, binary, digest):
    target = root / "target"
    target.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="git-navigation-", dir=target) as tmp, \
            scratch.active(root, Path(tmp)) as lease:
        inspect_workspace(Path(tmp), binary, digest, lease)


def inspect_workspace(home, binary, digest, lease):
    project, env, snapshot = fixture(home)
    before = snapshot()
    print(f"Isolated Git workspace {project}\nBASIC-R SHA-256 {digest}", flush=True)
    with (home / "app.log").open("wb") as log:
        subprocess.run([binary, project], cwd=home, env=env, pass_fds=(lease,),
                       stdout=log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, check=True)
    if before != snapshot():
        raise RuntimeError("Git HEAD, refs, index, status or worktree changed")
    check_window_log((home / "app.log").read_bytes())
    result = (f"{digest}\nHEAD, refs, index, status and files unchanged. "
              "No stale window errors. UI observations must be recorded separately.")
    print(result)


if __name__ == "__main__":
    main()
