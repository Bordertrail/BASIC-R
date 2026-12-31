#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
folder=$(mktemp -d "$PWD/target/tile-host.XXXXXX")
trap 'rm -rf -- "$folder"' EXIT
plugin="${1:-${WB_BUNDLE:-dist/BASIC-R.app}/Contents/PlugIns/BASICRDockTile.plugin}"
codesign --verify --strict "$plugin"
xcrun clang -fobjc-arc -Wall -Werror -framework AppKit -framework Foundation \
    scripts/test_dock.m -o "$folder/host"
"$folder/host" "$plugin"
codesign --verify --strict "$plugin"
