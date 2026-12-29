#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p target
folder=$(mktemp -d "$PWD/target/pasteboard.XXXXXX")
xcrun clang -fobjc-arc -Wall -Werror -framework AppKit -framework UniformTypeIdentifiers scripts/test_pasteboard.m -o "$folder/test"
cd "$folder"
"$folder/test"
