use super::*;
fn contrast(c: u32, bg: u32) {
    let a = luminance(c) + 0.05;
    let b = luminance(bg) + 0.05;
    assert!(a.max(b) / a.min(b) >= 4.5, "{c:06X} on {bg:06X}");
}
#[test]
fn extension_format_characters() {
    assert_eq!(
        Colors::normalize("\u{200b}.VUE\u{200b}").as_deref(),
        Some("vue")
    );
    for value in [
        "\u{feff}X",
        "a\u{200b}z",
        "ab\u{2066}",
        "a\u{e0001}b",
        "👨‍⚕️",
        "A\u{ad}B",
    ] {
        assert_eq!(Colors::normalize(value), None);
    }
    assert_eq!(parse_hex("\u{200b} #123456\u{200b}"), Some(0x123456));
}
#[test]
fn calibrated_blends_on_paper() {
    for (base, expected) in [
        (0x69d3d8, 0x39787b),
        (0xf2cd73, 0x816d3a),
        (0x92b9ff, 0x576f9b),
        (0xf6a273, 0x976244),
        (0x7ccaa6, 0x487862),
        (0xf195a0, 0x9a5e65),
    ] {
        let color = display_color(base, 0xf5f2e9);
        assert_eq!(to_hex(color), expected);
        let ratio = (luminance(0xf5f2e9) + 0.05) / (relative_luminance(color) + 0.05);
        assert!(ratio >= 4.5);
        contrast(readable(base, 0xf5f2e9), 0xf5f2e9);
        assert_eq!(to_hex(display_color(base, 0x181b21)), base);
    }
}
#[test]
fn common_extensions() {
    let mut c = Colors::default();
    let extensions = c.extensions();
    for name in [
        "pom.XML",
        "migration.sql",
        "App.vue",
        "theme.css",
        "run.sh",
        "tool.py",
        "settings.toml",
        "logo.svg",
        "photo.jpg",
        "data.csv",
        "main.zig",
        "App.swift",
        "main.c",
        "Info.plist",
        "page.tpl",
        "data.xlsx",
        "events.jsonl",
        "shell.nix",
        "messages.po",
        "fragment.glsl",
    ] {
        assert!(
            extensions.contains(&name.rsplit('.').next().unwrap().to_lowercase()),
            "{name}"
        );
        assert!(c.label(name, false, 0).is_some());
    }
    let original = c.get("xml");
    c.set(".XML", Some(0xaa2244));
    assert_eq!(c.get("xml"), Some(0xaa2244));
    c.set(".xml", None);
    assert_eq!(c.get("xml"), original);
}
#[test]
fn folder_independent() {
    let mut c = Colors {
        folder: Some(0xf8e4a0),
        ..Default::default()
    };
    for suffix in [true, false] {
        c.suffix_only = suffix;
        for bg in [0xffffff, 0] {
            let folder = c.label("src.java", true, bg).unwrap();
            assert_eq!(Some(folder), c.label("src", true, bg));
            assert_ne!(folder.1, c.label("src.java", false, bg).unwrap().1);
            contrast(folder.1, bg);
        }
    }
    c.folder = None;
    assert_eq!(c.label("src.java", true, 0), None);
    assert_eq!(
        c.label("src.java", false, 0),
        Colors::default().label("src.java", false, 0)
    );
}
#[test]
fn unicode_extension_ranges() {
    let mut c = Colors::default();
    let name = "中文😀.MD";
    let (at, tint) = c.label(name, false, 0).unwrap();
    assert_eq!(at, 0);
    for file in ["notes.", "README"] {
        assert!(c.label(file, false, 0).is_none());
    }
    assert_eq!(c.label(".env.local", false, 0), c.label(".env", false, 0));
    c.suffix_only = true;
    let (at, short) = c.label(name, false, 0).unwrap();
    assert_eq!(&name[at..], ".MD");
    assert_eq!(short, tint);
    c.set(".local", Some(0xffffff));
    assert_eq!(c.label(".env.local", false, 0), Some((4, 0xffffff)));
}
#[test]
fn overrides_do_not_reset_background() -> std::io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let store = crate::workspace::Store::new(tmp.path().to_owned());
    store.save_background(PRESETS[3].1)?;
    let mut c: Colors =
        serde_json::from_str(r#"{"suffix_only":true,"overrides":{"java":3364249}}"#)?;
    assert_eq!(c.folder, None);
    assert!(c.suffix_only);
    assert_eq!(c.get("java"), Some(0x335599));
    c.set(" .JAVA ", Some(0x335599));
    c.set("xml", Some(0xaa2244));
    c.set("invalid", parse_hex("#abc"));
    c.set("../outside", Some(0xabcdef));
    c.folder = Some(0x315d8a);
    store.save_colors(c.clone())?;
    assert_eq!(store.colors()?, c);
    assert_eq!(c.overrides.len(), 2);
    c.set("java", None);
    assert_eq!(c.get("java"), Colors::default().get("java"));
    store.save_colors(Colors::default())?;
    assert_eq!(store.colors()?, Colors::default());
    assert_eq!(store.background()?, PRESETS[3].1);
    Ok(())
}
#[test]
fn readable_palette() {
    let mut c = Colors::default();
    c.set(".md", Some(0xf8f8f8));
    for bg in [0xffffff, 0] {
        for name in ["README.md", "app.js", "Main.java", "App.TSX", ".env.local"] {
            contrast(c.label(name, false, bg).unwrap().1, bg);
        }
        for ext in c.extensions() {
            contrast(c.label(&format!("a.{ext}"), false, bg).unwrap().1, bg);
        }
    }
}
#[test]
fn opaque_rgb() {
    assert_eq!(parse_hex("  #2168ac\n"), Some(0x2168ac));
    assert_eq!(PRESETS[0].1, None);
    assert_eq!(PRESETS[3].1, Some(0xf5f2e9));
    for s in [
        "",
        "#123",
        "#FF123456",
        "+ABCDE",
        "#12FFGG",
        "missing-preset",
    ] {
        assert_eq!(parse_hex(s), None);
    }
}
#[test]
fn saturated_contrast() {
    let original = 0x93b6f6;
    assert_eq!(readable(original, 0x182436), original);
    for bg in [0xf5f2e9, 0x777777, 0x2168ac, 0xff00ff, 0xeeee00, 0] {
        for c in [original, bg, 0xffffff, 0] {
            contrast(readable(c, bg), bg);
        }
    }
}
