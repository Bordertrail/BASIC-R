"""Verify the nine workspace footprint scenarios using only a debug bundle."""
import os
import argparse
import resource
import statistics
import time
from pathlib import Path
import re
import subprocess
import tempfile
from window_session import window_session

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--cycles", type=int, default=1, help="repeat all nine stages in the same GUI process (1–50)")
parser.add_argument("--settle", type=int, default=0, help="observe native views after the last close for 0–180 seconds")
args = parser.parse_args()
cycles = args.cycles
if not 1 <= cycles <= 50:
    parser.error("cycles must be between 1 and 50")
if not 0 <= args.settle <= 180:
    parser.error("settle must be between 0 and 180")
app = Path(os.environ.get("WB_BUNDLE", "dist/BASIC-R.app")).resolve()
exe = app / "Contents/MacOS/BASIC-R"
expected = [
    ("idle-baseline", 0), ("first-workspace", 1), ("tasks", 1),
    ("markdown", 1), ("after-close", 0), ("restore-two", 2),
    ("activate-second", 2), ("switch-back", 2), ("after-closing-multiple", 0),
]
with window_session(exe), tempfile.TemporaryDirectory(prefix="Workbench benchmark ") as directory:
    home = Path(directory).resolve() / "profile"
    home.mkdir()
    env = dict(PATH="/usr/bin:/bin:/usr/sbin:/sbin", SHELL="/bin/zsh", LANG="en_US.UTF-8",
               HOME=str(home), CFFIXED_USER_HOME=str(home), ZDOTDIR=str(home),
               CODEX_HOME=str(home / "codex"), XDG_CONFIG_HOME=str(home / "config"),
               XDG_STATE_HOME=str(home / "state"), XDG_CACHE_HOME=str(home / "cache"),
               GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1",
               GIT_TERMINAL_PROMPT="0", WB_TEST_STATE=str(home / "workbench"))
    env["WB_BENCH_CYCLES"] = str(cycles)
    env["WB_BENCH_SETTLE"] = str(args.settle)
    start = time.monotonic()
    result = subprocess.run([exe, "--workspace-benchmark", directory], env=env,
                            cwd=directory, text=True, timeout=60*cycles + args.settle,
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
    counts = r" windows=(\d+) terminals=(\d+) previews=(\d+) views=(\d+) layers=(\d+)$"
    live = re.findall(r"^workspace-live ([a-z-]+)" + counts, result.stdout, re.MULTILINE)
    if [r[0] for r in live] != [r[0] for r in rows]:
        raise SystemExit("Missing native object samples")
    for (_, windows, terminals, previews, views, layers), (stage, visible) in zip(live, expected*cycles):
        if (min(map(int, (windows, terminals, views, layers))) < visible
                or (stage == "markdown" and not int(previews))):
            raise SystemExit(f"Native objects not observed during {stage}")
    if args.settle:
        settled = re.findall(
            r"^workspace-settle (\d+)s ([\d.]+) MiB" + counts,
            result.stdout, re.MULTILINE)
        times = sorted({1, *range(5, args.settle + 1, 5), args.settle})
        if [int(r[0]) for r in settled] != times or any(float(r[1]) <= 0 for r in settled):
            raise SystemExit("Missing post-close memory samples")
        if any(map(int, settled[-1][2:])):
            raise SystemExit(f"Native objects still alive after {args.settle}s: {settled[-1][2:]}")
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    print(f"Process tree CPU seconds {usage.ru_utime+usage.ru_stime:.2f}, elapsed {duration:.2f} s")
    for index,(name,_) in enumerate(expected):
        stages=rows[index::len(expected)]
        footprints=[float(row[1]) for row in stages]
        latencies=[float(row[2]) for row in stages]
        print(f"Stage {name} median={statistics.median(footprints):.2f} MiB "
              f"last-first={footprints[-1]-footprints[0]:+.2f} MiB "
              f"median={statistics.median(latencies):.2f} ms")
    # One initial workspace and two independently restored workspaces.
    surfaces = 3 * cycles
    if ("Workspace benchmark complete" not in result.stdout
            or result.stdout.splitlines().count(
                f"M0 created={surfaces} released={surfaces} remaining=0") != 1):
        raise SystemExit("Workspace benchmark incomplete or surfaces still live")
