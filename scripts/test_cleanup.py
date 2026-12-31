"""Retention tests only touch disposable data."""
from pathlib import Path
import plistlib
import tempfile
import unittest
from unittest.mock import patch

import archive_source
import bundle
import cleanup
import install_local
from bundle import NAME


def digest(app):
    return (app / "Contents/MacOS/BASIC-R").read_text()


def build(path, version):
    exe = path / NAME / "Contents/MacOS/BASIC-R"
    exe.parent.mkdir(parents=True)
    exe.write_text(version)
    return path / NAME


class Retention(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.dist = self.root / "dist"
        self.apps = self.root / "Applications"
        self.apps.mkdir()

    def publish(self, version, number=None):
        with tempfile.TemporaryDirectory(dir=self.root) as folder:
            stage = Path(folder)
            app = build(stage / "root", version)
            number = str(number or (cleanup.FIRST + ord(version) - ord("a")))
            (app / "Contents/Info.plist").write_bytes(plistlib.dumps(dict(
                CFBundleVersion=number, CFBundleShortVersionString=cleanup.PREFIX + number)))
            (app / "Contents/Resources").mkdir()
            (app / "Contents/Resources" / cleanup.NOTES).write_text(version)
            (stage / cleanup.PKG).write_text(version)
            (stage / cleanup.SOURCE).write_text("source-" + version)
            return cleanup.publish(stage, self.dist, digest)

    def test_number_is_from_bundle_and_collision_does_not_replace_anything(self):
        original = self.publish("a", 217)
        self.assertEqual(original.name, "release-217")
        with self.assertRaises(FileExistsError):
            self.publish("b", 217)
        with self.assertRaises(ValueError):
            self.publish("c", 216)
        self.assertEqual((original / cleanup.NOTES).read_text(), "a")
        self.assertEqual(digest(original / NAME), "a")
        self.assertEqual((original / cleanup.PKG).read_text(), "a")

    def test_local_edits_to_notes_are_preserved(self):
        original = self.publish("a")
        (original / cleanup.NOTES).write_text("annotated")
        self.publish("b")
        self.publish("c")
        self.assertEqual((original / cleanup.NOTES).read_text(), "annotated")

    def test_release_pair_repeated_build_and_user_notes(self):
        first = self.publish("a")
        note = first / "benchmark.json"
        note.write_text("keep")
        second = self.publish("b")
        with self.assertRaises(ValueError):
            bundle.stage(first / NAME)
        self.assertEqual(second, self.publish("b"))
        self.assertTrue((first / NAME).exists())
        third = self.publish("c")
        self.assertFalse((first / NAME).exists())
        self.assertFalse((first / cleanup.PKG).exists())
        self.assertFalse((first / cleanup.NOTES).exists())
        self.assertFalse((first / cleanup.SOURCE).exists())
        self.assertEqual(note.read_text(), "keep")
        for folder in (second, third):
            self.assertEqual(digest(folder / NAME), (folder / cleanup.PKG).read_text())
            self.assertEqual((folder / cleanup.SOURCE).read_text(), "source-" + digest(folder / NAME))

    def test_unmanaged_changed_and_linked_copies_never_count(self):
        foreign = build(self.dist / "release-14", "user")
        original = self.publish("a")
        (original / cleanup.PKG).write_text("modified")
        good = self.publish("b")
        (self.dist / "release-91").symlink_to(original)
        self.publish("c")
        self.assertTrue((good / NAME).exists())
        self.publish("d")
        self.assertFalse(good.exists())
        self.assertTrue(foreign.exists())
        self.assertTrue((original / NAME).exists())
        self.assertTrue((self.dist / "release-91").is_symlink())

    @patch.object(install_local, "verify", side_effect=digest)
    def test_install_rotate_and_restore(self, verify):
        archive = self.dist / "rollback"
        prev = None
        for version in "abcd":
            prev, backup = install_local.install(build(self.root / version, version),
                                                 self.apps, archive, prev)
        self.assertEqual(digest(backup), "c")
        self.assertCountEqual([digest(p) for p in archive.glob("*/" + NAME)], ["c"])
        install_local.install(backup, self.apps, archive, "d")
        self.assertEqual(digest(self.apps / NAME), "c")
        self.assertCountEqual([digest(p) for p in archive.glob("*/" + NAME)], ["d"])

    @patch.object(install_local, "verify", side_effect=digest)
    def test_releases_are_the_rollback_and_do_not_get_duplicated(self, verify):
        archive = self.dist / "rollback"
        first = self.publish("a") / NAME
        second = self.publish("b") / NAME
        install_local.install(first, self.apps, archive)
        current, old = install_local.install(second, self.apps, archive, "a")
        self.assertEqual(old, first)
        self.assertFalse(list(archive.glob("*/" + NAME)))
        self.assertEqual(install_local.install(old, self.apps, archive, current), ("a", second))
        self.assertFalse(list(archive.glob("*/" + NAME)))
        self.assertEqual(digest(self.apps / NAME), "a")

    def test_prune_order_uses_release_number_not_timestamp(self):
        first = self.publish("a")
        second = self.publish("b")
        (first / cleanup.STAMP).touch()
        third = self.publish("c")
        self.assertFalse(first.exists())
        self.assertTrue(second.exists() and third.exists())

    def test_finished_runs_expire_without_removing_active_tests(self):
        live = self.root / "checks-live"
        live.mkdir()
        for n in range(7):
            run = self.root / f"checks-{n}"
            run.mkdir()
            cleanup.complete(run, "checks")
        cleanup.prune_runs(self.root, False)
        self.assertEqual(len(list(self.root.glob("checks-*"))), 8)
        cleanup.prune_runs(self.root, True, keep=1)
        self.assertEqual(len(list(self.root.glob("checks-*"))), 2)
        cleanup.prune_runs(self.root, True)
        self.assertTrue(live.is_dir())
        self.assertEqual(len(list(self.root.glob("checks-*"))), 1)

    def test_source_build_failure_removes_extraction(self):
        with patch.object(archive_source, "archive", side_effect=ValueError("test")):
            with self.assertRaises(ValueError):
                archive_source.verify_build(self.root)
        self.assertFalse(list((self.root / "target").iterdir()))

    def test_aborted_copy_does_not_leave_a_backup(self):
        archive = self.dist / "rollback"
        with patch.object(install_local, "verify", side_effect=digest), \
                patch.object(install_local.subprocess, "run", side_effect=OSError("failed copy")), \
                self.assertRaises(OSError):
            install_local.install(build(self.root / "a", "a"), self.apps, archive)
        self.assertFalse(list(archive.iterdir()))
        self.assertFalse((self.apps / NAME).exists())

    def test_source_archive_rotation_and_link(self):
        self.dist.mkdir()
        for text in ("1", "2", "3"):
            tmp = self.dist / "source"
            tmp.write_text(text)
            tmp.rename(self.dist / f"BASIC-R-source-{cleanup.sha(tmp)[:12]}.tar.gz")
        link = self.dist / "BASIC-R-source-000000000000.tar.gz"
        link.symlink_to(self.apps)
        cleanup.prune_sources(self.dist, True)
        self.assertTrue(link.is_symlink())
        self.assertEqual(sum(p.is_file() for p in self.dist.iterdir()), 2)

    def test_running_old_release_deferred_until_next_cleanup(self):
        first = self.publish("a")
        second = self.publish("b")
        with patch.object(cleanup, "in_use", return_value=True):
            third = self.publish("c")
        self.assertTrue(first.exists())
        cleanup.retain_versions(self.dist, digest, True)
        self.assertFalse(first.exists())
        self.assertTrue(second.exists() and third.exists())

    def development_app(self, path):
        stage = bundle.stage(path)
        build(stage.parent, "test")
        (stage / "Contents/Info.plist").write_bytes(plistlib.dumps(dict(
            CFBundleIdentifier=bundle.IDENTIFIER, CFBundleExecutable="BASIC-R")))
        return cleanup.publish_bundle(self.root, path, stage)

    def test_cleanup_standalone_archives_and_registered_development_builds(self):
        builds = [self.development_app(p) for p in cleanup.development_outputs(self.root)]
        release = self.publish("a")
        custom = self.development_app(self.root / "custom" / NAME)
        sources = self.dist / "sources"
        sources.mkdir()
        temp = sources / "tmp"
        temp.write_text("generated")
        archived = temp.rename(sources / f"BASIC-R-source-{cleanup.sha(temp)[:12]}.tar.gz")
        note = sources / "BASIC-R-source-123456789abc.tar.gz"
        note.write_text("changed")
        cleanup.prune_intermediates(self.root, False)
        self.assertTrue(all(p.exists() for p in builds) and archived.exists())
        cleanup.prune_intermediates(self.root, True)
        self.assertFalse(any(p.exists() for p in builds) or archived.exists())
        self.assertTrue(custom.exists() and note.exists() and (release / cleanup.SOURCE).exists())

    def test_never_clean_untracked_running_or_changed_bundles(self):
        apps = [self.development_app(p) for p in cleanup.development_outputs(self.root)]
        (apps[0] / "notes").write_text("private addition")
        (apps[1].parent / cleanup.TRANSIENT).unlink()
        (apps[2] / "Contents/MacOS/BASIC-R").unlink()
        with patch.object(cleanup, "in_use", return_value=True):
            cleanup.prune_intermediates(self.root, True)
        self.assertTrue(all(p.exists() for p in apps))
        cleanup.prune_intermediates(self.root, True)
        self.assertTrue(all(p.exists() for p in apps[:3]))
        self.assertFalse(apps[3].exists())


if __name__ == "__main__":
    unittest.main()
