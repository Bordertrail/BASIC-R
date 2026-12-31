#!/bin/bash
# Build in a fresh staging directory. Never run Installer or write into /Applications.
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1
cd "$(dirname "$0")/.."
mkdir -p target
stage=$(mktemp -d "$PWD/target/installer.XXXXXX")
trap 'rm -rf -- "$stage"' EXIT
exec 8>"$stage/.basic-r-work"
python3 -B scripts/scratch.py "$stage" 8
root="$stage/root"
app="$root/BASIC-R.app"
pkg="$stage/BASIC-R.pkg"
mkdir -p "$root"
WB_BUNDLE="$app" scripts/package.sh --release
info="$app/Contents/Info.plist"
bin="$app/Contents/MacOS/BASIC-R"
id=$(plutil -extract CFBundleIdentifier raw -o - "$info")
version=$(plutil -extract CFBundleShortVersionString raw -o - "$info")
[[ "$id" == dev.rustworkbench.app ]]
[[ "$(plutil -extract NSDockTilePlugIn raw -o - "$info")" == BASICRDockTile.plugin ]]
plugin="$app/Contents/PlugIns/BASICRDockTile.plugin"
codesign --verify --strict "$plugin"
[[ "$(plutil -extract CFBundleIdentifier raw -o - "$plugin/Contents/Info.plist")" == "$id.dock-tile" ]]
otool -L "$plugin/Contents/MacOS/BASICRDockTile" | awk 'NR>1 && $1 !~ /^\/(System\/Library|usr\/lib)\// { print "Unexpected Dock dependency:", $1; exit 1 }'
codesign --verify --deep --strict "$app"
[[ -s "$app/Contents/Resources/Sparkle-LICENSE" ]]
codesign --verify --deep --strict "$app/Contents/Frameworks/Sparkle.framework"
[[ "$(plutil -extract SUEnableAutomaticChecks raw -o - "$info")" == false ]]
[[ -f "$app/Contents/Resources/Ghostty-LICENSE" ]]
for variant in base beige chrome plastic crt-effect ghosty gloss screen-mask screen-dark official blueprint chalkboard microchip glass holographic paper retro xray; do
    [[ -s "$app/Contents/Resources/icons/$variant.png" ]]
done
cmp resources/zh-Hans.lproj/Localizable.strings "$app/Contents/Resources/zh-Hans.lproj/Localizable.strings"
cmp vendor/jetbrains-mono/OFL.txt "$app/Contents/Resources/JetBrainsMono-OFL.txt"
cmp vendor/jetbrains-mono/AUTHORS.txt "$app/Contents/Resources/JetBrainsMono-AUTHORS.txt"
cmp vendor/gpui/LICENSE-APACHE "$app/Contents/Resources/gpui-LICENSE"
cmp vendor/gpui_platform_macos/LICENSE-APACHE "$app/Contents/Resources/gpui_platform_macos-LICENSE"
cmp vendor/gpui_platform_apple/LICENSE-APACHE "$app/Contents/Resources/gpui_platform_apple-LICENSE"
for notice in LICENSE-APACHE LICENSE-MIT LICENSE.chromium; do
    cmp "vendor/accesskit_macos/$notice" "$app/Contents/Resources/accesskit_macos-$notice"
done
cmp vendor/swift-cmark/COPYING "$app/Contents/Resources/swift-cmark-LICENSE"
cmp resources/terminal.conf "$app/Contents/Resources/terminal.conf"
cmp resources/project-shell/.zshenv "$app/Contents/Resources/project-shell/.zshenv"
helper="$app/Contents/MacOS/basic-r-rg"
[[ -x "$helper" && ! -L "$helper" ]]
cmp vendor/ripgrep/LICENSES "$app/Contents/Resources/ProjectSearch-LICENSES.txt"
codesign --verify --strict "$helper"
"$helper" --version | grep -F 'ripgrep 15.2.0 (rev e89fff89ac)'
otool -L "$helper" | awk 'NR>1 && $1 !~ /^\/(System\/Library|usr\/lib)\// { print "Unexpected search dependency:", $1; exit 1 }'
otool -L "$bin" > "$stage/dependencies.txt"
# Swift concurrency uses @rpath even when supplied by macOS. Restrict its
# entire search path to the system Swift runtime, including release builds.
paths=$(otool -l "$bin" | awk '/cmd LC_RPATH/{getline;getline;print $2}')
[[ "$paths" == /usr/lib/swift ]] || { echo "Unexpected runtime paths: $paths" >&2; exit 1; }
awk 'NR>1 && $1 != "@rpath/libswift_Concurrency.dylib" && $1 !~ /^\/(System\/Library|usr\/lib)\// { print "Unexpected dynamic dependency:", $1; exit 1 }' "$stage/dependencies.txt"
python3 -B scripts/test_intents.py "$app"
python3 - "$bin" <<'PY'
from pathlib import Path
import sys
import json
exe = Path(sys.argv[1])
metadata = json.loads((exe.parents[1] / "Resources/Metadata.appintents/extract.actionsdata").read_text())
required = {"NewTerminalIntent","QuickTerminalIntent","FocusTerminalIntent","CloseTerminalIntent",
            "GetTerminalDetailsIntent","KeybindIntent","CommandPaletteIntent","InputTextIntent",
            "KeyEventIntent","MouseButtonIntent","MousePosIntent","MouseScrollIntent"}
if set(metadata["actions"]) != required or set(metadata["entities"]) != {"TerminalEntity","CommandEntity"}:
    raise SystemExit("Incomplete Shortcuts actions or entities")
binary = exe.read_bytes()
if bytes(Path.cwd()) + b"/target/" in binary:
    raise SystemExit("Local build directory embedded in release binary")
for marker in (b"WB_NOTICE_SETTINGS_TEST", b"Notice badge_policy=", b"Intents perform ",
               b"wb_fixture_source_history", b"Source history ", b"Merge find ", b"wb_fixture_source_pinyin", b"Source IME ",
               b"WB_VIEWER_TEST", b"wb_fixture_picture_wheel", b"Picture zoom wide=", b"Viewer CSV source=", b"WB_PATH_TREE_TEST", b"Path tree ", b"WB_FILES_ROUTING", b"Find routed_preview=", b"WB_POSITION_TEST", b"Position interrupt ready", b"Position timeout case=",
               b"WB_PINYIN_TABLE", b"Window find source=", b"Git ref_repeat=", b"Git change_repeat=", b"Git preview_toggle=",
               b"WB_CAPTURE_TERMINAL_FRAMES", b"Terminal background %s valid=",
               b"WB_GPU_METRICS", b"WB_DRAWABLE_LIMIT", b"WB_KEEP_DRAWABLES", b"WB_CONTROL_METRICS",
               b"WB_BENCH_SETTLE", b"workspace-settle ", b"workspace-live ", b"wb_memory_sample", b"Runtime blocked i=", b"Remote pixels ",
               b"wb_fixture_window_occluded", b"Project actions ", b"Source history event boundary",
               b"Git overview focused=", b"History picker all_paths=", b"Diff picker finish page=",
               b"WB_CYCLE_TABS", b"WBFrames n=", b"WBMounted tab=", b"WBStorage hidden=", b"wb_frame_bytes",
               b"IME terminal unavailable", b"IME outside range=", b"IME paging stopped", b"Draft fast_save=",
               b"Draft moved=", b"WB_DRAFT_RESTORE", b"Diff picker key=", b"History reset picker=",
               b"Split before tab same_pid=", b"Split after search project=", b"Split origin viewport=",
               b"IME focus lost step=", b"IME input source changed step=",
               b"Monitor old_filename_index_released=",
               b"WB-PWD-DONE", b"Ordinary waiting for physical pwd",
               b"Window find native_next=", b"wb_fixture_source_mark", b"Window find preview_previous=",
               b"WB_FIXTURE_AX_PATH", b"Task AX english=", b"WB_HISTORY_ARROWS", b"WB_AX_CHECK", b"WB_PINYIN_PERIOD", b"WB_PINYIN_EQUALS",
               b"Intents two_lists=", b"Intents stale_action=", b"../../resources/terminal.conf", b"WB_MENU_AUDIT", b"WB_TEST_STATE", b"WB_FIXTURE_ENGLISH", b"WB_LAUNCH_TEST", b"isolated editor fixture",
               b'{"frontend":"echo existing"}', b"--edit-check", b"--bulk-check",
               b"Theme resolved=", b"wb_fixture_editor_colors", b"wb_fixture_visible_runs", b"wb_fixture_syntax_color", b"Syntax contrast=", b"Markdown pixels bg=", b"wb_fixture_preview_stats", b"Preview find replay=", b"wb_fixture_preview_colors", b"CLI launch error_in_detail=", b"Basket file=true", b"Returning multiple=", b"Remote additional_copy=", b"Git diff_picker history=",b"File history metadata_copy=", b"wb_fixture_file_answer", b"wb_fixture_refresh_window", b"wb_fixture_occluded_capture", b"Background pixels ", b"Appearance foreground step=", b"WB_SEARCH_METRICS", b"WBSearch result=", b"wb_search_time_poll", b"WB_SEARCH_TEST", b"WB_SEARCH_OUTSIDE", b"WB_SEARCH_CONFIRM", b"wb_fixture_folder_target", b"Search pixels ", b"wb_fixture_search_move", b"Search sheet files=", b"Appearance sheet ", b"WB_CATALOG_TEST", b"Monitor sheet_live=", b"wb_fixture_visibility", b"wb_fixture_quit_alert", b"wb_fixture_request_quit", b"Quit probe ", b"Prompt finished discard=", b"Quit repeat alert=", b"Quit dispatched review=", b"Quit sheet=true", b"Catalog crash ready", b"Catalog checkpoint ready", b"wb_fixture_miniaturized", b"Catalog minimized=", b"WB_APPEARANCE_TEST", b"Appearance colors add=", b"Style picker count=", b"WB_SERVICE_SPLITS", b"Review copy cancel=", b"WB_REVIEW_SHOTS", b"Service timeout elapsed_ms=", b"Service find empty=", b"Service history inserted=", b"Service tree first=", b"Service tree extra=", b"WB_LOG_TEST", b"Task pixels ",b"Task live origin=", b"Task archived normalized=", b"Task invalid cleared=", b"wb_fixture_task_log", b"WB_SYNTAX_TEST", b"Syntax verified ", b"wb_fixture_syntax_range", b"WB_OUTLINE_TEST", b"Outline last visible=", b"Outline attached=", b"Environment repeated=", b"WB_TREE_DRAG_TEST", b"Drag tree click=", b"wb_fixture_reference_prompt", b"Reference sheet valid=", b"Tree fill ", b"File dialog trash=", b"File prompts create=", b"WB_TREE_TEST", b"Tree ZIP menu=", b"Tree visible_only=", b"Tree cleared=", b"WB_STRIP_TEST", b"Project strip compact=", b"wb_fixture_project_controls", b"Files failure dismissed=", b"WB_CLI_HISTORY", b"WB_HISTORY_IDS", b"CLI history matching=", b"WB_MANUAL_CLI", b"Manual CLI", b"WB-SHELL-READY", b"WB_CLI_RECOVERY", b"CLI launch missing=", b"Git error_copy sync=", b"Tag inspector annotation=", b"Service shell_exit=", b"Service background search=", b"Tag sheet attached=", b"WB_GIT_LEAVE", b"Git confirmation destructive=", b"Git leave stash_cancel=", b"Editor face mixed=", b"WB_TYPE_TEST", b"Git native_diff_escape=", b"Font reload=", b"Git page_popover=", b"Keys target step=", b"Keys contextual_find=", b"Terminal drop files=", b"WB_DROP_TEST", b"Composition target step=", b"Composition local_replay=", b"Git quick_stale=", b"WB_READONLY_TEST", b"Read-only popover=", b"Git quick_popover=", b"WB_WINDOW_UNDO_TEST", b"Undo find ", b"WB_MANAGED_TEST", b"Managed first=", b"Git staged_amend=", b"Terminal command direct=", b"WBIdle ", b"WB_IDLE_SHELLS", b"Restore frame tabs=", b"WB_PROJECT_REQUEST", b"RestoredFileHere", b"WB_NPM_CLI", b"CLI npm group=", b"Terminal restore layout=", b"Ordinary position=", b"wb_fixture_icon_applied", b"Quick fullscreen=", b"wb_fixture_quick_layout", b"Quick panel=",  b"Terminal drop pending step=", b"Dock rebuilds=", b"Dock index=", b"Dock hidden=", b"Dock image=", b"Shield shown=", b"WBScroll ",
               b"Decorations new=", b"Geometry active=", b"Run isolated window regression",
               b"WBEcho event=", b"WBStartup ", b"--measure-startup", b"Pointer control=", b"Clear sheet escape=", b"About link_targets ", b"History controls revert_cancel=", b"Tag controls review=", b"Ref controls unborn_visible=", b"Ref forms empty_blocked=", b"Ref menu current_protected=", b"Palette named_color=", b"Tab reset clicked=", b"Service interrupt readonly=", b"Git abort unresolved_blocked=", b"Board linked=", b"Board switch_empty_blocked=", b"Transfer undo_redo=",b"Transfer stale_rejected=",b"Review edge step=",b"WB_TRANSFER_TEST",b"Transfer detached=",b"WB_REVIEW_SHOTS",b"Move split pointer=",b"New split undo_redo=",b"Notice gate and cleanup=", b"AX Chinese selection=", b"AX progress=",
               b"WB_WINDOW_CLOSE_TEST", b"wb_fixture_window_alert", b"Window alerts step=", b"WB_PROJECT_EXIT", b"WB-EXIT-READY", b"Project exit step=", b"Terminal controls add=", b"wb_fixture_terminal_alert",
               b"Sync controls fetched=", b"Tag partial rejected=", b"Split pixels ready=", b"Service layout local_responder=", b"Push pixels ready=",
               b".reject-destination", b"Page group primary=", b"Page queries ", b"Shell queries ", b"WB_EXPIRY_TEST", b"Expiry retained=", b"WB_GRAB_LAYOUT", b"Split image scaled=", b"Service endpoint cancel=", b"QA page compressed", b"QA display link", b"Intents commands normalized=", b"Script child live=", b"WB_PINYIN_KEYS", b"WB_PARENT_SHEET", b"WB_GIT_FOREGROUND", b"Git reveal ", b"WB_SKIP_DEFAULTS", b"Runtime bell loaded=", b"WB_RUNTIME_TEST", b"Runtime profiles complete", b"WB_PIXEL_TEST", b"Surface pixels output=", b"WB_SURFACE_OPTIONS", b"Surface config scroll=", b"wb_fixture_history_state",
               b"WB_SCHEME_TEST", b"WB_SCHEME_FILE", b"Terminal scheme reports=", b"Terminal scheme single=", b"WB_STYLE_LAYOUT", b"Terminal links osc8=", b"Link settings osc8_only=", b"wb_fixture_hover_link", b"HOVER-LABEL",
               b"WB_KEY_BADGE", b"wb_fixture_fail_next_terminal", b"Terminal attention border=", b"Key indicator help=",
               b"WB_TERM_FIND", b"Menu find ", b"wb_fixture_find_route", b"Split find moved=", b"Press route ", b"Transfer find ", b"wb_fixture_needle", b"Service history search_hidden=", b"Routing finder=", b"Window retained ", b"WB_SCROLL_LAYOUT", b"wb_fixture_unhealthy", b"Project tabs current=",
               b"WB_EXPORT_TEST", b"Export sheet attached=", b"Inspector export=", b"Inspector keys=", b"Exit banner=", b"Resize overlay=", b"Zoom navigation retained=",
               b"Terminal search callback closed=", b"Pointer captured=", b"Inline stage=",
               b"Tasks reloaded=", b"CLI task_primary=", b"Service sheet cancel=", b"Project configuration attached=", b"Launcher invalid_blocked=", b"Tasks stale_archive=", b"WB_STARTUP_CHECK", b"Launcher startup=", b"WB_GIT_DRAFT_TEST", b"Git draft cancel=", b"Git restore full=", b"Merge history route=", b"Conflict result diff3=", b"Conflict file binary=", b"Conflict popover attached=", b"Appearance menu count=" , b"WB_HISTORY_TEST", b"Commits unborn=", b"Board upstream=", b"Worktrees count=15", b"Commits target_tag=", b"wb_fixture_file_rows", b"WB_GIT_LISTS", b"Round nested=", b"Git sync_paged=", b"Git worktree_keys=", b"refs/heads/zz-pagination", b"History more=", b"Git same_status=", b"History end=", b"Trash stale=true", b"Unexpected fixture trash request", b"CLI basket=true", b"CLI checkpoint=true", b"Basket creating parent=", b"Updates overlay=true", b"Basket viewport=", b"Updates popup=true", b"Updates titlebar=true", b"Update bar=%d", b"WB_CRASH_TEST", b"WB_DRAFT_RESTORE", b"wb_fixture_question_key", b"WB_CLI_QUESTION", b"wb-local-question-fixture", b"wb_fixture_editor_draft", b"Draft recovered=true", b"Crash fixture ready", b"WB_WINDOW_FRAME", b"WB_LOCAL_EVENT_TEST", b"--script-sender",
               "运行检查 · M0".encode(), "验证面板".encode(), "验证文件".encode(), b"Preview query restored",
               b"--workspace-benchmark", b"Workspace benchmark complete", b"WBCopyFixture", b"WB_SCREENSHOTS", b"WB_CLIP_TEST", b"WB_KEYS_TEST", b"wb_fixture_key_target_ready", b"WB_INTENTS_TEST", b"Intents thumbnail=true", b"Intents async_refresh=true", b"SHORTCUT-"+"中文".encode(), b"LOCKED-INPUT", b"WB_KITTY_TEST", b"Equivalent first=", b"wb_fixture_equivalent", b"EQUIV-READY", b"--kitty-peer", b"WB_PICKERS_TEST", b"Picker keys=true", b"WB_REVIEWED", b"Keys sequence=true", b"About icons=9", b"--edit-check", b"M0 created=", b"M0 isolation=", b"welcome.html", b"M0-END-100000", b"WB_STYLE_TEST", b"wb_fixture_source_import", b"Source paste target=", b"Window save ", b"Window find shown=", b"Window styles position=", b"WB_FULLSCREEN_TEST", b"Fullscreen expected=", b"WB_ORDINARY_TEST", b"WB_SCRIPT_TEST", b"WBFixtureReply", b"WB_PANEL_TEST", b"Panel owner_removed=", b"Config invalid_copy=", b"Round failures start_copy=", b"WB_FRONT_ALIVE", b"super+c=text:REBOUND", b"Remote drafts=", b"CLI exited=true", b"WB_QUICK_TEST", b"WB_DOCK_TEST", b"WB_DOCUMENT_TEST", b"WB_SERVICE_TEST", b"WB_DIAGNOSTICS_TEST", b"WB_INSPECTOR_TEST", b"WB_LOCAL_COMPOSER", b"Workbench"+"草稿验证42".encode(), b"BASIC.app/Contents", b"Ghostty-x/"):
    if marker in binary:
        raise SystemExit(f"Unexpected release marker {marker!r}")
PY
pkgbuild --analyze --root "$root" "$stage/components.plist"
plutil -replace 0.BundleIsRelocatable -bool NO "$stage/components.plist"
plutil -replace 0.BundleOverwriteAction -string upgrade "$stage/components.plist"
pkgbuild --root "$root" --component-plist "$stage/components.plist" \
    --identifier "$id.installer" --version "$version" \
    --install-location /Applications "$pkg"
pkgutil --expand-full "$pkg" "$stage/expanded"
python3 - "$stage/expanded" "$version" <<'PY'
import sys
from pathlib import Path
from xml.etree import ElementTree
directory = Path(sys.argv[1])
info = ElementTree.parse(directory / "PackageInfo").getroot()
if info.get("version") != sys.argv[2]:
    raise SystemExit("Package and app versions differ")
if info.get("install-location") != "/Applications" or info.get("identifier") != "dev.rustworkbench.app.installer":
    raise SystemExit("Incorrect package destination")
if {p.name for p in (directory / "Payload").iterdir()} != {"BASIC-R.app"}:
    raise SystemExit("Unexpected top-level payload")
if (info.get("relocatable") != "false" or list(info.iterfind("./relocate/*"))
        or [b.get("id") for b in info.iterfind("./upgrade-bundle/bundle")] != ["dev.rustworkbench.app"]
        or any(b.get("path") != "./BASIC-R.app" and not b.get("path", "").startswith("./BASIC-R.app/")
               for b in info.iterfind("./bundle")) or (directory / "Scripts").exists()):
    raise SystemExit("Package must only upgrade BASIC-R in /Applications and run no scripts")
PY
unpacked="$stage/expanded/Payload/BASIC-R.app"
[[ "$(readlink "$unpacked/Contents/MacOS/ghostty")" == BASIC-R ]]
cmp vendor/gpui/LICENSE-APACHE "$unpacked/Contents/Resources/gpui-LICENSE"
cmp vendor/gpui_platform_macos/LICENSE-APACHE "$unpacked/Contents/Resources/gpui_platform_macos-LICENSE"
codesign --verify --deep --strict "$unpacked"
# Search a fresh document using only the helper from the expanded payload.
printf '%s\n' '前😀' 'SearchFixture' >"$stage/fixture.txt"
test "$(env -i "$unpacked/Contents/MacOS/basic-r-rg" --no-config -n '^SearchFixture$' "$stage/fixture.txt")" = '2:SearchFixture'
python3 -B scripts/compare_bundles.py "$app" "$unpacked"
# Execute the actual packaged binary and its shell alias in throwaway homes.
# A signed but unlaunchable build must never displace a working rollback.
WB_BUNDLE="$unpacked" python3 -B scripts/test_cli.py
python3 -B scripts/cleanup.py --publish "$stage"
printf 'Verified local package, ad hoc application signature, no notarization.\n'
