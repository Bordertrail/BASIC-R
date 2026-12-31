use std::{env, path::PathBuf};

fn main() {
    assert_eq!(
        env::var("TARGET").unwrap(),
        "aarch64-apple-darwin",
        "BASIC-R requires Apple Silicon"
    );
    // Cargo can reuse this build-script executable after the source tree
    // moves. Resolve the invoking manifest, not the path baked into the tool.
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("crate directory"))
        .join("../..")
        .canonicalize()
        .expect("workspace path");
    // Only debug probes can link the disposable instrumented Zig build.
    println!("cargo:rerun-if-env-changed=WB_ENGINE_PROBE");
    println!("cargo:rerun-if-env-changed=BASIC_R_BUILD_ROOT");
    println!("cargo:rerun-if-env-changed=PWD");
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
    println!("cargo:rerun-if-changed=../../vendor/sparkle/include");
    // bridge.m includes implementation fragments. Track the directory so a
    // new direct or nested include cannot silently escape incremental builds.
    println!("cargo:rerun-if-changed=../../native");
    for file in [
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
