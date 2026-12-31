"""Publish a verified macOS build without merging it with old resources."""
import base64
import ctypes
import json
import urllib.parse
import os
from pathlib import Path
import plistlib
import shutil
import sys
import tempfile

if __package__:  # sparkle.sh imports scripts.bundle from the checkout root.
    from . import scratch
else:
    import scratch

NAME = "BASIC-R.app"
IDENTIFIER = "dev.rustworkbench.app"


def release_cargo(home, env):
    """Keep the builder's home out of file!() and panic paths in dependencies."""
    flag = f"--remap-path-prefix={home}=~"
    # Cargo ignores build.rustflags if either environment override is set.
    # Use its encoded form to keep a home containing spaces a single argument.
    if "CARGO_ENCODED_RUSTFLAGS" in env or "RUSTFLAGS" in env:
        if "CARGO_ENCODED_RUSTFLAGS" in env:
            flags = env["CARGO_ENCODED_RUSTFLAGS"]
        else:
            flags = "\x1f".join(filter(None, env["RUSTFLAGS"].split(" ")))
        env["CARGO_ENCODED_RUSTFLAGS"] = (flags + "\x1f" if flags else "") + flag
        return ["cargo", "build"]
    # Let Cargo merge with existing configuration when there are no overrides.
    return ["cargo", "build", "--config", "build.rustflags=" + json.dumps([flag], ensure_ascii=False)]


def update_settings(env):
    """Keep the installed BASIC policy. Only explicitly supplied feeds can be contacted."""
    info = {"SUEnableAutomaticChecks": False, "SUAutomaticallyUpdate": False}
    stable = env.get("WB_UPDATE_FEED")
    tip = env.get("WB_UPDATE_TIP_FEED")
    key = env.get("WB_UPDATE_PUBLIC_KEY")
    if not (stable or tip or key):
        return info
    if not stable or not key or len(base64.b64decode(key, validate=True)) != 32:
        raise ValueError("Expected stable feed and Base64 Ed25519 public key")
    for label, url in (("SUFeedURL", stable), ("WBTipFeedURL", tip)):
        if not url:
            continue
        parts = urllib.parse.urlsplit(url)
        host = (parts.hostname or "").encode("idna").decode("ascii").lower().rstrip(".")
        if (not host or parts.scheme != "https" or parts.username is not None
                or host.split(".")[-2:] == ["ghostty", "org"] or "%" in host
                or parts.port == 0 or "#" in url or "\\" in url
                or any(c.isspace() or not c.isprintable() for c in url)):
            raise ValueError(f"Expected independent HTTPS appcast for {label}")
        info[label] = url
    info["SUPublicEDKey"] = key
    return info


def check_identity(bundle):
    info = bundle / "Contents" / "Info.plist"
    if any(p.is_symlink() for p in [bundle, info.parent, info]):
        raise ValueError("Refusing a link in the output bundle identity path")
    with info.open("rb") as stream:
        data = plistlib.load(stream)
    if (data.get("CFBundleIdentifier"), data.get("CFBundleExecutable")) != (IDENTIFIER, "BASIC-R"):
        raise ValueError(f"Unrelated application at {bundle}")


def destination(raw):
    path = Path(raw)
    parent = path.parent.resolve()
    if path.name != NAME or any(p.suffix.casefold() == ".app" for p in (parent, *parent.parents)):
        raise ValueError("Build output must be a standalone BASIC-R.app")
    for system in (Path("/Applications"), Path("/System"), Path.home() / "Applications"):
        # Normalize path components as well as aliases on case-insensitive APFS.
        boundary = tuple(part.casefold() for part in system.parts)
        if tuple(part.casefold() for part in parent.parts[:len(boundary)]) == boundary:
            raise ValueError("Use a staging directory outside installed applications")
    path = parent / NAME
    if (parent / ".basic-r-complete").exists():
        raise ValueError("Refusing to overwrite a retained release or rollback")
    if path.is_symlink() or path.exists():
        check_identity(path)
    return path


def stage(raw):
    output = destination(raw)
    output.parent.mkdir(parents=True, exist_ok=True)
    return Path(tempfile.mkdtemp(prefix=".basic-r-build-", dir=output.parent)) / NAME


def publish(raw, built, before_swap=None):
    output = destination(raw)
    if (built.parent.parent != output.parent or built.name != NAME or
            not built.parent.name.startswith(".basic-r-build-") or built.parent.is_symlink()):
        raise ValueError("Expected a local staging directory")
    check_identity(built)
    # sys/stdio.h. A concurrent build cannot cause a partial directory copy.
    rename = ctypes.CDLL(None, use_errno=True).renamex_np
    rename.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint]
    rename.restype = ctypes.c_int
    previous = output.exists()
    if previous:
        check_identity(output)
    if before_swap:
        before_swap()
    swap, exclusive = 2, 4
    if rename(os.fsencode(built), os.fsencode(output), swap if previous else exclusive):
        code = ctypes.get_errno()
        raise OSError(code, os.strerror(code), str(output))
    if previous:
        # Only the verified app displaced by this swap is disposable.
        check_identity(built)
        shutil.rmtree(built)
    # A packaging shell keeps its lease until the old bundle and the
    # publication metadata are both settled. Its EXIT trap owns the stage.
    if not (built.parent / scratch.MARK).exists():
        built.parent.rmdir()
    return output


if __name__ == "__main__":
    if sys.argv[1:2] == ["release-build"]:
        os.execvp("cargo", release_cargo(Path.home(), os.environ) + sys.argv[2:])
    elif len(sys.argv) == 3 and sys.argv[1] == "stage":
        print(stage(sys.argv[2]))
    elif len(sys.argv) == 4 and sys.argv[1] == "publish":
        from cleanup import ROOT, publish_bundle
        print(publish_bundle(ROOT, sys.argv[2], Path(sys.argv[3])))
    else:
        raise SystemExit("Expected release-build ARGS, stage DESTINATION or publish DESTINATION STAGED")
