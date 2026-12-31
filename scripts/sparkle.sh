#!/bin/bash
# Match Sparkle's upstream SwiftPM artifact. The cache is optional.
set -euo pipefail
cd "$(dirname "$0")/.."
app=${1:?missing application bundle}
scratch="${BASIC_R_BUILD_ROOT:-$PWD}/.cache"
zip="$scratch/Sparkle-2.9.6.zip"
sum=8d5fb41d960b43f4a68aa14126bf62b098544ec8d191cdcc73eb14e63a8e7606
cache="$HOME/Library/Caches/org.swift.swiftpm/artifacts/https___github_com_sparkle_project_Sparkle_releases_download_2_9_6_Sparkle_for_Swift_Package_Manager_zip"
mkdir -p "$scratch" "$app/Contents/Frameworks"
tmp=""
stage=""
cleanup_unpack() {
    if [[ -n "$tmp" ]]; then rm -f -- "$tmp"; fi
    if [[ -n "$stage" ]]; then rm -rf -- "$stage"; fi
}
trap cleanup_unpack EXIT
if [[ ! -f "$zip" ]]; then
    tmp=$(mktemp "$scratch/sparkle.XXXXXX")
    if [[ -f "$cache" ]]; then
        cp "$cache" "$tmp"
    else
        curl -fL --retry 3 https://github.com/sparkle-project/Sparkle/releases/download/2.9.6/Sparkle-for-Swift-Package-Manager.zip -o "$tmp"
    fi
    echo "$sum  $tmp" | shasum -a 256 -c -
    mv "$tmp" "$zip"
fi
echo "$sum  $zip" | shasum -a 256 -c -
stage=$(mktemp -d "$scratch/unpack.XXXXXX")
unzip -qo "$zip" 'Sparkle.xcframework/macos-arm64_x86_64/Sparkle.framework/*' LICENSE -d "$stage"
framework="$app/Contents/Frameworks/Sparkle.framework"
ditto "$stage/Sparkle.xcframework/macos-arm64_x86_64/Sparkle.framework" "$framework"
codesign --verify --deep --strict "$framework"
cp "$stage/LICENSE" "$app/Contents/Resources/Sparkle-LICENSE"
python3 -B - "$app/Contents/Info.plist" <<'PYTHON'
import os, pathlib, plistlib, sys
from scripts.bundle import update_settings
path = pathlib.Path(sys.argv[1])
info = plistlib.loads(path.read_bytes())
info.update(update_settings(os.environ))
path.write_bytes(plistlib.dumps(info))
PYTHON
