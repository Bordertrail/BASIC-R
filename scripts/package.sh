#!/bin/bash
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1
cd "$(dirname "$0")/.."
if [[ -z "${DEVELOPER_DIR:-}" && -d /Applications/Xcode-16.4.app ]]; then
    export DEVELOPER_DIR=/Applications/Xcode-16.4.app/Contents/Developer
fi
features=()
cargo_build=(cargo build)
case "${1:-}" in
    "") build=dev; output=dist ;;
    --release) build=release; output=dist/release; cargo_build=(python3 -B scripts/bundle.py release-build) ;;
    --metrics) build=release; output=target/metrics; features=(--features startup-metrics) ;;
    *) echo "Usage: $0 [--release|--metrics]" >&2; exit 2 ;;
esac
destination="${WB_BUNDLE:-$output/BASIC-R.app}"
app=$(python3 scripts/bundle.py stage "$destination")
stage=${app%/BASIC-R.app}
[[ "${stage##*/}" == .basic-r-build-?* ]]
trap 'rm -rf -- "$stage"' EXIT
exec 7>"$stage/.basic-r-work"
python3 -B scripts/scratch.py "$stage" 7
# Standalone builds own all intermediates. A caller supplying a shared Cargo
# directory retains control of it (e.g. verify.sh uses a single temporary one).
if [[ -z "${CARGO_TARGET_DIR:-}" ]]; then
    export CARGO_TARGET_DIR="$stage/cargo"
    export CARGO_INCREMENTAL=0
fi
# An explicit engine.sh build is a reusable development dependency. Otherwise
# keep the compiler, Zig sources, native kit and Sparkle inside this stage.
if [[ -z "${BASIC_R_BUILD_ROOT:-}" && ! -d .cache/ghostty ]]; then
    export BASIC_R_BUILD_ROOT="$stage/inputs"
fi
ghostty="${BASIC_R_BUILD_ROOT:-$PWD}/.cache/ghostty"
snapshot="$stage/version.json"
python3 -B scripts/version.py freeze "$snapshot"
scripts/engine.sh
# Stage the executable and metadata from the same Cargo invocation, including
# when a release or a measurement build uses its own CARGO_TARGET_DIR.
artifacts=$("${cargo_build[@]}" --locked -p workbench-app --bin workbench-app --profile "$build" ${features[@]+"${features[@]}"} --message-format=json-render-diagnostics |
    python3 -c 'import sys,json
items=[item for item in map(json.loads,sys.stdin) if "/crates/workbench-app#" in item.get("package_id", "")]
paths=[item["out_dir"] for item in items if item["reason"]=="build-script-executed"]
binaries=[item["executable"] for item in items if item["reason"]=="compiler-artifact" and item.get("executable") and item["target"]["name"]=="workbench-app"]
if len(paths)!=1 or len(binaries)!=1 or any("\n" in s for s in paths+binaries):
    raise SystemExit("Unable to locate matching BASIC-R executable and App Intents metadata")
print(paths[0])
print(binaries[0])')
metadata=${artifacts%$'\n'*}
executable=${artifacts##*$'\n'}
res="$app/Contents/Resources"
mkdir -p "$res" "$app/Contents/MacOS"
# Unmodified upstream release asset, verified before signing our copy.
echo 'a326a1fb48074202e9ad41e4cd1e389eeea372c8c6f7d7e80da81176d5d9430e  vendor/ripgrep/rg' | shasum -a 256 -c -
echo '7c53f797ec935c2bc5d56d7e85acfe86ac3894104e4048155ee54abac2b6549c  vendor/ripgrep/LICENSES' | shasum -a 256 -c -
install -m 755 vendor/ripgrep/rg "$app/Contents/MacOS/basic-r-rg"
cp vendor/ripgrep/LICENSES "$res/ProjectSearch-LICENSES.txt"
codesign --force --sign - "$app/Contents/MacOS/basic-r-rg"
codesign --verify --strict "$app/Contents/MacOS/basic-r-rg"
ditto "$metadata/Metadata.appintents" "$res/Metadata.appintents"
plutil -lint resources/zh-Hans.lproj/Localizable.strings
ditto resources/zh-Hans.lproj "$res/zh-Hans.lproj"
python3 -B scripts/version.py app "$app" "$snapshot"
bash scripts/dock-tile.sh "$app/Contents/PlugIns/BASICRDockTile.plugin" "$snapshot"
bash scripts/sparkle.sh "$app"
xmllint --noout --dtdvalid /System/Library/DTDs/sdef.dtd resources/BASIC-R.sdef
cp resources/BASIC-R.sdef "$res/"
cp resources/terminal.conf "$res/"
mkdir -p "$res/project-shell"
cp resources/project-shell/.zshenv "$res/project-shell/"
# Use the checked-in iconutil output. Verify the artwork as well so a PNG
# change cannot silently ship an outdated icon on a headless builder.
(cd resources && shasum -a 256 -c BASIC-R.iconset.sha256)
cp resources/BASIC-R.icns "$res/BASIC-R.icns"
icon_manifest="$PWD/native/ghostty-icons.sha256"
(cd "$ghostty" && shasum -a 256 -c "$icon_manifest")
mkdir -p "$res/icons"
cp vendor/gpui/LICENSE-APACHE "$res/gpui-LICENSE"
cp vendor/gpui_platform_macos/LICENSE-APACHE "$res/gpui_platform_macos-LICENSE"
cp vendor/gpui_platform_apple/LICENSE-APACHE "$res/gpui_platform_apple-LICENSE"
for notice in LICENSE-APACHE LICENSE-MIT LICENSE.chromium; do
    cp "vendor/accesskit_macos/$notice" "$res/accesskit_macos-$notice"
done
cp vendor/swift-cmark/COPYING "$res/swift-cmark-LICENSE"
cp vendor/jetbrains-mono/OFL.txt "$res/JetBrainsMono-OFL.txt"
cp vendor/jetbrains-mono/AUTHORS.txt "$res/JetBrainsMono-AUTHORS.txt"
cp "$ghostty/LICENSE" "$res/Ghostty-LICENSE"
cp "$ghostty/macos/Assets.xcassets/ResetZoom.imageset/ResetZoom.pdf" "$res/icons/ResetZoom.pdf"
cp resources/BASIC-R.iconset/icon_128x128@2x.png "$res/icons/official.png"
for layer in "$ghostty/macos/Assets.xcassets/Custom Icon/"*.imageset/*.png; do
    cp "$layer" "$res/icons/"
done
for variant in Blueprint Chalkboard Microchip Glass Holographic Paper Retro Xray; do
    name=$(printf '%s' "$variant" | tr '[:upper:]' '[:lower:]')
    cp "$ghostty/macos/Assets.xcassets/Alternate Icons/${variant}Image.imageset/macOS-AppIcon-1024px.png" "$res/icons/$name.png"
done
ditto "$ghostty/zig-out/share/ghostty" "$res/ghostty"
ditto "$ghostty/zig-out/share/terminfo" "$res/terminfo"
ditto "$executable" "$app/Contents/MacOS/BASIC-R"
# The bundled shell integration invokes $GHOSTTY_BIN_DIR/ghostty.
ln -s BASIC-R "$app/Contents/MacOS/ghostty"
# Check the staged bytes, even when a concurrent Cargo build changed the
# unversioned executable between build completion and ditto.
python3 - "$app/Contents/MacOS/BASIC-R" "${1:-}" <<'PYTHON'
import pathlib, sys
data = pathlib.Path(sys.argv[1]).read_bytes()
metrics = sys.argv[2] == "--metrics"
for marker in (b"WBStartup ", b"WBEcho event=", b"WBSearch result="):
    if (marker in data) != metrics:
        raise SystemExit("Wrong startup instrumentation in the staged binary")
if (b"M0 created=" in data) != (sys.argv[2] != "--release"):
    raise SystemExit("Unexpected build profile in the staged binary")
if sys.argv[2] == "--release" and bytes(pathlib.Path.home()) + b"/" in data:
    raise SystemExit("Local home directory embedded in release binary. Check target-specific Rust flags.")
PYTHON
plutil -lint "$app/Contents/Info.plist"
for key in CFBundleName CFBundleDisplayName CFBundleExecutable; do
    [[ "$(plutil -extract "$key" raw -o - "$app/Contents/Info.plist")" == BASIC-R ]]
done
[[ -x "$app/Contents/MacOS/BASIC-R" && -s "$res/BASIC-R.icns" && -s "$res/BASIC-R.sdef" ]]
python3 -B scripts/version.py verify "$app" "$snapshot"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
unlink "$snapshot"
if [[ "$CARGO_TARGET_DIR" == "$stage/cargo" ]]; then
    rm -rf -- "$stage/cargo"
fi
if [[ "${BASIC_R_BUILD_ROOT:-}" == "$stage/inputs" ]]; then
    rm -rf -- "$stage/inputs"
fi
# The stage retains its lease across the swap and is removed by the EXIT
# trap. After a hard stop the next build can reclaim the displaced copy.
python3 scripts/bundle.py publish "$destination" "$app"
