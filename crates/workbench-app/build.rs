use std::{env, path::PathBuf, process::Command};

fn tool(name: &str) -> Command {
    let mut command = Command::new(name);
    let developer = "/Applications/Xcode-16.4.app/Contents/Developer";
    if env::var_os("DEVELOPER_DIR").is_none() && std::path::Path::new(developer).is_dir() {
        command.env("DEVELOPER_DIR", developer);
    }
    command
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    for file in [
        "native/Shortcuts.h",
        "native/IntentEnums.json",
        "native/Shortcuts.swift",
        "native/NotificationDuration.swift",
        "scripts/shortcuts.py",
        "scripts/intent_metadata.py",
        "crates/ghostty-host/src/script_keys.rs",
    ] {
        println!("cargo:rerun-if-changed={}", root.join(file).display());
    }
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    assert!(
        tool("python3")
            .current_dir(&root)
            .arg("scripts/shortcuts.py")
            .arg(&out)
            .arg(env::var("PROFILE").unwrap())
            .status()
            .unwrap()
            .success(),
        "App Intents metadata"
    );
    let swift = tool("xcrun").args(["--find", "swiftc"]).output().unwrap();
    let swift = PathBuf::from(std::str::from_utf8(&swift.stdout).unwrap().trim());
    let libs = swift
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("lib/swift/macosx");
    println!("cargo:rustc-link-search=native={}", libs.display());
    println!("cargo:rustc-link-search=native=/usr/lib/swift");
    println!("cargo:rustc-link-arg={}", out.join("Intents.o").display());
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    if env::var("PROFILE").as_deref() == Ok("release") {
        // CoreServices re-exports exp2 and log2. Xcode 16.4 can resolve
        // either import through a transitive framework or libSystem even
        // with -reproducible. Put both providers before other frameworks.
        println!("cargo:rustc-link-lib=framework=CoreServices");
        println!("cargo:rustc-link-lib=dylib=System");
        // Strip debug paths before ld computes the content-based Mach-O UUID.
        // Keep the UUID for crash reports and symbolication.
        println!("cargo:rustc-link-arg=-Wl,-S,-reproducible");
    }
    println!("cargo:rustc-link-lib=framework=AppIntents");
}
