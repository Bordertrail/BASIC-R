"""Exercise publication with disposable files. No installed app is opened."""
from pathlib import Path
import base64
import plistlib
import subprocess
import sys
import tempfile
import unittest

import bundle
import cleanup
import install_local
from unittest.mock import patch


class PublishTest(unittest.TestCase):
    def test_release_preserves_rust_flags_and_remaps_paths_with_spaces(self):
        home = Path("/Users/构建 用户")
        flag = "--remap-path-prefix=/Users/构建 用户=~"
        self.assertEqual(bundle.release_cargo(home, {}), [
            "cargo", "build", "--config", f'build.rustflags=["{flag}"]'])
        for env, expected in [
            ({"RUSTFLAGS": " -C  opt-level=2 "}, "-C\x1fopt-level=2\x1f"),
            ({"CARGO_ENCODED_RUSTFLAGS": "-L\x1fa b", "RUSTFLAGS": "-Dwarnings"}, "-L\x1fa b\x1f"),
            ({"CARGO_ENCODED_RUSTFLAGS": ""}, ""),
        ]:
            with self.subTest(env=env):
                self.assertEqual(bundle.release_cargo(home, env), ["cargo", "build"])
                self.assertEqual(env["CARGO_ENCODED_RUSTFLAGS"], expected + flag)

    def test_sparkle_packaging_import_from_project_root(self):
        subprocess.run([sys.executable, "-B", "-c",
                        "from scripts.bundle import update_settings; update_settings({})"],
                       cwd=Path(__file__).resolve().parents[1], check=True)

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.output = self.root / bundle.NAME

    def build(self, identifier=bundle.IDENTIFIER):
        app = bundle.stage(self.output)
        info = app / "Contents" / "Info.plist"
        info.parent.mkdir(parents=True)
        info.write_bytes(plistlib.dumps({"CFBundleIdentifier": identifier,
                                         "CFBundleExecutable": "BASIC-R"}))
        return app

    def test_two_builds_do_not_merge(self):
        first = self.build()
        (first / "obsolete").write_text("first")
        bundle.publish(self.output, first)
        second = self.build()
        (second / "new").write_text("second")
        self.assertTrue((self.output / "obsolete").is_file())
        bundle.publish(self.output, second)
        self.assertFalse((self.output / "obsolete").exists())
        self.assertFalse(second.parent.exists())
        self.assertEqual((self.output / "new").read_text(), "second")

    def test_refuse_link_and_foreign_destination(self):
        staged = self.build()
        other = self.build("com.example.other")
        self.output.symlink_to(other, target_is_directory=True)
        with self.assertRaises(ValueError):
            bundle.publish(self.output, staged)
        self.output.unlink()
        other.rename(self.output)
        with self.assertRaises(ValueError):
            bundle.publish(self.output, staged)
        self.assertTrue(staged.exists())

    def test_refuse_installed_or_nested_bundle(self):
        for target in [self.root / "BASIC.app", self.root / "Other.app" / "Contents" / bundle.NAME,
                       Path("/Applications") / bundle.NAME, Path("/applications/Local") / bundle.NAME,
                       Path("/SYSTEM/Applications") / bundle.NAME, Path.home() / "applications" / bundle.NAME]:
            with self.assertRaises(ValueError):
                bundle.destination(target)

    def test_bad_build_does_not_replace_existing(self):
        bundle.publish(self.output, self.build())
        with self.assertRaises(ValueError):
            bundle.publish(self.output, self.build("com.example.other"))
        bundle.check_identity(self.output)


class LocalInstallTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.apps = self.root / "Applications"
        self.apps.mkdir()
        self.backups = self.root / "archive"
        self.target = self.apps / bundle.NAME
        self.new = self.make("new")
        self.old = self.make("old")

    def make(self, name):
        app = self.root / name / bundle.NAME
        exe = install_local.binary_path(app)
        exe.parent.mkdir(parents=True)
        exe.write_text(name)
        exe.chmod(0o755)
        for relative in install_local.EXECUTABLES:
            helper = app / "Contents" / relative
            if helper != exe:
                helper.parent.mkdir(parents=True, exist_ok=True)
                helper.write_text("helper")
                helper.chmod(0o755)
        (exe.parent / "ghostty").symlink_to(exe.name)
        (exe.parent.parent / "Info.plist").write_bytes(plistlib.dumps({
            "CFBundleIdentifier": bundle.IDENTIFIER, "CFBundleExecutable": "BASIC-R",
            "CFBundleName": "BASIC-R", "CFBundleDisplayName": "BASIC-R",
            "CFBundlePackageType": "APPL"}))
        return app

    @staticmethod
    def read(app):
        return install_local.binary_path(app).read_text()

    def install(self, source, digest=None):
        return install_local.install(source, self.apps, self.backups, digest)

    def test_signed_but_nonexecutable_copy_is_not_installable(self):
        with patch.object(install_local.subprocess, "run") as sign:
            install_local.verify(self.new)
            sign.assert_called_once()
            sign.reset_mock()
            for relative in install_local.EXECUTABLES:
                with self.subTest(path=relative):
                    helper = self.new / "Contents" / relative
                    helper.chmod(0o644)
                    with self.assertRaisesRegex(ValueError, "Invalid release executable"):
                        self.install(self.new)
                    helper.chmod(0o755)
            sign.assert_not_called()
        self.assertFalse(self.target.exists())
        self.assertFalse(self.backups.exists())

    def test_missing_or_redirected_search_helper_is_rejected(self):
        folder = self.new / "Contents/MacOS"
        helper = folder / "basic-r-rg"
        helper.unlink()
        with self.assertRaisesRegex(ValueError, "basic-r-rg"):
            install_local.verify(self.new)
        helper.symlink_to(self.old / "Contents/MacOS/basic-r-rg")
        with self.assertRaisesRegex(ValueError, "basic-r-rg"):
            install_local.verify(self.new)
        self.assertEqual(helper.read_text(), "helper")

    def test_redirected_dock_plugin_directory_is_rejected(self):
        plugins = self.new / "Contents/PlugIns"
        plugins.rename(self.root / "saved")
        plugins.symlink_to(self.old / "Contents/PlugIns", target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "BASICRDockTile"):
            install_local.verify(self.new)

    @patch.object(cleanup, "in_use", return_value=False)
    @patch.object(install_local.subprocess, "run")
    def test_broken_helper_cannot_evict_working_rollback(self, sign, in_use):
        dist = self.root / "dist"
        releases = [self.make(f"dist/release-{n}") for n in (111, 112, 113)]
        for app in releases:
            pkg = app.parent / cleanup.PKG
            pkg.write_text("pkg")
            cleanup.complete(app.parent, f"{install_local.verify(app)} {cleanup.sha(pkg)}")
        helper = releases[-1] / "Contents/MacOS/basic-r-rg"
        helper.chmod(0o644)
        kept = cleanup.retain_versions(dist, install_local.verify, True)
        self.assertCountEqual(kept.values(), releases[:2])
        self.assertTrue(all(app.is_dir() for app in releases))
        helper.chmod(0o755)
        kept = cleanup.retain_versions(dist, install_local.verify, True)
        self.assertCountEqual(kept.values(), releases[1:])
        self.assertFalse(releases[0].exists())

    def test_bad_executable_or_redirected_output(self):
        self.target.symlink_to(self.old)
        with self.assertRaises(ValueError):
            self.install(self.new)
        self.assertEqual(self.read(self.old), "old")
        exe = install_local.binary_path(self.new)
        exe.write_text("WB_TEST_STATE")
        with self.assertRaises(ValueError):
            install_local.verify(self.new)
        exe.unlink()
        exe.symlink_to(install_local.binary_path(self.old))
        with self.assertRaises(ValueError):
            install_local.verify(self.new)
        self.assertFalse(self.backups.exists())

    def test_first_install_reverted_on_postcheck_failure(self):
        def inspect(app):
            if app == self.target:
                raise ValueError("simulated signing check failure")
            return self.read(app)
        with patch.object(install_local, "verify", inspect), self.assertRaises(ValueError):
            self.install(self.new)
        self.assertFalse(self.target.exists())
        self.assertEqual(self.read(next(self.backups.glob("*/BASIC-R.app"))), "new")

    def test_upgrade_failure_restores_old_directory(self):
        self.old.rename(self.target)
        initial = install_local.identity(self.target)
        def inspect(app):
            if app == self.target and self.read(app) == "new":
                raise ValueError("simulated signing check failure")
            return self.read(app)
        with patch.object(install_local, "verify", inspect), self.assertRaises(ValueError):
            self.install(self.new, "old")
        self.assertEqual(self.read(self.target), "old")
        self.assertEqual(install_local.identity(self.target), initial)
        self.assertEqual(self.read(next(self.backups.glob("*/BASIC-R.app"))), "new")

    def test_same_version_republished_during_copy(self):
        self.old.rename(self.target)
        other = self.make("other")
        install_local.binary_path(other).write_text("old")
        identity = install_local.identity(other)
        def inspect(app):
            if app.parent.parent == self.backups:
                self.target.rename(self.old)
                other.rename(self.target)
            return self.read(app)
        with patch.object(install_local, "verify", inspect), self.assertRaises(RuntimeError):
            self.install(self.new, "old")
        self.assertEqual(install_local.identity(self.target), identity)
        self.assertEqual(self.read(self.old), "old")

    def test_foreign_arrival_during_first_install(self):
        def inspect(app):
            if app.parent.parent == self.backups:
                self.old.rename(self.target)
            return self.read(app)
        with patch.object(install_local, "verify", inspect), self.assertRaises(FileExistsError):
            self.install(self.new)
        self.assertEqual(self.read(self.target), "old")
        self.assertEqual(list(self.backups.iterdir()), [])


class UpdateFeeds(unittest.TestCase):
    base = dict(WB_UPDATE_FEED="https://release.example.com/stable.xml",
                WB_UPDATE_PUBLIC_KEY=base64.b64encode(bytes(range(32))).decode())

    def test_manual_only_and_channel_isolation(self):
        offline = bundle.update_settings({})
        self.assertEqual(offline, {"SUEnableAutomaticChecks": False, "SUAutomaticallyUpdate": False})
        stable = bundle.update_settings(self.base)
        self.assertNotIn("WBTipFeedURL", stable)
        tip = "https://release.example.com/beta.xml"
        both = bundle.update_settings(dict(self.base, WB_UPDATE_TIP_FEED=tip))
        self.assertEqual(both.pop("WBTipFeedURL"), tip)
        self.assertEqual(stable, both)
        self.assertEqual(stable["SUFeedURL"], self.base["WB_UPDATE_FEED"])
        self.assertFalse(both["SUEnableAutomaticChecks"])
        self.assertFalse(both["SUAutomaticallyUpdate"])

    def test_require_stable_and_complete_key(self):
        for env in ({"WB_UPDATE_FEED": self.base["WB_UPDATE_FEED"]},
                    {"WB_UPDATE_PUBLIC_KEY": self.base["WB_UPDATE_PUBLIC_KEY"]},
                    {"WB_UPDATE_TIP_FEED": self.base["WB_UPDATE_FEED"]},
                    dict(self.base, WB_UPDATE_PUBLIC_KEY="YQ==")):
            with self.assertRaises(ValueError):
                bundle.update_settings(env)

    def test_independent_https_required_for_both_channels(self):
        for url in ("https://ghostty.org/", "https://TIP.files.ghostty.org./appcast.xml",
                    "https://Ghostty。org/", "https://user@example.com/x", "http://example.com",
                    "https://example.com:invalid/", "https://example.com/test#x", "https://example.com/a b"):
            for field in ("WB_UPDATE_FEED", "WB_UPDATE_TIP_FEED"):
                with self.subTest(url=url, field=field), self.assertRaises(ValueError):
                    bundle.update_settings({**self.base, field: url})


if __name__ == "__main__":
    unittest.main()
