//! Same macOS natural comparison as ProjectFileStore and ProjectSearch.
//! Build one immutable Foundation string per sort key, never per comparison.
use objc2::rc::Retained;
use objc2_foundation::NSString;
use std::{cmp::Ordering, path::Path};

/// Match Foundation's whitespacesAndNewlines for workspace commands.
pub fn trim(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_whitespace() || c == '\u{200b}')
}

/// Display comparisons only. Git may precompose a path supplied in decomposed
/// form by the filesystem. File operations must keep the original spelling.
pub fn display_key(value: &str) -> String {
    if value.is_ascii() {
        return value.to_owned();
    }
    objc2::rc::autoreleasepool(|_| {
        NSString::from_str(value)
            .precomposedStringWithCanonicalMapping()
            .to_string()
    })
}

pub struct Name(Retained<NSString>);
impl Name {
    pub fn new(value: &str) -> Self {
        Self(NSString::from_str(value))
    }
    pub fn path(value: &Path) -> Self {
        Self::new(&value.to_string_lossy())
    }
    pub fn leaf(value: &Path) -> Self {
        Self::new(&value.file_name().unwrap_or_default().to_string_lossy())
    }
}
impl Ord for Name {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.localizedStandardCompare(&other.0).into()
    }
}
impl PartialOrd for Name {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Name {}

/// Match Swift's localizedCaseInsensitiveContains, including the current
/// locale and canonically equivalent Unicode spellings of a path or subject.
pub struct Needle(Option<Retained<NSString>>);
impl Needle {
    pub fn new(value: &str) -> Self {
        Self((!value.is_empty()).then(|| NSString::from_str(value)))
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
    pub fn matches(&self, value: &str) -> bool {
        let Some(needle) = &self.0 else { return true };
        objc2::rc::autoreleasepool(|_| {
            NSString::from_str(value).localizedCaseInsensitiveContainsString(needle)
        })
    }
}

/// CommandPalette sorts titles independently of Finder's natural path order.
pub struct CommandTitle(Retained<NSString>);
impl CommandTitle {
    pub fn new(title: &str) -> Self {
        Self(NSString::from_str(&title.replace(':', "\t")))
    }
}
impl Ord for CommandTitle {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.localizedCaseInsensitiveCompare(&other.0).into()
    }
}
impl PartialOrd for CommandTitle {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for CommandTitle {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for CommandTitle {}

pub fn command_match(text: &str, query: &str) -> Option<std::ops::Range<usize>> {
    objc2::rc::autoreleasepool(|_| {
        let range = NSString::from_str(text).rangeOfString_options(
            &NSString::from_str(query),
            objc2_foundation::NSStringCompareOptions::CaseInsensitiveSearch,
        );
        (range.length > 0).then(|| range.location..range.location + range.length)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn git_query_matches_equivalent_unicode() {
        assert!(Needle::new("école").matches("feat/E\u{301}COLE/测试"));
        assert!(Needle::new("e\u{301}COLE").matches("École"));
        assert!(!Needle::new("ecole").matches("école"));
        assert!(Needle::new("").matches(""));
        assert!(Needle::new("👨‍👩‍👧").matches("中文👨‍👩‍👧"));
    }
}
