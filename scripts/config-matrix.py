"""Check configuration declarations against the matrix, without a reference checkout."""
from pathlib import Path
import hashlib
import os
import re

root = Path(__file__).resolve().parents[1]
zig = Path(os.environ.get("BASIC_R_BUILD_ROOT") or root) / ".cache/ghostty/src/config/Config.zig"
baseline = "d27011bddca9e35c9f82adf87bcfb3701a64ffd064c9a295304ac24e087d4cfa"
if hashlib.sha256(zig.read_bytes()).hexdigest() != baseline:
    raise SystemExit("Configuration source changed. Review against the recorded BASIC revision.")

declarations = []
for i, line in enumerate(zig.read_text().splitlines(), 1):
    match = re.match(r'^(?:@"([^"]+)"|([a-z][a-z0-9_]*)): ', line)
    if match:
        declarations.append((match[1] or match[2], str(i)))
matrix = (root / "docs/功能覆盖矩阵.md").read_text()
rows = re.findall(r"^\|([^|]+)\|src/config/Config.zig:(\d+)\|", matrix, re.M)
if sorted(rows) != sorted(declarations):
    raise SystemExit(f"Configuration matrix mismatch: {set(rows) ^ set(declarations)}")
print(f"Configuration declarations: {len(rows)} names and source positions match")

fixture = root / "scripts/fixtures/terminal-options.ghostty"
cases = [line.split(" = ", 1)[0] for line in fixture.read_text().splitlines()
         if line and not line.startswith("#")]
exceptions = ["link", "_xdg-terminal-exec", "config-default-files"]
if sorted(cases + exceptions) != sorted(key for key, _ in declarations):
    raise SystemExit("Missing, duplicate or unexpected runtime configuration fixtures")
print(f"CLI profiles: {len(cases)} overrides, {len(exceptions)} special cases")
