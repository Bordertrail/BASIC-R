#!/bin/bash
# Pinned upstream, never reads a sibling working tree.
set -euo pipefail
cd "$(dirname "$0")/.."
sha=9ad3c422222e45b32c5f9ab9f4cd32e0e3694ef7
header=6540cbd145f3a489b44252d0aefdb612f3a59e45b3978af2488c63ce21cac1f2
zig_sha=75f1bc7a1e9852f17ec9a0c1895f767c4ec56d46bc8a834920eece1d0359dd8d
tool=zig-aarch64-macos-0.17.1
kit=.cache/ghostty/macos/GhosttyKit.xcframework/macos-arm64
[[ "$(uname -sm)" == "Darwin arm64" ]] || { echo "Requires macOS arm64" >&2; exit 1; }
mkdir -p .cache/tools
scratch=$(mktemp -d "$PWD/.cache/engine.XXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
if [[ ! -d .cache/ghostty ]]; then
    git init --bare "$scratch/upstream.git"
    git -C "$scratch/upstream.git" fetch --depth=1 https://github.com/ghostty-org/ghostty.git "$sha"
    src="$scratch/ghostty"
    mkdir "$src"
    git -C "$scratch/upstream.git" archive "$sha" | tar -x -C "$src"
    echo "$sha" >"$src/.pinned-revision"
    mv "$src" .cache/ghostty
fi
if [[ "$(cat .cache/ghostty/.pinned-revision)" != "$sha" ]]; then
    echo "Move the existing .cache/ghostty aside before changing revisions." >&2
    exit 1
fi
manifest="$PWD/native/ghostty-workbench.sha256"
stamp=$(shasum -a 256 "$manifest" | cut -d' ' -f1)
if echo "$header  .cache/ghostty/include/ghostty.h" | shasum -a 256 -c - >/dev/null 2>&1; then
    git apply --check --directory=.cache/ghostty native/ghostty-workbench.patch
    git apply --directory=.cache/ghostty native/ghostty-workbench.patch
fi
if echo "87775c32d08c56e43f9c462e0b65a21561648ba7d9732276451d76fc8544e275  .cache/ghostty/include/ghostty.h" | shasum -a 256 -c - >/dev/null 2>&1; then
    git apply --check --directory=.cache/ghostty native/ghostty-global-shortcuts.patch
    git apply --directory=.cache/ghostty native/ghostty-global-shortcuts.patch
fi
if echo "e6ebfe8246e5e5648f4b40504faa7ba9fb6caec21b838b1b14ce8f98e199be0d  .cache/ghostty/include/ghostty.h" | shasum -a 256 -c - >/dev/null 2>&1; then
    git apply --check --directory=.cache/ghostty native/ghostty-action-keys.patch
    git apply --directory=.cache/ghostty native/ghostty-action-keys.patch
fi
if echo "6d0fe8984336435de6bb0e110cdceb512d975aedb0c4f4847ef39d2cd311e421  .cache/ghostty/include/ghostty.h" | shasum -a 256 -c - >/dev/null 2>&1; then
    git apply --check --directory=.cache/ghostty native/ghostty-cwd.patch
    git apply --directory=.cache/ghostty native/ghostty-cwd.patch
fi
if echo "f73be93eeb5b1f1a41b0fcd3cc340b7d1b9c72219d9ccbbc1c79c1512ae6c121  .cache/ghostty/src/os/macos.zig" | shasum -a 256 -c - >/dev/null 2>&1; then
    git apply --check --directory=.cache/ghostty native/ghostty-data-directories.patch
    git apply --directory=.cache/ghostty native/ghostty-data-directories.patch
fi
if echo "8b23c24e20de07176e783d6f07cea7ab562ceebf0552ffac5fb3f754771783b9  .cache/ghostty/src/apprt/embedded.zig" | shasum -a 256 -c - >/dev/null 2>&1; then
    git apply --check --directory=.cache/ghostty native/ghostty-surface-env.patch
    git apply --directory=.cache/ghostty native/ghostty-surface-env.patch
fi
if echo "838dfda6527b889ab4810a6b3b81132baa2611f08083365417f55ddd7d69820b  .cache/ghostty/src/apprt/embedded.zig" | shasum -a 256 -c - >/dev/null 2>&1; then
    git apply --check --directory=.cache/ghostty native/ghostty-managed-command.patch
    git apply --directory=.cache/ghostty native/ghostty-managed-command.patch
fi
if echo "bafa1966efad917c848784607d1c17e4da40c4291b985d2b61081f2e79a6ddc5  .cache/ghostty/src/cli/args.zig" | shasum -a 256 -c - >/dev/null 2>&1; then
    git apply --check --directory=.cache/ghostty native/ghostty-cli-args.patch
    git apply --directory=.cache/ghostty native/ghostty-cli-args.patch
fi
if echo "3dcd30d3088091b40cc24f22caef29ae40333b6bf43e6c6901eda1f031f1fcdb  .cache/ghostty/src/renderer/metal/IOSurfaceLayer.zig" | shasum -a 256 -c - >/dev/null 2>&1; then
    git apply --check --directory=.cache/ghostty native/ghostty-presentation.patch
    git apply --directory=.cache/ghostty native/ghostty-presentation.patch
fi
if echo "ca27522ef4121bf7339eff72efe93455732d53f063255751be612e1b216fc1a6  .cache/ghostty/include/ghostty.h" | shasum -a 256 -c - >/dev/null 2>&1; then
    git apply --check --directory=.cache/ghostty native/ghostty-scheme.patch
    git apply --directory=.cache/ghostty native/ghostty-scheme.patch
fi
if echo "878d71bd483b9cf9d413628c21ae6fe814e716124cc764747176120c1e013642  .cache/ghostty/include/ghostty.h" | shasum -a 256 -c - >/dev/null 2>&1; then
    git apply --check --directory=.cache/ghostty native/ghostty-inverse-run.patch
    git apply --directory=.cache/ghostty native/ghostty-inverse-run.patch
fi
(cd .cache/ghostty && shasum -a 256 -c "$manifest")
if [[ "$(cat .cache/ghostty/.workbench-built 2>/dev/null || true)" == "$stamp" && -f "$kit/libghostty-internal.a" && -f .cache/ghostty/zig-out/share/terminfo/78/xterm-ghostty && "$#" -eq 0 ]]; then
    cmp .cache/ghostty/include/ghostty.h "$kit/Headers/ghostty.h"
    exit 0
fi
if [[ ! -x ".cache/tools/$tool/zig" ]]; then
    curl -fL --retry 3 "https://ziglang.org/download/0.17.1/$tool.tar.xz" -o "$scratch/$tool.tar.xz"
    echo "$zig_sha  $scratch/$tool.tar.xz" | shasum -a 256 -c -
    tar -xJf "$scratch/$tool.tar.xz" -C "$scratch"
    mv "$scratch/$tool" .cache/tools/
fi
zig="$PWD/.cache/tools/$tool/zig"
[[ "$("$zig" version)" == 0.17.1 ]]
cd .cache/ghostty
"$zig" build --cache-dir "$scratch/zig-cache" -Demit-macos-app=false -Demit-xcframework=true -Dxcframework-target=native -Doptimize=ReleaseFast
cmp include/ghostty.h macos/GhosttyKit.xcframework/macos-arm64/Headers/ghostty.h
echo "$stamp" >.workbench-built
