"""Inspect real GPUI/AppKit menus before any project windows start."""
from collections import Counter
import os
from pathlib import Path
import re
import subprocess
import tempfile

binary = Path(os.environ.get("WB_BUNDLE", "dist/BASIC-R.app")).resolve()/"Contents/MacOS/BASIC-R"
if b"WB_MENU_AUDIT" not in binary.read_bytes():
    raise RuntimeError("Build the debug application first")
seen = []
for language in ("zh", "en"):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        project = root/"workspace"
        project.mkdir()
        env = dict(HOME=temp, CFFIXED_USER_HOME=temp, TMPDIR=temp, ZDOTDIR=temp,
                   WB_MENU_AUDIT="1", PATH="/usr/bin:/bin:/usr/sbin:/sbin",
                   GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1", GIT_ALLOW_PROTOCOL="file")
        if language == "en":
            env["WB_FIXTURE_ENGLISH"] = "1"
        child = subprocess.run([binary, "--edit-check", project], env=env, cwd=project,
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=25)
        log = child.stdout.decode(errors="replace")
        symbols = re.findall(r"^Menu symbol (\S+) matched=1 imagePolicy=1$", log, re.M)
        bindings = re.findall(r"^Menu binding (\S+) action=1$", log, re.M)
        print(language, len(symbols), "symbols", len(bindings), "bindings", flush=True)
        if (child.returncode or len(symbols) != 38 or len(bindings) != 54
                or bindings.count("alternate_quit") != 1 or "Menu missing" in log
                or f"Menu inspected english={str(language == 'en').lower()}" not in log):
            print(log)
            raise SystemExit("Unexpected menu configuration")
        seen.append((Counter(symbols), Counter(bindings)))
assert seen[0] == seen[1]
print("Both languages matched without invoking menu actions")
