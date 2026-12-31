#!/bin/bash
set -euo pipefail
plugin="${1:?Expected a new Dock tile plug-in path}"
[[ ! -e "$plugin" && ! -L "$plugin" && "${plugin##*/}" == BASICRDockTile.plugin ]]
plutil -lint resources/DockTile-Info.plist
mkdir -p "$plugin/Contents/MacOS" "$plugin/Contents/Resources"
python3 -B scripts/version.py plugin "$plugin" "${2:?Expected a version snapshot}"
cp resources/BASIC-R.iconset/icon_256x256@2x.png "$plugin/Contents/Resources/AppIconImage.png"
xcrun clang -O2 -mmacosx-version-min=13.0 -fobjc-arc -bundle -Wall -Werror \
    -framework AppKit -framework Foundation native/DockTile.m -o "$plugin/Contents/MacOS/BASICRDockTile"
codesign --force --sign - "$plugin"
codesign --verify --strict "$plugin"
