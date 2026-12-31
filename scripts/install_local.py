"""Install a locally built BASIC-R release or rehearse an upgrade offline.

The destination name is fixed. No installer scripts run, no configuration is
migrated, and this tool never quits an app. Count rollback and release copies together.
"""
import argparse
import ctypes
import hashlib
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import tempfile

from bundle import NAME, check_identity
from cleanup import complete, locked, retain_versions
import scratch

APPLICATIONS = Path("/Applications")
ARCHIVE = Path(__file__).resolve().parents[1] / "dist" / "rollback"
# Use the real paths from the pinned Sparkle framework, not its public symlinks.
SPARKLE = "Frameworks/Sparkle.framework/Versions/B"
EXECUTABLES = (
    "MacOS/BASIC-R",
    "MacOS/basic-r-rg",
    "PlugIns/BASICRDockTile.plugin/Contents/MacOS/BASICRDockTile",
    f"{SPARKLE}/Sparkle",
    f"{SPARKLE}/Autoupdate",
    f"{SPARKLE}/Updater.app/Contents/MacOS/Updater",
    f"{SPARKLE}/XPCServices/Downloader.xpc/Contents/MacOS/Downloader",
    f"{SPARKLE}/XPCServices/Installer.xpc/Contents/MacOS/Installer",
)


def binary_path(app):
    return app / "Contents" / "MacOS" / "BASIC-R"


def verify(app):
    if app.name != NAME:
        raise ValueError(f"Expected {NAME}")
    check_identity(app)
    binary = binary_path(app)
    info = plistlib.loads((app / "Contents" / "Info.plist").read_bytes())
    if (info.get("CFBundleName") != "BASIC-R" or info.get("CFBundleDisplayName") != "BASIC-R"
            or info.get("CFBundlePackageType") != "APPL"):
        raise ValueError("Unexpected release identity")
    # A valid signature survives chmod -x. An unusable copy must never
    # displace a working rollback, even if its checksum still matches.
    contents = app.resolve() / "Contents"
    for relative in EXECUTABLES:
        path = contents / relative
        if (not path.is_file() or path.resolve() != path
                or not os.access(path, os.R_OK | os.X_OK)):
            raise ValueError(f"Invalid release executable: {relative}")
    alias = binary.parent / "ghostty"
    if not alias.is_symlink() or os.readlink(alias) != "BASIC-R":
        raise ValueError("Invalid executable layout")
    content = binary.read_bytes()
    if any(k in content for k in (b"M0 created=", b"WB_SCREENSHOTS", b"WBStartup ",
                                  b"WB_TEST_STATE", b"--workspace-benchmark")):
        raise ValueError("Refusing a test or instrumented build")
    subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", str(app)], check=True)
    # Include all app resources and the signature in the reviewed identity.
    # The signature seals the resource manifest in Contents/_CodeSignature.
    return hashlib.sha256(content).hexdigest()


def identity(path):
    entry = path.lstat()
    return entry.st_dev, entry.st_ino


def move(a, b, swap):
    rename = ctypes.CDLL(None, use_errno=True).renamex_np
    rename.argtypes = (ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint)
    rename.restype = ctypes.c_int
    if rename(os.fsencode(a), os.fsencode(b), 2 if swap else 4):
        code = ctypes.get_errno()
        raise OSError(code, os.strerror(code), str(b))


def require_stopped(target):
    if target.parent != APPLICATIONS:
        return
    check = subprocess.run(
        ["/usr/bin/pgrep", "-f", r"^/Applications/BASIC-R\.app/Contents/MacOS/(BASIC-R|ghostty)([[:space:]]|$)"],
        stdout=subprocess.DEVNULL,
    )
    if check.returncode != 1:
        raise RuntimeError("Close the installed BASIC-R before changing it")


def install(source, applications, archive, expected=None):
    with locked(archive.parent):
        return _install(source, applications, archive, expected)


def _install(source, applications, archive, expected):
    target = applications / NAME
    if applications.is_symlink() or not applications.is_dir() or target.is_symlink():
        raise ValueError("Refusing a redirected application path")
    if target.exists() and not expected:
        raise FileExistsError("BASIC-R already exists. Inspect its identity before replacing it.")
    current = identity(target) if target.exists() else None
    if expected is not None and (current is None or verify(target) != expected):
        raise ValueError("The installed version differs from the reviewed build")
    if target.exists() and source.samefile(target):
        raise ValueError("Cannot install from the destination")
    wanted = verify(source)
    if wanted == expected:
        raise ValueError("This exact BASIC-R build is already installed")
    require_stopped(target)
    if archive.is_symlink() or archive.parent.is_symlink():
        raise ValueError("Refusing a redirected archive")
    archive.mkdir(parents=True, exist_ok=True)
    if archive.stat().st_dev != applications.stat().st_dev:
        raise ValueError("The local archive and /Applications must be on the same volume")
    transaction = Path(tempfile.mkdtemp(dir=archive, prefix="build-"))
    staged = transaction / NAME
    try:
        with (transaction / scratch.MARK).open("xb") as lease:
            scratch.register(transaction, lease.fileno())
            subprocess.run(["/usr/bin/ditto", str(source), str(staged)], check=True,
                           pass_fds=(lease.fileno(),))
            candidate = identity(staged)
            if verify(staged) != wanted:
                raise RuntimeError(f"Staged build does not match source at {staged}")
            require_stopped(target)
            replace = expected is not None
            if replace and (verify(target) != expected or identity(target) != current):
                raise RuntimeError("Destination changed during staging")
            if identity(staged) != candidate:
                raise RuntimeError("Staged app was replaced")
            # Disarm scratch cleanup while still locked. After the swap this
            # directory can contain the only copy of the previous installation.
            (transaction / scratch.MARK).unlink()
    except Exception:
        # No swap has been attempted. This is only the failed copy.
        shutil.rmtree(transaction)
        raise
    try:
        move(staged, target, replace)
    except OSError:
        # RENAME_EXCL can fail if another app arrived during the first copy.
        if staged.exists() and identity(staged) == candidate:
            shutil.rmtree(transaction)
        raise
    try:
        if (identity(target) != candidate or verify(target) != wanted
                or (replace and (identity(staged) != current or verify(staged) != expected))):
            raise RuntimeError("Post-install verification failed")
    except Exception:
        # A failed transaction never intentionally discards either app.
        # Never swap back over another concurrent publisher.
        if (target.exists() and identity(target) == candidate
                and (not replace or (staged.exists() and identity(staged) == current))):
            move(target, staged, replace)
        raise
    retained = None
    if not replace:
        transaction.rmdir()
    else:
        # Failed or interrupted transactions have no completion marker.
        # They never evict a known good rollback.
        complete(transaction, expected)
        retained = retain_versions(archive.parent, verify, True, current=wanted,
                                    archive=archive).get(expected)
    return wanted, retained


def rehearse(previous, candidate):
    with tempfile.TemporaryDirectory(prefix="BASIC-R isolated upgrade ") as tmp:
        base = Path(tmp).resolve()
        apps = base / "Applications"
        apps.mkdir()
        backups = base / "Archive"
        config = base / "Library/Application Support/dev.rustworkbench.app/config.ghostty"
        config.parent.mkdir(parents=True)
        config.write_text("font-size = 17\n")
        other = apps / "BASIC.app"
        other.mkdir()
        (other / "marker").write_text("untouched")
        original, _ = install(previous, apps, backups)
        try:
            install(candidate, apps, backups)
        except FileExistsError:
            pass
        else:
            raise RuntimeError("Unapproved replacement succeeded")
        try:
            install(candidate, apps, backups, "0" * 64)
        except ValueError:
            pass
        else:
            raise RuntimeError("An incorrect current digest was accepted")
        updated, retained = install(candidate, apps, backups, original)
        restored, retained_update = install(retained, apps, backups, updated)
        if not (restored == original == verify(apps / NAME) and verify(retained_update) == updated
                and config.read_text() == "font-size = 17\n"
                and (other / "marker").read_text() == "untouched"
                and {p.name for p in apps.iterdir()} == {"BASIC.app", NAME}):
            raise RuntimeError("Installation isolation or rollback check failed")
        print(f"Rehearsed install, upgrade and rollback\n{original} -> {updated} -> {restored}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--rehearse", nargs=2, type=Path, metavar=("PREVIOUS", "CANDIDATE"))
    mode.add_argument("--inspect", action="store_true")
    mode.add_argument("--install", type=Path, metavar="BASIC-R.app")
    parser.add_argument("--replace", metavar="EXPECTED_DIGEST")
    args = parser.parse_args()
    if args.replace is not None and not args.install:
        parser.error("--replace needs --install")
    if args.rehearse:
        rehearse(*args.rehearse)
    elif args.inspect:
        print(verify(APPLICATIONS / NAME))
    else:
        digest, previous = install(args.install, APPLICATIONS, ARCHIVE, args.replace)
        print(f"Installed {APPLICATIONS / NAME}\nExecutable SHA-256 {digest}")
        if previous:
            print(f"Previous build retained at {previous}")


if __name__ == "__main__":
    main()
