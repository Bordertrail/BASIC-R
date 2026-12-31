"""Keep an isolated UI test's app available between launches."""
from contextlib import ExitStack
import fcntl

from cleanup import ROOT, locked


def window_session(executable, root=ROOT):
    # Coordinate acquisition with publication and cleanup. lsof observes the
    # open file while the suite waits for focus and when no child is running.
    # Never hold the publication lock while waiting for a different suite.
    with ExitStack() as session:
        with locked(root / "dist"):
            session.enter_context(executable.open("rb"))
        target = root / "target"
        target.mkdir(exist_ok=True)
        lock = session.enter_context((target / ".window-tests.lock").open("a"))
        fcntl.flock(lock, fcntl.LOCK_EX)
        return session.pop_all()
