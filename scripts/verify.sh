#!/bin/bash
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1
cd "$(dirname "$0")/.."
if [[ -z "${DEVELOPER_DIR:-}" && -d /Applications/Xcode-16.4.app ]]; then
    export DEVELOPER_DIR=/Applications/Xcode-16.4.app/Contents/Developer
fi
mkdir -p target
run=$(mktemp -d "$PWD/target/checks-XXXXXX")
exec 8>"$run/.basic-r-work"
python3 -B scripts/scratch.py "$run" 8
if [[ -z "${CARGO_TARGET_DIR:-}" ]]; then
    export CARGO_TARGET_DIR="$run/helpers/cargo"
    export CARGO_INCREMENTAL=0
fi
if [[ -z "${BASIC_R_BUILD_ROOT:-}" && ! -d .cache/ghostty ]]; then
    export BASIC_R_BUILD_ROOT="$run/helpers/inputs"
fi
export WB_BUNDLE="${WB_BUNDLE:-$run/helpers/BASIC-R.app}"
finish_checks() {
    rm -rf -- "$run/helpers"
    python3 -B scripts/cleanup.py --finish-run "$run"
    rm -f -- "$run/.basic-r-work"
}
trap finish_checks EXIT
exec > >(tee "$run/verify.log") 2>&1
if [[ "${1:-}" == --screens ]]; then
    WB_SCREENSHOTS="$run/screenshots"
    mkdir "$WB_SCREENSHOTS"
    export WB_SCREENSHOTS
    printf 'Window snapshots %s\n' "$WB_SCREENSHOTS"
    shift
    if [[ $# == 0 ]]; then set -- --editing; fi
fi
scripts/package.sh
bash scripts/test_dock.sh
python3 -B scripts/test_menus.py
python3 -B scripts/test_intents.py "${WB_BUNDLE:-dist/BASIC-R.app}"
WB_BUNDLE="${WB_BUNDLE:-dist/BASIC-R.app}" python3 -B scripts/test_updates.py
bash scripts/test_pasteboard.sh
ruler_dir="$run/helpers"
mkdir -p "$ruler_dir"
xcrun clang -fobjc-arc -Wall -Werror -framework AppKit scripts/test_ruler.m -o "$ruler_dir/check"
"$ruler_dir/check"
xcrun clang -fobjc-arc -Wall -Werror -framework AppKit -framework IOSurface -framework QuartzCore scripts/test_overview_thumbnail.m -o "$ruler_dir/overview-thumbnail"
"$ruler_dir/overview-thumbnail"
xcrun swiftc -module-cache-path "$ruler_dir/intent-modules" native/NotificationDuration.swift scripts/test_notification_duration.swift -o "$ruler_dir/notification-duration"
for lang in zh-Hans en; do
    "$ruler_dir/notification-duration" -AppleLanguages "($lang)" -AppleLocale "$lang"
done
xcrun clang -fobjc-arc -Wall -Werror -framework AppKit scripts/test_input.m -o "$ruler_dir/input"
"$ruler_dir/input"
xcrun clang -fobjc-arc -Wall -Werror -framework AppKit scripts/test_project_undo.m -o "$ruler_dir/project-undo"
"$ruler_dir/project-undo"
xcrun clang -fobjc-arc -Wall -Werror -framework AppKit scripts/test_tooltip.m -o "$ruler_dir/tooltip"
"$ruler_dir/tooltip"
python3 scripts/config-matrix.py
python3 -B scripts/test_bundle.py
python3 -B scripts/test_cleanup.py
python3 -B scripts/test_version.py
python3 -B scripts/test_startup.py
python3 -B scripts/test_release.py
python3 -B scripts/test_cli.py
cargo fmt --all --check
cargo check --workspace --release --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
unset GHOSTTY_RESOURCES_DIR
python3 scripts/check.py "$@"
