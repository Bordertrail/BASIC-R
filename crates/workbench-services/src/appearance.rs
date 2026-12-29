//! File tree color preferences shared across project windows.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::LazyLock};
static DEFAULTS: LazyLock<BTreeMap<String, u32>> = LazyLock::new(|| {
    let mut map = BTreeMap::new();
    for (keys, color) in [
        ("md markdown txt", 0x69D3D8),
        ("js jsx mjs cjs zig", 0xF2CD73),
        ("ts tsx mts cts c h cpp cc glsl", 0x92B9FF),
        ("java swift", 0xF6A273),
        ("vue", 0x7CCAA6),
        ("html htm tpl", 0xF195A0),
        ("css scss", 0xDAA1DD),
        (
            "json jsonl yaml yml env xml toml properties ini plist xib zon nix blp po",
            0xC4A6EB,
        ),
        ("sql csv tsv xlsx xls hex", 0x77C4B8),
        ("sh bash zsh fish ps1 nu", 0xABC682),
        ("py", 0x849FFC),
        ("png jpg jpeg webp svg ico ttf otf", 0xE4AC88),
    ] {
        for key in keys.split_whitespace() {
            map.insert(key.into(), color);
        }
    }
    map
});
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Colors {
    pub suffix_only: bool,
    pub folder: Option<u32>,
    overrides: BTreeMap<String, u32>,
}
impl Colors {
    pub fn validate(&self) -> std::io::Result<()> {
        if self.folder.is_some_and(|v| v > 0xffffff)
            || self.overrides.iter().any(|(name, &value)| {
                value > 0xffffff || Self::normalize(name).as_ref() != Some(name)
            })
        {
            return Err(std::io::Error::other("文件树配色无效"));
        }
        Ok(())
    }
    pub fn normalize(input: &str) -> Option<String> {
        // Test Unicode scalars directly. Constructing an NSString from UTF-8
        // can consume a leading byte-order mark before it can be rejected.
        let value = trim_color_input(input);
        if !value.is_ascii()
            && objc2::rc::autoreleasepool(|_| {
                let controls = objc2_foundation::NSCharacterSet::controlCharacterSet();
                value
                    .chars()
                    .any(|c| controls.longCharacterIsMember(c as u32))
            })
        {
            return None;
        }
        let value = value.strip_prefix('.').unwrap_or(value);
        if value.is_empty()
            || value
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '.' | '/' | '\\'))
        {
            return None;
        }
        Some(value.to_lowercase())
    }
    pub fn extensions(&self) -> Vec<String> {
        let mut keys = DEFAULTS
            .keys()
            .chain(self.overrides.keys())
            .cloned()
            .collect::<Vec<_>>();
        keys.sort();
        keys.dedup();
        keys
    }
    pub fn overridden(&self, key: &str) -> bool {
        self.overrides.contains_key(key)
    }
    pub fn get(&self, key: &str) -> Option<u32> {
        self.overrides
            .get(key)
            .or_else(|| DEFAULTS.get(key))
            .copied()
    }
    pub fn set(&mut self, name: &str, color: Option<u32>) {
        if let Some(name) = Self::normalize(name) {
            if let Some(v) = color.filter(|&v| v <= 0xffffff && Some(&v) != DEFAULTS.get(&name)) {
                self.overrides.insert(name, v);
            } else {
                self.overrides.remove(&name);
            }
        }
    }
    pub fn label(&self, name: &str, dir: bool, background: u32) -> Option<(usize, u32)> {
        self.match_name(name, dir)
            .map(|(at, c)| (at, readable(c, background)))
    }
    pub fn match_name(&self, name: &str, dir: bool) -> Option<(usize, u32)> {
        if dir {
            return self.folder.map(|v| (0, v));
        }
        let (stem, suffix) = name.rsplit_once('.')?;
        if suffix.is_empty() {
            return None;
        }
        let (offset, c) = if let Some(c) = self.get(&suffix.to_lowercase()) {
            (stem.len(), c)
        } else if name
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case(".env."))
        {
            (0, self.get("env")?)
        } else {
            return None;
        };
        Some((if self.suffix_only { offset } else { 0 }, c))
    }
}
fn channels(c: u32) -> [f64; 3] {
    [16, 8, 0].map(|shift| f64::from((c >> shift) & 255u32) / 255.)
}
fn luminance(c: u32) -> f64 {
    relative_luminance(channels(c))
}
fn relative_luminance(rgb: [f64; 3]) -> f64 {
    let [r, g, b] = rgb.map(|v| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}
mod contrast;
pub use contrast::{display_channels, display_color, readable, to_hex};
#[test]
fn matching_modes_contrast_and_storage() {
    let mut c = Colors::default();
    assert_eq!(c.label("pom.XML", false, 0), Some((0, 0xc4a6eb)));
    c.suffix_only = true;
    assert_eq!(c.label(".env.local", false, 0), Some((0, 0xc4a6eb)));
    c.set(" .LOCAL ", Some(0x92b9ff));
    assert_eq!(c.label(".env.local", false, 0), Some((4, 0x92b9ff)));
    assert_eq!(c.label("中文.kt", false, 0), None);
    c.set(".kt", Some(0));
    assert_eq!(c.label("中文.kt", false, 0), Some((6, readable(0, 0))));
    assert!(luminance(readable(0, 0)) >= 0.175);
    assert!(luminance(readable(0xffffff, 0xffffff)) <= 1.05 / 4.5 - 0.05);
    assert!(Colors::normalize("a.b").is_none());
    let temp = tempfile::tempdir().unwrap();
    let store = crate::workspace::Store::new(temp.path().into());
    store.save_colors(c.clone()).unwrap();
    assert_eq!(store.colors().unwrap(), c);
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Choice {
    pub family: Option<String>,
    pub size: Option<u8>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Fonts(pub [Choice; 5]);
impl Fonts {
    pub const MAX: [u8; 5] = [24, 20, 24, 48, 48];
    pub fn validate(&self) -> std::io::Result<()> {
        for (choice, max) in self.0.iter().zip(Self::MAX) {
            if choice.size.is_some_and(|n| !(8..=max).contains(&n))
                || choice
                    .family
                    .as_ref()
                    .is_some_and(|s| s.is_empty() || s.chars().any(char::is_control))
            {
                return Err(std::io::Error::other("字体名称或字号无效"));
            }
        }
        Ok(())
    }
    pub fn css(&self) -> String {
        use std::fmt::Write;
        let mut css = String::new();
        for (role, element) in [(0, "body"), (3, "code,pre")] {
            let choice = &self.0[role];
            if let Some(name) = &choice.family {
                let escaped = name
                    .chars()
                    .map(|c| format!("\\{:x} ", c as u32))
                    .collect::<String>();
                write!(css, "{element}{{font-family:'{escaped}'}}").unwrap();
            }
            if let Some(size) = choice.size {
                write!(css, "{element}{{font-size:{size}px}}").unwrap();
            }
        }
        css
    }
}
#[test]
fn font_ranges_and_safe_markdown() {
    let mut fonts = Fonts::default();
    for (i, size) in Fonts::MAX.into_iter().enumerate() {
        fonts.0[i].size = Some(size + 1);
        assert!(fonts.validate().is_err());
        fonts.0[i].size = Some(size);
        assert!(fonts.validate().is_ok());
    }
    fonts.0[0].family = Some("</style>".into());
    assert!(!fonts.css().contains('<'));
    assert!(fonts.css().contains("48px"));
}

pub const PRESETS: [(&str, Option<u32>); 4] = [
    ("跟随终端", None),
    ("石墨灰", Some(0x24262b)),
    ("午夜蓝", Some(0x182436)),
    ("纸白", Some(0xf5f2e9)),
];

/// A manually entered hex value remains custom even when its RGB happens
/// to equal a named preset. Old stores only persisted the numeric color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowColor {
    pub rgb: Option<u32>,
    pub custom: bool,
}

impl WindowColor {
    pub fn hex(rgb: u32) -> Self {
        Self {
            rgb: Some(rgb),
            custom: true,
        }
    }
}
impl From<Option<u32>> for WindowColor {
    fn from(rgb: Option<u32>) -> Self {
        Self {
            rgb,
            custom: !PRESETS.iter().any(|p| p.1 == rgb),
        }
    }
}

#[test]
fn custom_equal_to_named_background_survives_reload_and_reset() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::workspace::Store::new(dir.path().into());
    let paper = PRESETS[3].1;
    let custom = WindowColor::hex(paper.unwrap());
    store.save_background_choice(custom).unwrap();
    let reload = crate::workspace::Store::new(dir.path().into());
    assert_eq!(reload.background_choice().unwrap(), custom);
    assert_eq!(reload.background().unwrap(), paper);
    assert!(
        reload
            .save_background_choice(WindowColor::hex(0x1000000))
            .is_err()
    );
    assert_eq!(reload.background_choice().unwrap(), custom);
    reload.save_background(paper).unwrap();
    assert_eq!(
        reload.background_choice().unwrap(),
        WindowColor::from(paper)
    );
    reload.save_background(Some(0x112233)).unwrap();
    assert!(reload.background_choice().unwrap().custom);
    reload.save_background(None).unwrap();
    assert_eq!(reload.background_choice().unwrap(), WindowColor::default());
}
fn trim_color_input(value: &str) -> &str {
    // Foundation also trims zero-width spaces at either end.
    value.trim_matches(|c: char| c.is_whitespace() || c == '\u{200b}')
}
pub fn parse_hex(value: &str) -> Option<u32> {
    let digits = trim_color_input(value);
    let digits = digits.strip_prefix('#').unwrap_or(digits);
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

pub fn light(background: u32) -> bool {
    luminance(background) > 1.05_f64.mul_add(0.05, 0.).sqrt() - 0.05
}

pub fn tint(background: u32, percent: u32) -> u32 {
    let anchor = if light(background) { 0 } else { 255 };
    let p = percent.min(100);
    [16, 8, 0].into_iter().fold(0, |n, shift| {
        let v = (background >> shift) & 255;
        n * 256 + (v * (100 - p) + anchor * p + 50) / 100
    })
}

#[test]
fn window_background_presets_and_hex() {
    assert_eq!(parse_hex(" #F5f2e9 "), PRESETS[3].1);
    assert_eq!(parse_hex("000000"), Some(0));
    for input in ["#000", "000000ff", "１２３", "##fffff", "+fffff", "aabbcX"] {
        assert!(parse_hex(input).is_none())
    }
    let temp = tempfile::tempdir().unwrap();
    let store = crate::workspace::Store::new(temp.path().into());
    for (_, color) in PRESETS {
        store.save_background(color).unwrap();
        assert_eq!(store.background().unwrap(), color);
        if let Some(c) = color {
            assert_eq!(light(c), c == 0xf5f2e9);
            assert_ne!(tint(c, 4), c);
            assert_eq!(readable(readable(c, c), c), readable(c, c));
        }
    }
    assert!(store.save_background(Some(1 << 24)).is_err());
    assert_eq!(store.background().unwrap(), PRESETS[3].1)
}

#[cfg(test)]
mod parity;
