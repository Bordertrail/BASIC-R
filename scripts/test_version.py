"""Version, archive and bundle tests, with only temporary local repositories."""
import contextlib
import io
import plistlib
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import archive_source
import version


class Versions(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve() / "repository"
        self.root.mkdir()
        self.git("init", "-q")
        self.commit("first")

    def git(self, *args):
        return subprocess.check_output([
            "git", "-c", "user.name=BuildTest", "-c", "user.email=test@example.invalid",
            "-c", "commit.gpgSign=false", "-c", "tag.gpgSign=false",
            "-c", "core.hooksPath=/dev/null", *args], cwd=self.root, text=True).strip()

    def commit(self, name):
        (self.root / "source").write_text(name)
        self.git("add", "source")
        self.git("commit", "-qm", name)

    def test_clean_rebuild_and_tag_have_identical_identity(self):
        initial = version.resolve(self.root)
        self.assertEqual(initial.number, 113)
        self.assertFalse(initial.dirty)
        self.git("tag", "-a", initial.tag, "-m", "test")
        self.assertEqual(version.resolve(self.root), initial)
        self.commit("第二次")
        second = version.resolve(self.root)
        self.assertEqual(second.number, 114)
        self.assertIn("第二次", second.changes)
        self.assertNotIn("first", second.changes)
        self.git("tag", second.tag)
        self.assertEqual(version.resolve(self.root), second)
        (self.root / "extra").write_text("untracked")
        modified = version.resolve(self.root)
        self.assertTrue(modified.dirty)
        self.assertEqual(modified.number, 115)

    def test_ignore_other_branch_and_unrelated_tags(self):
        first = self.git("rev-parse", "HEAD")
        self.git("tag", "v1.0.0")
        self.commit("not on main")
        self.git("tag", "v0.1.900")
        self.git("switch", "--detach", "-q", first)
        self.assertEqual(version.resolve(self.root).number, 113)

    def test_deterministic_archive_and_nested_build(self):
        self.git("tag", "v0.1.115")
        self.commit("package")
        build = version.resolve(self.root)
        self.assertEqual(build.number, 116)
        archive_dir = self.root.parent / "archives"
        with patch.object(archive_source, "ENTRIES", ("source",)), contextlib.redirect_stdout(io.StringIO()):
            path = archive_source.archive(self.root, archive_dir)
            self.assertEqual(path, archive_source.archive(self.root, archive_dir))
            with tarfile.open(path) as data:
                data.extractall(self.root, filter="data")
            self.commit("foreign project")
            inner = self.root / "RustWorkbench"
            self.assertEqual(version.resolve(inner), build)
            (inner / "source").write_text("changed")
            self.assertTrue(version.resolve(inner).dirty)
            self.assertNotIn("foreign project", version.resolve(inner).changes)

    def test_dock_and_app_must_match(self):
        build = version.resolve(self.root)
        app = self.root / "BASIC-R.app"
        plugin = app / "Contents/PlugIns/BASICRDockTile.plugin"
        (app / "Contents/Resources").mkdir(parents=True)
        (plugin / "Contents").mkdir(parents=True)
        version.stamp(app, build)
        version.stamp(plugin, build, True)
        version.verify(app, build)
        info = plugin / "Contents/Info.plist"
        info.write_bytes(plistlib.dumps({"CFBundleVersion": "1"}))
        with self.assertRaises(ValueError):
            version.verify(app, build)


if __name__ == "__main__":
    unittest.main()
