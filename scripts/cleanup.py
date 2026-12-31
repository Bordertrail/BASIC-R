"""Bound verified releases, rollback copies and completed test runs.

Only rotate outputs explicitly registered by these scripts. Never sweep arbitrary
target directories, user-selected output paths, or an unverified backup.
"""
import argparse
import contextlib
import fcntl
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile

from bundle import NAME
import scratch
from version import FIRST, NOTES, PREFIX

ROOT = Path(__file__).resolve().parents[1]
STAMP = ".basic-r-complete"
# App, package, release notes and source each have a hex digest followed by
# one ASCII space or the final newline. Older records have fewer fields.
MAX_STAMP_BYTES = 4 * (hashlib.sha256().digest_size * 2 + 1)
PKG = "BASIC-R.pkg"
SOURCE = "BASIC-R-source.tar.gz"
TRANSIENT = ".basic-r-transient"


def sha(path):
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()


def local(directory):
    if directory.resolve() != directory.absolute():
        raise ValueError(f"Redirected build directory: {directory}")


@contextlib.contextmanager
def locked(directory):
    local(directory)
    directory.mkdir(parents=True, exist_ok=True)
    fd = os.open(directory / ".retention.lock", os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW, 0o600)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX)
        yield
    finally:
        os.close(fd)


def complete(directory, value):
    with (directory / STAMP).open("x") as out:
        out.write(value + "\n")


def completed(base, pattern):
    if not base.exists():
        return []
    local(base)
    records = []
    for folder in base.iterdir():
        if not re.fullmatch(pattern, folder.name) or folder.is_symlink() or not folder.is_dir():
            continue
        stamp = folder / STAMP
        if not stamp.is_symlink() and stamp.is_file() and stamp.stat().st_size <= MAX_STAMP_BYTES:
            try:
                value = stamp.read_text(encoding="ascii").strip()
            except UnicodeError:
                continue
            records.append((stamp.stat().st_mtime_ns, folder, value))
    return sorted(records, reverse=True)


def prune_apps(base, release, verify, apply, current=None, retained=None):
    """Call under the publication lock. A changed record never displaces a good backup."""
    kept = {} if retained is None else retained
    if current:
        kept.setdefault(current, None)
    pattern = r"release-[0-9]+" if release else r"build-[a-zA-Z0-9_-]+"
    records = completed(base, pattern)
    if release:
        records.sort(key=lambda r: int(r[1].name[8:]), reverse=True)
    for _, folder, record in records:
        app = folder / NAME
        files = [app, folder / STAMP]
        if release:
            files.append(folder / PKG)
            if len(record.split()) >= 3:
                files.append(folder / NOTES)
            if len(record.split()) == 4:
                files.append(folder / SOURCE)
        if (app.is_symlink() or not app.is_dir()
                or any(p.is_symlink() or not p.is_file() for p in files[1:])):
            continue
        fields = record.split()
        if len(fields) != len(files) - 1:
            continue
        try:
            digest = verify(app)
        except (ValueError, OSError, subprocess.CalledProcessError) as error:
            print(f"Preserving unverifiable backup {app}: {error}", file=sys.stderr)
            continue
        if fields != [digest, *(sha(p) for p in files[2:])]:
            continue
        if digest != current and digest not in kept and len(kept) < 2:
            kept[digest] = app
            continue
        if in_use(app):
            print("Preserving running application", app, file=sys.stderr)
            continue
        print("Expire", app, "+ package" if release else "(rollback)")
        if apply:
            # Preserve e.g. hand-written notes and benchmark.json.
            shutil.rmtree(app)
            for item in files[1:]:
                item.unlink()
            if not any(folder.iterdir()):
                folder.rmdir()
    return kept


def retain_versions(dist, verify, apply, current=None, archive=None):
    """One two-version budget across verified packages and displaced bundles."""
    kept = prune_apps(dist, True, verify, apply)
    return prune_apps(archive or dist / "rollback", False, verify, apply,
                      current=current, retained=kept)


def publish(stage, dist, verify):
    from compare_bundles import manifest
    with locked(dist):
        app, pkg = stage / "root" / NAME, stage / PKG
        digest = verify(app)
        checksum = sha(pkg)
        info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
        number = info["CFBundleVersion"]
        if (not re.fullmatch(r"[1-9][0-9]{0,3}", number) or int(number) < FIRST
                or info.get("CFBundleShortVersionString") != PREFIX + number):
            raise ValueError("Package build number does not match its version")
        notes = app / "Contents/Resources" / NOTES
        if notes.is_symlink() or not notes.is_file():
            raise ValueError("Missing release notes")
        notes_sha = sha(notes)
        source = stage / SOURCE
        if not source.is_file() or source.is_symlink():
            raise ValueError("Missing verified source archive")
        source_sha = sha(source)
        dest = dist / f"release-{number}"
        if dest.exists() or dest.is_symlink():
            records = {p: record for _, p, record in completed(dist, r"release-[0-9]+")}
            if (dest in records and not (dest / NAME).is_symlink() and (dest / NAME).is_dir()
                    and all(not p.is_symlink() and p.is_file() for p in (dest / PKG, dest / NOTES, dest / SOURCE))
                    and records[dest] == f"{digest} {sha(dest / PKG)} {notes_sha} {source_sha}"
                    and sha(dest / SOURCE) == source_sha and sha(dest / NOTES) == notes_sha
                    and manifest(dest / NAME) == manifest(app)):
                # The package timestamp can differ between identical builds.
                retain_versions(dist, verify, True)
                return dest
            raise FileExistsError(f"Refusing to replace {dest}. Check the release tag and bundle.")
        if any(int(p.name[8:]) > int(number) for _, p, _ in completed(dist, r"release-[0-9]+")):
            raise ValueError("Use an isolated build directory to package an older release")
        # Move the app and its verified pkg together on the same volume.
        output = stage / "verified"
        output.mkdir()
        shutil.copyfile(notes, output / NOTES)
        source.rename(output / SOURCE)
        app.rename(output / NAME)
        pkg.rename(output / PKG)
        complete(output, f"{digest} {checksum} {notes_sha} {source_sha}")
        output.rename(dest)
        retain_versions(dist, verify, True)
        return dest


def prune_runs(target, apply, keep=0):
    runs = [p for _, p, tag in completed(target, r"checks-[a-zA-Z0-9_]+") if tag == "checks"]
    for run in runs[keep:]:
        print("Expire", run)
        if apply:
            shutil.rmtree(run)


def finish_run(target, run):
    """Keep only explicitly captured screenshots and their matching log."""
    if run.parent != target or not re.fullmatch(r"checks-[a-zA-Z0-9]{6}", run.name):
        raise ValueError("Unexpected check directory")
    with locked(target):
        # A matching directory name alone must never authorize deletion.
        record = scratch.identity(run)
        marker = run / scratch.MARK
        if (not record or (run / STAMP).exists() or (run / STAMP).is_symlink()
                or marker.is_symlink() or not marker.is_file()
                or marker.stat().st_size != len(record) or marker.read_bytes() != record):
            raise ValueError("Unregistered check directory")
        captures = run / "screenshots"
        retained = (captures.is_dir() and not captures.is_symlink()
                    and any(p.is_file() and not p.is_symlink() for p in captures.rglob("*.png")))
        prune_runs(target, True)
        if retained:
            complete(run, "checks")
        else:
            shutil.rmtree(run)


def prune_sources(base, apply, keep=2):
    local(base)
    files = sorted((p for p in base.glob("BASIC-R-source-*.tar.gz")
                    if re.fullmatch(r"BASIC-R-source-[0-9a-f]{12}\.tar\.gz", p.name)
                    and not p.is_symlink() and p.is_file()),
                   key=lambda p: p.stat().st_mtime_ns, reverse=True)
    valid = 0
    for path in files:
        if path.name != f"BASIC-R-source-{sha(path)[:12]}.tar.gz":
            continue
        valid += 1
        if valid > keep:
            print("Expire", path)
            if apply:
                path.unlink()


def development_outputs(root):
    for folder in ("dist", "dist/release", "target/metrics", "target/engineQA"):
        yield root / folder / NAME


def bundle_digest(app):
    from compare_bundles import manifest
    tree = json.dumps(manifest(app), sort_keys=True, separators=(",", ":"))
    return hashlib.sha256(tree.encode("ascii")).hexdigest()


def publish_bundle(root, raw, built):
    """Record only verified scratch apps under the four default output paths."""
    from bundle import destination, publish
    app = destination(raw)
    if app not in development_outputs(root):
        return publish(raw, built)
    marker = app.parent / TRANSIENT
    with locked(root / "dist"):
        previous = registered_digests(marker)
        if marker.is_symlink() or (marker.exists() and not previous):
            raise ValueError(f"Unrecognized build marker: {marker}")
        current = None
        if app.exists():
            if in_use(app):
                raise RuntimeError(f"Build still in use: {app}")
            current = bundle_digest(app) if previous else None
            if previous and current not in previous:
                raise ValueError(f"Preserving locally modified build: {app}")
        incoming = bundle_digest(built)

        def record(*digests):
            with tempfile.TemporaryDirectory(dir=app.parent) as tmp:
                pending = Path(tmp) / TRANSIENT
                pending.write_text("bundle " + " ".join(digests) + "\n", encoding="ascii")
                pending.replace(marker)

        # Termination on either side of renamex_np must leave a recognizable
        # output. Never extend that protection to an unregistered old app.
        def prepare():
            if current and current != incoming:
                record(current, incoming)
            elif not app.exists():
                record(incoming)

        result = publish(raw, built, before_swap=prepare)
        record(incoming)
        return result


def registered_digests(marker):
    if marker.is_symlink() or not marker.is_file() or marker.stat().st_size not in (72, 137):
        return None
    match = re.fullmatch(rb"bundle ([0-9a-f]{64}(?: [0-9a-f]{64})?)\n", marker.read_bytes())
    return match[1].decode("ascii").split() if match else None


def in_use(app):
    result = subprocess.run(["/usr/sbin/lsof", "-nP", "-t", app / "Contents/MacOS/BASIC-R"],
                            capture_output=True)
    return result.returncode != 1 or bool(result.stderr)


def prune_development(root, apply):
    """Call under the dist lock. Never delete changed, linked or running apps."""
    for app in development_outputs(root):
        if not app.is_dir() or app.resolve() != app or (app.parent / STAMP).exists():
            continue
        marker = app.parent / TRANSIENT
        digests = registered_digests(marker)
        if not digests:
            continue
        try:
            if bundle_digest(app) not in digests or in_use(app):
                continue
        except (OSError, ValueError) as error:
            print(f"Preserving unverified build {app}: {error}", file=sys.stderr)
            continue
        print("Expire", app)
        if apply:
            shutil.rmtree(app)
            marker.unlink()
            if app.parent != root / "dist" and not any(app.parent.iterdir()):
                app.parent.rmdir()


def prune_intermediates(root, apply):
    scratch.prune(root, apply)
    dist = root / "dist"
    with locked(dist):
        prune_development(root, apply)
    # Release sources are already stored alongside their matching app.
    if (dist / "sources").exists():
        with locked(dist / "sources"):
            prune_sources(dist / "sources", apply, keep=0)
    with locked(root / "target"):
        prune_runs(root / "target", apply)


def main():
    from install_local import verify
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--apply", action="store_true", help="apply the previewed retention rules")
    mode.add_argument("--publish", type=Path, help=argparse.SUPPRESS)
    mode.add_argument("--finish-run", type=Path, help=argparse.SUPPRESS)
    args = parser.parse_args()
    dist, target = ROOT / "dist", ROOT / "target"
    if args.publish:
        stage = args.publish.absolute()
        local(stage)
        if stage.parent != target or not re.fullmatch(r"installer\.[a-zA-Z0-9]{6}", stage.name):
            parser.error("Unexpected installer stage")
        from archive_source import archive
        import version
        build = version.resolve(ROOT)
        version.verify(stage / "root" / NAME, build)
        archive(ROOT, stage / "archive").rename(stage / SOURCE)
        if version.resolve(ROOT) != build:
            raise ValueError("Revision changed during source packaging")
        dest = publish(stage, dist, verify)
        print(dest / NAME)
        print(dest / NOTES)
        print(sha(dest / PKG), dest / PKG)
        print(sha(dest / SOURCE), dest / SOURCE)
        prune_intermediates(ROOT, True)
        return
    if args.finish_run:
        finish_run(target, args.finish_run.absolute())
        return
    if not args.apply:
        print("Preview only. Use --apply to expire managed outputs.")
    with locked(dist):
        retain_versions(dist, verify, args.apply)
    prune_intermediates(ROOT, args.apply)


if __name__ == "__main__":
    main()
