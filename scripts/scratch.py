"""Recognize abandoned BASIC-R build stages without using age or a PID.

The creating shell keeps the descriptor open. A child can outlive that shell
and still hold its lock. Only registered, private directories in this checkout
are eligible after the last holder exits, including after SIGKILL or a reboot.
"""
import contextlib
import fcntl
import os
from pathlib import Path
import re
import shutil
import stat
import sys

ROOT = Path(__file__).resolve().parents[1]
MARK = ".basic-r-work"
BUILDS = r"\.basic-r-build-[a-z0-9_]{8}"
PARENTS = {
    "target": (r"(?:(?:checks-|installer\.|tile-host\.|pasteboard\.)[a-zA-Z0-9]{6}"
               r"|(?:engine-qa-|from-archive-|git-navigation-|wb-links-)[a-z0-9_]{8})"),
    ".cache": r"(?:engine|sparkle)\.[a-zA-Z0-9]{6}",
    "dist/sources": r"\.basic-r-source-[a-z0-9_]{8}",
    "dist/rollback": r"build-[a-z0-9_]{8}",
    **{directory: BUILDS for directory in ("dist", "dist/release", "target/metrics", "target/engineQA")},
}


def identity(folder):
    info = folder.lstat()
    if (not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o077
            or folder.resolve() != folder):
        return None
    return f"BASIC-R stage 1 {info.st_dev} {info.st_ino} {folder.name}\n".encode()


def register(folder, fd):
    record = identity(folder)
    file = os.fstat(fd)
    if (not record or not stat.S_ISREG(file.st_mode) or file.st_nlink != 1
            or file.st_size or not os.path.samestat(file, (folder / MARK).lstat())):
        raise ValueError(f"Unexpected temporary build marker at {folder}")
    fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    if os.write(fd, record) != len(record):
        raise OSError("Unable to register temporary build")


def prune(root, apply):
    for parent, pattern in PARENTS.items():
        base = root / parent
        if not base.is_dir() or base.resolve() != base:
            continue
        for folder in list(base.iterdir()):
            if not re.fullmatch(pattern, folder.name):
                continue
            marker = folder / MARK
            try:
                record = identity(folder)
                if not record or (folder / ".basic-r-complete").exists():
                    continue
                info = marker.lstat()
                if (not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid()
                        or info.st_nlink != 1 or info.st_size != len(record)):
                    continue
                fd = os.open(marker, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
                try:
                    fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    if (not os.path.samestat(os.fstat(fd), info) or os.read(fd, 256) != record
                            or identity(folder) != record or not os.path.samestat(marker.lstat(), info)):
                        continue
                    print("Abandoned build", folder, file=sys.stderr)
                    if apply:
                        shutil.rmtree(folder)
                finally:
                    os.close(fd)
            except (BlockingIOError, FileNotFoundError):
                # The build is still running or completed during inspection.
                continue
            except OSError as error:
                print(f"Skipping temporary directory {folder}: {error}", file=sys.stderr)


@contextlib.contextmanager
def active(root, folder):
    with (folder / MARK).open("xb") as marker:
        register(folder, marker.fileno())
        prune(root, True)
        yield marker.fileno()


if __name__ == "__main__":
    register(Path(sys.argv[1]), int(sys.argv[2]))
    prune(ROOT, True)
