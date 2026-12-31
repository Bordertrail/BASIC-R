use std::{env, path::PathBuf};

fn main() {
    assert_eq!(
        env::var("TARGET").unwrap(),
        "aarch64-apple-darwin",
        "BASIC-R requires Apple Silicon"
    );
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace path");
    // Only debug probes can link the disposable instrumented Zig build.
    println!("cargo:rerun-if-env-changed=WB_ENGINE_PROBE");
    println!("cargo:rerun-if-env-changed=BASIC_R_BUILD_ROOT");
    let kit = if let Ok(name) = env::var("WB_ENGINE_PROBE") {
        assert_eq!(env::var("PROFILE").as_deref(), Ok("debug"));
        assert!(
            name.starts_with("engine-qa-")
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        root.join("target")
            .join(name)
            .join("ghostty/macos/GhosttyKit.xcframework/macos-arm64")
    } else {
        let inputs = env::var_os("BASIC_R_BUILD_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.clone());
        assert!(inputs.is_absolute(), "build root must be absolute");
        inputs.join(".cache/ghostty/macos/GhosttyKit.xcframework/macos-arm64")
    };
    let bridge = root.join("native/bridge.m");
    println!(
        "cargo:rerun-if-changed={}",
        root.join("vendor/sparkle/include").display()
    );
    for file in [
        &bridge,
        &root.join("native/tooltip.inc"),
        &root.join("native/inspector.inc"),
        &root.join("native/accessibility_focus.inc"),
        &root.join("native/popover.inc"),
        &root.join("native/titles.inc"),
        &root.join("native/project_dust.inc"),
        &root.join("native/window_preferences.inc"),
        &root.join("native/fullscreen.inc"),
        &root.join("native/tab_style.inc"),
        &root.join("native/tab_editor.inc"),
        &root.join("native/terminal_pointer.inc"),
        &root.join("native/terminal_keyboard.inc"),
        &root.join("native/terminal_mouse.inc"),
        &root.join("native/terminal_scroll.inc"),
        &root.join("native/terminal_links.inc"),
        &root.join("native/terminal_link_alert.inc"),
        &root.join("native/terminal_notifications.inc"),
        &root.join("native/terminal_status.inc"),
        &root.join("native/terminal_scheme.inc"),
        &root.join("native/terminal_drag.inc"),
        &root.join("native/overview_thumbnail.inc"),
        &root.join("native/terminal_accessibility.inc"),
        &root.join("native/document_keys.inc"),
        &root.join("native/terminal_clip.inc"),
        &root.join("native/pasteboard_text.inc"),
        &root.join("native/events.inc"),
        &root.join("native/quick.inc"),
        &root.join("native/global.inc"),
        &root.join("native/updates.inc"),
        &root.join("native/menu.inc"),
        &root.join("native/project_undo.inc"),
        &root.join("native/window_menu.inc"),
        &root.join("native/tab_overview.inc"),
        &root.join("native/scripting.inc"),
        &root.join("native/Shortcuts.h"),
        &root.join("native/intents.inc"),
        &root.join("native/script_input.inc"),
        &root.join("native/script_windows.inc"),
        &root.join("native/split.inc"),
        &root.join("native/secure.inc"),
        &root.join("native/icons.inc"),
        &root.join("native/history.inc"),
        &root.join("native/shortcut.inc"),
        &root.join("native/path.inc"),
        &root.join("native/screenshots.inc"),
        &root.join("native/echo_metrics.inc"),
        &root.join("native/search_metrics.inc"),
        &root.join("native/idle_metrics.inc"),
        &root.join("native/decorations.inc"),
        &root.join("native/shield.inc"),
        &root.join("native/app_icon.inc"),
        &root.join("native/dock_icon.h"),
        &root.join("native/probes.inc"),
        &root.join("native/preview.inc"),
        &root.join("native/ruler.inc"),
        &root.join("native/source_utf8.inc"),
        &root.join("native/caret.inc"),
        &root.join("native/fonts.inc"),
        &root.join("native/query.inc"),
        &root.join("native/search_preview.inc"),
        &root.join("native/input.inc"),
        &root.join("native/files.inc"),
        &root.join("native/file_prompt.inc"),
        &root.join("native/trash.inc"),
        &root.join("native/highlight.inc"),
        &kit.join("Headers/ghostty.h"),
        &kit.join("libghostty-internal.a"),
    ] {
        println!("cargo:rerun-if-changed={}", file.display());
        assert!(
            file.is_file(),
            "Missing {}. Run scripts/engine.sh first.",
            file.display()
        );
    }
    let mut compiler = cc::Build::new();
    let metrics = env::var_os("CARGO_FEATURE_STARTUP_METRICS").is_some()
        && env::var("PROFILE").as_deref() == Ok("release");
    if metrics {
        compiler.define("WB_STARTUP_METRICS", None);
    }
    if metrics || env::var("PROFILE").as_deref() != Ok("release") {
        compiler.define("WB_FIXTURES", None);
        println!("cargo:rustc-link-lib=framework=ScreenCaptureKit");
        println!("cargo:rustc-link-lib=framework=CoreMedia");
        println!("cargo:rustc-link-lib=framework=VideoToolbox");
    }
    compiler
        .file(bridge)
        .include(kit.join("Headers"))
        .include(root.join("vendor/sparkle/include"))
        .flag("-fobjc-arc")
        .flag("-fblocks")
        .flag("-Wno-unused-parameter")
        .compile("workbench_bridge");
    println!("cargo:rustc-link-search=native={}", kit.display());
    // Link the shared build input at final link time. Do not copy the
    // entire Zig archive into every feature/profile variant of this rlib.
    println!("cargo:rustc-link-lib=static:-bundle=ghostty-internal");
    for name in [
        "AppKit",
        "ImageIO",
        "WebKit",
        "QuartzCore",
        "Metal",
        "MetalKit",
        "CoreVideo",
        "CoreText",
        "CoreGraphics",
        "CoreImage",
        "CoreFoundation",
        "CoreServices",
        "Carbon",
        "IOSurface",
        "IOKit",
        "Security",
        "UserNotifications",
        "UniformTypeIdentifiers",
        "AVFoundation",
        "AudioToolbox",
        "CoreAudio",
        "Foundation",
    ] {
        println!("cargo:rustc-link-lib=framework={name}");
    }
    for lib in ["c++", "z", "iconv", "sqlite3"] {
        println!("cargo:rustc-link-lib={lib}");
    }
}
