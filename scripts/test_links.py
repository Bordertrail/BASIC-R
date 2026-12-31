"""Test terminal URL confirmation against a temporary private handler."""
from pathlib import Path
import plistlib
import shutil
import subprocess
import tempfile
import time
import uuid

root = Path(__file__).resolve().parents[1]
token = uuid.uuid4().hex
scheme = "wblinktest" + token
(root / "target").mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(prefix="wb-links-", dir=root / "target") as d:
    base = Path(d)
    sender = base / "sender"
    app = base / "WBReceiver.app"
    contents = app / "Contents"
    (contents / "MacOS").mkdir(parents=True)
    subprocess.run(["xcrun", "clang", "-fobjc-arc", "-Wall", "-Werror", "-framework", "AppKit",
                    root / "scripts/test_links.m", "-o", sender], check=True)
    shutil.copy2(sender, contents / "MacOS/WBReceiver")
    info = dict(CFBundleIdentifier="dev.rustworkbench.test.links." + token,
                CFBundleName="WBReceiver", CFBundleExecutable="WBReceiver", CFBundlePackageType="APPL",
                CFBundleVersion="1", LSUIElement=True, CFBundleURLTypes=[
                    dict(CFBundleURLName=scheme, CFBundleURLSchemes=[scheme], CFBundleTypeRole="Viewer")])
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    subprocess.run(["codesign", "-s", "-", app], check=True)
    subprocess.run(["open", "-n", "-g", "-j", app], check=True, timeout=10)
    for _ in range(80):
        if (base / "ready").exists():
            break
        time.sleep(.05)
    else:
        raise SystemExit("Temporary receiver was not ready")
    env = dict(HOME=d, CFFIXED_USER_HOME=d, PATH="/usr/bin:/bin")
    subprocess.run([sender, scheme], cwd=base, env=env, check=True, timeout=15)
    receipt = base / "delivered"
    for _ in range(80):
        if receipt.exists():
            break
        time.sleep(.05)
    if not receipt.exists() or receipt.read_text() != scheme + "://fixture/a//b/../c?x=1":
        raise SystemExit("Temporary handler did not receive the exact confirmed URL")
    print("Launch Services private handler received the exact confirmed URL")
