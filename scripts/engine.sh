#!/bin/bash
# Pinned upstream, never reads a sibling working tree.
set -euo pipefail
cd "$(dirname "$0")/.."
project="$PWD"
if [[ -n "${BASIC_R_BUILD_ROOT:-}" ]]; then
    [[ "$BASIC_R_BUILD_ROOT" == /* ]] || { echo "Expected an absolute build root" >&2; exit 1; }
    mkdir -p "$BASIC_R_BUILD_ROOT"
    cd -P "$BASIC_R_BUILD_ROOT"
fi
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE
export GIT_CEILING_DIRECTORIES="$(dirname "$PWD")"
sha=9ad3c422222e45b32c5f9ab9f4cd32e0e3694ef7
archive_sha=f58674532b4e8c1d062b6f4d2345dd564d0a470882baa328bb24511e6dd64e1e
header=6540cbd145f3a489b44252d0aefdb612f3a59e45b3978af2488c63ce21cac1f2
zig_sha=75f1bc7a1e9852f17ec9a0c1895f767c4ec56d46bc8a834920eece1d0359dd8d
tool=zig-aarch64-macos-0.17.1
kit=.cache/ghostty/macos/GhosttyKit.xcframework/macos-arm64
[[ "$(uname -sm)" == "Darwin arm64" ]] || { echo "Requires macOS arm64" >&2; exit 1; }
mkdir -p .cache/tools
scratch=$(mktemp -d "$PWD/.cache/engine.XXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
exec 6>"$scratch/.basic-r-work"
python3 -B "$project/scripts/scratch.py" "$scratch" 6
if [[ ! -d .cache/ghostty ]]; then
    src="$scratch/ghostty"
    mkdir "$src"
    # GitHub can regenerate tarballs. Never unpack unverified bytes. If
    # the compressed representation changes, verify the commit with Git.
    archive="$scratch/upstream.tar.gz"
    if curl --http1.1 -fsSL --retry 2 --connect-timeout 30 --speed-time 120 --speed-limit 1024 \
        "https://codeload.github.com/ghostty-org/ghostty/tar.gz/$sha" -o "$archive" &&
        echo "$archive_sha  $archive" | shasum -a 256 -c -; then
        tar -xzf "$archive" --strip-components 1 -C "$src"
    else
        echo "Falling back to the pinned Ghostty Git commit" >&2
        git init -q --bare "$scratch/upstream.git"
        git -C "$scratch/upstream.git" -c http.version=HTTP/1.1 fetch --depth=1 https://github.com/ghostty-org/ghostty.git "$sha"
        git -C "$scratch/upstream.git" archive "$sha" | tar -x -C "$src"
    fi
    echo "$sha" >"$src/.pinned-revision"
    mv "$src" .cache/ghostty
fi
if [[ "$(cat .cache/ghostty/.pinned-revision)" != "$sha" ]]; then
    echo "Move the existing .cache/ghostty aside before changing revisions." >&2
    exit 1
fi
manifest="$project/native/ghostty-workbench.sha256"
stamp=$(shasum -a 256 "$manifest" | cut -d' ' -f1)
# Apply from a clean dependency root even if it happens to be nested in a
# Git checkout. Git otherwise silently skips paths outside its current prefix.
apply_if_original() {
    local digest=$1 file=$2 patch="$project/native/$3"
    if echo "$digest  .cache/ghostty/$file" | shasum -a 256 -c - >/dev/null 2>&1; then
        git apply --no-index --check --directory=.cache/ghostty "$patch"
        git apply --no-index --directory=.cache/ghostty "$patch"
    fi
}
apply_if_original "$header" include/ghostty.h ghostty-workbench.patch
apply_if_original "87775c32d08c56e43f9c462e0b65a21561648ba7d9732276451d76fc8544e275" include/ghostty.h ghostty-global-shortcuts.patch
apply_if_original "e6ebfe8246e5e5648f4b40504faa7ba9fb6caec21b838b1b14ce8f98e199be0d" include/ghostty.h ghostty-action-keys.patch
apply_if_original "6d0fe8984336435de6bb0e110cdceb512d975aedb0c4f4847ef39d2cd311e421" include/ghostty.h ghostty-cwd.patch
apply_if_original "f73be93eeb5b1f1a41b0fcd3cc340b7d1b9c72219d9ccbbc1c79c1512ae6c121" src/os/macos.zig ghostty-data-directories.patch
apply_if_original "8b23c24e20de07176e783d6f07cea7ab562ceebf0552ffac5fb3f754771783b9" src/apprt/embedded.zig ghostty-surface-env.patch
apply_if_original "838dfda6527b889ab4810a6b3b81132baa2611f08083365417f55ddd7d69820b" src/apprt/embedded.zig ghostty-managed-command.patch
apply_if_original "bafa1966efad917c848784607d1c17e4da40c4291b985d2b61081f2e79a6ddc5" src/cli/args.zig ghostty-cli-args.patch
apply_if_original "3dcd30d3088091b40cc24f22caef29ae40333b6bf43e6c6901eda1f031f1fcdb" src/renderer/metal/IOSurfaceLayer.zig ghostty-presentation.patch
apply_if_original "ca27522ef4121bf7339eff72efe93455732d53f063255751be612e1b216fc1a6" include/ghostty.h ghostty-scheme.patch
apply_if_original "878d71bd483b9cf9d413628c21ae6fe814e716124cc764747176120c1e013642" include/ghostty.h ghostty-inverse-run.patch
(cd .cache/ghostty && shasum -a 256 -c "$manifest")
if [[ "$(cat .cache/ghostty/.workbench-built 2>/dev/null || true)" == "$stamp" && -f "$kit/libghostty-internal.a" && -f .cache/ghostty/zig-out/share/terminfo/78/xterm-ghostty && "$#" -eq 0 ]]; then
    cmp .cache/ghostty/include/ghostty.h "$kit/Headers/ghostty.h"
    exit 0
fi
if [[ ! -x ".cache/tools/$tool/zig" ]]; then
    curl -fsSL --retry 3 --connect-timeout 30 --speed-time 120 --speed-limit 1024 \
        "https://ziglang.org/download/0.17.1/$tool.tar.xz" -o "$scratch/$tool.tar.xz"
    echo "$zig_sha  $scratch/$tool.tar.xz" | shasum -a 256 -c -
    tar -xJf "$scratch/$tool.tar.xz" -C "$scratch"
    mv "$scratch/$tool" .cache/tools/
fi
zig="$PWD/.cache/tools/$tool/zig"
[[ "$("$zig" version)" == 0.17.1 ]]
cd .cache/ghostty
ZIG_GLOBAL_CACHE_DIR="$scratch/global-cache" ZIG_LOCAL_CACHE_DIR="$scratch/zig-cache" \
    "$zig" build -Demit-macos-app=false -Demit-xcframework=true -Dxcframework-target=native -Doptimize=ReleaseFast
cmp include/ghostty.h macos/GhosttyKit.xcframework/macos-arm64/Headers/ghostty.h
echo "$stamp" >.workbench-built
