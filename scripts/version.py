"""Resolve the macOS build identity once, before signing any nested bundle."""
from dataclasses import asdict, dataclass
import json
from pathlib import Path
import plistlib
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
ARCHIVE_INFO = "BASIC-R-version.json"
NOTES = "CHANGELOG.md"
FIRST = 113  # Older candidate numbers predate versioned bundles and tags.
PREFIX = "0.1."
TAG = re.compile(r"v0\.1\.([1-9][0-9]{0,3})")


@dataclass(frozen=True)
class Build:
    number: int
    commit: str
    dirty: bool
    changes: str

    def __post_init__(self):
        if (type(self.number) is not int or not FIRST <= self.number <= 9999
                or not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}|unknown", self.commit)
                or type(self.dirty) is not bool or not isinstance(self.changes, str)):
            raise ValueError("Invalid BASIC-R build metadata")

    @property
    def version(self):
        return PREFIX + str(self.number)

    @property
    def tag(self):
        return "v" + self.version

    def snapshot(self):
        return (json.dumps(asdict(self), ensure_ascii=False, sort_keys=True, indent=2) + "\n").encode()

    def fields(self):
        return dict(CFBundleVersion=str(self.number), CFBundleShortVersionString=self.version,
                    BASICRCommit=self.commit, BASICRModified=self.dirty)

    def notes(self):
        status = "（本地修改）" if self.dirty else ""
        return (f"# BASIC-R {self.version}\n\n构建 {self.number} · `{self.commit}`{status}\n\n"
                + (self.changes or "此源码副本未提供提交记录。") + "\n").encode()


def git(root, *args):
    return subprocess.check_output(["git", "-C", str(root), *args], text=True,
                                   encoding="utf-8", errors="replace").strip()


def resolve(root=ROOT):
    # A source archive can be built inside another checkout. Never attribute it
    # to the outer project's HEAD or expose any of that project's git log.
    if not (root / ".git").exists():
        saved = root / ARCHIVE_INFO
        if saved.is_file():
            from archive_source import fingerprint
            snapshot = json.loads(saved.read_bytes())
            fields = snapshot["build"]
            if snapshot["tree"] != fingerprint(root):
                fields["dirty"] = True
            return Build(**fields)
        return Build(FIRST, "unknown", True, "")
    head = git(root, "rev-parse", "HEAD")
    dirty = bool(git(root, "status", "--porcelain", "--untracked-files=normal"))
    tags = git(root, "tag", "--merged", head, "--list", "v0.1.*").splitlines()
    versions = {int(m[1]): tag for tag in tags if (m := TAG.fullmatch(tag))}
    previous = max(versions, default=FIRST - 1)
    exact = previous in versions and git(root, "rev-parse", versions[previous] + "^{commit}") == head
    number = max(FIRST, previous + (0 if exact and not dirty else 1))
    base = max((n for n in versions if n < number), default=None)
    span = f"{versions[base]}..{head}" if base is not None else head
    log = git(root, "log", "--no-decorate", "--reverse", "--format=%H %s", span)
    changes = []
    for row in log.splitlines():
        revision, _, title = row.partition(" ")
        if base is None and title.startswith("BASIC-R 112:"):
            changes.clear()
            continue
        # Use code spans so commit subjects cannot add linked images to the notes.
        subject = title.replace("`", "ʼ")
        changes.append(f"- `{revision[:8]}` `{subject}`")
    return Build(number, head, dirty, "\n".join(changes))


def stamp(bundle, build, plugin=False):
    template = "DockTile-Info.plist" if plugin else "Info.plist"
    info = plistlib.loads((ROOT / "resources" / template).read_bytes())
    info.update(build.fields())
    (bundle / "Contents/Info.plist").write_bytes(plistlib.dumps(info, sort_keys=False))
    if not plugin:
        (bundle / "Contents/Resources" / NOTES).write_bytes(build.notes())


def verify(app, build):
    for bundle in (app, app / "Contents/PlugIns/BASICRDockTile.plugin"):
        info = plistlib.loads((bundle / "Contents/Info.plist").read_bytes())
        if any(info.get(key) != val for key, val in build.fields().items()):
            raise ValueError(f"Version mismatch in {bundle}")
    if (app / "Contents/Resources" / NOTES).read_bytes() != build.notes():
        raise ValueError("Release notes mismatch")


def main(args):
    if not args:
        print(resolve().snapshot().decode(), end="")
        return
    op, *paths = args
    if op == "freeze":
        Path(paths[0]).write_bytes(resolve().snapshot())
        return
    bundle, snapshot = map(Path, paths)
    build = Build(**json.loads(snapshot.read_bytes()))
    if op in ("app", "plugin"):
        stamp(bundle, build, op == "plugin")
    elif op == "verify":
        verify(bundle, build)
        if resolve() != build:
            raise ValueError("Source revision changed during packaging. Rebuild from a stable checkout.")
        print(f"BASIC-R {build.version} ({build.number}) {build.commit}" +
              (" + local edits" if build.dirty else ""))
    else:
        raise SystemExit("Unknown version operation")


if __name__ == "__main__":
    main(sys.argv[1:])
