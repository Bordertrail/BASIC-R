"""Offline scroll diagnostics. No build, window or live process is needed."""
import contextlib
import io
from subprocess import CompletedProcess, TimeoutExpired
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import startup
import runtime_profiles


class RuntimeFrames(unittest.TestCase):
    def check_reply(self, name, data):
        output = "".join(f"Runtime sample i=0 step={step} data={[0]*12} grid={[0]*4}\n"
                         for step in range(1, 5)) + "Runtime profiles complete count=1\n"
        with TemporaryDirectory() as directory, contextlib.redirect_stdout(io.StringIO()):
            project = Path(directory)
            folder = project / ".runtime"
            folder.mkdir()
            if data is not None:
                (folder / "0.out").write_bytes(data)
            return runtime_profiles.validate(project, [(name, None)], output)

    def test_title_and_color_reports_can_arrive_in_either_order(self):
        rgb = b"\x1b]10;rgb:eeee/eeee/eeee\x07"
        for name, title in [("title-report", b"\x1b]lCaseTitle\x1b\\"),
                            ("title", b"\x1b]lFixedTitle\x1b\\")]:
            for reply in [rgb + title, title + rgb]:
                with self.subTest(name=name, reply=reply):
                    self.assertEqual(self.check_reply(name, reply), [])

    def test_missing_extra_incomplete_and_incorrect_reports_fail(self):
        rgb = b"\x1b]10;rgb:eeee/eeee/eeee\x07"
        title = b"\x1b]lFixedTitle\x1b\\"
        for reply in [None, b"", title, rgb, title + rgb + rgb, rgb + title + title,
                      title[:-1] + rgb, title + rgb[:-1], rgb + b"\x1b]lCaseTitle\x1b\\",
                      title + rgb.replace(b"eeee", b"eeee0"), title + b" " + rgb]:
            with self.subTest(reply=reply):
                self.assertEqual(self.check_reply("title", reply), ["title"])
        self.assertEqual(self.check_reply("title-report", title + rgb), ["title-report"])
        self.assertEqual(self.check_reply("enquiry-response", rgb + b"ready"), ["enquiry-response"])

    def test_interrupted_profile_retains_focus_and_surface_details(self):
        cases = [("control", None), ("nofocus", None)]
        blocked = "Runtime blocked i=1 step=1 key_target=false marker=true"
        self.assertEqual(runtime_profiles.validate(Path("."), cases, blocked),
                         [f"nofocus: {blocked}"])
        for bad in (blocked.replace("i=1", "i=19"), blocked + " incomplete", "Runtime blocked other"):
            self.assertEqual(runtime_profiles.validate(Path("."), cases, bad),
                             ["invalid runtime timeout record"])

    def test_incomplete_and_duplicate_profiles_are_reported_as_failures(self):
        cases = [("nofocus", None)]
        frames = [f"Runtime sample i=0 step={step} data={[0]*12} grid={[0]*4}\n"
                  for step in range(1, 5)]
        complete = "Runtime profiles complete count=1\n"

        def failure(lines):
            return runtime_profiles.validate(Path("."), cases, "".join(lines))[0]

        self.assertIn("nofocus", failure(frames[:3]))
        self.assertIn("duplicate runtime sample", failure(frames + frames[:1]))
        self.assertIn("unexpected runtime profile", failure(frames + [frames[0].replace("i=0", "i=1")]))
        self.assertIn("completion", failure(frames))
        self.assertIn("completion", failure(frames + ["Runtime profiles complete count=10\n"]))
        self.assertIn("completion", failure(frames + [complete, complete]))
        self.assertIn("completion", failure(frames + [complete, "Runtime profiles complete count=10\n"]))
        self.assertIn("malformed", failure(frames + ["Runtime sample i=0 step=1 data=\n", complete]))
        self.assertIn("invalid runtime sample", failure([frames[0].replace("grid=[0", "grid=[?")]))
        self.assertIn("shape", failure([frames[0].replace("grid=[0, ", "grid=[")]))


def fixture():
    # A 500ms capture gap, with producers still updating, then a 60ms
    # unchanged terminal region while captures continue every 10ms.
    for ms in range(0, 31011, 10):
        t = 60 + ms / 1000
        yield (f"WBDrive us={ms * 1000} work=10 host={t:.7f} top={ms} row={ms} "
               f"surface={int(not 3000 < ms < 3200)} visible=1 key=1")
        if ms > 31000 or 1000 < ms < 1500:
            continue
        yield (f"WBScroll t={ms} tree=1 terminal={int(not 5000 < ms < 5060)} "
               f"pts={t:.7f} display={t:.7f} received={t+.001:.7f} hash_us=100")
    yield "WBHeartbeat path=gcd sent=63.000 ran=63.050 ms=50"
    yield "WBHeartbeat path=gcd sent=63.060 ran=63.140 ms=80"
    yield "WBHeartbeat path=cf sent=63.180 ran=63.280 ms=100"
    yield "WBEcho result=1"


def report(text):
    with contextlib.redirect_stdout(io.StringIO()) as output:
        startup.scroll_report(text)
    return output.getvalue()


class SearchTests(unittest.TestCase):
    def log(self):
        return "".join(f"WBSearch n={i} debounce=101 worker=48 layout=56 visible=65 total=166 display=66 ink=206 key=1 occluded=0\n"
                       for i in range(101))+"WBSearch result=1\n"

    def test_uses_all_warm_visible_frames(self):
        out=io.StringIO()
        with contextlib.redirect_stdout(out):
            startup.search_report(self.log().replace("visible=65 total=166","visible=400 total=501",1))
        self.assertIn("Search visible n=100 median=65.000 p95=65.000",out.getvalue())

    def test_rejects_missing_blank_out_of_order_or_slow_frames(self):
        for old,new in (("n=5 ","n=4 "),("ink=206","ink=1"),("total=166","total=7"),
                        ("visible=65 total=166","visible=310 total=411"),("result=1","result=-1"),
                        ("result=1","result=-1\nWBSearch result=1"),
                        ("worker=48","worker=59"),("visible=65","visible=nan")):
            with self.subTest(old=old),self.assertRaises(RuntimeError),contextlib.redirect_stdout(io.StringIO()):
                startup.search_report(self.log().replace(old,new))


class TabCycleTests(unittest.TestCase):
    def sample(self):
        mounts = [f"WBMounted tab={i} bytes=4096 ms=15.00" for i in range(4)]
        rows = mounts[:]
        for n in (0, 5, 15, 60):
            rows.extend(f"WBStorage hidden=1 id={10+i} seed=2 purgeable=1" for i in range(3))
            rows.append(f"WBFrames n={n} active=4096 hidden=12288")
        return "\n".join(rows+mounts)

    def test_warm_return_and_discard(self):
        with contextlib.redirect_stdout(io.StringIO()) as output:
            startup.cycle_report(self.sample(), 4)
            startup.cycle_report(self.sample().replace("id=10 seed=2", "id=0 seed=0"), 4)
        self.assertIn("Hidden layers=3 first_bytes=12288 last_bytes=12288 changed=0", output.getvalue())

    def test_reject_empty_active_frame_unhidden_changed_and_missing_layers(self):
        for old, new in (("tab=2", "tab=1"), ("bytes=4096", "bytes=0"),
                         ("active=4096", "active=0"), ("hidden=1 ", "hidden=0 "),
                         ("n=15 ", "n=60 "), ("seed=2", "seed=3"), ("id=12", "id=13"),
                         ("WBStorage", "missing"), ("WBFrames", "missing")):
            with self.subTest(old=old), self.assertRaises(RuntimeError):
                startup.cycle_report(self.sample().replace(old, new, 1), 4)


class ScrollTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.log = "\n".join(fixture())

    def test_capture_and_producer_stalls_stay_separate(self):
        output = report(self.log)
        self.assertIn("scroll tree n=2951 median=10.000 p95=10.000 max=500.000 over20=1", output)
        self.assertIn("scroll terminal n=2946 median=10.000 p95=10.000 max=500.000 over20=2", output)
        self.assertIn("stall tree start_ms=1000.000 end_ms=1500.000 gap_ms=500.000 capture=1 drive=50", output)
        self.assertIn("stall terminal start_ms=5000.000 end_ms=5060.000 gap_ms=60.000 capture=6 drive=6", output)
        self.assertIn("drive_after_last_receive=1", output)
        self.assertIn("surface gaps over100=1 combined_ms=200.000 coverage=full", output)
        self.assertIn("gcd_overlap_ms=80.000 cf_overlap_ms=20.000", output)
        self.assertRegex(output, r"heartbeat gcd n=2 .*surface_gaps_overlap_gt20=1/1")
        self.assertRegex(output, r"heartbeat cf n=1 .*surface_gaps_overlap_gt20=0/1")

    def test_crossing_edges_and_incomplete_coverage(self):
        # The first and last stalls crossing the window boundaries must retain
        # their full duration. A gap of exactly 100ms is outside this count.
        beats = [dict(path="gcd", sent=60 + start / 1000, ran=60 + end / 1000, ms=end-start)
                 for start, end in [(100, 450), (490, 530), (30490, 30550), (30560, 30600)]]
        with contextlib.redirect_stdout(io.StringIO()) as out:
            startup.heartbeat_report(beats, 60, [400, 600, 700, *range(800, 30401, 100), 30600])
        self.assertIn("over100=2 combined_ms=400.000 coverage=full", out.getvalue())
        self.assertIn("heartbeat gcd n=2 median=50.000 p95=60.000 max=60.000", out.getvalue())
        self.assertIn("surface_gaps_overlap_gt20=2/2 raw_n=4 raw_max=350.000", out.getvalue())
        self.assertIn("heartbeat cf unavailable", out.getvalue())
        self.assertIn("coverage=incomplete", report(self.log.replace("surface=1", "surface=0")))

    def test_divider_drag_requires_host_and_native_movement(self):
        trace = "WBDrag axis=height amplitude=40\n" + self.log.replace(" row=", " height=")
        output = report(trace)
        self.assertIn("drag divider n=2951", output)
        self.assertIn("drag terminal n=2946", output)
        self.assertIn("sample terminal-height", output)
        with self.assertRaises(RuntimeError):
            report(trace.replace(" height=", " height=500 row="))

    def test_invalid_measurements_fail_closed(self):
        for original, replacement in [
            ("WBEcho result=1", "WBEcho result=10"),
            ("WBScroll t=31000", "WBScroll t=30100"),
            ("WBScroll t=1000", "WBScroll t=990"),
            ("tree=1", "tree=0"),
            ("ms=50", "ms=1"),
            ("ms=80", "ms=nan"),
            ("sent=63.060 ran=63.140", "sent=63.040 ran=63.120"),
        ]:
            with self.subTest(replacement=replacement), self.assertRaises(RuntimeError):
                report(self.log.replace(original, replacement))

    def test_failure_tail_does_not_duplicate_samples_or_hide_failure(self):
        duplicate = "\n1 failure " + self.log[-2400:]
        with self.assertRaisesRegex(RuntimeError, "Recorded run failed"):
            report(self.log + duplicate)
        partial = "\n".join(line for line in self.log.splitlines()
                            if not line.startswith("WBDrive") or float(line.split("host=")[1].split()[0]) <= 78)
        with self.assertRaisesRegex(RuntimeError, "Incomplete scroll drive .*last_ms=18000.000"):
            report(partial + duplicate)

    def test_failed_process_keeps_one_timeline_and_the_exit_code(self):
        with TemporaryDirectory() as folder:
            root = Path(folder)
            result = CompletedProcess([], -9, stdout=self.log)
            with (contextlib.redirect_stdout(io.StringIO()) as out,
                  patch.object(startup.subprocess, "run", return_value=result),
                  self.assertRaisesRegex(RuntimeError, "returncode=-9 .*released=False")):
                startup.launch("unused", root, root / "home", False, "full")
            self.assertEqual(self.log, out.getvalue())

    def test_timeout_preserves_partial_capture_and_still_fails(self):
        with TemporaryDirectory() as folder:
            root = Path(folder)
            timeout = TimeoutExpired([], 60, output=b"WBScroll t=9.1 tree=1 terminal=0")
            with (contextlib.redirect_stdout(io.StringIO()) as out,
                  patch.object(startup.subprocess, "run", side_effect=timeout),
                  self.assertRaises(TimeoutExpired)):
                startup.launch("unused", root, root / "home", False, "full")
            self.assertEqual(timeout.stdout.decode(), out.getvalue().strip())

    def test_old_logs_and_offline_cli(self):
        old = "\n".join(s.split(" pts=")[0] for s in self.log.splitlines()
                        if s.startswith(("WBScroll ", "WBEcho ")))
        with TemporaryDirectory() as folder:
            log = Path(folder) / "frames.times"
            log.write_text(old)
            with (patch.object(sys, "argv", ["startup.py", "--analyze-scroll", str(log)]),
                  patch.object(startup.subprocess, "run") as launch,
                  contextlib.redirect_stdout(io.StringIO()) as out):
                startup.main()
                launch.assert_not_called()
            self.assertIn("gaps terminal without_intermediate_capture=1", out.getvalue())
            self.assertNotIn("heartbeat", out.getvalue())


if __name__ == "__main__":
    unittest.main()
