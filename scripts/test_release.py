"""Negative tests for the disposable Release PTY and recovery checks."""
import contextlib
import io
from pathlib import Path
import plistlib
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import check_release as release


class WindowDiagnostics(unittest.TestCase):
    def test_callback_after_close(self):
        with self.assertRaisesRegex(RuntimeError, "WindowId"):
            release.check_window_log(
                b"Release sample\nERROR  dispatching input for window WindowId(2v3): window not found\n"
                b"Release requested quit immediate=1\n")

    def test_unrelated_warning(self):
        release.check_window_log(b"WARN  skipping duplicate font\nRelease requested quit\n")


class RollbackChecks(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.state = self.root / "workspaces.json"
        self.state.write_bytes(b'{"browsers":{"project":{"terminal":5}}}')
        self.checkpoint = self.root / "workspaces.last-good.json"

    def test_rollback_requires_distinct_builds_before_installation(self):
        with patch.object(release, "verify", return_value="same"), patch.object(release, "install") as install:
            with self.assertRaisesRegex(ValueError, "distinct"):
                release.check_rollback(None, self.root / "project", "early", "latest")
            install.assert_not_called()

    @unittest.skipUnless(sys.platform == "darwin", "macOS bundle resolution")
    def test_driver_resolves_private_var_without_accepting_another_executable(self):
        base = self.root.resolve()
        driver = base / "release-launch"
        subprocess.run(["/usr/bin/clang", "-fobjc-arc", "-Wall", "-Werror", "-framework", "AppKit",
                        release.ROOT / "scripts/release-launch.m", "-o", driver], check=True)
        app = base / "Applications" / release.NAME
        exe = release.binary_path(app)
        exe.parent.mkdir(parents=True)
        (app / "Contents/Info.plist").write_bytes(plistlib.dumps(dict(
            CFBundleIdentifier="dev.rustworkbench.app", CFBundleExecutable=exe.name, CFBundlePackageType="APPL")))
        # An existing start marker stops the driver after the identity checks
        # but before launching any child. A different file must fail earlier.
        (base / "started").touch()
        for path, expected in ((exe, 4), (exe.with_name("different"), 3)):
            path.touch(mode=0o755)
            self.assertEqual(subprocess.run([driver, path], cwd=base).returncode, expected)

    def test_reopen_does_not_recreate_or_overwrite_settings(self):
        config = self.root / "Library/Application Support/dev.rustworkbench.app/config.ghostty"
        args = (None, self.root / "app", self.root, self.root / "project", "reopen")
        with self.assertRaises(FileNotFoundError):
            release.run(*args)
        config.write_bytes(b"unexpected")
        with self.assertRaisesRegex(RuntimeError, "Configuration changed"):
            release.run(*args)
        self.assertEqual(config.read_bytes(), b"unexpected")

    def test_previous_release_may_lack_checkpoint_but_must_retain_selection(self):
        release.check_restored_state(self.state, "project", 5)
        with self.assertRaisesRegex(RuntimeError, "Selected tab"):
            release.check_restored_state(self.state, "project", 0)

    def test_checkpoint_must_be_current_and_independent(self):
        args = (self.state, "project", 5, self.checkpoint)
        with self.assertRaises(FileNotFoundError):
            release.check_restored_state(*args)
        self.checkpoint.hardlink_to(self.state)
        with self.assertRaisesRegex(RuntimeError, "checkpoint"):
            release.check_restored_state(*args)
        self.checkpoint.unlink()
        self.checkpoint.write_bytes(b"stale")
        with self.assertRaisesRegex(RuntimeError, "checkpoint"):
            release.check_restored_state(*args)
        self.checkpoint.write_bytes(self.state.read_bytes())
        release.check_restored_state(*args)


class SoakRecords(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.app = self.home / "BASIC-R.app"
        (self.app / "Contents/MacOS").mkdir(parents=True)
        (self.app / "Contents/Resources/ghostty").mkdir(parents=True)
        self.folders = [self.home / f"独立目录 {i} 😀" for i in range(8)]
        # These are record parser tests. Never probe the host PID space.
        child_check = patch.object(release, "check_exited")
        self.exited = child_check.start()
        self.addCleanup(child_check.stop)
        for i, folder in enumerate(self.folders):
            self.record(i, folder, i)

    def record(self, i, folder, device):
        pid = 201 + i
        (self.home / f"login-{pid}").write_text(
            f"{pid}\n{folder}\n{self.app}/Contents/MacOS\n{self.app}/Contents/Resources/ghostty\n"
            f"本机测试\n/dev/ttys{device:03}\n")
        self.heartbeat(pid, range(1, 6))

    def heartbeat(self, pid, numbers):
        (self.home / f"heartbeat-{pid}").write_text(
            "".join(f"{n} {n}.000 {n}.015\n" for n in numbers))

    def verify(self):
        with contextlib.redirect_stdout(io.StringIO()) as output:
            release.verify_terminals(self.home, self.app, self.folders, 5)
        return output.getvalue()

    def test_every_tab_is_accounted_for(self):
        self.assertIn("shells=8 ttys=8 cycles=5..5 lines=1280 remaining=0", self.verify())
        self.assertEqual(self.exited.call_count, 8)
        self.assertFalse(list(self.home.glob("login-*")))
        self.assertFalse(list(self.home.glob("heartbeat-*")))

    def test_resource_path_can_use_another_spelling_of_same_parent(self):
        alias = self.home / "alias"
        alias.symlink_to(self.app, target_is_directory=True)
        login = self.home / "login-202"
        lines = login.read_text().splitlines()
        lines[3] = str(alias / "Contents/Resources/ghostty")
        login.write_text("\n".join(lines) + "\n")
        self.assertIn("shells=8 ttys=8", self.verify())

    def test_reject_foreign_missing_or_relative_release_directories(self):
        fields = (self.home / "login-202").read_text().splitlines()[2:5]
        for index in (0, 1):
            for wrong in (self.home, self.home / "gone", "Contents/MacOS", ""):
                other = fields.copy()
                other[index] = str(wrong)
                self.assertFalse(release.release_environment(other, self.app))

    def test_duplicate_tty(self):
        self.record(7, self.folders[7], 0)
        with self.assertRaisesRegex(RuntimeError, "identity"):
            self.verify()

    def test_wrong_working_directory(self):
        self.record(5, self.folders[0], 5)
        with self.assertRaisesRegex(RuntimeError, "identity"):
            self.verify()

    def test_missing_inactive_tab(self):
        (self.home / "login-205").unlink()
        with self.assertRaisesRegex(RuntimeError, "unreported"):
            self.verify()

    def test_interrupted_output(self):
        self.heartbeat(203, [1, 2, 4, 5, 6])
        with self.assertRaisesRegex(RuntimeError, "interrupted"):
            self.verify()

    def test_early_exit(self):
        self.heartbeat(205, [1, 2])
        with self.assertRaisesRegex(RuntimeError, "interrupted"):
            self.verify()

    def test_all_slow_shells_reported(self):
        self.heartbeat(201, [1])
        self.heartbeat(206, [1, 2, 3])
        with self.assertRaisesRegex(RuntimeError, "login-201 after 1 cycles, login-206 after 3 cycles"):
            self.verify()
        self.assertEqual(self.exited.call_count, 8)

    def test_write_and_sleep_measured_separately(self):
        (self.home / "heartbeat-201").write_text("1 0 0.25\n2 1 1.5\n3 3.1 3.2\n4 4 4.1\n")
        self.assertIn("max_write=0.500 max_wait=1.600 waits_over_1.5s=1", self.verify())

    def test_surviving_child_is_a_failure(self):
        self.exited.side_effect = RuntimeError("still alive")
        with self.assertRaisesRegex(RuntimeError, "still alive"):
            self.verify()


class IntentMetadata(unittest.TestCase):
    def test_unordered_declarations_and_pairs(self):
        import json
        from intent_metadata import encode

        def sample(reverse):
            pairs = [("Multiline", {"int": 1}), ("Autocorrect", {"int": 0})]
            enums = [{"identifier": name, "cases": ["z", "a"]} for name in ("Key", "Action")]
            if reverse:
                pairs.reverse()
                enums.reverse()
            params = [{"name": "text", "typeSpecificMetadata": [v for p in pairs for v in p]},
                      {"name": "terminal"}]
            return {"enums": enums, "actions": {"InputTextIntent": {"parameters": params}}}

        encoded = encode(sample(True))
        self.assertEqual(encoded, encode(sample(False)))
        self.assertEqual(encoded, encode(json.loads(encoded)))
        obj = json.loads(encoded)
        self.assertEqual([e["cases"] for e in obj["enums"]], [["z", "a"], ["z", "a"]])
        params = obj["actions"]["InputTextIntent"]["parameters"]
        self.assertEqual([p["name"] for p in params], ["text", "terminal"])
        self.assertEqual(params[0]["typeSpecificMetadata"],
                         ["Autocorrect", {"int": 0}, "Multiline", {"int": 1}])

    def test_unknown_parameter_formats(self):
        import json
        from intent_metadata import encode

        for values in [["z", {}, "z", {}], ["z", {}, "x"], ["z", 2, "a", 1], {}, []]:
            obj = {"actions": {"Intent": {"parameters": [{"typeSpecificMetadata": values}]}}}
            expected = json.loads(json.dumps(obj))
            self.assertEqual(json.loads(encode(obj)), expected)


class BundleComparison(unittest.TestCase):
    def test_compare_contents_links_and_modes(self):
        from compare_bundles import compare
        with tempfile.TemporaryDirectory() as base, contextlib.redirect_stdout(io.StringIO()):
            apps = [Path(base) / name for name in ("first", "second")]
            for app in apps:
                folder = app / "Contents/MacOS"
                folder.mkdir(parents=True)
                exe = folder / "BASIC-R"
                exe.write_bytes(b"program")
                exe.chmod(0o755)
                (folder / "ghostty").symlink_to("BASIC-R")
            compare(*apps)
            exe.write_bytes(b"different")
            with self.assertRaises(ValueError):
                compare(*apps)
            exe.write_bytes(b"program")
            exe.chmod(0o644)
            with self.assertRaises(ValueError):
                compare(*apps)
            exe.chmod(0o755)
            (folder / "ghostty").unlink()
            (folder / "ghostty").symlink_to("./BASIC-R")
            with self.assertRaises(ValueError):
                compare(*apps)


if __name__ == "__main__":
    unittest.main()
