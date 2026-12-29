"""Verify the nine workspace footprint scenarios using only a debug bundle."""
import os
import argparse
import fcntl
import resource
import statistics
import time
from pathlib import Path
import re
import subprocess
import tempfile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--cycles", type=int, default=1, help="repeat all nine stages in the same GUI process (1–50)")
cycles = parser.parse_args().cycles
if not 1 <= cycles <= 50:
    parser.error("cycles must be between 1 and 50")
app = Path(os.environ.get("WB_BUNDLE", "dist/BASIC-R.app")).resolve()
exe = app / "Contents/MacOS/BASIC-R"
expected = [
    ("idle-baseline", 0), ("first-workspace", 1), ("tasks", 1),
    ("markdown", 1), ("after-close", 0), ("restore-two", 2),
    ("activate-second", 2), ("switch-back", 2), ("after-closing-multiple", 0),
]
lockdir = Path(__file__).resolve().parents[1] / "target"
lockdir.mkdir(exist_ok=True)
with (lockdir / ".window-tests.lock").open("a") as lock, tempfile.TemporaryDirectory(prefix="Workbench benchmark ") as directory:
    fcntl.flock(lock, fcntl.LOCK_EX)
    home = Path(directory).resolve() / "profile"
    home.mkdir()
    env = dict(PATH="/usr/bin:/bin:/usr/sbin:/sbin", SHELL="/bin/zsh", LANG="en_US.UTF-8",
               HOME=str(home), CFFIXED_USER_HOME=str(home), ZDOTDIR=str(home),
               CODEX_HOME=str(home / "codex"), XDG_CONFIG_HOME=str(home / "config"),
               XDG_STATE_HOME=str(home / "state"), XDG_CACHE_HOME=str(home / "cache"),
               GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1",
               GIT_TERMINAL_PROMPT="0", WB_TEST_STATE=str(home / "workbench"))
    env["WB_BENCH_CYCLES"] = str(cycles)
    start = time.monotonic()
    result = subprocess.run([exe, "--workspace-benchmark", directory], env=env,
                            cwd=directory, text=True, timeout=60*cycles,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    duration = time.monotonic()-start
    print(result.stdout, end="")
    if (home / "codex").exists():
        raise SystemExit("Unexpected Codex activity in the workspace benchmark")
    result.check_returncode()
    if "ERROR " in result.stdout:
        raise SystemExit("Runtime error during workspace benchmark")
    rows = re.findall(r"^workspace-performance ([a-z-]+) ([\d.]+) MiB ([\d.]+) ms windows=(\d+)$",
                      result.stdout, re.MULTILINE)
    if [(name, int(n)) for name, _, _, n in rows] != expected*cycles:
        raise SystemExit("Unexpected workspace scenarios or window counts")
    if any(float(mib) <= 0 for _, mib, _, _ in rows):
        raise SystemExit("Invalid footprint")
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    print(f"Process tree CPU seconds {usage.ru_utime+usage.ru_stime:.2f}, elapsed {duration:.2f} s")
    for index,(name,_) in enumerate(expected):
        stages=rows[index::len(expected)]
        footprints=[float(row[1]) for row in stages]
        latencies=[float(row[2]) for row in stages]
        print(f"Stage {name} median={statistics.median(footprints):.2f} MiB "
              f"last-first={footprints[-1]-footprints[0]:+.2f} MiB "
              f"median={statistics.median(latencies):.2f} ms")
    if "Workspace benchmark complete" not in result.stdout or not re.search(
            r"M0 created=([1-9]\d*) released=\1 remaining=0", result.stdout):
        raise SystemExit("Workspace benchmark incomplete or surfaces still live")
