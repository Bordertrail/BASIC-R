"""Compare two BASIC-R bundles, including link targets and permission bits."""
import argparse
import hashlib
import os
from pathlib import Path
import stat


def entries(folder):
    for path in sorted(folder.iterdir()):
        yield path
        if stat.S_ISDIR(path.lstat().st_mode):
            yield from entries(path)


def manifest(root):
    if not root.is_dir() or root.is_symlink() or not (root / "Contents/MacOS/BASIC-R").is_file():
        raise ValueError(f"Expected an application bundle at {root}")
    items = {}
    for path in entries(root):
        mode = path.lstat().st_mode
        if stat.S_ISLNK(mode):
            value = os.readlink(path)
        elif stat.S_ISREG(mode):
            with path.open("rb") as handle:
                digest = hashlib.sha256()
                for chunk in iter(lambda: handle.read(1024 * 1024), b""):
                    digest.update(chunk)
                value = digest.hexdigest()
        elif stat.S_ISDIR(mode):
            value = None
        else:
            raise ValueError(f"Unsupported file type {path}")
        items[str(path.relative_to(root))] = (mode, value)
    return items


def compare(first, second):
    a, b = manifest(first), manifest(second)
    diff = [k for k in sorted(a.keys() | b.keys()) if a.get(k) != b.get(k)]
    if diff:
        for k in diff[:20]:
            print(k, a.get(k), b.get(k))
        raise ValueError(f"{len(diff)} differences in files, links, directories or modes")
    files = sum(stat.S_ISREG(mode) for mode, _ in a.values())
    links = sum(stat.S_ISLNK(mode) for mode, _ in a.values())
    print(f"Identical content and modes for {files} files, {links} links, "
          f"{len(a) - files - links} directories")
    print("Executable SHA-256", a["Contents/MacOS/BASIC-R"][1])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("first", type=Path)
    parser.add_argument("second", type=Path)
    args = parser.parse_args()
    compare(args.first, args.second)
