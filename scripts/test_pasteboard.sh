#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p target
folder=$(mktemp -d "$PWD/target/pasteboard.XXXXXX")
trap 'rm -rf -- "$folder"' EXIT
exec 7>"$folder/.basic-r-work"
python3 -B scripts/scratch.py "$folder" 7
xcrun clang -fobjc-arc -Wall -Werror -framework AppKit -framework UniformTypeIdentifiers scripts/test_pasteboard.m -o "$folder/test"
cd "$folder"
"$folder/test"
