"""Bound verified releases, rollback copies and completed test runs.

Only rotate outputs explicitly registered by these scripts. Never sweep arbitrary
target directories, user-selected output paths, or an unverified backup.
"""
import argparse
import contextlib
import fcntl
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

from bundle import NAME

ROOT = Path(__file__).resolve().parents[1]
STAMP = ".basic-r-complete"
PKG = "BASIC-R.pkg"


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
        if not stamp.is_symlink() and stamp.is_file() and stamp.stat().st_size <= 256:
            try:
                value = stamp.read_text(encoding="ascii").strip()
            except UnicodeError:
                continue
            records.append((stamp.stat().st_mtime_ns, folder, value))
    return sorted(records, reverse=True)


def prune_apps(base, release, verify, apply, current=None):
    """Call under the publication lock. A changed record never displaces a good backup."""
    kept = set()
    pattern = r"release-[0-9]+" if release else r"build-[a-zA-Z0-9_-]+"
    for _, folder, record in completed(base, pattern):
        app = folder / NAME
        files = [app, folder / STAMP]
        if release:
            files.append(folder / PKG)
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
        if fields[0] != digest or (release and sha(files[-1]) != fields[1]):
            continue
        if digest != current and digest not in kept and len(kept) < 2:
            kept.add(digest)
            continue
        print("Expire", app, "+ package" if release else "(rollback)")
        if apply:
            # Preserve e.g. hand-written notes and benchmark.json.
            shutil.rmtree(app)
            for item in files[1:]:
                item.unlink()
            if not any(folder.iterdir()):
                folder.rmdir()


def publish(stage, dist, verify):
    from compare_bundles import manifest
    with locked(dist):
        app, pkg = stage / "root" / NAME, stage / PKG
        digest = verify(app)
        checksum = sha(pkg)
        records = completed(dist, r"release-[0-9]+")
        if records:
            _, last, record = records[0]
            if (record.split()[:1] == [digest] and not (last / PKG).is_symlink()
                    and not (last / NAME).is_symlink() and (last / NAME).is_dir()
                    and (last / PKG).is_file() and record == f"{digest} {sha(last / PKG)}"
                    and manifest(last / NAME) == manifest(app)):
                # The package timestamp can differ between identical builds.
                prune_apps(dist, True, verify, True)
                return last
        number = max((int(p.name[8:]) for p in dist.iterdir()
                      if re.fullmatch(r"release-[0-9]+", p.name)), default=0) + 1
        dest = dist / f"release-{number}"
        # Move the app and its verified pkg together on the same volume.
        output = stage / "verified"
        output.mkdir()
        app.rename(output / NAME)
        pkg.rename(output / PKG)
        complete(output, f"{digest} {checksum}")
        output.rename(dest)
        prune_apps(dist, True, verify, True)
        return dest


def prune_runs(target, apply):
    runs = [p for _, p, tag in completed(target, r"checks-[a-zA-Z0-9_]+") if tag == "checks"]
    for run in runs[5:]:
        print("Expire", run)
        if apply:
            shutil.rmtree(run)


def prune_sources(base, apply):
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
        if valid > 2:
            print("Expire", path)
            if apply:
                path.unlink()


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
        dest = publish(stage, dist, verify)
        print(dest / NAME)
        print(sha(dest / PKG), dest / PKG)
        return
    if args.finish_run:
        run = args.finish_run.absolute()
        local(run)
        if run.parent != target or not re.fullmatch(r"checks-[a-zA-Z0-9_]+", run.name):
            parser.error("Unexpected check directory")
        with locked(target):
            complete(run, "checks")
            prune_runs(target, True)
        return
    if not args.apply:
        print("Preview only. Use --apply to expire managed outputs.")
    with locked(dist):
        prune_apps(dist, True, verify, args.apply)
        prune_apps(dist / "rollback", False, verify, args.apply)
    if (dist / "sources").exists():
        with locked(dist / "sources"):
            prune_sources(dist / "sources", args.apply)
    with locked(target):
        prune_runs(target, args.apply)


if __name__ == "__main__":
    main()
