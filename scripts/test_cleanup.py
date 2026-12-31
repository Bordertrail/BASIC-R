"""Retention tests only touch disposable data."""
from pathlib import Path
import os
import plistlib
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import archive_source
import bundle
import check_git_navigation
import cleanup
import install_local
import scratch
import update_fixture
from bundle import NAME
from window_session import capture_group, failure_detail, git_window_timeout, window_session


class WindowCaptures(unittest.TestCase):
    def test_missing_image_includes_failed_step_without_private_text(self):
        self.assertEqual(failure_detail("Drag fixture timeout step=5 active=false error=private\n"
                                        "M0 created=2 released=2 remaining=0"),
                         " (Drag fixture timeout step=5 active=false)")
        self.assertEqual(failure_detail("Split failed step=73"), " (Split failed step=73)")
        self.assertEqual(failure_detail("Service timeout recovered=true\nSnapshot service-timeout"), "")

    def test_foreground_timeout_identifies_last_matching_sample(self):
        active = "Git switch n=8 retry=0 active=true loading=false repo=true"
        lost = "Git switch n=9 retry=60 active=false loading=false"
        failure = "Git activation timeout step=8"
        output = "\n".join([active, lost.replace("60", "0"), lost + " repo=true",
                            failure, lost.replace("false", "true")])
        self.assertEqual(git_window_timeout(output), f"{failure} ({lost})")
        self.assertEqual(git_window_timeout(active + "\n" + failure), failure)
        self.assertIsNone(git_window_timeout(active + "\nGit activation invalidated=true"))
        self.assertEqual(git_window_timeout("Git reveal timeout step=1"), "Git reveal timeout step=1")

    def test_shared_fixtures_have_one_capture_producer_per_group(self):
        for probe in (
            {"kitty": "keys"}, {"foreground": "reveal"},
            {"clip": True, "parent_sheet": "ClipHost"}, {"cli_history": "early"},
            *({"service_splits": kind} for kind in
              ("group-project", "group-tools", "endpoint", "undo", "vacant")),
        ):
            with self.subTest(probe=probe):
                self.assertIsNone(capture_group(probe))
        producers = (
            {"kitty": True}, {"foreground": True}, {"viewer": True}, {"clip": True},
            {"service_splits": True}, {"service_splits": "timeout"},
            {"service_splits": "history"}, {"cli_history": "initial"},
            {"cli_history": "reopen"}, {"file_ui": True}, {"catalog": "quit-review"},
        )
        self.assertEqual([capture_group(probe) for probe in producers], [
            "kitty", "git-foreground", "viewer", "clip", "service-splits", "service-timeout",
            "service-history", "cli-history-initial", "cli-history-reopen", "files", "quit-review",
        ])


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

    def test_update_host_reclaims_only_its_empty_files_even_on_failure(self):
        library = self.root / "Library"
        preferences = library / "Preferences"
        preferences.mkdir(parents=True)
        real = preferences / "dev.rustworkbench.app.plist"
        real.write_bytes(b"unchanged")
        with patch.object(Path, "home", return_value=self.root), \
                patch.object(update_fixture.subprocess, "run") as defaults, self.assertRaises(InterruptedError):
            with update_fixture.temporary_host(install=True) as host:
                prefs = preferences / (host + ".plist")
                prefs.write_bytes(plistlib.dumps({}, fmt=plistlib.FMT_BINARY))
                cache = library / "Caches" / host
                (cache / "org.sparkle-project.Sparkle/Installation").mkdir(parents=True)
                raise InterruptedError()
        self.assertEqual(defaults.call_args.args[0], ["/usr/bin/defaults", "delete", host])
        self.assertFalse(prefs.exists())
        self.assertFalse(cache.exists())
        self.assertEqual(real.read_bytes(), b"unchanged")

    def test_update_host_refuses_existing_and_redirected_paths(self):
        preferences = self.root / "Library/Preferences"
        preferences.mkdir(parents=True)
        saved = self.root / "untouched"
        saved.write_text("keep")
        with patch.object(Path, "home", return_value=self.root), \
                patch.object(update_fixture.subprocess, "run") as defaults, \
                patch.object(update_fixture.uuid, "uuid4") as random:
            random.return_value.hex = "0" * 32
            with update_fixture.temporary_host() as host:
                link = preferences / (host + ".plist")
                link.symlink_to(saved)
            with self.assertRaises(FileExistsError), update_fixture.temporary_host():
                self.fail("must not reuse a test domain")
            defaults.assert_not_called()
        self.assertTrue(link.is_symlink())
        self.assertEqual(saved.read_text(), "keep")

    def publish(self, version, number=None, verify=digest):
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
            return cleanup.publish(stage, self.dist, verify)

    def test_release_with_four_full_sha256_records_rotates_and_republishes(self):
        def verify(app):
            return cleanup.sha(install_local.binary_path(app))

        first = self.publish("a", verify=verify)
        self.assertEqual((first / cleanup.STAMP).stat().st_size, 260)
        self.assertEqual(first, self.publish("a", verify=verify))
        second = self.publish("b", verify=verify)
        third = self.publish("c", verify=verify)
        self.assertCountEqual(self.dist.glob("release-*"), [second, third])
        with patch.object(install_local, "verify", side_effect=verify):
            archive = self.dist / "rollback"
            current, _ = install_local.install(second / NAME, self.apps, archive)
            _, rollback = install_local.install(third / NAME, self.apps, archive, current)
        self.assertEqual(rollback, second / NAME)
        self.assertFalse(list(archive.glob("*/" + NAME)))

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

    def test_plain_checks_and_empty_capture_runs_leave_no_log(self):
        target = self.root / "target"
        for empty in (False, True):
            with self.subTest(empty_capture_directory=empty):
                run = target / "checks-ABC123"
                run.mkdir(mode=0o700, parents=True)
                with scratch.active(self.root, run), (run / "verify.log").open("w") as log:
                    log.write("checking")
                    if empty:
                        (run / "screenshots").mkdir()
                    cleanup.finish_run(target, run)
                self.assertFalse(run.exists())

    def test_only_latest_explicit_screenshots_survive_until_cleanup(self):
        target = self.root / "target"
        first = target / "checks-first1"
        second = target / "checks-other2"
        for run in (first, second):
            run.mkdir(mode=0o700, parents=True)
            with scratch.active(self.root, run):
                image = run / "screenshots/splits/page.png"
                image.parent.mkdir(parents=True)
                image.write_bytes(b"image")
                (run / "verify.log").write_text("matches")
                cleanup.finish_run(target, run)
            self.assertTrue(image.exists())
            self.assertEqual((run / "verify.log").read_text(), "matches")
        self.assertFalse(first.exists())
        cleanup.prune_intermediates(self.root, True)
        self.assertFalse(second.exists())

    def test_finish_cannot_remove_unregistered_or_redirected_directory(self):
        target = self.root / "target"
        folder = target / "checks-notour"
        folder.mkdir(mode=0o700, parents=True)
        (folder / "document").write_text("untouched")
        link = target / "checks-alias1"
        link.symlink_to(folder, target_is_directory=True)
        for path in (folder, link):
            with self.assertRaises(ValueError):
                cleanup.finish_run(target, path)
        (folder / scratch.MARK).write_bytes(b"wrong")
        with self.assertRaises(ValueError):
            cleanup.finish_run(target, folder)
        self.assertTrue(link.is_symlink())
        self.assertEqual((folder / "document").read_text(), "untouched")

    def test_source_build_failure_removes_extraction(self):
        with patch.object(archive_source, "archive", side_effect=ValueError("test")):
            with self.assertRaises(ValueError):
                archive_source.verify_build(self.root)
        self.assertFalse(list((self.root / "target").iterdir()))

    def test_git_navigation_fixture_is_removed_even_when_child_fails(self):
        with patch("builtins.print"):
            check_git_navigation.run_check(self.root, "/usr/bin/true", "fixture")
            self.assertFalse(list((self.root / "target").iterdir()))
            with self.assertRaises(subprocess.CalledProcessError):
                check_git_navigation.run_check(self.root, "/usr/bin/false", "fixture")
            self.assertFalse(list((self.root / "target").iterdir()))

    def test_abandoned_stages_only_after_last_holder_exits(self):
        for path in ("target/installer.ABc678", "target/checks-ABC123", "target/from-archive-xy1234_a",
                     "target/git-navigation-abcd1234", "target/tile-host.HiJ123", "target/pasteboard.123456",
                     "target/engine-qa-11223344", "target/wb-links-1234abcd", ".cache/sparkle.Ab12cD",
                     ".cache/engine.A1B2C3", "dist/.basic-r-build-abc123_x",
                     "dist/release/.basic-r-build-abcdef12", "target/metrics/.basic-r-build-abcdef12",
                     "target/engineQA/.basic-r-build-abcdef12", "dist/sources/.basic-r-source-xy1234_a",
                     "dist/rollback/build-abcdefgh"):
            with self.subTest(path=path):
                folder = self.root / path
                folder.mkdir(parents=True, mode=0o700)
                with scratch.active(self.root, folder) as lease:
                    (folder / "intermediate").write_bytes(b"never a published release")
                    scratch.prune(self.root, True)
                    self.assertTrue(folder.is_dir())
                    worker = subprocess.Popen([sys.executable, "-c", "import sys; sys.stdin.read()"],
                                              pass_fds=(lease,), stdin=subprocess.PIPE)
                with worker:
                    try:
                        scratch.prune(self.root, True)
                        self.assertTrue(folder.is_dir())
                    finally:
                        worker.stdin.close()
                scratch.prune(self.root, False)
                self.assertTrue(folder.is_dir())
                scratch.prune(self.root, True)
                self.assertFalse(folder.exists())

    def test_interrupted_bash_stage_and_ignored_neighbours(self):
        parent = self.root / "target"
        parent.mkdir()
        victim = parent / "installer.aBc123"
        victim.mkdir(mode=0o700)
        # Use the same descriptor handoff as installer.sh. Interrupt only
        # this disposable child shell while its built-in read is blocked.
        shell = 'exec 8>"$1/.basic-r-work"; "$2" -B -c "$3" "$1"; echo ready; read -r reply'
        register = ('import sys; from pathlib import Path; sys.path.insert(0, '
                    + repr(str(Path(__file__).resolve().parent))
                    + '); import scratch; scratch.register(Path(sys.argv[1]), 8)')
        with subprocess.Popen(["/bin/bash", "-ec", shell, "fixture", victim, sys.executable, register],
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
            try:
                self.assertEqual(child.stdout.readline(), b"ready\n")
                scratch.prune(self.root, True)
                self.assertTrue(victim.exists())
            finally:
                child.kill()
        copied = (victim / scratch.MARK).read_bytes()
        other = parent / "installer.xYz789"
        other.mkdir(mode=0o700)
        (other / scratch.MARK).write_bytes(copied)
        linked = parent / "checks-aaaaaa"
        linked.symlink_to(other, target_is_directory=True)
        foreign = parent / "checks-bbbbbb"
        foreign.mkdir(mode=0o700)
        (foreign / scratch.MARK).symlink_to(other / scratch.MARK)
        scratch.prune(self.root, True)
        self.assertFalse(victim.exists())
        self.assertTrue(linked.is_symlink() and (foreign / scratch.MARK).is_symlink())
        self.assertEqual((other / scratch.MARK).read_bytes(), copied)

    def test_never_reap_custom_completed_moved_or_public_stage(self):
        paths = [self.root / name for name in (
            "outside/installer.abcdef", "target/checks-123456", "target/installer.123456",
            "dist/.basic-r-build-a1b2c3d4", "dist/release-112")]
        for folder in paths:
            folder.mkdir(parents=True, mode=0o700)
            with (folder / scratch.MARK).open("xb") as marker:
                scratch.register(folder, marker.fileno())
        cleanup.complete(paths[1], "checks")
        paths[2] = paths[2].rename(paths[2].with_name("installer.654321"))
        os.chmod(paths[3], 0o755)
        scratch.prune(self.root, True)
        self.assertTrue(all(p.is_dir() for p in paths))

    def test_aborted_copy_does_not_leave_a_backup(self):
        archive = self.dist / "rollback"
        with patch.object(install_local, "verify", side_effect=digest), \
                patch.object(install_local.subprocess, "run", side_effect=OSError("failed copy")), \
                self.assertRaises(OSError):
            install_local.install(build(self.root / "a", "a"), self.apps, archive)
        self.assertFalse(list(archive.iterdir()))
        self.assertFalse((self.apps / NAME).exists())

    def test_interrupted_install_only_reaps_a_pre_swap_copy(self):
        target = build(self.apps, "old")
        source = build(self.root / "candidate", "new")
        archive = self.dist / "rollback"
        # Exercise ditto and the real directory swap. Stop the child during
        # verification on either side of the swap, without unwinding Python.
        child = """
import os, sys, install_local
from pathlib import Path
source, apps, archive = map(Path, sys.argv[1:4])
def verify(app):
    value = install_local.binary_path(app).read_text()
    if value == 'new' and app != source and (app.parent == apps) == (sys.argv[4] == 'after'):
        os._exit(37)
    return value
install_local.verify = verify
install_local.install(source, apps, archive, 'old')
"""
        for phase in ("before", "after"):
            with self.subTest(phase=phase):
                run = subprocess.run([sys.executable, "-B", "-c", child, source, self.apps, archive, phase],
                                     cwd=Path(__file__).parent, timeout=15)
                self.assertEqual(run.returncode, 37)
                copy, = archive.glob("build-*/" + NAME)
                self.assertEqual(digest(copy), "new" if phase == "before" else "old")
                cleanup.prune_intermediates(self.root, True)
                self.assertEqual(digest(source), "new")
                if phase == "before":
                    self.assertEqual(digest(target), "old")
                    self.assertEqual(list(archive.iterdir()), [])
                else:
                    self.assertEqual(digest(target), "new")
                    self.assertEqual(digest(copy), "old")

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

    def stage_development_app(self, path, version="test"):
        stage = bundle.stage(path)
        build(stage.parent, version)
        (stage / "Contents/Info.plist").write_bytes(plistlib.dumps(dict(
            CFBundleIdentifier=bundle.IDENTIFIER, CFBundleExecutable="BASIC-R")))
        return stage

    def development_app(self, path):
        return cleanup.publish_bundle(self.root, path, self.stage_development_app(path))

    def test_development_swap_interruption_allows_only_the_two_registered_digests(self):
        for failed_at, path in zip(("before", "after", "modified"), cleanup.development_outputs(self.root)):
            with self.subTest(failed_at=failed_at):
                old = self.development_app(path)
                stage = self.stage_development_app(path, "next")
                with scratch.active(self.root, stage.parent):
                    if failed_at == "before":
                        with patch.object(bundle.ctypes, "CDLL") as libc:
                            libc.return_value.renamex_np.return_value = -1
                            with self.assertRaises(OSError):
                                cleanup.publish_bundle(self.root, path, stage)
                        self.assertEqual(digest(old), "test")
                    else:
                        remove = bundle.shutil.rmtree

                        def stop_at_old_copy(folder, *args, **kwargs):
                            if folder == stage:
                                raise InterruptedError("Interrupted while removing old app")
                            return remove(folder, *args, **kwargs)

                        with patch.object(bundle.shutil, "rmtree", side_effect=stop_at_old_copy), \
                                self.assertRaises(InterruptedError):
                            cleanup.publish_bundle(self.root, path, stage)
                        self.assertEqual(digest(path), "next")
                        self.assertEqual(digest(stage), "test")
                    scratch.prune(self.root, True)
                    self.assertTrue(stage.is_dir())
                scratch.prune(self.root, True)
                self.assertFalse(stage.parent.exists())
                if failed_at == "modified":
                    (path / "note").write_text("manual")
                    cleanup.prune_intermediates(self.root, True)
                    self.assertEqual((path / "note").read_text(), "manual")
                    with self.assertRaisesRegex(ValueError, "modified"):
                        self.development_app(path)
                else:
                    self.assertEqual(self.development_app(path), path)
                    self.assertEqual((path.parent / cleanup.TRANSIENT).stat().st_size, 72)

    def test_packaging_shell_holds_the_stage_through_publication(self):
        path = self.dist / NAME
        stage = self.stage_development_app(path)
        with scratch.active(self.root, stage.parent):
            self.assertEqual(cleanup.publish_bundle(self.root, path, stage), path)
            self.assertTrue((stage.parent / scratch.MARK).exists())
        scratch.prune(self.root, True)
        self.assertFalse(stage.parent.exists())
        self.assertEqual(digest(path), "test")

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

    def test_rebuilding_keeps_running_and_modified_development_copies(self):
        app = self.development_app(self.dist / NAME)
        marker = app.parent / cleanup.TRANSIENT
        digest = marker.read_bytes()
        binary = app / "Contents/MacOS/BASIC-R"
        # An open handle also protects the gaps between test launches.
        with window_session(binary, self.root):
            cleanup.prune_intermediates(self.root, True)
            self.assertTrue(binary.exists())
            with self.assertRaisesRegex(RuntimeError, "in use"):
                self.development_app(app)
        self.assertEqual(marker.read_bytes(), digest)
        self.assertEqual(self.development_app(app), app)
        (app / "note").write_text("preserve")
        with self.assertRaisesRegex(ValueError, "modified"):
            self.development_app(app)
        self.assertEqual((app / "note").read_text(), "preserve")
        self.assertEqual(marker.read_bytes(), digest)

    def test_rollback_window_session_protects_both_inputs_until_exit(self):
        paths = list(cleanup.development_outputs(self.root))[:3]
        first, second, other = map(self.development_app, paths)
        binary = install_local.binary_path
        with window_session(binary(first), self.root, related=(binary(second),)):
            cleanup.prune_intermediates(self.root, True)
            self.assertTrue(first.exists() and second.exists())
            self.assertFalse(other.exists())
        cleanup.prune_intermediates(self.root, True)
        self.assertFalse(first.exists() or second.exists())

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
