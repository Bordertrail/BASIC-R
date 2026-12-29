use objc2_foundation::{NSString, NSStringCompareOptions};
use std::{collections::HashMap, ops::Range};

pub(super) fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    objc2::rc::autoreleasepool(|_| {
        NSString::from_str(text)
            .stringByFoldingWithOptions_locale(NSStringCompareOptions::CaseInsensitiveSearch, None)
            .to_string()
    })
}

/// Incremental KMP on folded bytes. A match must consume whole original
/// scalars, including expansions such as ß -> ss. Keep just one needle's
/// worth of source offsets so a long line does not need a full offset map.
pub(super) struct Folded {
    needle: Vec<u8>,
    failure: Vec<usize>,
    starts: Vec<usize>,
    cache: HashMap<char, String>,
}
impl Folded {
    pub fn new(pattern: &str) -> Self {
        let needle = fold(pattern).into_bytes();
        let mut failure = vec![0; needle.len()];
        let mut prefix = 0;
        for i in 1..needle.len() {
            while prefix > 0 && needle[prefix] != needle[i] {
                prefix = failure[prefix - 1]
            }
            if needle[prefix] == needle[i] {
                prefix += 1
            }
            failure[i] = prefix;
        }
        Self {
            starts: vec![0; needle.len()],
            needle,
            failure,
            cache: HashMap::new(),
        }
    }
    // Non-ASCII buffers must still take the full scalar matching path.
    pub fn ascii_prefix(&self) -> Option<regex::Regex> {
        if self.needle.is_empty() || !self.needle.is_ascii() {
            return None;
        }
        let prefix = std::str::from_utf8(&self.needle[..self.needle.len().min(64)]).ok()?;
        regex::RegexBuilder::new(&regex::escape(prefix))
            .unicode(false)
            .case_insensitive(true)
            .build()
            .ok()
    }
    pub fn find(&mut self, line: &str) -> Option<Range<usize>> {
        let width = self.needle.len();
        if width == 0 {
            return None;
        }
        let mut prefix = 0;
        let mut cursor = 0;
        for (at, c) in line.char_indices() {
            let ascii = [c.to_ascii_lowercase() as u8];
            let bytes = if c.is_ascii() {
                &ascii[..]
            } else {
                if self.cache.len() >= 16384 {
                    self.cache.clear()
                }
                self.cache
                    .entry(c)
                    .or_insert_with(|| fold(c.encode_utf8(&mut [0; 4])))
                    .as_bytes()
            };
            for (i, &b) in bytes.iter().enumerate() {
                self.starts[cursor] = if i == 0 { at } else { usize::MAX };
                cursor += 1;
                if cursor == width {
                    cursor = 0
                }
                while prefix > 0 && self.needle[prefix] != b {
                    prefix = self.failure[prefix - 1]
                }
                if self.needle[prefix] == b {
                    prefix += 1
                }
                if prefix == width {
                    let start = self.starts[cursor];
                    if i + 1 == bytes.len() && start != usize::MAX {
                        return Some(start..at + c.len_utf8());
                    }
                    prefix = self.failure[width - 1]
                }
            }
        }
        None
    }
}

#[test]
fn expanding_folds_respect_original_boundaries() {
    for (needle, line, want) in [
        ("STRASSE", "Straße", "Straße"),
        ("straße", "STRASSE", "STRASSE"),
        ("office", "中文🙂oﬃce", "oﬃce"),
        ("ss", "sß", "ß"),
        ("s", "ßs", "s"),
    ] {
        let range = Folded::new(needle).find(line).unwrap();
        assert_eq!(&line[range], want)
    }
    let line = "ﬀ".repeat(512);
    assert_eq!(
        Folded::new(&"f".repeat(1024)).find(&line),
        Some(0..line.len())
    );
    assert_eq!(Folded::new(&"f".repeat(1023)).find(&line), None);
}
