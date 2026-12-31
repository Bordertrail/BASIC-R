"""Run the packaged macOS app, requiring explicit success markers and clean exit."""
import argparse
import atexit
import contextlib
import uuid
import hashlib
import json
import threading
import socket
import signal
from http.server import BaseHTTPRequestHandler, HTTPServer
import os
import platform
from pathlib import Path
import re
import subprocess
import tempfile
import time
from window_session import capture_group, git_window_timeout, window_session

app = Path(os.environ.get("WB_BUNDLE", "dist/BASIC-R.app")).resolve()
exe = app / "Contents/MacOS/BASIC-R"


def alive(pid):
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False


class WindowFailure(Exception):
    """A concluded isolated run with no remaining foreground processes."""

failures=[]
def check(mode, count, markers, *positional, **options):
    try:
        _check(mode, count, markers, *positional, **options)
        return True
    except WindowFailure as error:
        if not args.all and not args.parent_sheets:
            raise SystemExit(str(error)) from error
        flags=" ".join(name for name, value in options.items() if value)
        label=f"{mode} {flags or (markers[0].split('=')[0] if markers else 'startup')}"
        failures.append(f"{label} / {error}")
        print(f"FAILED {failures[-1]}",flush=True)
        return False

def _check(mode, count, markers, workspace=None, resume=False, splits=False, ordinary=False, quick=False, dock=False, inspector=False, diagnostics=False, services=False, documents=False, panel=None, automation=False, endpoint=None, intents=False, kitty=False, pickers=False, clip=False, crash=False, gitlists=False, startup=False, gitdraft=False, transfer=False, request=None, npm=None, child_launcher=False, fullscreen=False, styles=False, style_layout=False, restore_mode=None, managed=False, undo=False, readonly=False, drop=False, keys=False, typography=False, gitleave=False, editing=False, cli_recovery=False, manual_cli=False, cli_history=None, strip=False, tree=False, path_tree=None, drag_tree=False, outline=False, syntax=False, search=False, appearance=False, catalog=None, task_log=False, service_splits=False, history=False, reviewshots=False, project_exit=False, window_close=False, term_find=False, key_badge=False, scheme=False, surface_options=False, pixels=False, runtime=None, no_defaults=False, foreground=False, parent_sheet=None, position=None, viewer=False, draft_restore=None, cli_question=False):
    with tempfile.TemporaryDirectory(prefix="M0 中文路径 ") as temp, contextlib.ExitStack() as cleanup:
        root = Path(temp)
        project = (workspace or root) / "项目 01"
        project.mkdir(exist_ok=True)
        if mode == "--files-check" and request not in ("again","never") and cli_history not in ("early", "reopen"):
            folder = project / "源代码"
            folder.mkdir()
            (folder / "例子.txt").write_bytes("前😀\r\n终端后".encode("utf-8-sig"))
            (folder / "另一个.txt").write_text("other")
            (folder / "文 档#.md").write_text("# 终&#31471;\n")
            (folder / "本地样式.css").write_bytes(b"/*"+b" "*131068+b"*/")
            (folder / "网页.html").write_text('<meta charset=utf-8><link rel="stylesheet" href="本地样式.css"><h1>终&#31471;</h1>')
            (folder / "demo.ts").write_text("// 😀\nexport function hello() { return 3 }"+"\n// filler"*240)
            (folder / "binary").write_bytes(b"\x00")
            (project / "node_modules").mkdir()
            (project / "alias").symlink_to(folder)
        if mode == "--windows-check":
            (project / "子项目/docs").mkdir(parents=True)
            (project / "子项目/docs/setup.md").write_text("setup")
            (project / "子项目/existing").write_text("move")
            (project / "existing").write_text("keep")
            if catalog=="window-find":
                (project / "双查找.md").write_text("# 终端\n\n终端搜索\n")
            for name in ("保存.txt","放弃.txt","替换.txt"):
                (project / "子项目" / name).write_text("disk")
            (project / "重试").mkdir()
        env = dict(os.environ)
        file_ui = mode == "--files-check" and not (request or crash or cli_recovery or cli_history) and workspace is not None
        env.pop("WB_CLI_HISTORY", None)
        env.pop("WB_HISTORY_IDS", None)
        env.pop("WB_MANUAL_CLI", None)
        env.pop("WB_CLI_RECOVERY", None)
        env.pop("WB_PROJECT_EXIT",None)
        env.pop("WB_SCROLL_LAYOUT",None)
        if args.scroll_layout:
            assert mode == "--bulk-check"
            env["WB_SCROLL_LAYOUT"]="1"
        if kitty == "keys" or foreground == "reveal":
            env.pop("WB_SCREENSHOTS", None)
        if args.all and (directory := env.get("WB_SCREENSHOTS")):
            # A second producer must never overwrite the first one's evidence.
            name = capture_group(locals())
            if name:
                folder = Path(directory) / name
                try:
                    folder.mkdir()
                except FileExistsError as error:
                    raise WindowFailure(f"Duplicate screenshot group {name}") from error
                env["WB_SCREENSHOTS"] = str(folder)
            else:
                env.pop("WB_SCREENSHOTS")
        for key in ("WB_PROJECT_REQUEST","GHOSTTY_PROJECT_WORKSPACE","GHOSTTY_PROJECT_TOOLS","GHOSTTY_PROJECT_FILE"):
            env.pop(key,None)
        if request:
            env.update(WB_PROJECT_REQUEST=request,GHOSTTY_PROJECT_WORKSPACE=str(project.resolve()),GHOSTTY_PROJECT_TOOLS="git")
            if request in ("idle","resume","again","never","shell-cli") or request.startswith("cancel-"):
                env.pop("GHOSTTY_PROJECT_WORKSPACE")
                env.pop("GHOSTTY_PROJECT_TOOLS")
            if request=="file":
                env["GHOSTTY_PROJECT_FILE"]="源代码/例子.txt"
        env.pop("WB_DRAFT_RESTORE", None)
        if draft_restore:
            assert mode=="--restore-files" and workspace and resume
            env["WB_DRAFT_RESTORE"]=draft_restore
        env.pop("WB_CRASH_TEST",None)
        if crash:
            assert mode=="--files-check" and workspace and not resume
            env["WB_CRASH_TEST"]="1"
        env.pop("WB_CLIP_TEST",None)
        if args.clip or mode=="--edit-check" and clip:
            env["WB_CLIP_TEST"]="1"
        env.pop("WB_INTENTS_TEST",None)
        if intents:
            env["WB_INTENTS_TEST"]="1"
        env.pop("WB_KITTY_TEST",None)
        if kitty:
            env["WB_KITTY_TEST"]="keys" if kitty=="keys" else "1"
        env.pop("WB_PICKERS_TEST",None)
        if pickers:
            env["WB_PICKERS_TEST"]="1"
        env.pop("WB_STARTUP_CHECK",None)
        if startup:
            env["WB_STARTUP_CHECK"]="1"
        env.pop("WB_GIT_LEAVE",None)
        if gitleave:
            env["WB_GIT_LEAVE"]="1"
        env.pop("WB_GIT_DRAFT_TEST",None)
        if gitdraft:
            env["WB_GIT_DRAFT_TEST"]="1"
        env.pop("WB_HISTORY_TEST",None)
        if history:
            env["WB_HISTORY_TEST"]="1"
        env.pop("WB_GIT_LISTS",None)
        if gitlists:
            env["WB_GIT_LISTS"]="1"
        env.pop("WB_TYPE_TEST",None)
        if typography:
            env["WB_TYPE_TEST"]="1"
        env.pop("WB_SURFACE_OPTIONS",None)
        env.pop("WB_PIXEL_TEST",None)
        if pixels:
            env["WB_PIXEL_TEST"]="1"
        env.pop("WB_PINYIN_KEYS",None)
        if args.pinyin_navigation and mode=="--ime-keys":
            env["WB_PINYIN_KEYS"]="navigation"
        elif (args.pinyin_keys or args.pinyin_pages) and mode=="--ime-keys":
            env["WB_PINYIN_KEYS"]="pages" if args.pinyin_pages else "1"
        env.pop("WB_GIT_FOREGROUND",None)
        if foreground:
            env["WB_GIT_FOREGROUND"]="reveal" if foreground=="reveal" else "1"
        env.pop("WB_RUNTIME_TEST",None)
        if runtime:
            import runtime_profiles
            cases=runtime_profiles.prepare(project,runtime)
            count=2+len(cases)
            env["WB_RUNTIME_TEST"]=str(project/".runtime")
            env.update(HOME=env["WB_RUNTIME_TEST"],CFFIXED_USER_HOME=env["WB_RUNTIME_TEST"],ZDOTDIR=env["WB_RUNTIME_TEST"])
        if surface_options or pixels or runtime:
            env["WB_SURFACE_OPTIONS"]="1"
            env.pop("WB_SCREENSHOTS",None)
        env.pop("WB_SCHEME_TEST",None)
        if scheme:
            reports = root / "scheme"
            reports.mkdir()
            env["WB_SCHEME_TEST"] = str(reports)
            env.pop("WB_SCREENSHOTS",None)
        env.pop("WB_KEY_BADGE",None)
        if key_badge:
            env["WB_KEY_BADGE"]="1"
        env.pop("WB_TERM_FIND",None)
        if term_find:
            env["WB_TERM_FIND"]=term_find if isinstance(term_find,str) else "1"
        env.pop("WB_PINYIN_TABLE",None)
        if args.pinyin_table and keys:
            env["WB_PINYIN_TABLE"]="1"
        env.pop("WB_KEYS_TEST",None)
        if keys:
            env["WB_KEYS_TEST"]="1"
        env.pop("WB_EVENT_TEST",None)
        env.pop("WB_LOCAL_EVENT_TEST",None)
        if automation and (args.events or args.localevents or args.all):
            env["WB_EVENT_TEST"]="1"
        if automation and (args.localevents or (args.all and not args.events)):
            env["WB_LOCAL_EVENT_TEST"]="1"
        env.pop("WB_SCRIPT_TEST",None)
        if automation:
            env["WB_SCRIPT_TEST"]="1"
        env.pop("WB_PANEL_TEST",None)
        if panel:
            env["WB_PANEL_TEST"]=str(panel)
        env.pop("WB_EXPORT_TEST",None)
        if inspector=="save":
            home=root/"独立配置"
            home.mkdir()
            export=root/"隔离导出"
            export.mkdir()
            env.update(WB_EXPORT_TEST=str(export.resolve()), HOME=str(home), CFFIXED_USER_HOME=str(home), ZDOTDIR=str(home))
        env.pop("WB_INSPECTOR_TEST",None)
        if inspector:
            env["WB_INSPECTOR_TEST"]="1"
        env.pop("WB_SEARCH_TEST",None)
        env.pop("WB_SEARCH_CONFIRM",None)
        if args.search_confirm:
            env["WB_SEARCH_CONFIRM"]="1"
        if search:
            home=root/"search-home"
            home.mkdir()
            env.update(WB_SEARCH_TEST="1", WB_SEARCH_OUTSIDE=str(project.resolve()), HOME=str(home),
                       CFFIXED_USER_HOME=str(home), ZDOTDIR=str(home))
        env.pop("WB_CATALOG_TEST",None)
        if catalog:
            assert workspace and mode in ("--windows-check","--restore-windows")
            env["WB_CATALOG_TEST"]=catalog
            if catalog=="quit-direct":
                (project/"另一路"/"子项目").mkdir(parents=True)
            if catalog=="checkpoint":
                (project/"另一路"/"子项目").mkdir(parents=True)
                (workspace/"state").mkdir()
                (workspace/"state"/"workspaces.json").write_text(json.dumps({
                    "version":1,"recent":[],"layouts":{},"at_quit":[str(project.resolve())]
                }))
            if catalog in ("order","interrupt"):
                parked=project/"未打开"/"子项目"
                parked.mkdir(parents=True)
                (project/"另一路"/"子项目").mkdir(parents=True)
                (workspace/"state").mkdir()
                (workspace/"state"/"workspaces.json").write_text(json.dumps({
                    "version":1, "recent":[str(parked.resolve())], "layouts":{},
                    "at_quit":[str(project.resolve())]
                }))
        env.pop("WB_APPEARANCE_TEST",None)
        if appearance:
            env["WB_APPEARANCE_TEST"]="1"
        env.pop("WB_SERVICE_SPLITS",None)
        if service_splits:
            env["WB_SERVICE_SPLITS"]=service_splits if isinstance(service_splits,str) else "1"
            if service_splits in ("group-project","group-tools","endpoint","undo","vacant"):
                env.pop("WB_SCREENSHOTS",None)
        env.pop("WB_LOG_TEST",None)
        env.pop("WB_FIXTURE_AX_PATH",None)
        if task_log:
            env["WB_LOG_TEST"]="1"
        if (task_log or strip) and "WB_AX_CHECK" in env:
            env["WB_FIXTURE_AX_PATH"]=str(root)
        env.pop("WB_SYNTAX_TEST",None)
        if syntax:
            env["WB_SYNTAX_TEST"]="1"
        env.pop("WB_OUTLINE_TEST",None)
        if outline:
            env["WB_OUTLINE_TEST"]="1"
        env.pop("WB_PATH_TREE_TEST",None)
        if path_tree:
            env["WB_PATH_TREE_TEST"]=path_tree
            env.pop("WB_SCREENSHOTS",None)
        env.pop("WB_TREE_DRAG_TEST",None)
        if drag_tree:
            env["WB_TREE_DRAG_TEST"]="1"
        env.pop("WB_VIEWER_TEST",None)
        if viewer:
            env["WB_VIEWER_TEST"]="1"
        env.pop("WB_TREE_TEST",None)
        if tree:
            env["WB_TREE_TEST"]="1"
        env.pop("WB_STRIP_TEST",None)
        if strip:
            env["WB_STRIP_TEST"]="1"
        env.pop("WB_DIAGNOSTICS_TEST",None)
        if diagnostics:
            env["WB_DIAGNOSTICS_TEST"]="1"
        env.pop("WB_SERVICE_TEST",None)
        if services:
            env["WB_SERVICE_TEST"]="1"
        env.pop("WB_DOCUMENT_TEST",None)
        if documents:
            env["WB_DOCUMENT_TEST"]="1"
        env.pop("WB_DOCK_TEST",None)
        if dock:
            env["WB_DOCK_TEST"]="1"
        env.pop("WB_DROP_TEST",None)
        if drop:
            writer = root / "sender"
            subprocess.run(["xcrun","clang","-fobjc-arc","-Wall","-Werror","-framework","AppKit",
                            "-framework","UniformTypeIdentifiers",
                            str(Path(__file__).with_name("test_pasteboard.m")),"-o",writer],check=True)
            token = "WB-Drop-" + str(uuid.uuid4())
            cleanup.callback(subprocess.run,[writer,"release",token,root],check=True)
            subprocess.run([writer,"write",token,root],check=True)
            env["WB_DROP_TEST"]=token
        env.pop("WB_READONLY_TEST",None)
        if readonly:
            env["WB_READONLY_TEST"]="1"
        env.pop("WB_MANAGED_TEST",None)
        env.pop("WB_WINDOW_CLOSE_TEST",None)
        if window_close:
            env["WB_WINDOW_CLOSE_TEST"]="1"
            env.pop("WB_SCREENSHOTS",None)
        env.pop("WB_WINDOW_UNDO_TEST",None)
        if managed:
            env.update(WB_MANAGED_TEST="1", GHOSTTY_QUICK_TERMINAL="parent",
                       WORKBENCH_CLI="parent", WORKBENCH_PROJECT="parent")
        if undo:
            env["WB_WINDOW_UNDO_TEST"]="find" if undo=="find" else "1"
        env.pop("WB_QUICK_TEST",None)
        if quick:
            env["WB_QUICK_TEST"]="1"
        env.pop("WB_EXPIRY_TEST",None)
        if transfer=="expiry":
            env["WB_EXPIRY_TEST"]="1"
            env.pop("WB_SCREENSHOTS",None)
        env.pop("WB_TRANSFER_TEST",None)
        if transfer:
            env["WB_TRANSFER_TEST"]="1"
        env.pop("WB_STYLE_TEST",None)
        env.pop("WB_STYLE_LAYOUT",None)
        if style_layout:
            env["WB_STYLE_LAYOUT"]="1"
            env.pop("WB_SCREENSHOTS",None)
        if styles:
            env["WB_STYLE_TEST"]="1"
        env.pop("WB_FULLSCREEN_TEST",None)
        if fullscreen:
            env["WB_FULLSCREEN_TEST"]="1"
        env.pop("WB_ORDINARY_TEST",None)
        if ordinary:
            env["WB_ORDINARY_TEST"]="1"
            markers = [*(f"Inherited shell physical_pwd step={step} valid=true"
                         for step in (61, 72, 93, 104)), *markers]
        env.pop("WB_GRAB_LAYOUT",None)
        if args.grab_layout or term_find in ("split","press"):
            env["WB_GRAB_LAYOUT"]="1"
            env.pop("WB_SCREENSHOTS",None)
        env.pop("WB_SPLIT_TEST",None)
        if splits:
            env["WB_SPLIT_TEST"]="1"
        env.pop("WB_REVIEW_SHOTS",None)
        if reviewshots:
            env["WB_REVIEW_SHOTS"]="1"
        env.pop("WB_LAUNCH_TEST", None)
        env.pop("WB_PARENT_SHEET",None)
        if parent_sheet:
            env["WB_PARENT_SHEET"]=parent_sheet
            env.pop("WB_SCREENSHOTS",None)
        if args.launcher or parent_sheet=="ConfigSheet":
            env["WB_LAUNCH_TEST"] = "1"
        env.pop("GHOSTTY_RESOURCES_DIR", None)
        env.pop("WB_TEST_STATE", None)
        if workspace:
            env["WB_TEST_STATE"] = str(workspace / "state")
        env.pop("WB_FILES_ROUTING",None)
        # Crash recovery needs a populated editor, not keyboard ownership.
        # Keep the separate --files run (also in --all) on the AppKit monitor.
        if crash or (file_ui and args.files_routing):
            env["WB_FILES_ROUTING"]="1"
        env.pop("WB_POSITION_TEST",None)
        if position:
            assert workspace and resume and mode == "--restore-files"
            env["WB_POSITION_TEST"]=position
        if request:
            state = (workspace or root) / "state"
            state.mkdir(exist_ok=True)
            policy="always" if request in ("resume","again") else "never"
            initial="true" if request.startswith("cancel-") or request=="shell-cli" else "false"
            (state / "config.ghostty").write_text(f"initial-window = {initial}\nwindow-save-state = {policy}\n")
            snapshot = state / "terminal-windows-v1.json"
            if request=="resume":
                def shell(path,title,focused):
                    return {"Shell":dict(directory=str(path.resolve()),title=title,focused=focused)}
                pair={"Pair":dict(horizontal=True,ratio=0.37,children=[
                    shell(project,"左",False),shell(project / "源代码","右😀",True)])}
                tabs=[dict(tree=pair,color=4,title="项目😀",zoom=True),
                      dict(tree=shell(project,"末尾",True),color=0,title="",zoom=False)]
                group=dict(tabs=tabs,selected=0,frame=[140,110,808,536],fullscreen=False)
                if restore_mode:
                    group.update(tabs=tabs[:1],fullscreen=True,fullscreen_mode=restore_mode)
                snapshot.write_text(json.dumps([group]))
            if request in ("resume","again","never"):
                before=json.loads(snapshot.read_text())
                assert len(before)==1 and len(before[0]["tabs"])==(1 if restore_mode else 2)
            env["WB_TEST_STATE"]=str(state)
        if mode == "--edit-check":
            env = {k: v for k, v in env.items() if not k.startswith("GIT_")}
            env.update(GIT_CONFIG_GLOBAL="/dev/null",GIT_CONFIG_NOSYSTEM="1",
                       GIT_AUTHOR_NAME="Workbench Test",GIT_AUTHOR_EMAIL="test@example.invalid",
                       GIT_COMMITTER_NAME="Workbench Test",GIT_COMMITTER_EMAIL="test@example.invalid")
        if mode == "--codex-check" or cli_recovery or manual_cli or cli_history:
            # No inherited CLI credentials, user config, project hooks or prompts.
            base = workspace if cli_history else root
            home = base / "home"
            profile = base / "codex"
            home.mkdir(exist_ok=cli_history in ("early", "reopen"))
            profile.mkdir(exist_ok=cli_history in ("early", "reopen"))
            if endpoint:
                (profile / "config.toml").write_text(f"""
model_provider = "local_test"
cli_auth_credentials_store = "file"
model = "gpt-5"
check_for_update_on_startup = false
[analytics]
enabled = false
[projects.{json.dumps(str(project.resolve()),ensure_ascii=False)}]
trust_level = "trusted"
[model_providers.local_test]
name = "Local Test"
base_url = "{endpoint}/v1"
wire_api = "responses"
requires_openai_auth = false
""")
            screenshots = env.get("WB_SCREENSHOTS")
            env = {k: env[k] for k in ("USER", "TMPDIR") if k in env}
            if cli_question:
                assert mode == "--codex-check" and re.fullmatch(r"http://127\.0\.0\.1:[0-9]+", endpoint)
                env.update(WB_CLI_QUESTION=endpoint.rsplit(":", 1)[1], ZDOTDIR=str(home),
                           CFFIXED_USER_HOME=str(home), HTTP_PROXY="http://127.0.0.1:9",
                           HTTPS_PROXY="http://127.0.0.1:9", NO_PROXY="127.0.0.1,localhost")
            if manual_cli:
                assert endpoint and mode == "--files-check" and not cli_recovery
                env.update(WB_MANUAL_CLI="1", ZDOTDIR=str(home), CFFIXED_USER_HOME=str(home))
                import shlex
                (home / ".zshrc").write_text(
                    f'[[ "$HOME" -ef {shlex.quote(str(home))} ]] || {{ echo WB-HOME-MISMATCH; exit 82; }}\n'
                    f'[[ "$CODEX_HOME" -ef {shlex.quote(str(profile))} ]] || {{ echo WB-CLI-HOME-MISMATCH; exit 83; }}\n'
                    'export PATH="/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"\n'
                    'HISTFILE=/dev/null\nPROMPT="WB-SHELL-READY> "\n')
                if screenshots:
                    env["WB_SCREENSHOTS"] = screenshots
            if cli_recovery:
                assert endpoint and mode == "--files-check"
                env["WB_CLI_RECOVERY"] = "1"
                if screenshots:
                    env["WB_SCREENSHOTS"] = screenshots
            env.update(HOME=str(home), CODEX_HOME=str(profile), LANG="en_US.UTF-8",
                       GIT_CONFIG_GLOBAL="/dev/null",GIT_CONFIG_NOSYSTEM="1",GIT_ALLOW_PROTOCOL="file",GIT_TERMINAL_PROMPT="0",
                       PATH="/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin")
            if cli_history:
                import cli_history as histories
                assert endpoint and workspace and mode == "--files-check"
                env["CFFIXED_USER_HOME"] = str(home)
                histories.setup(workspace, project, env, cli_history)
                if screenshots and cli_history != "early":
                    env["WB_SCREENSHOTS"] = screenshots
            if endpoint:
                env["WB_LOCAL_COMPOSER"]="1"
                if npm:
                    env["WB_NPM_CLI"]=str(npm)
                if child_launcher:
                    # Model older npm's spawn/stdio=inherit contract, with the
                    # real installed CLI and no inherited user configuration.
                    shim = root / "launch-child.js"
                    shim.write_text("""#!/usr/bin/env node
const {spawn} = require('node:child_process');
const child = spawn(process.env.WB_NATIVE_CLI, process.argv.slice(2), {stdio:'inherit'});
process.on('SIGINT', () => {});
child.on('exit', (code) => process.exit(code ?? 1));
""")
                    shim.chmod(0o700)
                    env["WB_NPM_CLI"]=str(shim)
                    env["WB_NATIVE_CLI"]=str(npm.resolve().parents[1] / "node_modules/@openai/codex-darwin-arm64/vendor/aarch64-apple-darwin/bin/codex")
                    assert Path(env["WB_NATIVE_CLI"]).is_file()
        if project_exit:
            assert mode=="--files-check" and not workspace
            import shlex
            home = root / "exit-home"
            state = root / "exit-state"
            home.mkdir()
            state.mkdir()
            (state / "config.ghostty").write_text("command = /bin/sh -c 'pwd -P; exec /bin/cat'\n")
            (home / ".zshrc").write_text(
                f'[[ "$HOME" -ef {shlex.quote(str(home))} ]] || {{ echo WB-HOME-MISMATCH; exit 83; }}\n'
                'HISTFILE=/dev/null\nPROMPT="WB-EXIT-READY> "\n')
            env = {k:env[k] for k in ("USER","TMPDIR") if k in env}
            env.update(WB_PROJECT_EXIT="1",HOME=str(home),ZDOTDIR=str(home),CFFIXED_USER_HOME=str(home),
                       WB_TEST_STATE=str(state),PATH="/usr/bin:/bin:/usr/sbin:/sbin",LANG="en_US.UTF-8")
        env.pop("WB_CAPTURE_TERMINAL_FRAMES", None)
        if (editing or typography) and env.get("WB_SCREENSHOTS"):
            env["WB_CAPTURE_TERMINAL_FRAMES"] = "1"
        with (root / "run.log").open("w+") as log:
            start = time.monotonic()
            samples = []
            # Each ScreenCaptureKit frame adds two presentation waits plus
            # enumeration, capture, PNG encoding and disk I/O. Keep the
            # existing limit for runs without screenshots. The app also
            # enforces its own 12-second timeout for each pending capture.
            timeout = 420 if mode=="--ime-keys" or args.search_confirm else 180
            if mode=="--edit-check" and env.get("WB_SCREENSHOTS") and (args.editing or args.all):
                timeout += 125
            command = [exe, mode] if resume or request else [exe, mode, project]
            if request=="shell-cli":
                profile = state.resolve()
                xdg = profile / "basic-r"
                xdg.mkdir()
                support=profile / "Library/Application Support/dev.rustworkbench.app"
                support.mkdir(parents=True)
                (xdg / "config").write_text("background = 303040\nenv = WB_LAYER_A=a\n")
                (xdg / "config.ghostty").write_text("env = WB_LAYER_B=b\n")
                (support / "config").write_text("env = WB_LAYER_C=c\n")
                (support / "config.ghostty").write_text("env = WB_LAYER_D=d\nconfig-file = 递归.ghostty\nfont-size = 21\n")
                (support / "递归.ghostty").write_text("env = WB_LAYER_E=e\n")
                env.update(HOME=str(profile), CFFIXED_USER_HOME=str(profile), XDG_CONFIG_HOME=str(profile),
                           WB_TEST_STATE=str(profile), WORKBENCH_CLI="inherited", WORKBENCH_PROJECT="inherited",
                           GHOSTTY_QUICK_TERMINAL="inherited", GHOSTTY_BIN_DIR=str(root / "wrong"),
                           EXPECT_BIN=str(Path(exe).resolve().parent))
                command.extend(["--font-size=16","--working-directory="+str(project.resolve()),
                                "-e","/bin/sh","-c",
                                'echo ARGV-START; test "$1" = "$EXPECT" && echo ARGV-LITERAL; '
                                'test "$2" = "+help" && echo ARGV-SUFFIX; test -f "源代码/例子.txt" && echo ARGV-CWD; '
                                'layers="$WB_LAYER_A$WB_LAYER_B$WB_LAYER_C$WB_LAYER_D$WB_LAYER_E"; '
                                'test "$layers" = abcde && echo ARGV-LAYERS; '
                                'if test "$1" = "$EXPECT" && test "$2" = "+help" && test -f "源代码/例子.txt" && '
                                'test "$layers" = abcde && test -z "$WORKBENCH_CLI$WORKBENCH_PROJECT$GHOSTTY_QUICK_TERMINAL" && '
                                'test "$EXPECT_BIN" = "$GHOSTTY_BIN_DIR" && test -x "$GHOSTTY_BIN_DIR/ghostty"; '
                                'then echo ARGV-OK; else echo ARGV-ERROR; fi; exec /bin/cat',
                                "shell", "中文 # * $HOME", "+help"])
                if no_defaults:
                    explicit=profile/"单独.ghostty"
                    explicit.write_text("background = 582130\nenv = WB_LAYER_A=abcde\n")
                    command[2:2]=["--config-default-files=false","--config-file="+str(explicit)]
                    env["WB_SKIP_DEFAULTS"]="1"
                else:
                    env.pop("WB_SKIP_DEFAULTS",None)
                env["EXPECT"]="中文 # * $HOME"
            with subprocess.Popen(command, cwd=root if resume or request=="shell-cli" else project, env=env,
                                  stdout=log, stderr=subprocess.STDOUT) as child:
                killed = False
                timed_out = False
                while child.poll() is None:
                    interrupt = False
                    if position=="interrupt" and b"Position interrupt ready" in (root/"run.log").read_bytes():
                        browser=json.loads((workspace/"state"/"workspaces.json").read_bytes())["browsers"][str(project.resolve())]
                        interrupt=(browser.get("start")==3 and browser.get("end")==7
                                   and abs(browser.get("scroll_y",0)-880)<2)
                    if catalog=="interrupt" and b"Catalog crash ready windows=3" in (root/"run.log").read_bytes():
                        state_index=json.loads((workspace/"state"/"workspaces.json").read_text())
                        primary=project.resolve()
                        expected=[str(primary/"另一路"/"子项目"),str(primary),str(primary/"子项目")]
                        interrupt=state_index.get("open_projects")==expected and state_index.get("recent")==expected
                    if catalog=="checkpoint" and b"Catalog checkpoint ready windows=3" in (root/"run.log").read_bytes():
                        state_index=json.loads((workspace/"state"/"workspaces.json").read_text())
                        primary=project.resolve()
                        expected=[str(primary),str(primary/"子项目"),str(primary/"另一路"/"子项目")]
                        saved=state_index["layouts"]
                        interrupt=(state_index.get("open_projects")==expected and state_index.get("recent")==expected
                                   and all(saved.get(p,{}).get("sidebar")==s and saved[p]["top"]==t
                                           for p,s,t in zip(expected,[.32,.35,.38],[.55,.60,.65])))
                    if crash and b"Crash fixture ready dirty=true" in (root / "run.log").read_bytes():
                        drafts = list((workspace/"state/editor-recovery").glob("*.draft"))
                        interrupt = len(drafts)==1 and "崩溃前未保存的变更😀".encode() in drafts[0].read_bytes()
                    if interrupt:
                        child.kill()
                        killed = True
                        child.wait()
                        break
                    if time.monotonic() - start > timeout:
                        child.terminate()
                        try:
                            child.wait(timeout=3)
                        except subprocess.TimeoutExpired:
                            child.kill()
                            child.wait()
                        timed_out = True
                        break
                    if mode == "--stress":
                        value = subprocess.run(["ps", "-o", "rss=", "-p", str(child.pid)],
                                               capture_output=True, text=True).stdout.strip()
                        if value.isdigit():
                            samples.append(int(value)/1024)
                    time.sleep(0.5)
            log.seek(0)
            output = log.read()
        if scheme:
            files=[p for p in reports.iterdir() if p.is_file() and not p.is_symlink() and p.name.isdecimal()]
            print("Terminal reports",[(p.name,p.stat().st_size) for p in files])
        print(mode, f"{time.monotonic()-start:.1f}s",flush=True)
        print(re.sub(r"^(?:M0 pid=|CLI child=|WARN gpui_platform_apple).*?\n","",output,flags=re.M),end="")
        if strip and "WB_AX_CHECK" in env:
            english = "WB_FIXTURE_ENGLISH" in env
            switch = "Switch Project Workspace" if english else "切换项目工作区"
            # EditTest creates its own disposable Git repo inside the app.
            repo_name, = re.findall(r"^Strip project=(.+)$", output, re.M)
            titles = [repo_name, "Project Tools" if english else "项目工具",
                      "工作内容 — 😀 e\u0301", "很长的标题，保留首尾及文字中间的省略号 — 示例命令与结果 2026"]
            for stage, active in ((7, 3), (14, 2), (23, 0), (25, 1), (62, 0)):
                ax_tree = json.loads((root/f"ax-strip-{stage}.json").read_text())
                buttons = [node["aria"] for node in ax_tree["nodes"].values()
                           if node.get("aria", {}).get("role") == "Button"]
                for index, title in enumerate(titles):
                    tabs = [b for b in buttons if b.get("label") == title and "selected" in b]
                    assert len(tabs) == 1, f"strip stage={stage} tab={index} buttons={len(tabs)}"
                    assert tabs[0]["selected"] == (index == active), f"strip stage={stage} tab={index} selection"
                values = [b.get("value") for b in buttons if b.get("label") == switch]
                assert values == [repo_name], f"strip stage={stage} switch={values}"
                if active == 0:
                    rail = (["Files", "Git", "Search Project", "Codex Context Basket", "Round Review",
                             "Collapse upper panel"] if english else
                            ["文件", "Git", "搜索项目", "Codex 上下文篮子", "本轮改动审查", "收起上方面板"])
                    for index, label in enumerate(rail):
                        found = [b for b in buttons if b.get("label") == label]
                        assert found, f"strip stage={stage} missing rail button {label}"
                        if index < 2:
                            assert [b["selected"] for b in found if "selected" in b] == [index == 0], (stage, label, found)
                    print(f"Rail AX stage={stage} buttons=6 files_selected=true english={english}")
                print(f"Strip AX stage={stage} titles=4 selected={active} switch={bool(values)} english={english}")
        if task_log and "WB_AX_CHECK" in env:
            import unicodedata
            english = str("WB_FIXTURE_ENGLISH" in env).lower()
            assert f"Task AX english={english}" in output, "Incorrect task language"
            for stage in (4, 10, 17):
                ax_tree = json.loads((root/f"ax-task-{stage}.json").read_text())
                buttons = [node["aria"] for node in ax_tree["nodes"].values()
                           if node.get("aria", {}).get("role") == "Button"]
                tasks = [b for b in buttons if unicodedata.normalize("NFC", b.get("label","")) == "构建前检查 Café"]
                assert len(tasks) == 1 and tasks[0].get("selected") is True, f"task selection {stage}"
                assert tasks[0].get("description") == "/bin/zsh -f 检查.zsh", f"task command {stage}"
                if stage != 4:
                    runs = [b for b in buttons if " · " in b.get("label","") and "selected" in b]
                    assert len(runs) == 1 and runs[0]["selected"] == (stage == 17), f"task run selection {stage}: {runs}"
                print(f"Task AX stage={stage} name=true command=true selected=true archive={stage == 17}")
        if inspector=="save":
            saved=export/"ghostty-terminal-io.txt"
            exact=(list(export.iterdir())==[saved] and not saved.is_symlink()
                   and saved.is_file() and saved.read_bytes()=="ab\0导出".encode())
            print(f"Export sheet saved={exact}")
        if endpoint:
            # Only validate schema names and row counts in the temporary,
            # signed-out CLI profile created above. Never open a user database.
            import sqlite3
            for prefix,table,required in (
                ("state","threads",{"id","cwd","source","thread_source","recency_at_ms","archived","preview"}),
                ("logs","logs",{"ts","ts_nanos","process_uuid","thread_id"}),
            ):
                for file in profile.glob(prefix+"_*.sqlite"):
                    assert file.is_file() and not file.is_symlink() and file.resolve().parent==profile.resolve()
                    db=sqlite3.connect(file.resolve().as_uri()+"?mode=ro",uri=True)
                    try:
                        fields={r[1] for r in db.execute("PRAGMA table_info("+table+")")}
                        if not fields:
                            continue
                        row_count=db.execute("SELECT count(*) FROM "+table).fetchone()[0]
                        print(f"CLI schema {file.name} missing={sorted(required-fields)} rows={row_count}",flush=True)
                    finally:
                        db.close()
        if request in ("resume","again","never"):
            after=json.loads(snapshot.read_text())
            if request=="never":
                assert after==[],after
            else:
                assert after==before, (before, after)
        if child_launcher:
            groups={int(n) for n in re.findall(r"^CLI npm group=(\d+)",output,re.M)}
        if samples:
            print(f"RSS, MiB, {len(samples)} samples, peak {max(samples):.1f}, last {samples[-1]:.1f}")
            print("RSS at 25/50/75/100%:", [round(samples[(len(samples)-1)*i//4],1) for i in range(1,5)])
        pids = {int(n) for n in re.findall(r"^(?:M0 pid|CLI child)=(\d+)$",output,re.M)}-{0}
        if child_launcher:
            pids.update(groups)
        for _ in range(30):
            if not any(map(alive,pids)):
                break
            time.sleep(0.1)
        remaining=[n for n in pids if alive(n)]
        print(f"Observed {len(pids)} distinct PIDs, remaining {remaining}",flush=True)
        interrupted=catalog in ("interrupt","checkpoint") or position=="interrupt"
        expected_exit = -signal.SIGKILL if (crash or interrupted) and killed else 0
        if interrupted and (not killed or len(pids)!=count):
            raise WindowFailure(f"Crash not exercised as expected killed={killed} pids={len(pids)}/{count}")
        if crash and (not killed or (project / "源代码/例子.txt").read_bytes() != "前😀\r\n终端后".encode("utf-8-sig")):
            raise SystemExit("Crash checkpoint missing or original document modified")
        if remaining or "Unexpected fixture trash request" in output:
            raise SystemExit(f"{mode} failed isolation or process cleanup")
        if timed_out:
            raise WindowFailure(f"{mode} timed out after {timeout}s")
        if child.returncode != expected_exit or re.search(r"^ERROR .*window not found",output,re.M) or "RefCell already borrowed" in output or "no text will be rendered" in output or re.search(r"^ERROR\s+(?:dispatching input|handling move|handling active status change) for window", output, re.M):
            raise WindowFailure(f"{mode} process check failed exit={child.returncode} expected={expected_exit}")
        if inspector=="save" and not exact:
            raise WindowFailure("Missing expected file or incorrect bytes in the temporary export folder")
        if dock and "Dock icon application timed out" in output:
            raise WindowFailure("Dock icon application timed out")
        if runtime:
            unresolved=runtime_profiles.validate(project,cases,output)
            if unresolved:
                raise WindowFailure(f"Runtime {runtime}: {unresolved}")
        if keys and "Keys timeout waiting for active terminal" in output:
            raise WindowFailure("Keys timeout waiting for active terminal")
        if foreground and (failure := git_window_timeout(output)):
            raise WindowFailure(failure)
        if gitdraft and (failure:=re.search(r"^(?:Conflict file failed|Git draft failed|Merge history unavailable|Git submodule failed|Conflict menu timed out) .+$",output,re.M)):
            raise WindowFailure(failure[0])
        if gitlists and (failure := re.search(r"^(?:Git paging failed|Remote stale failure) .+$",output,re.M)):
            raise WindowFailure(failure[0])
        if search:
            marker = "Search directory confirmed=1" if args.search_confirm else "Search directory fixture selected=1"
            if output.splitlines().count(marker) != 4:
                raise WindowFailure(f"Expected four directory choices via {marker}")
        if "Launcher menu_snapshot=true" in markers:
            if (output.splitlines().count("Launcher generation queued") != 2 or
                output.splitlines().count("Pointer repeated=generate times=2") != 2 or
                output.splitlines().count("Pointer repeated=launch times=2") != 1 or
                output.count("Launcher IDEA precedence=") != 1):
                raise WindowFailure("Unexpected repeated action in project launcher")
        if quick and output.count("Quick composition anchor=1 floating=1 cleared=1") != 2:
            raise WindowFailure("Missing resized or restored composition anchor")
        if quick and output.count("Quick child environment_pwd=true") != 4:
            raise WindowFailure("Missing quick terminal environment or directory confirmation")
        if child_launcher and len(groups)!=2:
            raise WindowFailure(f"Unexpected npm foreground group count {len(groups)}")
        if len(pids) < (count-1 if mode=="--bulk-check" and not args.scroll_layout else count):
            reason = next((line for line in reversed(output.splitlines()) if re.search(r"failed step=|timed out|timeout|valid=false|Window style (?:step|menus)|Assertion failed",line,re.I)),None)
            detail = f" ({reason})" if reason else ""
            raise WindowFailure(f"{mode} sampled {len(pids)} foreground PIDs, expected {count}{detail}")
        if splits and env.get("WB_SCREENSHOTS") and "Split pixels ready=1 " not in output:
            raise WindowFailure("Split divider or inactive overlay missing from composed window")
        if mode=="--edit-check" and env.get("WB_SCREENSHOTS"):
            required = {"restore-large","restore-binary"} if gitdraft else ({"restore","restore-file"} if editing else set())
            verified = set(re.findall(r"^Restore pixels (restore[-a-z]*) valid=1 ",output,re.M))
            if pickers and "Push pixels ready=1 " not in output:
                raise WindowFailure("Tag push preview or submit button was not presented")
            if gitlists and "Round pixels empty=1 " not in output:
                raise WindowFailure("Round empty state was not presented")
            for label in (["merge-discard","gitlink-confirm"] if gitdraft else ["round-end"] if editing or gitlists else []):
                if f"Attached confirmation {label} visible=1" not in output:
                    raise WindowFailure(f"Confirmation sheet absent {label}")
            if required-verified:
                raise WindowFailure(f"Restore content or panel color missing {sorted(required-verified)}")
        if cli_recovery and env.get("WB_SCREENSHOTS"):
            image = Path(env["WB_SCREENSHOTS"]) / "codex-unavailable.png"
            if "Snapshot codex-unavailable " not in output or not image.is_file() or image.stat().st_size < 1024:
                raise WindowFailure("Missing Codex launch failure screenshot")
        if cli_history and env.get("WB_SCREENSHOTS"):
            expected={"history-first","history-switched"} if cli_history == "initial" else {"history-reopened"}
        elif file_ui and env.get("WB_SCREENSHOTS"):
            expected={"context-selection","context-refused","context-file","context-empty","open-failure"}
        elif manual_cli and env.get("WB_SCREENSHOTS"):
            expected={"manual-draft","manual-filled"}
        elif search and env.get("WB_SCREENSHOTS"):
            expected={"search-recent","search-files","search-empty","search-folder","search-preview","search-selected","search-case","search-regex","search-error","search-none","search-cap","search-open","search-removed-line"}
            verified=set(re.findall(r"^Search pixels (search-[a-z]+(?:-[a-z]+)*) valid=1 ",output,re.M))
            invalid=expected-{"search-open"}-verified
            if invalid:
                raise WindowFailure(f"Search sheet pixels missing or stale {sorted(invalid)}")
        elif appearance and env.get("WB_SCREENSHOTS"):
            expected={"colors-default","colors-invalid","colors-added","colors-reset","font-terminal",
                      "font-large","bg-initial","bg-night","bg-invalid","bg-color","bg-saved"}
            verified=set(re.findall(r"^Background pixels (bg-[a-z]+) valid=1 ",output,re.M))
            invalid={label for label in expected if label.startswith("bg-")}-verified
            if invalid:
                raise WindowFailure(f"Background sheet color or size incorrect {sorted(invalid)}")
        elif service_splits=="timeout" and env.get("WB_SCREENSHOTS"):
            expected={"service-waiting","service-timeout"}
        elif service_splits and env.get("WB_SCREENSHOTS"):
            expected={"service-history-added","service-history-restored"} if service_splits=="history" else {"service-empty","service-one","service-resized","service-artifact","service-front","service-nested","service-restarted","service-zoom","service-remaining"}
        elif task_log and env.get("WB_SCREENSHOTS"):
            expected={"task-live","task-scroll","task-finished","task-location","task-archive","task-invalid"}
            verified=set(re.findall(r"^Task pixels (task-[a-z]+) valid=1 ",output,re.M))
            invalid=expected-{"task-location"}-verified
            if invalid:
                raise WindowFailure(f"Task log pixels missing or stale {sorted(invalid)}")
        elif foreground and env.get("WB_SCREENSHOTS"):
            expected={"git-before-background","git-after-activation"}
        elif history and env.get("WB_SCREENSHOTS"):
            for name in ("remotes-end", "remotes-multiple"):
                if f"Remote pixels {name} valid=1 " not in output:
                    raise WindowFailure(f"Remote list and name field not presented together in {name}")
            expected={"worktrees-current","worktrees-locked","worktrees-detached","worktrees-open-failed","worktrees-prunable","worktrees-unavailable","remotes-multiple","remotes-end","commits-empty","commits-create-tag","switch-list-start","switch-list-end","commits-failure","commits-graph","commits-filter","commits-missing","commits-retained","commits-more","commits-restored","stashes-empty","board-upstream","board-fetched","switch-unrepresentable"}
        elif syntax and env.get("WB_SCREENSHOTS"):
            expected={"syntax-sql","syntax-vue","syntax-java","syntax-js","syntax-ts",
                      "syntax-tsx","syntax-env","syntax-json","syntax-scrolled"}
        elif catalog=="quit-review" and env.get("WB_SCREENSHOTS"):
            expected={"quit-unsaved","quit-single","quit-review"}
            for name in expected:
                if f"Attached confirmation {name} visible=1" not in output:
                    raise WindowFailure(f"Missing native quit sheet {name}")
        elif outline and env.get("WB_SCREENSHOTS"):
            expected={"outline-file","outline-list","outline-long","outline-empty","outline-large","outline-keys","outline-query","outline-missing","outline-selection"}
        elif drag_tree and env.get("WB_SCREENSHOTS"):
            expected={"drag-folder","drag-root","drag-sheet","drag-applied","drag-scrolled"}
        elif viewer and env.get("WB_SCREENSHOTS"):
            expected={"viewer-"+name for name in ("wheel","zoom","half","compact","csv","source","edited","excel","sheet","legacy","png","jpeg","page")}
        elif tree and env.get("WB_SCREENSHOTS"):
            expected={"tree-compressed","tree-extracted","tree-filter","tree-cleared","tree-empty","tree-mark","tree-narrow","tree-large","file-new","file-rename","file-folder","file-trash","file-multi"}
        elif strip and env.get("WB_SCREENSHOTS"):
            expected={"strip-wide","strip-compact","strip-narrow","strip-large","strip-restored"}
        elif kitty and env.get("WB_SCREENSHOTS"):
            expected={"kitty-read","kitty-image","kitty-write"}
        elif clip and env.get("WB_SCREENSHOTS"):
            expected={"clipboard-paste","clipboard-access","clipboard-replaced"}
        elif diagnostics and env.get("WB_SCREENSHOTS"):
            expected={"theme-paper","theme-override","theme-night","theme-find","about","configuration-errors","update-permission","update-checking","update-offer","update-download","update-current","update-error"}
        elif mode == "--edit-check" and not key_badge and not term_find and not gitleave and not drop and not managed and not undo and not transfer and not automation and not dock and not inspector and not diagnostics and not services and not documents and env.get("WB_SCREENSHOTS"):
            expected = set(re.findall(r'=>\s*Some\(c"([a-z-]+)"\)', Path("crates/workbench-app/src/editing/probe.rs").read_text()+Path("crates/workbench-app/src/launcher.rs").read_text()+Path("crates/workbench-app/src/clipboard.rs").read_text()+Path("crates/workbench-app/src/clipboard/settings.rs").read_text()))
            if gitlists:
                expected={"review-endpoint-changed","remote-stale","amend-stale","round-start-error","round-detail-error","round-truncated","round-binary","round-replaced","round-empty","round-end"}
            if gitdraft:
                expected={"merge-diff-three","merge-incoming","merge-base","merge-edited","merge-discard","merge-stale","merge-binary","merge-removed","merge-delete-menu","restore-large","restore-binary","gitlink-versions","gitlink-preview","gitlink-conflict","gitlink-confirm","gitlink-stale","gitlink-resolved"}
            elif pickers:
                expected={"refs-unborn","returning-multiple","returning-truncated","history-diff-files","history-one-file","history-all-files","branch-one-file","tag-inspector","tag-review","tag-error","tag-existing","tag-conflict","tag-partial","tag-disagreement","board-linked","board-create","board-merge","board-confirm","board-switch","refs-new","refs-tag","refs-rename","refs-stash"}
            if reviewshots:
                expected={"copy-occupied","copy-saved","external-missing","external","review","save-review","review-stale","review-empty","review-large"}
            if args.launcher:
                expected = {"launcher","launcher-review","workspace","shell-page","terminal-path","source-find","terminal-find","terminal-locked","palette","palette-filter","named-tab","title-sheet","clipboard","clipboard-confirm","settings"}
            if env.get("WB_SPLIT_TEST"):
                expected={"nested-split","split-zoom","page-split", *("resize-"+p for p in ("center","top-left","top-center","top-right","bottom-left","bottom-center","bottom-right"))}
            if typography:
                expected={"fonts","font-tree","appearance-trigger","background-sheet","paper","custom-background","custom-tree"}
            if panel:
                expected={"service-occupied","service-search","config-invalid"}
            if readonly:
                expected={"read-only"}
            if quick:
                expected={"quick-terminal","quick-fullscreen"}
            if styles:
                expected={"style-native","style-transparent","style-hidden","style-borderless","style-tabs"}
            if ordinary:
                expected={"ordinary","ordinary-tabs","ordinary-split"}
        else:
            expected = None
        if expected is not None:
            for view in expected & {"paper", "custom-tree"}:
                if f"Terminal background {view} valid=1 " not in output:
                    raise WindowFailure(f"Terminal theme missing or stale in {view}")
            for view in expected & {"workspace", "strip-narrow", "strip-large", "strip-restored"}:
                if f"Workspace geometry {view} corners=16 gaps=3 " not in output:
                    raise WindowFailure(f"Panel corners or spacing changed in {view}")
            if tree:
                for state in ("tree-filter","tree-large","tree-cleared"):
                    if f"Tree fill {state} matched=1 " not in output:
                        raise WindowFailure(f"Tree background mismatch in {state}")
            captured = set(re.findall(r"^Snapshot ([a-z-]+) [0-9]+x[0-9]+ scale=", output, re.M))
            frames = {}
            for label in sorted(expected):
                path = Path(env["WB_SCREENSHOTS"]) / (label + ".png")
                if not path.is_file() or path.stat().st_size < 1024:
                    raise WindowFailure(f"Missing window image {label}")
                digest = hashlib.sha256(path.read_bytes()).digest()
                if digest in frames:
                    raise WindowFailure(f"Duplicate window image {frames[digest]} and {label}")
                frames[digest] = label
            if "terminal-path" in expected and "Snapshot editor-body-visible=true" not in output:
                raise WindowFailure("Terminal path opened but the editor body was not visible")
            if not expected or expected != captured:
                raise WindowFailure(f"Snapshot mismatch {expected ^ captured}")
        final = ["Crash fixture ready dirty=true"] if crash else [f"M0 created={count} released={count} remaining=0"]
        if catalog=="interrupt":
            final = ["Catalog crash ready windows=3"]
        if catalog=="checkpoint":
            final=["Catalog checkpoint ready windows=3"]
        if position=="interrupt":
            final=["Position interrupt ready"]
        for marker in [*markers,*final]:
            if marker not in output:
                raise WindowFailure(f"{mode} missing {marker}")
        if catalog:
            primary=project.resolve()
            one=primary/"子项目"
            two=primary/"另一路"/"子项目"
            sequence=[two,primary,one] if catalog in ("order","interrupt") else [one]
            if catalog in ("checkpoint","read-checkpoint"):
                sequence=[primary,one,two]
            if catalog in ("quit-review","quit-reopen"):
                sequence=[primary,one]
            elif catalog in ("quit-dialog","quit-background","source-pinyin"):
                sequence=[primary]
            elif catalog=="quit-direct":
                sequence=[one,two,primary]
            elif catalog in ("monitor","window-find"):
                sequence=[one,primary]
            expected_paths=list(map(str,sequence))
            try:
                stored=json.loads((workspace/"state"/"workspaces.json").read_text())
            except (OSError,ValueError) as error:
                raise WindowFailure(f"Catalog {catalog} persistence failure") from error
            expected_quit=[str(primary)] if interrupted else expected_paths
            checkpoint=expected_paths if interrupted else None
            if (stored.get("at_quit")!=expected_quit or stored.get("open_projects")!=checkpoint
                    or stored.get("recent")!=([] if catalog=="recover" else expected_paths)):
                raise WindowFailure(f"Catalog {catalog} disk mismatch recent={stored.get('recent')} quit={stored.get('at_quit')} live={stored.get('open_projects')}")
            print(f"Catalog disk={catalog} recent={len(stored['recent'])} restore={len(expected_paths)}",flush=True)
        if cli_history:
            try:
                histories.verify(workspace, project)
            except (KeyError, AssertionError, FileNotFoundError) as error:
                raise WindowFailure(f"CLI history {cli_history} persistence failed") from error


parser=argparse.ArgumentParser()
opts=parser.add_mutually_exclusive_group()
for name in ("cli-question","viewer","path-tree","position","files-routing","split-press","key-equivalent","git-reveal","menu-find","undo-find","transfer-find","split-find","find-routing","source-pinyin","pinyin-table","window-find","monitor","window-close","project-exit","quit-background","quit-sheet","quit","checkpoint","history","search-confirm","search","catalog","appearance","task-log","service-endpoint","service-timeout","service-history","service-undo","service-move","service-splits","service-layout","detach-project","detach-tools","syntax","outline","drag-tree","tree","strip","cli-history","manual-cli","cli-recovery","gitleave","typography","drop","readonly","managed","undo","styles","style-layout","fullscreen","nodechild","termrestore","project","gitdraft","transfer","expiry","reviewshots","startup","gitlists","intents","kitty","pickers","clip","keys","events","localevents","automation","panel","inspector","export-panel","diagnostics","services","documents","dock","quick","ordinary","splits","grab-layout","launcher","stress","all","codex","bulk","scroll-layout","term-find","key-badge","scheme","surface-options","pinyin-keys","pinyin-pages","pinyin-navigation","parent-sheets","git-foreground","runtime-options","surface-pixels","ime","restore","recovery","windows","files","crash","editing"):
    opts.add_argument("--"+name,action="store_true")
args=parser.parse_args()
# Only one native test session per checkout may own keyboard focus.
# The kernel releases the lock on any exit, including an interrupted suite.
atexit.register(window_session(exe).close)
if screenshots := os.environ.get("WB_SCREENSHOTS"):
    destination = Path(screenshots)
    destination.mkdir(parents=True, exist_ok=True)
    if any(destination.iterdir()):
        # Preserve prior evidence. The native capture path never overwrites.
        fresh = tempfile.mkdtemp(prefix="rerun-", dir=destination)
        print("Window snapshot rerun",fresh,flush=True)
        os.environ["WB_SCREENSHOTS"]=fresh
if args.cli_question:
    import cli_question
    with cli_question.provider() as endpoint:
        check("--codex-check", 3, ["CLI question arrows=true shift=true answers=true isolated=true"],
              endpoint=endpoint, cli_question=True)
    raise SystemExit(0)
if args.termrestore or args.all:
    with tempfile.TemporaryDirectory(prefix="终端恢复 ") as temp:
        for case in ("resume","again"):
            check("--files-check",3,["Terminal restore layout=true"],workspace=Path(temp),request=case)
        check("--files-check",0,["Project idle empty=true"],workspace=Path(temp),request="never")
    if args.termrestore:
        raise SystemExit(0)
if args.project or args.all:
    check("--files-check",0,["Project idle empty=true"],request="idle")
    check("--files-check",1,["Terminal profile layers=true recursive=true reload=true inherited_clean=true resources=true","Terminal command direct=true literal=true font=true cwd=true"],request="shell-cli")
    for case in ("cancel-escape","cancel-close","cancel-red"):
        check("--files-check",1,[f"Launcher {case} ordinary=true explicit_unchanged=true"],request=case)
    for case in ("file","git"):
        check("--files-check",1,[f"Project request {case} valid=true"],request=case)
    if args.project:
        raise SystemExit(0)
if args.history or args.all:
    check("--edit-check",2,["Pointer control=clear-query ", "Pointer control=more-history ", "Pointer control=revision-tag ", "Pointer control=ref-confirm ",
        "Commits unborn=true error_copy=true","Commits merge=true lanes=true refs=true file=true",
        "Commits filtered=true retained=true retry=true missing=true cleared=true",
        "Git held arrows=true bounds=true modifiers=true",
        "History reveal first=true last=true scrollable_insets=true",
        *([f"History AppKit up={up} count={count} shift={shift} released=1"
           for up,count,shift in ((1,12,0),(0,3,1),(0,12,0),(0,3,0))]
          if "WB_HISTORY_ARROWS" in os.environ else []),
        "Commits paged=true keyboard=true preserved=true preview_cancel=true search_cancel=true stash_empty=true","Commits target_tag=true annotation=true preserved_after_selection=true","Board remote_rows=50 preferred_visible=true home=true down=true end=true close=true sheet_reload_isolated=true","Worktrees count=15 copy=true cached=true refreshed=true cancelled=true stale_blocked=true prunable=true retry=true scroll=true","Board switch_wrap=true scroll=true copy=true cancelled=true","Board upstream=true chosen=true sync_kept=true fetched=true removed_fallback=true","Commits opaque=true counted=true commit_blocked=true stash_verified=true"],history=True)
    if args.history:
        raise SystemExit(0)
if args.gitleave or args.all:
    check("--edit-check",2,["Git confirmation destructive=1 attached=1 valid=1","Git confirmation destructive=0 attached=1 valid=1","Git leave stash_cancel=true saved=true reviewed=true","Git leave apply_cancel=true apply_discard=true drop_destructive=true drop_dirty_preserved=true","Git leave pull_cancel=true local_fast_forward=true","Git leave stale=true revert=true pick_cancel=true pick=true disk_preserved=true"],gitleave=True)
    if args.gitleave:
        raise SystemExit(0)
if args.gitdraft or args.all:
    check("--edit-check",2,["Merge find result_focus=true show=true next=true previous=true hide=false",
          "Merge find native=0", "Merge find native=1", "Merge find native=2", "Merge find native=3",
          "Merge find hidden=true escape=true focused=true draft=true sources=true",
          "Conflict result diff3=true compact=true stages=true markers=true navigation=true utf16=true undo=true redo=true cancel=true stale=true retained=true saved=true","Conflict file binary=true current=true missing=true cancelled=true deleted=true index=true","Conflict popover attached=true keyboard=true pending_incoming=true unchanged=true","Git restore full=true tail_checked=true stale_blocked=true index_preserved=true binary=true","Git switch draft cancel=true discard=true save=true conflict=true branch_preserved=true","Git draft cancel=true stale=true review=true stage=true conflict_blocked=true","Git draft ignore=true batch=true merge=true index_unresolved=true","Git abort unresolved_blocked=true cancel=true expired=true confirmed=true","Git submodule preview=true cancel=true stale=true parent_index=true child_head=true staged=true dirty=true untracked=true"],gitdraft=True)
    if args.gitdraft:
        raise SystemExit(0)
if args.expiry or args.all:
    check("--edit-check",6,["Expiry local_ms=", "Expiry cross_window_ms=",
        "Expiry retained=true detached=true disabled=true released=true notification_isolated=true"],transfer="expiry")
    if args.expiry:
        raise SystemExit(0)
if args.transfer or args.all:
    check("--edit-check",5,["Transfer preview=true","Transfer undo_redo=true","Transfer stale_rejected=true","Transfer detached=true","Transfer merged=true","Transfer rollback=true","Transfer input=true"],transfer=True)
    if args.transfer:
        raise SystemExit(0)
if args.reviewshots or args.all:
    check("--edit-check",2,["Pointer control=close ","Pointer control=save ","Review copy cancel=true stale=true exclusive=true draft=true baseline=true","Review copy missing=true restored=true comparison=true","Review edge step=37 valid=true","Review edge step=44 valid=true","Review disk preserved=true","Review capture diff=true stale_blocked=true","Edit clean_reload=true dirty_kept=true review=true"],reviewshots=True)
    if args.reviewshots:
        raise SystemExit(0)
if args.startup or args.all:
    check("--edit-check",6,["Pointer control=launch ","Launcher replaced=true no_write=true no_process=true","Launcher startup=true separate=true once=true stale_blocked=true"],startup=True)
    if args.startup:
        raise SystemExit(0)
if args.gitlists or args.all:
    check("--edit-check",2,["Pointer control=sync-more ", "Pointer control=review-refresh ", "Pointer control=compare-branch ",
        "Pointer control=review-outgoing ", "Pointer control=review-close ",
        "Remote additional_copy=true", "visible=true metadata_copy=true","File history metadata_copy=true","Git error_copy sync=true remote=true amend_index=true amend_branch=true","Git sync_paged=true preserved=true patch_only=true truncated=true","Git file_paged=true preserved=true oldest=true",
        "Git review sheet=true diff_attached=true focus=true outside=true close=true cancelled_open=true cancelled_diff=true",
        "Git file_sheet=true diff_attached=true input_attached=true focus=true repeat=true query=true compact=true outside=true cancelled=true older_blame=true",
        "Git remote_sheet=true fields=true repeated_remove_blocked=true cancel=true stale=true refreshed=true outside=true close=true",
        "Git quick_stale=true reopened=true branch_copy=true error_copy=true manual_refresh=true worktree_preserved=true",
        "Pointer control=quick-refresh ", "Pointer control=quick-open ",
        "Git quick_refresh=true input=true moved_selection=true escape=true",
        "Git quick_popover=true anchored=true groups=true keyboard=true modifiers=true empty=true persisted=true outside=true opened=true",
        "Git staged_amend=true sheet=true target=true cancel=true stale_index=true stale_branch=true draft=true parent_unchanged=true worktree_preserved=true",
        "Round nested=true numeric=true truncated=true binary=true detail_cancel=true compare_cancel=true replaced=true recovered=true empty=true",
        "Round failures start_copy=true detail_copy=true refreshed=true preserved=true",
        "Round sheet=true outside=true latest=true diff_attached=true basket=true opened=true cancel=true end=true files_preserved=true"],gitlists=True)
    if args.gitlists:
        raise SystemExit(0)
if args.intents or args.all:
    check("--edit-check",7,["Intents permission_denied=true", "Intents readonly_error=true",
          "Intents snapshot_denied=true", "Intents selection_nonempty=true unicode=true",
          "Intents closed_snapshot=true live_text_rejected=3",
          "Intents preferred_parent=true quick_excluded=true",
          "Intents perform key_pair=true details=5 text=true focus=true",
          "Intents perform keybind=true position=true button_pair=true scroll=true palette=true",
          "Intents perform close=true","Intents perform quick=true quick_repeat=true",
          "Notice windows=1 attention_off=1 after_clear=1 cleared=0",
          "Notice windows=2 attention_off=1 after_clear=1 cleared=0",
          *(["Intents perform window=true"] if int(platform.mac_ver()[0].split(".")[0])>=15 else []),
          "Intents commands normalized=true ordered=true suggestions=true malformed=true","Intents commands stale=true",
          "Intents two_lists=true order=true keys=true count=", "Intents stale_action=true wrong_terminal=true performed=true",
          "Intents custom_unicode=true live_second=true saved_first=true case_sensitive=true sibling_clean=true",
          "Intents palette_reload=true retired_hidden=true live_target=true",
          "Intents queued_stale=true sibling_live=true terminal_missing=true",
          "Intents thumbnail=true live=true uuid=true duplicate_removed=true","Intents async_refresh=true pid=true tty=true cwd=true","Intents quick_split_env=true quick_split_input=true isolated=true","Intents denied=true input=true split=true stale=true locked=true quick=true window=true tab=true environment=true"],intents=True)
    if args.intents:
        raise SystemExit(0)
if args.key_equivalent or args.all:
    check("--edit-check",2,["Equivalent first=1 second=1 zero=1 stale=1 paired=1",
          "Terminal drop marked=1 cancelled=1 pending=1 resumed=1",
          "Equivalent utf8=1","Equivalent arrows=1","Equivalent synthetic_escape=1","Equivalent once=1 ctrl=1 repeated=1 marked=1 focus=1",
          "Equivalent slash=1 enter=1","Equivalent empty_cancel=1 consumed=1 split_pending=1 cleared=1",
          "Equivalent pty=true isolated=true"],kitty="keys")
    if args.key_equivalent:
        raise SystemExit(0)
if args.kitty or args.all:
    check("--edit-check",2,["Kitty private=true remember=true isolated=true image=true denied=true write=true sheet=true"],kitty=True)
    if args.kitty:
        raise SystemExit(0)
if args.pickers or args.all:
    check("--edit-check",2,["Pointer control=review-tag ", "Pointer control=tag-recheck ", "Pointer control=ref-confirm ",
        "Git overview focused=true project_and_close=true",
        "History picker all_paths=9 both_files=true displayed=true",
        "Pointer control=new-ref ", "Pointer control=git-form-option ", "Pointer control=stash-create ",
        "Pointer control=revision-pick ", "Pointer control=revision-revert ",
        "Tag partial rejected=true copied=true retained=true reloaded=true blocked=true",
        "Ref controls unborn_visible=true disabled=true","Tag controls review=true refresh=true submit=true conflict_blocked=true cancel=true escape=true","History controls revert_cancel=true revert=true pick_cancel=true pick=true tree_equal=true", "Returning multiple=true selected=true unseen_refused=true truncated=true index_off=true entries_retained=true","Git diff_picker history=true refs=true literal=true copy=true all=true outside=true stale=true","Tag inspector annotation=true subject=true target=true object=true","Tag sheet attached=true stale=true error_copy=true retained=true reload=true conflict=true objects_copy=true dismissed=true","Ref forms empty_blocked=true switched=true annotated=true rename_cancel=true stash_cancel=true","Ref menu current_protected=true upstream=true rename=true delete_cancel=true merge_current=true","Picker keys=true cancel=true stale=true multiple=true selected=true existing=true","Board linked=true independent=true same_blocked=true review=true cancelled=true","Board switch_empty_blocked=true multiline=true untracked=true original_committed=true"],pickers=True)
    if args.pickers:
        raise SystemExit(0)
if args.clip or args.all:
    check("--edit-check",2,["Selection representations=2 private=true standard_unchanged=true",
        "Clipboard gate cancel=true snapshot=true isolated=true stale=true write=true sheet=true replaced=true outdated_click_blocked=true"],clip=True)
    if args.clip:
        raise SystemExit(0)
if args.typography or args.all:
    check("--edit-check",2,["Editor face mixed=true preserved=true clean=true","Font override=true","Font restored=true","Font reload=true","Fonts roles=true persisted=true cancel=true grid=true reset=true"],typography=True)
    if args.typography:
        raise SystemExit(0)
if args.parent_sheets or args.all:
    forms=["SearchSheet","StyleWindow","ContextSheet","config::ReviewWindow","ClipHost",
           "RoundHost","SyncHost","BranchHost","review_host::ReviewWindow",
           "ReviewSheet","HistoryHost","ConflictHost","ConfigSheet"]
    if "WB_SHEET_FILTER" in os.environ:
        selected=os.environ["WB_SHEET_FILTER"].split(",")
        if not set(selected)<=set(forms):
            raise ValueError("Unknown sheet")
        forms=selected
    for form in forms:
        print("Parent test",form,flush=True)
        check("--edit-check",2,[f"Child attached type={form}",f"Child released type={form} after_owner=true"],
              parent_sheet=form,clip=form=="ClipHost")
    if args.parent_sheets:
        raise SystemExit(1 if failures else 0)
if args.git_reveal or args.all:
    reveal_markers = ["Git reveal end=true","Git reveal inserted=true checked=true",
          "Git reveal staged=true diff=true","Git reveal crossing=true staged=true previous=true",
          "Git reveal worktree=true separate=true visible=true","Git reveal cleared=true index_unchanged=true",
          "Git reveal unstaged=true index=true intact=true","Git reveal refs_branches=true",
          "Git reveal refs_crossed=true","Git reveal refs_tag=true list=true main=true clean=true",
          "Git reveal refs_23 selected=true visible=true","Git reveal refs_24 selected=true visible=true",
          "Git reveal refs_25 selected=true visible=true","Git reveal refs_26 selected=true visible=false",
          "Git reveal modern=true right_ignored=true tag=true",
          "Git reveal filter=true responder=true isolated=true list=true",
          "Git reveal returned=true list=true main=true clean=true",
          "Git filter native start=1 end=1 commands=1 escape=1",
          "Git reveal native_arrows=true","Git reveal cleared_filter=true unchanged=true",
          "Git reveal batch unstage=false preview_cancelled=true",
          "Git reveal batch unstage=true preview_cancelled=true",
          "Git reveal batch clean=true selection=true intact=true opposite_kept=true"]
    if platform.mac_ver()[0].startswith("13."):
        reveal_markers = ["Git reveal move_commands=true detail=true clean=true"]
    check("--edit-check",2,reveal_markers,foreground="reveal")
    if args.git_reveal:
        raise SystemExit(0)
if args.git_foreground or args.all:
    check("--edit-check",2,["Git background first=false second=true","Git activation invalidated=true",
          "Git foreground same_status=true refreshed=true once=true"],foreground=True)
    if args.git_foreground:
        raise SystemExit(0)
if args.runtime_options or args.all:
    import runtime_profiles
    if "WB_RUNTIME_GROUPS" not in os.environ or "shell" in runtime_profiles.groups:
        check("--files-check",1,["Terminal defaults disabled=true reload=true","Terminal command direct=true literal=true font=true cwd=true"],request="shell-cli",no_defaults=True)
    for group in runtime_profiles.groups:
        check("--edit-check",2,["Runtime profiles complete"],runtime=group)
    if args.runtime_options:
        raise SystemExit(0)
if args.surface_pixels or args.all:
    check("--edit-check",5,["Surface pixels output=true selected=true search=true resized=true","Surface pixels selection_copy=true typing=true independent_grid=true"],pixels=True)
    if args.surface_pixels:
        raise SystemExit(0)
if args.surface_options or args.all:
    check("--edit-check",6,["Surface config scroll=true disabled=true history=true command=true environment=true input=true",
        "Surface config progress=true hidden=true restored=true threshold=true eof=true"],surface_options=True)
    if args.surface_options:
        raise SystemExit(0)
if args.scheme or args.all:
    check("--edit-check",2,["Terminal scheme single=true one_per_change=true explicit_reload=true",
        "Terminal scheme reports=true light=true dark=true hidden=true editor=true palette=true retained=true"],scheme=True)
    if args.scheme:
        raise SystemExit(0)
if args.key_badge or args.all:
    check("--edit-check",2,[*[f"Key indicator help={i} attached=true" for i in [4,8,13]],
        "Key indicator table=true sequence=true isolated=true threshold=true outside=true escape=true released=true",
        "Notice focused=1 fallback=1 unknown_retained=1 routed_once=1",
        "Terminal attention border=true notification=true highlight=true painted=true isolated=true settled=true",
        "Pointer control=terminal-error","Terminal errors successor=tools project_alive=true",
        "Pointer control=renderer-error",
        "Terminal errors no_pty=true close=true renderer=true recovered=true peers_alive=true",
        "Terminal titles command=true osc_latest=true reset=true scope=true",
        "Terminal links osc8=true hover_flip=true plain=true exit=true isolated=true",
        "Link settings osc8_only=true disabled=true url_toggle=true osc8_toggle=true defaults=true"],key_badge=True)
    if args.key_badge:
        raise SystemExit(0)
if args.transfer_find or args.all:
    check("--edit-check",4,[f"Transfer find {label}=true" for label in
        ("source9","detached9","next10","joined11","source12","detached12","next13","next14","rollback","joined15")],term_find="transfer")
    if args.transfer_find:
        raise SystemExit(0)
if args.split_press or args.all:
    check("--edit-check",3,["Press route left=true","Press route overlay=true","Press route body=true",
          "Press route right=true","Press route isolated=true"],term_find="press")
    if args.split_press:
        raise SystemExit(0)
if args.split_find or args.all:
    check("--edit-check",3,["Split find moved=true","Split find undo=true","Split find redo=true",
        "Split find activation=true","Split find parked=true survivor=true","Split find restored=true","Split find next=true",
        "Split find reclosed=true","Split find expired=true survivor=true"],term_find="split")
    if args.split_find:
        raise SystemExit(0)
if args.menu_find or args.all:
    check("--edit-check",2,["Menu find terminal=true next=true","Menu find source=true visible=true terminal=true",
         "Menu find resumed=true","Menu find preview=true terminal=true","Menu find returned=true counts=[0, 2]",
         "Menu find body_exempt=true","Menu find previous=true repeat_route=true","Menu find preview_again=true retained=true",
         "Menu find hide_independent=true","Menu find short_pending=true counts=[1, 2]",
         "Menu find navigated_before_delay=true","Menu find short_applied=true previous=true","Menu find case_change=[0, 2]",
         "Menu find case_next=[1, 2]","Menu find terminal_label=true","Menu find preview_label=true",
         "Menu find selected_preview=true","Menu find selected_source=true",
         'Menu find restored_preview=true query=Some("终端")',"Menu find restored_match=true term=Some([1, 2])",
         "Menu find parked_restored=true term=Some([1, 2])","Menu find done_hidden=true query_retained=true",
         "Menu find new_file_hidden=true empty=true","Menu find new_field_empty=true term=Some([1, 2])",
         "Menu find location_hidden=true caret=Some((2, 2))","Menu find back_preview=true",
         "Menu find forward_hidden=true query_retained=true caret=Some((2, 2))",
         "Menu find rename_source=true hidden=true empty=true text=true term=Some([1, 2])",
         "Menu find renamed_preview=true hidden=true empty=true", "Menu find renamed_match=true term=Some([1, 2])",
         "Menu find zero_back=true", "Menu find zero_source=true isolated=true term=Some([1, 2])",
         "Menu find rename_kept_source=true clean=true term=Some([1, 2])",
         "Menu find hid_terminal_first=true source_kept=true",
         "Menu find hid_source_second=true editor_enabled=true",
         "Menu find field_without_terminal_disabled=true",
         "Menu find web_reopen=true term=Some([-1, 2])",
         "Menu find web_buttons=true term=Some([-1, 2])"],term_find="menu")
    if args.menu_find:
        raise SystemExit(0)
if args.find_routing or args.all:
    check("--edit-check",4,["Routing finder=true", "Routing git=true", "Routing changes=true",
        "Routing shell=true", "Routing tasks=true", "Routing empty=true",
        "Routing service=true", "Routing restored=true", "Routing next=true",
        "Routing close_other=true", "Routing closed_released=true"],term_find="routing")
    if args.find_routing:
        raise SystemExit(0)
if args.term_find or args.all:
    check("--edit-check",2,["Find binding=true private=true read=true escape_focus=true",
        "Find immediate_responder=true",
        "Find reopened=true selected_utf16=true",
        "Find pending marked=1 deferred=1 immediate=1 replaced=1",
        "Find activation=true selected_all=true empty_closed=true",
        "Find queued_selection=true changed=true unicode=true","Find corner_roundtrip=true",
        "Pointer control=term-next ","Pointer control=term-prev ","Pointer control=term-close ",
        "Find buttons=true closed=true origin=true"],term_find=True)
    if args.term_find:
        raise SystemExit(0)
if args.pinyin_table:
    check("--edit-check",2,["Keys contextual_find=true", "Pinyin table marked_preserved=1",
          "Pinyin table marked_command=1",
          "Pinyin table bound=1 cleared_by_find=1", "Pinyin table focus_roundtrip=1",
          "Pinyin handoff moved=1 isolated=1 preserved=1 returned=1",
          "Pinyin table control_consumed=1", "Pinyin table step=43 result=1 isolated=true",
          "IME restored=1"],keys=True)
    raise SystemExit(0)
if args.keys or args.all:
    check("--edit-check",2,["Keys target step=4 gpui=true key=true responder=true","Keys target step=7 gpui=true key=true responder=true","Font reload=true","Keys option_bound=1 composition_preserved=1","Keys contextual_find=true","Keys sequence=true table=true isolated=true cleared=true"],keys=True)
    if args.keys:
        raise SystemExit(0)
if args.events or args.localevents or args.automation or args.all:
    round_trip = args.events or args.localevents or args.all
    check("--edit-check",6 if round_trip else 5,["Script configuration argument_errors=8","Script window group_id=true tab_id=true bad_direction=true",
          *(["Script child live=0 performed=0 status=", "Script child live=1 performed=1 status=0 transport=0"] if args.events else []),
          *[f"Script window stage={n} valid=true" for n in range(1,10 if round_trip else 9)]],automation=True)
    if args.events or args.localevents or args.automation:
        raise SystemExit(0)
if args.panel or args.all:
    with socket.socket() as listener:
        listener.bind(("127.0.0.1",0))
        listener.listen()
        check("--edit-check",7,["Pointer control=config-write ","Pointer control=config-cancel ","Config frontend=true backend=true cancel=true reopened=true trimmed=true command=true","Panel owner_removed=true attached=true","Config invalid_copy=true rejected=true unchanged=true retained=true retry=true","Service background search=true","Service restart focus=true","Service shell_exit=true reopened=true","Service interrupt readonly=true ordered=true distinct=true stopped=true","Service sheet cancel=true retained=true replace=true summary=true stale=true","Panel idle=true requested=true visibility=true occupied=true retained=true cancel=true closed=true"],panel=listener.getsockname()[1])
    if args.panel:
        raise SystemExit(0)
if args.export_panel or args.all:
    check("--edit-check",2,["Export sheet attached=1 ready=1 confirm=0","Export sheet cancelled=1 untouched=1","Export sheet attached=1 ready=1 confirm=1"],inspector="save")
    if args.export_panel:
        raise SystemExit(0)
if args.inspector or args.all:
    check("--edit-check",2,["Inspector export=true","Inspector keys=1 flags=1 wheel=1 marked=1 hidden=1","Inspector metal=true resize=true isolated=true restored=true reopened=true"],inspector=True)
    if args.inspector:
        raise SystemExit(0)
if args.search or args.search_confirm or args.all:
    check("--edit-check",2,["Search sheet files=true recent=true keys=true folder=true text=true",
          "Search removed_line=true stale_hidden=true recovered=true",
          "Search folder valid=true outside=true excluded=true root=true close=true stale=true",
          "Search enter=true existing=true unicode=true",
          "Search rows preview=true arrows=true focus=true single=true double=true selection=true",
          "Search extras case=true regex=true error_copy=true miss=true cap=true cancel=true preferred=true"],search=True)
    if args.search or args.search_confirm:
        raise SystemExit(0)
if args.appearance or args.all:
    check("--edit-check",2,[
        "Appearance colors add=true normalize=true selection=true reset=true commit=true cancel=true",
        "Appearance fonts family=true sizes=true preview=true cancel=true",
        "Appearance background presets=true nested_outside=true invalid=true saved=true restore=true",
        "Appearance picker_focus=true released=true",
        "Appearance identical_rgb custom=true reload=true named=true",
        "Style picker count=8 selected=5 target=4",
        "Style picker count=4 selected=-1 target=2",
        "Style picker count=42 selected=0 target=41",
        "Style picker count=7 selected=1 target=3",
        "Style picker count=7 selected=4 target=1",
    ], appearance=True)
    if args.appearance:
        raise SystemExit(0)
if args.service_endpoint or args.all:
    check("--edit-check",5,["Service endpoint cancel=true occupied_after_prompt=true retained=true ready=true lost=true stopped=true once=true",
          "Service exit=23 residual=true restart_blocked=true released=true autostart=false"],service_splits="endpoint")
    if args.service_endpoint:
        raise SystemExit(0)
if args.service_timeout or args.all:
    check("--edit-check",3,["same_job=true ignored_duplicates=true","Service timeout recovered=true stopped=true single_launch=true"],service_splits="timeout")
    if args.service_timeout:
        raise SystemExit(0)
if args.service_move or args.all:
    check("--edit-check",4,["Vacant tools rejected=true kept=true", "Vacant tools transferred=true focus=true",
        "Vacant tools query=true pid=true input=true", "Vacant tools redo=true isolated=true"],service_splits="vacant")
    if args.service_move:
        raise SystemExit(0)
if args.service_undo or args.all:
    check("--edit-check",5,["Service undo filtered=true redo=true", "Service undo last=true query=true",
        "Service undo first_match=true viewport=true", "Service undo inserted=true removed=true isolated=true", "Service undo expired=true"],service_splits="undo")
    if args.service_undo:
        raise SystemExit(0)
if args.service_history or args.all:
    check("--edit-check",10,["Service resize missing_axis_preserved=true","Service resize valid_axis_expanded=true",
        "Service restore step=34 zoom=true query=true process=true","Service restore step=36 zoom=true query=true process=true",
        "Service close first_to_next=true","Service close find_next=true",
        "Service EOF empty=true released=true parked=true","Service EOF restored=true",
        "Service EOF visible_input=true","Service EOF visible_find=true",
        "Service insert expanded=true search=true new=true","Service find empty=true tasks=true hidden=true active=true","Service history inserted=true removed=true restarted=true undo=true redo=true process=true",
        "Service history search_hidden=true search_restored=true next=true"],service_splits="history")
    if args.service_history:
        raise SystemExit(0)
if args.detach_project or args.detach_tools or args.all:
    for project in ([False,True] if args.all else [args.detach_project]):
        check("--edit-check",5,[f"Fullscreen rejoined project={str(project).lower()} services=2 queries=3 task=1",
            "Page group refused=true retained=true","Page group rebound=true git=true search=true modal_guard=true",
            "Page queries before11=true extra=true primary=true","Page queries before12=true extra=true primary=true","Page queries service=true shell=true isolated=true primary=true",
            f"Page group primary={str(project).lower()} service=true extra=true moved=true ratio=true task=true input=true source=true"],
            service_splits="group-project" if project else "group-tools")
    if not args.all:
        raise SystemExit(0)
if args.service_splits or args.service_layout or args.all:
    layout_only = args.service_layout and not (args.all or args.service_splits)
    prefix = ["Service layout local_responder=true foreground_test=false"] if layout_only else []
    check("--edit-check",7,[*prefix,"Service restart zoom=true isolated=true released=true replaced=true responder=true",
          "Service first_start key_find=true target=true focused=true","Service artifact drop=true escaped=true isolated=true","Service tree first=frontend reverse=true resized=true filtered=true",
          "Service tree retained_backend=true","Service tree simultaneous=true attached=true matches=true",
          "Service tree pointer_next=true pointer_prev=true close_other=true",
          "Service tree stale_released=true retained_match=true",
          "Service tree extra=true isolated=true restart=true geometry=true search=true",
          "Service tree zoom=true tasks=true navigation=true cancel=true close=true undo=true",
          "Service tree redo=true equal=true removed=true isolated_workspace=true"], service_splits="layout" if layout_only else True)
    if args.service_splits or args.service_layout:
        raise SystemExit(0)
if args.task_log or args.all:
    check("--edit-check",2,["Task live origin=true wrapped=false links=1",
          "Task title running=true success=true","Pointer control=run ","Pointer control=run-task ",
          "Task scroll running=true finished=true selection=true history=true",
          "Task link file=true caret=true saved=true","Task archived normalized=true clipped=true",
          "Task invalid cleared=true error_copy=true example_copy=true",
          "Task switch isolated=true late_output=true failure=true archive=true"],task_log=True)
    if args.task_log:
        raise SystemExit(0)
if args.syntax or args.all:
    check("--edit-check", 2, [f"Syntax verified {name} ranges={count} clean=true" for name,count in [
        ("查询.sql",10),("列表.vue",10),("Example.java",9),("统计.js",8),("项目.ts",7),("详情.tsx",7),
        (".env.local",7),("配置.json",5)
    ]]+["Source comment env=true dirty=true restored=true disk_preserved=true", "Syntax scroll=true offscreen=true restored=true edited=true latest=true disk_preserved=true"], syntax=True)
    if args.syntax:
        raise SystemExit(0)
if args.outline or args.all:
    check("--edit-check",2,["Outline last visible=true","Outline attached=true enter=true scrolled=true outside=true escape=true stale=true oversized=true",
          "Pointer control=environment ", "Pointer control=env-key ", "Environment reload=true retained=true keys_updated=true selected=true",
          "Environment repeated=true example=true filter=true missing=true selected=true reset=true"],outline=True)
    if args.outline:
        raise SystemExit(0)
if args.drag_tree or args.all:
    check("--edit-check",2,["Drag tree click=true same_parent=true folder=true sheet_cancel=true root=true",
          "Reference sheet valid=1 editable=0 size=420x130 action=2",
          "Reference sheet valid=1 editable=0 size=420x130 action=3",
          "Drag tree confirmed=true document=true references=true recycled=true autoscroll=true released=true"],drag_tree=True)
    if args.drag_tree:
        raise SystemExit(0)
if args.path_tree or args.all:
    for kind,offset in [("zero",2),("line",5),("plain",0)]:
        check("--edit-check",2,["Path tree cancel=true selection=true draft=true",
              f"Path tree kind={kind} caret=Some(({offset}, {offset})) source=true located=true",
              *(["Path tree saved=true"] if kind=="zero" else []),
              "Path tree same_file=true","Pointer control=tab-open ",
              "Path tree tabs=true multi_selection=true collapsed=true",
              "Path tree history=true explicit=true unchanged=true"],path_tree=kind)
    if args.path_tree:
        raise SystemExit(0)
if args.viewer or args.all:
    check("--edit-check",2,["Picture zoom wide=true narrow=true reset=true wheel=true","Viewer rapid_latest=true","Viewer reuse=true retired=true reopen=true","Viewer CSV source=true saved=true pages=true Excel xls=true sheets=true images=true unchanged=true malformed=true"],viewer=True)
    if args.viewer:
        raise SystemExit(0)
if args.tree or args.all:
    check("--edit-check",2,["Tree visible_only=true preserved=true context=true clipboard=true",
          "Tree cleared=true empty=true locate=true marks=true font=true narrow=true",
          "File prompts create=true rename=true filter=true folder=true multi_cancel=true",
          "File prompts cancel_draft=true stale_discard=true draft_preserved=true",
          "Tree ZIP menu=true multi=true extracted=true collision=true draft=true",
          "File dialog trash=0 valid=1 first_responder=1","File dialog trash=1 valid=1"],tree=True)
    if args.tree:
        raise SystemExit(0)
if args.strip or args.all:
    check("--edit-check",7,["Project detach rollback=true grouped=true pids=true title=true active=true input=true",
          "Project strip menu_once=true dock_selected=true no_extra_window=true",
          "Shell queries rollback=true peer=true","Shell queries moved=true peer=true",
          "Shell queries parked=true","Shell queries undo=true redo=true focus=true",
          "Project switch icon=true title=true chevron=true",
          "Project menu x=75.00 tab=148.00 menu=148.00",
          "Project arrow tools=true shell=true cancel=true label_selects=true",
          "Project strip compact=true shortcut=true long_title=true controls=true",
          "Project strip resizes=32 active=true font=true restored=true","Project controls red=quit cancel=true siblings=3",
          "Project strip append=true current=true moved=true",
          "Project strip stable_frame=true inserted=true appended=true",
          "Project divider edges=4 click=true threshold=true reset=true adjustable=true"],strip=True)
    if args.strip:
        raise SystemExit(0)
if args.diagnostics or args.all:
    check("--edit-check",2,["Update restart escape=true later=true now=true once=true check_again=true","Pointer control=update-pill ","Pointer control=update-action ","Pointer control=command-item ","Update controls=10 callbacks=true palette_mouse=true escape=true enter=true offline=true","About link_targets docs=true repository=true launched=false","Update channel tip=true retained=true stable=true","Update framework=true offline=true","Updates popup=true retry=true permission=true progress=true cancel=true stale=true approved=true current=true","About icons=9 cycle=true config=true version=true menu=true selectable=6","Diagnostics text=true ignore=true retained=true refreshed=true dismissed=true selectable=true","Syntax contrast=7 diff=2 readable=true","Preview find replay=true backwards=true skipped=true failed=true retried=true closed=true",*[f"Markdown pixels bg={bg} ink={ink} matched=1" for bg,ink in (("f0eadc","193752"),("f0eadc","254023"),("132134","ffffff"),("1e2128","e1e5ef"))],"Theme resolved=true editor=true terminal=true palette=true override=true restored=true night=true invalid_retained=true"],diagnostics=True)
    if args.diagnostics:
        raise SystemExit(0)
if args.services or args.all:
    check("--edit-check",5,["Services window_tab=true dedup=true directory_only=true","Services project_tab=true count=1"],services=True)
    if args.services:
        raise SystemExit(0)
if args.documents or args.all:
    check("--edit-check",3,["Document dismiss=true","Document script=true cwd=true waited=true isolated=true tab=true"],documents=True)
    if args.documents:
        raise SystemExit(0)
if args.dock or args.all:
    check("--edit-check",7,["Dock windowless_menu=true standalone=true","Dock rebuilds=16 stable_actions=true","Dock index=0 enabled=1", "Dock index=1 enabled=1", "Dock inactive_rejected=1 active_matched=1","Dock no_window_binding=true","Dock empty=true restored=true deduplicated=true","Dock menu new_tab=false grouped=true","Dock menu new_tab=true grouped=true","Dock hidden=true retained=true","Dock hidden=false retained=true","Dock image=custom valid=1","Dock image=custom valid=0","Dock image=custom-style valid=0",*[f"Dock image=custom-style valid=1 frame={f} colors=3" for f in ("aluminum","beige","chrome","plastic")]],dock=True)
    if args.dock:
        raise SystemExit(0)
if args.drop or args.all:
    check("--edit-check",4,["Terminal drop external=5","Terminal drop external=7","Terminal drop external=14","Terminal drop external=20",
          "Terminal drop marked=1 cancelled=1 pending=1 resumed=1",
          "Terminal drop files=true text=true guard=true confirm=true first_click=true split=true"],drop=True)
    if args.drop:
        raise SystemExit(0)
if args.readonly or args.all:
    check("--edit-check",2,["Read-only popover=true outside=true escape=true enter=true isolated=true focus=true"],readonly=True)
    if args.readonly:
        raise SystemExit(0)
if args.managed or args.all:
    check("--edit-check",3,["Managed invalid_cwd=true","Managed first=true input=true service_cwd=true codex=true parent_clean=true ordinary=true"],managed=True)
    if args.managed:
        raise SystemExit(0)
if args.window_close or args.all:
    check("--edit-check",5,["Window alerts project=true all=true background=true cancel=true review=true retained=true direct=true",
          *[f"Window sheet clicked kind={kind} index={index}" for kind,index in ((1,0),(1,1),(2,0),(2,1),(2,2),(3,1),(4,0))]],window_close=True)
    if args.window_close:
        raise SystemExit(0)
if args.undo_find or args.all:
    check("--edit-check",6,["Ordinary EOF focus=true query=true","Undo find frame=10 stable=true","Undo find frame=13 stable=true","Undo find phase=10 pids=true active=true hidden=true","Undo find phase=13 pids=true active=true hidden=true",
          "Undo find next=true","Undo find tabs=21 selected=true group=true","Undo find tabs=23 selected=true group=true","Undo find expired=true project=true"],undo="find")
    if args.undo_find:
        raise SystemExit(0)
if args.undo or args.all:
    check("--edit-check",8,["Window undo new=true cancel=true fresh=true tabs=true split=true focus=true group=true right=true others=true expiry=true project=true"],undo=True)
    if args.undo:
        raise SystemExit(0)
if args.quick or args.all:
    check("--edit-check",7,["Quick fullscreen=true normal_size=true","Quick panel=1 normal=1","Quick ordinary_env=true ordinary_input=true","Quick float_disabled=true save_disabled=true size_disabled=true","Quick binding=true local_excluded=true","Updates overlay=true inset=9 clicked=true removed=true","Quick hidden=true restored=true isolated=true closed=true","Quick restored split_focus_zoom=true separate=true cleared=true"],quick=True)
    if args.quick:
        raise SystemExit(0)
if args.style_layout:
    check("--edit-check",9,["Window find shown=true hidden=true menu_updated=true","Window layout position=true font=true native=true transparent=true hidden=true disabled=true tabs=true cleared=true foreground=untested"],style_layout=True)
    raise SystemExit(0)
if args.styles or args.all:
    check("--edit-check",9,["Window find shown=true hidden=true menu_updated=true","Window styles position=true font=true native=true transparent=true hidden=true disabled=true tabs=true cleared=true"],styles=True)
    if args.styles:
        raise SystemExit(0)
if args.fullscreen or args.all:
    check("--edit-check",3,["Fullscreen visible=true padded=true non_native=true native=true restore=true"],fullscreen=True)
    with tempfile.TemporaryDirectory(prefix="全屏恢复 ") as temp:
        for case in ("resume","again"):
            check("--files-check",2,["Terminal restore layout=true"],workspace=Path(temp),request=case,restore_mode="visible-menu")
    if args.fullscreen:
        raise SystemExit(0)
if args.ordinary or args.all:
    check("--edit-check",11,["Standalone reset clicked=true retained_split=true","Zoom button standalone=0 template=1 visible=1 size=20","Zoom button standalone=1 template=1 visible=1 size=20","Default size sheet_closed=true available=true","Script input argument_errors=7","Ordinary close_three=true","Ordinary position=current parent=1 inserted=2 count=3","Ordinary position=end parent=1 inserted=4 count=4","Exit banner=Some(Exit","Geometry active=true","Geometry hidden=true","Decorations restored=true","Decorations new=true","Decorations existing=true","Notice badge_policy=1 checked_surface=1","Notice gate and cleanup=true",*[f"Inline stage={stage} valid=true" for stage in (11,13,15,17,19)],"Tab style routed=true","Tab style isolated=true","Tab reset clicked=true retained_split=true","Palette named_color=true ranked=true","Split wait retained=true","Split wait key_closed=true","VT resize width_changed=1 height_preserved=1 anchor=1","VT resize tabs_blocked=true","Split EOF background=true survivor=true","Split EOF background=false survivor=true","Opacity step=3 opaque=false matched=true toggle=true","Opacity step=5 opaque=true matched=true toggle=true","Opacity step=7 opaque=false matched=true toggle=true","Opacity default_restored=true","Palette tab_roundtrip=true boundary=true","Palette close_others=true cancel=true","Palette native=move_tab:1 dispatched=true","Palette native=move_tab:-1 dispatched=true",*[f"Theme step={i} expected={value} valid=true sent=true" for i,value in enumerate([0,2,3,1,0,2,2],2)],"Window maximize=true reloaded=true unchanged=true","Window size absent=true unchanged=true restored=true","Script input enabled=1 validated=1","Script input enabled=0 validated=1",*[f"Script objects {n} valid=true" for n in (19,38,46,52)],"Updates titlebar=true clicked=true removed=true","Ordinary GPUI keys custom=true valid=true","Ordinary custom tab dispatched=true","Ordinary GPUI keys custom=false valid=true","Ordinary global=true reload=true","Ordinary signal=true","Menu key=y mods=1179648","Menu key=n mods=1048576","Ordinary isolated=true tabs=true switched=true split=true closed=true project=true"],ordinary=True)
    if args.ordinary:
        raise SystemExit(0)
if args.project_exit or args.all:
    check("--files-check",9,["Project EOF document=true released=true","Project directory physical_pwd=true","Pointer control=new-page ","Project retry explicit=true draft=true","Project exit selected_root=true cancelled=true kept=true save=true tools=true","Project exit parked=true visible=true focus=true",
        "Project directory left=true focused=true stored=true",
        "Project exit wait=true switched=true preserved=true",
        "Project exit successor=tools","Project exit pages=true search=true isolated=true",
        "Project exit launcher=true empty=true new=true"],project_exit=True)
    if args.project_exit:
        raise SystemExit(0)
if args.grab_layout:
    check("--edit-check",8,["Split image scaled=1 centered=1 visible=1 passive=1","Split image dismissed=1","Move split pointer=true","Move split cancel=true retained=true","Move split undo=true redo=true"],splits=True)
    raise SystemExit(0)
if args.splits or args.all:
    check("--edit-check",8,["Split after search project=true extra_split=true same_pid=true ready=true left_visible=true",
        "Split modifier zoom=0 counts=2,2,2 valid=1","Split modifier zoom=1 counts=2,0,0 valid=1","Resize positions=7 measured=true never=true","New split undo_redo=true","Close split undo=true","Move split pointer=true","Move split cancel=true retained=true","Move split undo=true redo=true","AX progress=true","AX Chinese selection=1 graphemes=1","Pointer wheel_phases=1 pressure_once=1","Resize overlay=Some(Overlay { position: 6","Links bundle=8 plist=2 confirm=1 invisible=5 alerts=1","Progress isolated=true","Progress error=true","Progress cleared=true","Pointer captured=1","Pointer inverse_run=1","Pointer mapping=1 menu=1 readonly=1","Native tabs right_confirm=true","Project tabs current=true moved=true stale_close_rejected=true","Binding stale_focus=true","Binding close_review=true","Binding new_tab=true goto_tab=true","Shift retained=true workspace=true focused=true","Page scope right=true others=true cancel=true isolated=true reopen=true","Zoom navigation retained=true","Terminal search callback closed=true","Splits nested=true isolated=true navigate=true resize=true equal=true zoom=true cancel=true close=true page=true"],splits=True)
    if args.splits:
        raise SystemExit(0)
launcher_checks=[
    *[f"Pointer control={name} " for name in ("projects","front","resume","idea","generate","config-write","launch")],
    "Titles sheet=true cancel=true reset=true isolated=true terminal=true",
    "Palette named_target=true",
    "Palette configured=true selected=true isolated=true jump=true cancel=true",
    "cursor_restored=true no_match=true",
    "Palette custom_table=true isolated=true original_config_restored=true",
    "Shield shown=1 inactive=1 disabled=1",
    "Shield click=1 explanation=1 dismissed=1",
    "Secure fixture=true scoped=true global=true reset=true",
    "Shortcut fixture=true invalid=true conflict=true cancel=true saved=true reset=true retry=true picker=true",
    "Configuration editor resolved=1 launched=0",
    "Clear sheet escape=1",
    "Clipboard private=true sensitive=true files=true image=true pause=true pin=true copy=true cancel=true clear=true panel=true selectable=true sheet=true",
    "ReadOnly blocked=true unlocked=true isolated=true",
    "Find session_isolated=true",
    "Find native=true counts=true restored=true",
    "Path click=true wide=true quoted=true caret=true",
    "Pages new=true switch=true cancel=true closed=true",
    "Launcher menu_snapshot=true",
    "Launcher IDEA precedence=1 fallback=1 missing_alert=1 background=1 opened=0",
    "Launcher native=true project=true command=true cancel=true",
    "Launcher config_menu=true cleared=true automatic=true sheet=true",
    "Launcher outside=true pair=true cancelled=true",
    "Launcher detected=true review=true cancelled=true preferred=true stale=true reused=true",
    "Launcher invalid_blocked=true rapid_switch=true latest=true"
]
if args.launcher:
    english = str("WB_FIXTURE_ENGLISH" in os.environ).lower()
    ax = [f"Launcher AX step={step} valid=true english={english}" for step in (810,817)] if "WB_AX_CHECK" in os.environ else []
    if ax:
        ax.extend(f"Launcher fields step={step} front=true back=true" for step in (810,817))
    check("--edit-check",3,[*launcher_checks, *ax])
    raise SystemExit(0)
if args.editing or args.all:
    check("--edit-check",8,[*[f"Pointer control={name} " for name in ("show-tasks","services-both","task","run-task","run","task-context","task-draft","stop-task","sidebar-start","restart-service","stop-service","task-reload","config","config-write")],
          "Pointer control=save ","Pointer control=git-pages ", "Pointer control=git-board ", "Pointer control=board-reload ", "Board refresh notice=true filter=true selection=true", "Pointer control=new-branch ", "Pointer control=branch-submit ", "Pointer control=dismiss-branch ", "Pointer control=new-here ", "Pointer control=switch-stash ", "Pointer control=switch ", "Pointer control=return-staged ", "Pointer control=return-all ", "Pointer control=return-apply ", "Pointer control=abort-operation ", "Pointer control=continue-operation ", "Pointer control=manage-remotes ", "Pointer control=git-reload ", "Pointer control=push-review ", "Pointer control=review-push ", "Pointer control=sync-fetch ", "Pointer control=sync-outgoing ", "Pointer control=sync-incoming ", "Pointer control=pull ", "Sync controls fetched=true outgoing=0 incoming=1 matched=true","Pointer control=remove-tag ","Pointer control=revision-apply ","Pointer control=revision-drop ","Git native_diff_escape=true","Git page_popover=true","Git refs_empty=true same_page=true restored=true","Font override=true","Font restored=true","Font reload=true","Review capture diff=true stale_blocked=true",*launcher_checks,"Find local_document=true repeats=true modifier_scope=true","Find terminal_passthrough=true","Menu installed=true zoom=true reset=true terminal_find=true source_find=true project=true","Keys sequence=true table=true isolated=true cleared=true","Config valid=true reload=true rejected=true restored=true","Background preset=true invalid=true cancel=true hex=true persisted=true reset=true","Fonts roles=true persisted=true cancel=true grid=true reset=true","Colors extension=true folder=true persisted=true cancel=true","Round baseline=true changed=true context=true line=true cancel=true end=true","Git quick=true filter=true switch_cancel=true opened=true","Conflict close_reopen=true dividers=true reset=true","Git conflict sides=true","Git nested diff=true","Git styled=true","Git nested=true root=true drafts=true selections=true","Environment duplicate=true missing=true filtered=true selected=true","Project configuration attached=true outside=true reopened=true","Configuration cancel=true merge=true reloaded=true passive=true","Services isolated=true restart=true search=true stop=true","Artifact copied=true stale_refused=true","Sidebar tasks=true services=true","Tools passive=true artifacts=true exit=true log=true archive=true draft=true location=true stop=true","Tasks stale_archive=true retained=true dates=true","Tasks reloaded=true services_preserved=true","Git file_history=true blame=true focused=true filtered=true draft_uncommitted=true","Remote drafts=true reset=true","Remote keyboard=true","Git remote_add=true publish_cancel=true published=true upstream=true pull=true remove=true","Git worktree=true detached=true status=true opened=true closed=true","Git abort_cancel=true conflict_both=true draft_kept=true staged=true continued=true","Git compact=true back=true resized=true","Git annotated=true tag_filter=true delete_cancel=true branch_rename=true delete=true","Git returning=true staged_preview=true apply_index=true","Git board=true switch_cancel=true saved=true created=true filtered=true switched=true stash_retained=true","History more=true","History clear=true","History end=true focus=true","Git ref_keys=true","Git ref_repeat=true previous_cancelled=2 current_live=true","Git change_repeat=true previous_cancelled=2 current_live=true","Git preview_toggle=true held_ignored=true cleared=true read_live=true","Git stash_keys=true","Git worktree_keys=true","Git review_keys=true","Git file_keys=true","Git change_keys=true toggled=true opened=true","Git same_status=true refreshed=true once=true","Git history=true search=true paths=true stash=true apply=true drop_cancel=true drop=true","Git amend_cancel=true message_only=true readback=true","Git restore_cancel=true restore_hunk=true batch=true ignore=true","Git commit=true hunk=true reversed=true disk_preserved=true","Git diff=true context=true staged=true unstaged=true","Edit cancellation=true saved=true conflict=true draft=true","Edit clean_reload=true dirty_kept=true review=true","Edit create=true directory=true duplicate=true rename_rebased=true trash_cancel=true","Edit filter=true batch_move=true batch_copy=true private_board=true","Edit drop_cancel=true drop_move=true links=true"],editing=True)
    if args.editing:
        raise SystemExit(0)
if args.position or args.all:
    with tempfile.TemporaryDirectory(prefix="Workbench position ") as directory:
        base=Path(directory)
        project=base/"项目 01"
        project.mkdir()
        state=base/"state"
        state.mkdir()
        doc=project/"滚动.md"
        original=("# 中😀e\u0301文\n"+"\n正文 123\n"*170).encode()
        doc.write_bytes(original)
        primary=str(project.resolve())
        index=state/"workspaces.json"
        def init_position(start, end, scroll):
            entry=dict(opened=doc.name, start=start, end=end, scroll_y=scroll,
                       terminals=[dict(id=0,directory=primary,codex=False)])
            index.write_text(json.dumps(dict(version=1,layouts={},recent=[primary],browsers={primary:entry})))
        init_position(4,6,880)
        for case,marker in [
            ("legacy","legacy source=true unicode=true"),
            ("zero","zero source=true start=true"),
            ("preview","preview rendered=true"),
            ("interrupt","interrupt ready"),
            ("reopen","reopen source=true unicode=true"),
            ("legacy-zero","legacy-zero rendered=true"),
        ]:
            if case=="legacy-zero":
                init_position(0,0,0)
            if not check("--restore-files",1,["Position "+marker],base,resume=True,position=case):
                break
            saved=json.loads(index.read_text())["browsers"][primary]
            assert saved["opened"]==doc.name and doc.read_bytes()==original
            if case in ("legacy","reopen"):
                assert (saved.get("start"),saved.get("end"),saved.get("scroll_y"))==(0,0,None)
            elif case!="interrupt":
                assert not {"start","end","scroll_y"}.intersection(saved)
            assert not list(state.glob("recovery-*"))
            print(f"Position disk={case} original=true recovery=false",flush=True)
    if args.position:
        raise SystemExit(0)
if args.files or args.files_routing or args.all:
    find_marker = "Find routed_preview=true monitor=untested" if args.files_routing else "Find local_preview=true"
    with tempfile.TemporaryDirectory(prefix="Workbench files ") as directory:
        prepared = check("--files-check",3,["Pointer control=select-context ","Pointer control=remove-context ","Pointer control=清空篮子 ","Pointer control=关闭 ","Pointer control=填入草稿 ","Pointer control=dismiss-open-failure ","Files failure manual=true draft=true","Basket file=true selected=true remove=true fallback=true multiline=true","Search menu_preserved=true hit_switched=true","Trash stale=true original=true replacement=true","Preview query restored=true","Preview asset text/css bytes=131072 main=1","Document copy=true focused=true empty=false shifted=false","Source comment single=true multiple=true undo=true redo=true readonly=true crlf=true","Terminal drag=true active=true","Terminal controls add=true cancel=true confirm=true native=true","Files pane_reopened=true repeated=true layout=true","Files draft_kept=true reselect=true same_file_history=true","Files independent_scroll=true stale=true emoji_boundary=true","Context root=true pin=true submenu=true tabs=true","Files recursive=true ancestor=true","Files deferred=true resumed=true","Files empty_service_return=true shortcut_roundtrip=true","Basket selection=true unique=true refused=true preserved=true cleared=true attached=true outside=true","Tabs isolated=true reordered=true protected=true cancel=true closed=true","Files failure dismissed=true","Files real=true focus=true selection=true binary_rejected=true","Files tabs=true history=true selection_restored=true",find_marker,"Files markdown=true html=true web_find=true","Files viewport=true clipped=true","Files color=true symbol=true unchanged=true","Search pointer=1 multiline=1 command_copy=1 highlight=1","Search preview=true selected=true private_copy=true readonly=true","Search modes=true folder_sheet=true cancel=true retained=true","Search attached=true focused=true paste=true private=true emoji=true modifiers=true","Files project_search=true regex=true context=true reveal=true"], Path(directory))
        if prepared:
            check("--restore-files",2,["Tools restored=true task=true passive=true","Tabs restored=true active=true","Files restarted=true expanded=true selection=true"], Path(directory), resume=True)
        else:
            print("BLOCKED --restore-files, initial file fixture did not complete",flush=True)
    if args.files or args.files_routing:
        raise SystemExit(0)
if args.checkpoint or args.all:
    with tempfile.TemporaryDirectory(prefix="Workbench three layouts ") as directory:
        base=Path(directory)
        if check("--windows-check",6,[],base,catalog="checkpoint"):
            check("--restore-windows",6,["Catalog checkpoint recovered windows=3 layouts=true ordered=true passive=true"],
                  base,resume=True,catalog="read-checkpoint")
    if args.checkpoint:
        raise SystemExit(0)
if args.crash or args.all:
    with tempfile.TemporaryDirectory(prefix="Workbench crash ") as directory:
        check("--files-check",3,["Files deferred=true resumed=true",
              "Find routed_preview=true monitor=untested"],Path(directory),crash=True)
        base = Path(directory)
        draft, = (base / "state/editor-recovery").glob("*.draft")
        record = draft.read_bytes()
        source = base / "项目 01/源代码/例子.txt"
        original = source.read_bytes()
        if (draft.stat().st_mode & 0o777) != 0o600 or (draft.parent.stat().st_mode & 0o777) != 0o700:
            raise SystemExit("Editor checkpoint permissions")
        layout = {}
        for name in ("workspaces.json", "workspaces.last-good.json"):
            path = base / "state" / name
            layout[path] = path.read_bytes()
            if "崩溃前".encode() in layout[path]:
                raise SystemExit("Editor text leaked into layout data")
        restored = ["Tools restored=true task=true passive=true","Tabs restored=true active=true",
                    "Files restarted=true expanded=true selection=true"]
        source.write_text("外部修改")
        check("--restore-files",2,restored+["Draft recovered=true external=true refused=true discarded=true"],
              base,resume=True,draft_restore="conflict")
        if source.read_text()!="外部修改" or draft.exists():
            raise SystemExit("Conflict or discarded checkpoint survived incorrectly")
        # An edit followed immediately by Cmd-S can be observed for the first
        # time while saving. A conflicting disk edit must leave a fresh draft.
        for path, content in layout.items():
            path.write_bytes(content)
        source.write_bytes(original)
        check("--restore-files",2,restored+["Draft fast_save=true conflict=true dirty=true"],
              base,resume=True,draft_restore="fast-save")
        if source.read_text()!="外部修改" or not draft.is_file() or draft.read_bytes()!=record:
            raise SystemExit("A failed immediate save lost the pending draft")
        draft.unlink()
        # Replay the exact crash snapshot. Discard + Reload in the first run
        # can legitimately move the cursor and persist another layout.
        for path, content in layout.items():
            path.write_bytes(content)
        source.write_bytes(original)
        with draft.open("xb") as f:
            draft.chmod(0o600)
            f.write(record)
        check("--restore-files",2,restored+["Draft moved=true marked_cancelled=true dirty=true"],
              base,resume=True,draft_restore="move-marked")
        moved = source.with_name("改名后.txt")
        migrated = list(draft.parent.glob("*.draft"))
        # Only the final path-bound SHA-256 checksum should change.
        if (source.exists() or moved.read_bytes()!=original or draft.exists() or len(migrated)!=1
                or migrated[0].read_bytes()[:-32]!=record[:-32]):
            raise SystemExit("A rename during composition lost the draft or kept marked text")
        check("--restore-files",2,restored+["Draft recovered=true external=false saved=true"],
              base,resume=True,draft_restore="save-moved")
        if any(draft.parent.glob("*.draft")) or moved.read_bytes()!="崩溃前未保存的变更😀\r\ne\u0301\r\n".encode("utf-8-sig"):
            raise SystemExit("Draft cleanup, BOM or line endings")
        print("Crash draft confirmed private=true conflict=true discard=true moved=true saved=true cleaned=true",flush=True)
    with tempfile.TemporaryDirectory(prefix="Workbench interrupted windows ") as directory:
        base=Path(directory)
        if check("--windows-check",8,["Catalog minimized=true selected=true reused=true parked_forgotten=true",
                "Catalog ordinary_close=true reopened=true activation=true count=3"],base,catalog="interrupt"):
            if check("--restore-windows",6,["Catalog recovered=true key=true responder=true order=true",
                    "Catalog remaining=true close_last=true"],base,resume=True,catalog="recover"):
                check("--restore-windows",2,["Catalog last_closed=true active=true"],base,resume=True,catalog="last")
    if args.crash:
        raise SystemExit(0)
if args.source_pinyin:
    with tempfile.TemporaryDirectory(prefix="Workbench source pinyin ") as directory:
        # Allow one frame after marking text for the GPUI menu to update.
        guarded=[f"Source IME step={step} marked=true save=false disk_unchanged=true result=0"
                 for step in (6,7,8,*range(11,18))]
        check("--windows-check",2,[*guarded,"Source IME cancel_exact=true","Source IME restored=1",
              "Source IME find step=7 routed=true intact=true focused=true hidden=true",
              "Source IME find step=13 routed=true intact=true focused=true hidden=true",
              "Source IME find after_cancel=true focused=true",
              "Source IME caret=1 selection=1 eof=1 scroll=1",
              "Source IME history=0",
              "Project actions marked files=false git=false search=false",
              "Project actions cancelled files=true git=true search=true",
              "Source IME step=9 marked=false save=true disk_unchanged=true result=0",
              "Source IME saved=true exact=true"], Path(directory),catalog="source-pinyin")
    raise SystemExit(0)
if args.window_find or args.all:
    with tempfile.TemporaryDirectory(prefix="Workbench window find ") as directory:
        check("--windows-check",4,["Window find source=true isolated=true terminal=true returned=true",
              "Window find concurrent=true terminal_hits=2","Window find native_next=true",
              "Window find composition=true visible=true focus=true","Window find source_next=true terminal_unchanged=true",
              "Window find terminal_previous=true close_independent=true",
              "Window find preview_previous=true preview_done=true source_toggle=true file_change=true peer_unchanged=true",
              "Window find tab_parked=true no_implicit_search=true restored=true closed_other=true",
              "Window save clean=false dirty=true shell=false saved=true peer_unchanged=true",
              "Window save immediate=true clean_after=true",
              "Project actions ready files=true git=true search=true",
              "Project actions finder files=false git=false search=false",
              "Project actions restored files=true git=true search=true",
              "Source history clean=0", "Source history edited=1",
              "Source history undone=3", "Source history redone=1",
              "Source history key_undo=3", "Source history key_redo=1",
              "Source paste target=1", "Window save private_import=true unicode=true untouched_peer=true",
              "Window retained finder=[-1, 2]", "Window retained git=[-1, 2]",
              "Window retained changes=[-1, 2]", "Window retained restored=[-1, 2]",
              "Window retained next=true"],
              Path(directory),catalog="window-find")
    if args.window_find:
        raise SystemExit(0)
if args.monitor or args.all:
    with tempfile.TemporaryDirectory(prefix="Workbench monitor ") as directory:
        check("--windows-check",4,["Monitor sheet_live=true draft=true",
              "Monitor old_filename_index_released=true","Monitor switched=true old_released=true returned=true",
              "Monitor tools_pause=true released_after_five=true resumed=true",
              "Monitor hidden=true restored=true minimized_unchanged=true"],
              Path(directory),catalog="monitor")
    if args.monitor:
        raise SystemExit(0)
if args.quit or args.all:
    with tempfile.TemporaryDirectory(prefix="Workbench reviewed quit ") as directory:
        base=Path(directory)
        if check("--windows-check",6,["Quit system=true single=true cancelled=true focus=true",
                "Quit red=true peer=true cancel_preserved=true save_resumed=true disk=true",
                "Quit review_cancelled=true closed_one=true remaining=true",
                "Quit accepted=true reviewed=2"],base,catalog="quit-review"):
            check("--restore-windows",4,["Quit reopened=true active=true draft=true order=true"],
                  base,resume=True,catalog="quit-reopen")
    with tempfile.TemporaryDirectory(prefix="Workbench direct quit ") as directory:
        check("--windows-check",6,["Quit changed_window_set=true stale_rejected=true live=3",
              "Quit direct=true processes=true"],Path(directory),catalog="quit-direct")
if args.quit or args.quit_sheet or args.quit_background or args.all:
    with tempfile.TemporaryDirectory(prefix="Workbench sheet quit ") as directory:
        focus = "false" if args.quit_background else "true"
        check("--windows-check",2,[f"Quit sheet=true duplicate_ignored=true cancel_intact=true discard_preserved_disk=true focus_checked={focus}"],
              Path(directory),catalog="quit-background" if args.quit_background else "quit-dialog")
    if args.quit or args.quit_sheet or args.quit_background:
        raise SystemExit(0)
if args.catalog or args.all:
    with tempfile.TemporaryDirectory(prefix="Workbench catalog ") as directory:
        base=Path(directory)
        if check("--windows-check",8,[
                "Catalog minimized=true selected=true reused=true parked_forgotten=true",
                "Catalog ordinary_close=true reopened=true activation=true count=3"],base,catalog="order"):
            if check("--restore-windows",6,["Catalog recovered=true key=true responder=true order=true",
                    "Catalog remaining=true close_last=true"],base,resume=True,catalog="recover"):
                check("--restore-windows",2,["Catalog last_closed=true active=true"],base,resume=True,catalog="last")
    if args.catalog:
        raise SystemExit(0)
if args.windows or args.all:
    with tempfile.TemporaryDirectory(prefix="Workbench windows ") as directory:
        check("--windows-check", 6, ["Projects native=true checked=true parked_only=true cancel=true","Projects selected=true reused=true duplicate_paths=true",
              "Projects roundtrip=true tools_preserved=true tabs_preserved=true",
              "Projects hold_close=true no_confirmation=true close_peer=true current_cancelled=true draft_preserved=true survivor=true",
              "Cut reopened=true cancel=true saved=true discarded=true replaced=true","Windows cut=true partial=true retry=true clipboard=true","Windows isolated=true duplicate_reused=true survivor=true"], Path(directory))
        check("--restore-windows", 4, ["Windows restored=2 ordered=true responder=true","Windows macOS active=true"], Path(directory), resume=True)
    if args.windows:
        raise SystemExit(0)
if args.recovery or args.all:
    with tempfile.TemporaryDirectory(prefix="Workbench recovery ") as directory:
        state = Path(directory) / "state"
        state.mkdir()
        metadata = state / "workspaces.json"
        corrupt = b'{"version":1,"recent":['
        metadata.write_bytes(corrupt)
        check("--smoke",2,["Workspace notice 工作区记录损坏", "M0 resize=true"],Path(directory))
        copies = list(state.glob("recovery-*/workspaces.json"))
        if len(copies)!=1 or copies[0].read_bytes()!=corrupt or json.loads(metadata.read_bytes())["version"]!=1:
            raise SystemExit("Invalid workspace quarantine")
        checkpoint = state / "workspaces.last-good.json"
        if checkpoint.read_bytes() != metadata.read_bytes() or checkpoint.samefile(metadata):
            raise SystemExit("Missing independent workspace checkpoint")
        metadata.write_bytes(b"damaged again")
        check("--smoke",2,["Workspace notice 工作区记录损坏，已恢复最近一次有效记录", "M0 resize=true"],Path(directory))
        copies = sorted(state.glob("recovery-*/workspaces.json"))
        if sorted(p.read_bytes() for p in copies) != sorted([corrupt, b"damaged again"]):
            raise SystemExit("Damaged workspace evidence was lost")
        future = b'{"version":42,"other":true}'
        metadata.write_bytes(future)
        check("--smoke",2,["Workspace notice 当前版本无法读取", "M0 resize=true"],Path(directory))
        if metadata.read_bytes()!=future or copies!=sorted(state.glob("recovery-*/workspaces.json")):
            raise SystemExit("Future workspace state was modified")
        print("Workspace quarantine=true defaults=true restored=true future_unchanged=true")
    if args.recovery:
        raise SystemExit(0)
if args.restore or args.all:
    with tempfile.TemporaryDirectory(prefix="Workbench restore ") as directory:
        check("--smoke", 2, ["Workspace start sidebar=0.27 top=0.6 collapsed=false", "M0 resize=true"], Path(directory))
        check("--smoke", 2, ["Workspace start sidebar=0.35 top=0.55 collapsed=false", "M0 resize=true"], Path(directory), resume=True)
    if args.restore:
        raise SystemExit(0)
if args.pinyin_navigation:
    check("--ime-keys",2,["IME arrows distance=12 moved=1 back=1 commits=3 rects=", " invalid=0", "IME restored=1"])
elif args.ime or args.pinyin_keys or args.pinyin_pages:
    if args.ime:
        print("在专用窗口键入 ni、=、-、Esc、abc、回车，随后重复 50 次 zhongwen 和空格。",flush=True)
    pages = ["IME candidate expanded=1 next=1 back=1 commits=55 han=1", " invalid=0", "result=1"] if args.pinyin_pages else []
    check("--ime-keys",2,[*pages,"IME groups=50 exact=true","IME restored=1",
          "control=24 before=1 after=1 commits=0","control=27 before=1 after=1 commits=0",
          "control=53 before=1 after=0 commits=0","control=36 before=1 after=0 commits=1"])
elif args.scroll_layout:
    check("--bulk-check",2,["Scroll layout offscreen=1 foreground_test=0",
          "Scrollbar overlay=true knob=true row=true drag=true style=true",
          "Scroll layout lines=100000 drag_top=true returned_tail=true"])
    raise SystemExit(0)
elif not (args.bulk or args.codex or args.nodechild or args.cli_recovery or args.manual_cli or args.cli_history):
    stress=args.stress or args.all
    markers=["M0 source+web=true","M0 isolation=true","M0 resize=true","M0 hide_restore=true drag_cancelled=true"]
    if stress:
        markers.append("M0 switches=100 buffers=true")
    check("--stress" if stress else "--smoke",102 if stress else 2,markers)
if args.all or args.bulk:
    check("--bulk-check",4,["Composition target step=11 gpui=true responder=true key=true","Composition target step=20 gpui=true responder=true key=true","Composition local_replay=true groups=50 controls=true pty=true","Keys sided=1 translation=1 replay=1 suppress=1","Scrollbar overlay=true knob=true row=true drag=true style=true","Composition rect=true cancelled=true","Composition committed=true split_emoji=true combining=true","M0 repeats=8","M0 background=100000 scroll=true tail=true","M0 cancelled_quit=true",
                            "M0 abnormal_exit=true restarted=true"])
if args.all or args.codex:
    check("--codex-check",3,["CLI target=true tui=true guarded=true","CLI cancel=true private_copy=true",
          "CLI checkpoint=true observed=true shell=true","CLI exited=true shell_return=true stale_refused=true","CLI switched=true closed=true shell_clean=true"])


if args.all or args.codex or args.nodechild or args.cli_recovery or args.manual_cli or args.cli_history:
    # The real CLI renders the composer against a local, non-generating
    # endpoint. No user credentials, command submission or external model.
    submissions = []
    class Observer(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass
        def do_POST(self):
            submissions.append(True)
            self.send_error(403)
    with HTTPServer(("127.0.0.1",0), Observer) as server:
        worker = threading.Thread(target=server.serve_forever,daemon=True)
        worker.start()
        try:
            if args.all or args.cli_history:
                with tempfile.TemporaryDirectory(prefix="BASIC-R 本地历史 ") as temp:
                    baseline = len(failures)
                    for phase in ("initial", "early", "reopen"):
                        if phase == "early":
                            check("--files-check", 2, ["CLI history preturn=true pinned=true fallback=true"],
                                  workspace=Path(temp), cli_history=phase,
                                  endpoint=f"http://127.0.0.1:{server.server_port}")
                            if len(failures) != baseline:
                                break
                            continue
                        check("--files-check", 2, ["CLI history matching=true titles=true isolated=true",
                             "CLI history live=true reordered=true released=true" if phase == "initial" else
                             "CLI history restored=true active=true order=true"],
                             workspace=Path(temp), cli_history=phase,
                             endpoint=f"http://127.0.0.1:{server.server_port}")
                        if len(failures) != baseline:
                            break
            if args.all or args.manual_cli:
                check("--files-check",2,["Manual CLI pipeline_rejected=true","Manual CLI checkpoint_on_switch=true isolated=true","Manual CLI foreground=true before_checkpoint=true cancelled=true inserted=true",
                      "Manual CLI returned=true stale_refused=true shell_clean=true"],
                      endpoint=f"http://127.0.0.1:{server.server_port}", manual_cli=True)
            if args.all or args.cli_recovery or args.codex:
                check("--files-check",2,["Codex note inactive=true add=true cancel=true edit=true clear=true","Pointer control=恢复项目 Codex 会话 ","Pointer control=新建 Codex 会话 ","CLI launch error_in_detail=true cleared=true","CLI launch missing=true no_shell=true preserved=true",
                      "CLI launch reordered=true stale_refused=true new=true focused=true"],
                      endpoint=f"http://127.0.0.1:{server.server_port}",cli_recovery=True)
            if not (args.nodechild or args.cli_recovery or args.manual_cli or args.cli_history):
                check("--codex-check",4,["Pointer control=填入草稿 ","CLI basket=true request_reset=true retained=true focus=true","CLI two_sessions=true stale_refused=true isolated=true","CLI task_primary=true returned=true","CLI shell_primary=true cancel_preserved=true isolated=true","CLI composer=true inserted=true preserved=true","CLI checkpoint=true observed=true shell=true","CLI exited=true shell_return=true stale_refused=true","CLI switched=true closed=true shell_clean=true"],endpoint=f"http://127.0.0.1:{server.server_port}")
            for prefix in (() if args.cli_recovery or args.manual_cli or args.cli_history else ("/opt/homebrew/bin", "/usr/local/bin")):
                npm=Path(prefix)/"codex"
                if npm.is_file() and npm.resolve().name=="codex.js":
                    for child_launcher in ((True,) if args.nodechild else (False,True)):
                        print("CLI launch", "Node child" if child_launcher else "installed npm",flush=True)
                        check("--codex-check",4,["CLI checkpoint=true observed=true shell=true","CLI task_primary=true returned=true","CLI shell_primary=true cancel_preserved=true isolated=true","CLI composer=true inserted=true preserved=true","CLI two_sessions=true stale_refused=true isolated=true","CLI exited=true shell_return=true stale_refused=true","CLI switched=true closed=true shell_clean=true"],endpoint=f"http://127.0.0.1:{server.server_port}",npm=npm,child_launcher=child_launcher)
                    break
            else:
                if args.nodechild:
                    raise SystemExit("CLI npm launcher unavailable")
                if not (args.cli_recovery or args.manual_cli or args.cli_history):
                    print("CLI npm launcher unavailable, wrapper test skipped",flush=True)
        finally:
            server.shutdown()
            worker.join()
    if submissions:
        raise SystemExit("Unexpected model endpoint POST")
    print("CLI local no submission=true",flush=True)

if args.all:
    if failures:
        raise SystemExit(f"{len(failures)} isolated window checks failed\n"+"\n".join(failures))
    print("All isolated window checks passed", flush=True)
