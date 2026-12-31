"""Lifetime of a single, uniquely named macOS update test host."""
import contextlib
import os
from pathlib import Path
import plistlib
import subprocess
import uuid


@contextlib.contextmanager
def temporary_host(*, install=False):
    # cfprefsd and Sparkle can use the login user's Library even when the
    # child has a temporary HOME. Never derive the ID from a supplied bundle.
    prefix = "dev.rustworkbench.qa." if install else "dev.rustworkbench.test.updates."
    identifier = prefix + uuid.uuid4().hex
    library = Path.home() / "Library"
    prefs = library / "Preferences" / (identifier + ".plist")
    cache = library / "Caches" / identifier
    for path in (prefs, cache):
        if path.resolve() != path or path.exists() or path.is_symlink():
            raise FileExistsError(f"Refusing a pre-existing test host path: {path}")
    try:
        yield identifier
    finally:
        # Synchronize the disposable domain with cfprefsd. An empty domain
        # can still have a 42-byte binary plist after 'defaults delete'.
        if prefs.resolve() == prefs and not prefs.is_symlink():
            subprocess.run(["/usr/bin/defaults", "delete", identifier],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)
        if prefs.is_file() and prefs.resolve() == prefs:
            info = prefs.lstat()
            if (info.st_uid == os.getuid() and info.st_nlink == 1 and info.st_size <= 256
                    and plistlib.loads(prefs.read_bytes()) == {}
                    and os.path.samestat(info, prefs.lstat())):
                prefs.unlink()
        sparkle = cache / "org.sparkle-project.Sparkle"
        for folder in (sparkle / "Installation", sparkle, cache):
            if folder.resolve() == folder:
                # Only remove empty directories, never payloads or other files.
                with contextlib.suppress(OSError):
                    folder.rmdir()
