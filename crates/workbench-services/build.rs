use std::path::Path;
fn main() {
    println!("cargo:rerun-if-changed=src/preview/image.c");
    cc::Build::new()
        .file("src/preview/image.c")
        .compile("workbench_image");
    for framework in ["CoreFoundation", "CoreGraphics", "ImageIO"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
    // swiftlang/swift-cmark 0.7.1, 5d9bdaa4228b381639fff09403e39a04926e2dbe.
    let root = Path::new("../../vendor/swift-cmark");
    let mut c = cc::Build::new();
    println!("cargo:rerun-if-changed=src/markdown.c");
    c.file("src/markdown.c");
    for sub in ["src", "extensions"] {
        let dir = root.join(sub);
        println!("cargo:rerun-if-changed={}", dir.display());
        let mut files = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|path| path.extension().is_some_and(|v| v == "c"))
            .collect::<Vec<_>>();
        files.sort();
        c.include(dir.join("include")).files(files);
    }
    c.warnings(false).compile("workbench_cmark");
}
