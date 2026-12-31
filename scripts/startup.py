"""Measure an instrumented release build in a disposable project."""
import argparse
from bisect import bisect_right
from collections import Counter
import math
import os
from pathlib import Path
from window_session import window_session
import re
import statistics
import subprocess
import tempfile
import time


def distribution(label, values):
    ordered = sorted(values)
    if not ordered or not all(map(math.isfinite, ordered)):
        raise RuntimeError(f"Missing or invalid {label} values")
    p95 = ordered[math.ceil(.95 * len(ordered)) - 1]
    print(f"{label} n={len(ordered)} median={statistics.median(ordered):.3f} "
          f"p95={p95:.3f} max={ordered[-1]:.3f}", end="")
    return p95


def in_scroll_window(a, b):
    # Keep the entire interval if it overlaps the measured 30 seconds.
    return b > 500 and a < 30500


def heartbeat_report(records, zero, surfaces):
    """Correlate long IOSurface gaps with completed probes on the same host clock."""
    paths = {"gcd": [], "cf": []}
    for record in records:
        try:
            path = record["path"]
            start, end = (round((float(record[k]) - zero) * 1000, 4) for k in ("sent", "ran"))
            ms = float(record["ms"])
        except (KeyError, ValueError) as error:
            raise RuntimeError("Incomplete heartbeat record") from error
        # The probe allows at most one outstanding block per path. Validate
        # the reported delay against the independently rounded timestamps.
        if (path not in paths or not all(map(math.isfinite, (start, end, ms)))
                or ms < 0 or end < start or abs(end - start - ms) > .0003
                or (paths[path] and start < paths[path][-1][1])):
            raise RuntimeError(f"Invalid {path} heartbeat timing")
        paths[path].append((start, end, ms))

    stalls = [(a, b) for a, b in zip(surfaces, surfaces[1:])
              if in_scroll_window(a, b) and round(b-a, 4) > 100]
    covered = bool(surfaces) and surfaces[0] <= 500 and surfaces[-1] >= 30500
    print(f"surface gaps over100={len(stalls)} combined_ms={sum(b-a for a,b in stalls):.3f} "
          f"coverage={'full' if covered else 'incomplete'}")
    overlaps = {}
    for path, raw in paths.items():
        measured = [(x, y, ms) for x, y, ms in raw if in_scroll_window(x, y)]
        if not measured:
            print(f"heartbeat {path} unavailable raw_n={len(raw)}")
            continue
        # One stall can contain multiple probes. Count a stall only once and
        # require >20ms of continuous overlap with one probe, not a sum.
        shared = [max(0., round(max(min(b, y) - max(a, x) for x, y, _ in measured), 4))
                  for a, b in stalls]
        overlaps[path] = shared
        durations = sorted(ms for _, _, ms in measured)
        ratio = f"{sum(v > 20 for v in shared)}/{len(stalls)}" if stalls else "none"
        distribution("heartbeat " + path, durations)
        print(f" p99={durations[math.ceil(.99*len(durations))-1]:.3f} "
              f"over20={sum(ms > 20 for ms in durations)} over100={sum(ms > 100 for ms in durations)} "
              f"surface_gaps_overlap_gt20={ratio} "
              f"raw_n={len(raw)} raw_max={max(ms for _, _, ms in raw):.3f}")
    for i, (a, b) in enumerate(stalls):
        print(f"surface gap start_ms={a:.3f} end_ms={b:.3f} gap_ms={b-a:.3f}",
              " ".join(f"{name}_overlap_ms={values[i]:.3f}" for name, values in overlaps.items()))


def scroll_report(log):
    """All scroll P95s include stalls crossing either edge of the 30s window."""
    # Old versions echoed the last 2400 bytes in the exception after printing
    # the full child log. Do not count those repeated frames as new captures.
    log, failed, _ = log.partition("\n1 failure ")
    if failed:
        print("Recorded run failed. Analyzing only the original process output.")

    def records(prefix):
        for line in log.splitlines():
            if line.startswith(prefix):
                yield dict(item.split("=", 1) for item in line.split()[1:])

    def intervals(times):
        return [(a, b) for a, b in zip(times, times[1:]) if in_scroll_window(a, b)]

    dragging = "WBDrag axis=height amplitude=40" in log
    frames = list(records("WBScroll t="))
    if (not re.search(r"^WBEcho result=1$", log, re.M) or not frames or float(frames[-1]["t"]) < 31000
            or float(frames[0]["t"]) != 0):
        raise RuntimeError("Incomplete scroll sampling")
    for screen in records("WBScroll scale="):
        print(f"display maximum_hz={screen['hz']} scale={screen['scale']} "
              f"refresh_ms={screen.get('refresh_ms', 'unknown')}")
    times = [float(f["t"]) for f in frames]
    if not all(map(math.isfinite, times)) or any(not b > a for a, b in zip(times, times[1:])):
        raise RuntimeError("Out-of-order capture timestamps")
    drive = list(records("WBDrive us="))
    if len(drive) > 1:
        clock = [int(d["us"]) / 1000 for d in drive]
        distribution("drive", [b-a for a, b in zip(clock, clock[1:])])
        print()
    statuses = Counter(int(s["status"]) for s in records("WBStream host="))
    if statuses:
        print(f"stream status counts={dict(statuses)} (1=idle 2=blank 3=suspended 5=stopped)")

    # The original PTS-based pixel metrics remain authoritative. The auxiliary
    # channels can expose gaps in capture and scheduling; none replaces them.
    channels = {"capture": times}
    if "pts" in frames[0]:
        zero = float(frames[0]["pts"])
        middle = [f for f in frames if 500 <= float(f["t"]) <= 30500]
        distribution("capture delivery ms", [
            1000 * (float(f["received"]) - float(f["pts"])) for f in middle])
        print()
        distribution("capture hash us", [float(f["hash_us"]) for f in middle])
        print()
        if all(float(f["display"]) > 0 for f in middle):
            distribution("capture display-pts ms", [
                1000 * (float(f["display"]) - float(f["pts"])) for f in middle])
            print()
        # Match the four decimals of the PTS log. Without rounding, a tick
        # exactly at a gap endpoint can be counted on the wrong side.
        ticks = [round((float(d["host"]) - zero) * 1000, 4) for d in drive]
        if not ticks or not all(map(math.isfinite, ticks)) or any(a > b for a, b in zip(ticks, ticks[1:])):
            raise RuntimeError("Missing or unordered drive timestamps")
        channels["drive"] = ticks
        geometry = (("gpui-divider", "top"), ("terminal-height", "height")) if dragging else (
            ("gpui-offset", "top"), ("ghostty-row", "row"))
        if dragging:
            for name, field in geometry:
                values = [float(d[field]) for d in drive]
                if not all(map(math.isfinite, values)) or max(values) - min(values) < 78:
                    raise RuntimeError(f"Incomplete divider movement for {name}")
        for label, field in geometry:
            channels[label] = [t for t, a, b in zip(ticks[1:], drive, drive[1:]) if a[field] != b[field]]
        channels["ghostty-layer"] = [t for t, d in zip(ticks, drive) if d["surface"] == "1"]
        # Count these samples in the timeline; never filter their frame gaps.
        for label, field in (("occluded", "visible"), ("not-key", "key")):
            channels[label] = [t for t, d in zip(ticks, drive) if d[field] == "0"]
        print("producer samples", " ".join(f"{k}={len(v)}" for k, v in channels.items()))
        if ticks[0] > 500 or ticks[-1] < 30500:
            raise RuntimeError(f"Incomplete scroll drive first_ms={ticks[0]:.3f} last_ms={ticks[-1]:.3f} "
                               f"last_visible={drive[-1]['visible']} last_key={drive[-1]['key']}")
        if channels["occluded"] or any(code != 1 for code in statuses):
            print("Visibility or stream interruption detected. Keep this run for diagnosis "
                  "and repeat with the test window visible.")
        for label in (*[name for name, _ in geometry], "ghostty-layer"):
            trace = channels[label]
            if trace and trace[0] <= 500 and trace[-1] >= 30500:
                distribution("sample " + label, [b-a for a, b in intervals(trace)])
                print()
            else:
                print(f"sample {label} incomplete")
                if dragging and label != "ghostty-layer":
                    raise RuntimeError(f"Incomplete movement for {label}")

    distribution("capture", [b-a for a, b in intervals(times)])
    print()
    for label in ("tree", "terminal"):
        changes = [t for t, f in zip(times, frames) if f[label] == "1"]
        if not changes or changes[0] > 500 or changes[-1] < 30500:
            raise RuntimeError(f"No sustained visual updates for {label}")
        pairs = intervals(changes)
        gaps = [round(b-a, 4) for a, b in pairs]
        action = "drag" if dragging else "scroll"
        if dragging and label == "tree":
            label = "divider"
        p95 = distribution(f"{action} {label}", gaps)
        stalls = [pair for pair, gap in zip(pairs, gaps) if gap > 20]
        print(f" over20={len(stalls)} excess_ms={sum(b-a-20 for a,b in stalls):.3f} "
              f"observed_p95_over20={int(p95 > 20)}")
        # One capture in (a, b] means no intermediate image was delivered.
        # Distinguish that case from a series of identical region hashes.
        def count(series, a, b):
            return bisect_right(series, b) - bisect_right(series, a)

        print(f"gaps {label} without_intermediate_capture="
              f"{sum(count(times, a, b) == 1 for a, b in stalls)}")
        for a, b in sorted(stalls, key=lambda pair: pair[0]-pair[1])[:5]:
            print(f"stall {label} start_ms={a:.3f} end_ms={b:.3f} gap_ms={b-a:.3f}",
                  " ".join(f"{k}={count(v, a, b)}" for k, v in channels.items()))
    if "ghostty-layer" in channels:
        last_received = float(frames[-1]["received"])
        print(f"raw frames={len(frames)} drive={len(drive)} "
              f"drive_after_last_receive={sum(float(d['host']) > last_received for d in drive)}")
        heartbeat_report(records("WBHeartbeat "), zero, channels["ghostty-layer"])
    if failed:
        raise RuntimeError("Recorded run failed. No acceptance result.")
    print("These are window-capture observations. Check the 60 Hz display and "
          "screen visibility before comparing with the 20 ms budget.")


def idle_report(log, expected):
    rows = [dict(pair.split("=",1) for pair in line.split()[1:])
            for line in log.splitlines() if line.startswith("WBIdle ")]
    if [int(row["n"]) for row in rows] != list(range(61)):
        raise RuntimeError("Missing idle samples")
    jobs = re.findall(r"^WBJobs (?:0|60) \{([\d, ]+)\}$", log, re.M)
    if len(jobs)!=2 or jobs[0]!=jobs[1]:
        raise RuntimeError("Shell jobs changed while idle")
    pids = {int(pid) for pid in jobs[0].split(",")}
    if len(pids)!=expected or min(pids)<2:
        raise RuntimeError("Unexpected number of live foreground processes")
    for _ in range(50):
        for pid in list(pids):
            try:
                os.kill(pid,0)
            except ProcessLookupError:
                pids.remove(pid)
        if not pids:
            break
        time.sleep(.1)
    if pids:
        raise RuntimeError(f"Shell processes still present: {pids}")
    elapsed=float(rows[-1]["host"])-float(rows[0]["host"])
    if elapsed<59.95 or any(float(a["host"])>=float(b["host"]) for a,b in zip(rows,rows[1:])):
        raise RuntimeError("Insufficient idle time")
    def delta(field):
        return int(rows[-1][field])-int(rows[0][field])
    if delta("renders")<0 or delta("cpu_us")<0:
        raise RuntimeError("Non-monotonic cumulative values")
    print(f"Idle shells={expected} seconds={elapsed:.2f} app_cpu_pct={delta('cpu_us')/elapsed/10000:.3f} "
          f"workbench_renders={delta('renders')} fd_delta={delta('fds')} "
          f"gpu_counter_delta={delta('gpu') if all(row['gpu_ok']=='1' for row in rows) else 'unavailable'} "
          f"occluded={sum(row['visible']=='0' for row in rows)} "
          f"inactive={sum(row['key']=='0' for row in rows)} remaining_pids=0")
    for label in ("rss","footprint"):
        values = [int(row[label])/1024**2 for row in rows]
        distribution(label+" MiB",values)
        print(f" last-first={values[-1]-values[0]:+.2f}")

def search_report(log):
    rows = [dict(re.findall(r"(\w+)=([^\s]+)", line)) for line in log.splitlines()
            if line.startswith("WBSearch n=")]
    results = [line for line in log.splitlines() if line.startswith("WBSearch result=")]
    if results != ["WBSearch result=1"] or [r.get("n") for r in rows] != list(map(str,range(101))):
        raise RuntimeError("Missing or unordered search frames")
    labels = ("debounce","worker","layout","visible","total","display")
    measurements = {label: [] for label in labels}
    for row in rows:
        try:
            times = [float(row[k]) for k in labels]
            ink, key, occluded = [int(row[k]) for k in ("ink","key","occluded")]
        except (KeyError,ValueError) as error:
            raise RuntimeError("Incomplete search measurement") from error
        debounce,worker,layout,visible,total,display = times
        if (not all(map(math.isfinite,times)) or debounce <= 0 or not 0 < worker <= layout <= visible < total
                or abs(debounce+visible-total)>.003 or ink<50 or key not in (0,1) or occluded not in (0,1)
                or (display != -1 and display <= 0)):
            raise RuntimeError("Invalid search measurement")
        for name,ms in zip(labels,times):
            measurements[name].append(ms)
    print("Search initial", *(f"{k}={v[0]:.3f}" for k,v in measurements.items()))
    print("Search warm", "occluded="+str(sum(r["occluded"]=="1" for r in rows[1:])),
          "inactive="+str(sum(r["key"]=="0" for r in rows[1:])))
    for name,values in measurements.items():
        warm = values[1:]
        if name=="display" and min(warm)<=0:
            print("Search display clock unavailable")
            continue
        p95=distribution("Search "+name,warm)
        print(" ms")
        if name=="visible" and p95>300:
            raise RuntimeError(f"Search first result P95 exceeded 300 ms ({p95:.3f})")


def cycle_report(log, expected):
    """Every foreground shell must have a frame before and after the idle minute."""
    mounts = re.findall(r"^WBMounted tab=(\d+) bytes=([1-9]\d*) ms=(\d+\.\d+)$", log, re.M)
    if [int(m[0]) for m in mounts] != list(range(expected))*2:
        raise RuntimeError("Missing foreground terminal frames before or after idle")
    phases, snapshots, hidden = [], [], []
    for line in log.splitlines():
        if line.startswith("WBStorage "):
            frame = re.fullmatch(r"WBStorage hidden=1 id=(\d+) seed=(\d+) purgeable=\d+", line)
            if not frame:
                raise RuntimeError("Background terminal is still visible")
            hidden.append(frame.groups())
        elif line.startswith("WBFrames "):
            row = re.fullmatch(r"WBFrames n=(\d+) active=([1-9]\d*) hidden=(\d+)", line)
            if not row or len(hidden) != expected-1:
                raise RuntimeError("Incomplete terminal storage sample")
            phases.append((int(row[1]), int(row[3])))
            snapshots.append(hidden)
            hidden = []
    if [n for n, _ in phases] != [0, 5, 15, 60] or hidden:
        raise RuntimeError("Missing or out-of-order terminal samples")
    # Discarded buffers are allowed. A different non-empty buffer, or a new
    # seed in the same buffer, indicates a hidden tab was redrawn.
    for previous, current in zip(snapshots, snapshots[1:]):
        if any(b[0] != "0" and a != b for a, b in zip(previous, current)):
            raise RuntimeError("Background terminal changed during idle")
    distribution("terminal remount", [float(m[2]) for m in mounts[expected:]])
    print(f"\nHidden layers={expected-1} first_bytes={phases[0][1]} last_bytes={phases[-1][1]} changed=0")


def launch(exe, root, home, echo, scroll, idle=None, search=False, cycle_tabs=False):
    home.mkdir()
    env = dict(HOME=str(home), CFFIXED_USER_HOME=str(home), ZDOTDIR=str(home),
               WB_TEST_STATE=str(home / "state"), GIT_CONFIG_GLOBAL="/dev/null",
               GIT_CONFIG_NOSYSTEM="1", GIT_TERMINAL_PROMPT="0", LANG="en_US.UTF-8",
               PATH="/usr/bin:/bin:/usr/sbin:/sbin", TMPDIR=tempfile.gettempdir())
    if echo:
        env["WB_ECHO_METRICS"] = "1"
    if scroll:
        env["WB_SCROLL_METRICS"] = scroll
    if search:
        env["WB_SEARCH_METRICS"]="1"
    if idle:
        env["WB_IDLE_SHELLS"]=str(idle)
        if cycle_tabs:
            env["WB_CYCLE_TABS"]="1"
    start = time.time_ns()
    before = time.monotonic()
    try:
        result = subprocess.run([exe, "--measure-startup", root], env=env, cwd=root,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                timeout=120 if search else 105 if idle else 60 if scroll else 25, text=True)
    except subprocess.TimeoutExpired as error:
        # TimeoutExpired can carry bytes even when subprocess.run uses text mode.
        if (scroll or search) and error.stdout:
            partial = error.stdout
            print(partial.decode(errors="replace") if isinstance(partial, bytes) else partial, flush=True)
        raise
    log = result.stdout
    if echo or scroll or idle or search:
        # Preserve the timeline even if the process failed its shutdown checks.
        print(log, end="", flush=True)
    if abs(time.monotonic() - before - (time.time_ns() - start)/1e9) > .02:
        raise RuntimeError("Clock changed")
    rows = re.findall(r"^WBStartup (tree|expanded|prompt) (\d+)$", log, re.M)
    values = {label: (int(timestamp)-start)/1e6 for label, timestamp in rows}
    startup_ok = (len(rows) == len(values) == 3 and 0 < values["tree"] <= values["expanded"]
                  and values["prompt"] > 0)
    released = bool(re.search(r"M0 created=([1-9]\d*) released=\1 remaining=0", log))
    if result.returncode or "ERROR " in log or not startup_ok or not released:
        if scroll or search:
            raise RuntimeError(f"measurement process returncode={result.returncode} errors={log.count('ERROR ')} "
                               f"startup_ok={startup_ok} released={released}")
        raise RuntimeError(log[-2400:])
    if echo:
        events = re.findall(r"^WBEcho event=(\d+) ms=([\d.]+)", log, re.M)
        if "WBEcho result=1" not in log or [int(i) for i, _ in events] != list(range(1, 101)):
            raise RuntimeError("Missing or unordered echo events")
        delays = sorted(float(ms) for _, ms in events)
        print(f"echo n=100 median={statistics.median(delays):.3f} p95={delays[94]:.3f} max={max(delays):.3f}")
    if scroll:
        if (scroll == "drag") != ("WBDrag axis=height amplitude=40" in log):
            raise RuntimeError("Unexpected or missing drag driver")
        scroll_report(log)
    if search:
        search_report(log)
    if idle:
        idle_report(log,idle)
        if cycle_tabs:
            cycle_report(log, idle)
    return values


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runs", default=30, type=int, choices=range(1, 101))
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--analyze-scroll", type=Path, metavar="LOG",
                      help="analyze an existing --scroll log without opening the app")
    mode.add_argument("--scroll", nargs="?", const="full", choices=["full", "crop"], help="measure 30 seconds of simultaneous scrolling")
    mode.add_argument("--drag", action="store_true", help="exercise GPUI divider and native terminal resizing for 30 seconds")
    mode.add_argument("--idle",type=int,choices=[1,4,8],help="sample the current process and its foreground shells for 60 seconds")
    parser.add_argument("--cycle-tabs",action="store_true",help="display each shell before and after --idle")
    mode.add_argument("--search", action="store_true", help="time 101 distinct visible result transitions in the search sheet")
    mode.add_argument("--echo", action="store_true", help="measure 100 key events in one run")
    args = parser.parse_args()
    if args.cycle_tabs and not args.idle:
        parser.error("--cycle-tabs requires --idle")
    if args.analyze_scroll:
        try:
            scroll_report(args.analyze_scroll.read_text())
        except (OSError, KeyError, ValueError, RuntimeError) as error:
            raise SystemExit(f"Invalid scroll recording: {error}") from error
        return
    if args.drag:
        args.scroll = "drag"
    if args.echo or args.scroll or args.idle or args.search:
        args.runs = 1
    exe = Path(os.getenv("WB_BUNDLE", "target/metrics/BASIC-R.app")).resolve() / "Contents/MacOS/BASIC-R"
    if b"WBStartup " not in exe.read_bytes():
        parser.error("Build with scripts/package.sh --metrics first")
    samples = []
    with window_session(exe), tempfile.TemporaryDirectory(prefix="startup 中文 ") as directory:
        root = Path(directory).resolve() / "project"
        for d in range(100):
            folder = root / f"dir{d:03}"
            folder.mkdir(parents=True)
            for i in range(100):
                contents=b"0123456789abcdef" * 655
                if args.search and i==(13*d+9)%100:
                    term=(73*(d-50))%100  # 37 * 73 == 1 mod 100
                    prefix=f"中文 😀 WorkbenchNeedle{term:03} 命中行\n".encode()
                    contents=prefix+contents[len(prefix):]
                (folder / f"file{i:03}.txt").write_bytes(contents)
        print("10000 files, 104800000 bytes, milliseconds,", "visible search" if args.search else
              "seq + cat" if args.scroll else "isolated zsh -fi", flush=True)
        for i in range(args.runs):
            try:
                sample = launch(exe, root, root.parent / f"home{i}", args.echo, args.scroll, args.idle, args.search, args.cycle_tabs)
                samples.append(sample)
                print(i+1, *(f"{k}={v:.2f}" for k, v in sample.items()), flush=True)
            except (RuntimeError, subprocess.TimeoutExpired) as error:
                print(i+1, "failure", error, flush=True)
                if not samples:
                    break
            time.sleep(.3)
    for label in ("tree", "expanded", "prompt"):
        times = sorted(s[label] for s in samples)
        if times:
            print(f"{label} n={len(times)} median={statistics.median(times):.2f} "
                  f"p95={times[math.ceil(.95*len(times))-1]:.2f} max={max(times):.2f}")
    print(f"requested={args.runs} failed={i+1-len(samples)} skipped={args.runs-i-1}")
    if len(samples) != args.runs:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
