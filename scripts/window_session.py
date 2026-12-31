"""Keep an isolated UI test's app available between launches."""
from contextlib import ExitStack
import fcntl
import re

from cleanup import ROOT, locked


def git_window_timeout(output):
    """Report the last window state before a missing capture hides the cause."""
    failure = re.search(r"^Git (activation|reveal) timeout step=(\d+)$", output, re.M)
    if not failure:
        return None
    if failure[1] == "reveal":
        return failure[0]
    # The driver counts finished steps. The probe reports the step under test.
    step = int(failure[2]) + 1
    samples = re.findall(
        rf"^Git switch n={step} retry=\d+ active=(?:true|false) loading=(?:true|false)\b",
        output[:failure.start()], re.M)
    return f"{failure[0]} ({samples[-1]})" if samples else failure[0]


def failure_detail(output):
    """Attach a failed step to a downstream PID, capture or marker error."""
    for line in reversed(output.splitlines()):
        # Limit the description to the probe state, not the document or error text.
        step = re.match(r"^[A-Za-z -]+ (?:timeout|timed out|failed) step=\d+(?: active=(?:true|false))?", line)
        if step:
            return f" ({step[0]})"
        if re.search(r"valid=false|Window style (?:step|menus)|Assertion failed", line, re.I):
            return f" ({line[:160]})"
    return ""


def capture_group(options):
    """Return the producer of the snapshots for one --all probe, if any."""
    if options.get("parent_sheet"):
        return None  # ClipHost uses the clipboard fixture without its captures.
    if options.get("catalog") == "quit-review":
        return "quit-review"
    if options.get("kitty") is True:
        return "kitty"
    if options.get("foreground") is True:
        return "git-foreground"
    services = options.get("service_splits")
    if services is True or services == "layout":
        return "service-splits"
    if services in ("timeout", "history"):
        return f"service-{services}"
    phase = options.get("cli_history")
    if phase in ("initial", "reopen"):
        return f"cli-history-{phase}"
    for flag in (
        "reviewshots", "history", "pickers", "gitlists", "typography", "gitdraft",
        "diagnostics", "clip", "strip", "viewer", "tree", "drag_tree", "outline",
        "syntax", "task_log", "search", "appearance", "readonly", "panel",
        "ordinary", "styles", "splits", "quick", "editing", "manual_cli", "cli_recovery",
    ):
        if options.get(flag):
            return flag.replace("_", "-")
    return "files" if options.get("file_ui") else None


def window_session(executable, root=ROOT, *, related=()):
    # Coordinate acquisition with publication and cleanup. lsof observes the
    # open file while the suite waits for focus and when no child is running.
    # Never hold the publication lock while waiting for a different suite.
    with ExitStack() as session:
        with locked(root / "dist"):
            for path in (executable, *related):
                session.enter_context(path.open("rb"))
        target = root / "target"
        target.mkdir(exist_ok=True)
        lock = session.enter_context((target / ".window-tests.lock").open("a"))
        fcntl.flock(lock, fcntl.LOCK_EX)
        return session.pop_all()
