"""Produce App Intents declarations from the same key names used by Rust."""
import json
from pathlib import Path
import re
import subprocess
import sys

from intent_metadata import stabilize

root = Path(__file__).resolve().parents[1]
out = Path(sys.argv[1]).resolve()
out.mkdir(exist_ok=True, parents=True)

def run(*args):
    return subprocess.check_output(args, text=True).strip()

sdk = run("xcrun", "--sdk", "macosx", "--show-sdk-path")
compiler = Path(run("xcrun", "--find", "swiftc"))
version = run("xcodebuild", "-version").split()[-1]
source = root / "native/Shortcuts.swift"
duration = root / "native/NotificationDuration.swift"
keys = re.findall(r'"(\w+)" => 0x', (root / "crates/ghostty-host/src/script_keys.rs").read_text())
assert len(keys)>100
enums = json.loads((root/"native/IntentEnums.json").read_text())
assert set(keys)==set(enums["Key"][1])

def swift_case(value):
    if value.startswith("split:"):
        return "split"+value[6:].title()
    if value.isdigit():
        return ["none","began","stationary","changed","ended","cancelled","mayBegin"][int(value)]
    return "repeatKey" if value=="repeat" else value

generated = out / "IntentEnums.swift"
with generated.open("w") as f:
    print("import AppIntents",file=f)
    for name,(title,cases) in enums.items():
        print(f"enum {name}: String, AppEnum {{",file=f)
        for case in cases:
            print(f'    case {swift_case(case)} = "{case}"',file=f)
        print(f'    static let typeDisplayRepresentation = TypeDisplayRepresentation(name:"{title}")',file=f)
        print('    static let caseDisplayRepresentations: [Self:DisplayRepresentation] = [',file=f)
        for case in cases:
            print(f'        .{swift_case(case)}: .init(title:{json.dumps(cases[case],ensure_ascii=False)}),',file=f)
        print('    ]\n}',file=f)
(out/"protocols.json").write_text(json.dumps(["AppIntent","AppEntity","EntityQuery","AppEnum","AppShortcutsProvider"]))
triple = "arm64-apple-macosx13.0"
module = "WorkbenchIntents"
values = out/"Intents.swiftconstvalues"
flags = ["-D","WB_FIXTURES","-Xcc","-DWB_FIXTURES"] if len(sys.argv)>2 and sys.argv[2]=="debug" else []
subprocess.run([compiler,*flags,"-module-cache-path",root/"target/intent-modules","-target",triple,
    "-module-name",module,"-sdk",sdk,"-parse-as-library","-whole-module-optimization","-O",
    "-emit-object","-o",out/"Intents.o","-emit-const-values-path",values,
    "-Xfrontend","-const-gather-protocols-file","-Xfrontend",out/"protocols.json",
    "-import-objc-header",root/"native/Shortcuts.h",source,generated,duration],check=True)
(out/"sources").write_text(f"{source}\n{generated}\n{duration}\n")
(out/"values").write_text(f"{values}\n")
subprocess.run(["xcrun","appintentsmetadataprocessor","--module-name",module,"--output",out,
    "--toolchain-dir",compiler.parents[2],"--sdk-root",sdk,"--xcode-version",version,"--platform-family","macOS",
    "--deployment-target","13.0","--target-triple",triple,"--source-file-list",out/"sources",
    "--swift-const-vals-list",out/"values","--force"],check=True)
metadata = json.loads((out/"Metadata.appintents/extract.actionsdata").read_text())
if set(metadata["actions"]) != set(re.findall(r"struct (\w+): AppIntent",source.read_text())):
    raise SystemExit("Incomplete App Intents metadata")

actions = metadata["actions"]
for name, action in actions.items():
    for parameter in action["parameters"]:
        if not parameter.get("parameterDescription", {}).get("key"):
            raise SystemExit(f"Missing description for {name}.{parameter['name']}")
    foreground = name in {"InputTextIntent", "KeyEventIntent", "KeybindIntent",
                          "MouseButtonIntent", "MousePosIntent", "MouseScrollIntent"}
    if action.get("openAppWhenRun") != foreground:
        raise SystemExit(f"Incorrect activation mode for {name}")
if not actions["CommandPaletteIntent"]["parameters"][1]["capabilities"]:
    raise SystemExit("Missing terminal-dependent command options")
summary = actions["GetTerminalDetailsIntent"]["actionConfiguration"]["actionSummary"]
if summary["wrapper"]["summaryString"]["parameterIdentifiers"] != ["detail", "terminal"]:
    raise SystemExit("Incorrect terminal detail summary")

stabilize(out / "Metadata.appintents")
