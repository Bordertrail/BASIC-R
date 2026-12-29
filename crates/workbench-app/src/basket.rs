use super::*;
use std::path::Path;

const LIMIT: usize = 12;
mod sheet;

fn bounded(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.into();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1
    }
    format!("{}… [excerpt truncated]", &text[..end])
}

#[derive(PartialEq, Debug, Clone)]
pub(super) struct Item {
    kind: &'static str,
    title: String,
    excerpt: String,
}
impl Item {
    pub fn failure(title: &str, log: &str) -> Self {
        Self {
            kind: "Task error",
            title: bounded(title, 1024),
            excerpt: bounded(log, 4096),
        }
    }

    pub fn diff(title: &str, text: &str) -> Self {
        Self {
            kind: "Diff",
            title: bounded(title, 1024),
            excerpt: bounded(text, 4096),
        }
    }
    pub fn file(path: &Path, text: &str, range: Option<(usize, usize)>) -> Self {
        let (title, excerpt) = codex::selection(path, text, range);
        Self {
            kind: if excerpt.is_empty() { "File" } else { "Code" },
            title: bounded(&title, 1024),
            excerpt: bounded(excerpt, 4096),
        }
    }
}
#[derive(Default)]
pub(super) struct Items(Vec<Item>);
impl Items {
    fn add(&mut self, item: Item) -> Option<usize> {
        if let Some(i) = self.0.iter().position(|v| v == &item) {
            return Some(i);
        }
        let i = self.0.len();
        if i >= LIMIT {
            return None;
        }
        self.0.push(item);
        Some(i)
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn draft(&self, request: &str) -> Option<String> {
        if self.0.is_empty() {
            return None;
        }
        let mut result = String::new();
        if !request.trim().is_empty() {
            result.push_str(&format!(
                "Request: {}  ",
                codex::quoted(&bounded(request.trim(), 4096))
            ));
        }
        result.push_str("Project context: ");
        for (index, item) in self.0.iter().enumerate() {
            if index != 0 {
                result.push_str("  ");
            }
            result.push_str(&format!(
                "{}. {}: {}",
                index + 1,
                item.kind,
                codex::quoted(&item.title)
            ));
            if !item.excerpt.is_empty() {
                result.push_str(&format!("; excerpt: {}", codex::quoted(&item.excerpt)));
            }
        }
        Some(result)
    }
}
#[derive(Default)]
pub(super) struct Basket {
    pub items: Items,
    pub request: String,
    pub insertion_error: Option<&'static str>,
    pub input: Option<std::rc::Rc<Pane>>,
    sheet: Option<WindowHandle<sheet::ContextSheet>>,
    epoch: u64,
    selected: usize,
}
impl Basket {
    pub fn reset_request(&mut self) {
        self.request.clear();
        if let Some(input) = &self.input {
            input.set_query("", Some(""));
        }
    }
    pub fn clear(&mut self) {
        self.selected = 0;
        self.items.0.clear();
    }
    fn remove(&mut self, index: usize) {
        if index >= self.items.len() {
            return;
        }
        self.items.0.remove(index);
        if self.selected == index {
            self.selected = 0;
        } else if self.selected > index {
            self.selected -= 1;
        }
    }
}
impl Workbench {
    pub(super) fn collect_item(&mut self, item: Item, cx: &mut Context<Self>) -> bool {
        cx.notify();
        if self.basket.items.add(item).is_some() {
            self.notice = format!("已加入 Codex 上下文（{}/12）", self.basket.items.len());
            true
        } else {
            self.browser.error = Some(tr("Codex 上下文篮子已满。请移除一项后重试。").into());
            false
        }
    }
}
#[cfg(test)]
mod tests {
    use super::{Basket, Item, Items, Path, bounded};
    #[test]
    fn removing_selected_item_resets_to_first_and_preserves_request() {
        let mut b = Basket {
            request: "分析问题".into(),
            ..Default::default()
        };
        for name in ["log", "docs", "src", "tests"] {
            b.items.add(Item::file(Path::new(name), "", None));
        }
        b.selected = 2;
        b.remove(0);
        assert_eq!(b.items.0[b.selected].title, "src");
        b.remove(1);
        assert_eq!(b.items.0[b.selected].title, "docs");
        b.clear();
        assert_eq!(b.request, "分析问题");
        assert!(b.items.draft(&b.request).is_none());
    }
    #[test]
    fn task_and_diff_drafts_match_context_labels() {
        let mut items = Items::default();
        items.add(Item::failure("构建 (exit 1)", "error\\n\n"));
        items.add(Item::diff("a.rs", "+x"));
        assert_eq!(
            items.draft("").unwrap(),
            r#"Project context: 1. Task error: "构建 (exit 1)"; excerpt: "error\\n\n"  2. Diff: "a.rs"; excerpt: "+x""#
        );
    }
    #[test]
    fn basket_limits_and_duplicate_at_capacity() {
        let mut items = Items::default();
        assert!(items.draft("").is_none());
        let file = |i| Item::file(Path::new(&format!("文件{i}")), "", None);
        for i in 0..12 {
            assert_eq!(items.add(file(i)), Some(i));
        }
        assert_eq!(items.add(file(0)), Some(0));
        assert_eq!(items.add(file(12)), None);
        assert!(bounded(&"中".repeat(2000), 4096).starts_with(&"中".repeat(1365)));
    }
    #[test]
    fn selected_context_is_quoted() {
        let mut items = Items::default();
        items.add(Item::file(Path::new("a.rs"), "😀\n中\n文", Some((3, 6))));
        let draft = items.draft(" 修复\n问题 ").unwrap();
        assert_eq!(
            draft,
            r#"Request: "修复\n问题"  Project context: 1. Code: "a.rs:2"; excerpt: "中\n文""#
        );
    }
}
