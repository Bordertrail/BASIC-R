//! Check the temporary colors actually painted by the native editor.
use super::*;
use std::{ffi::CStr, fs, path::Path};

const PLAIN: usize = 7;
struct Example {
    file: &'static str,
    label: &'static CStr,
    source: &'static str,
    // First occurrence, palette index or PLAIN for no override.
    checks: &'static [(&'static str, usize)],
}

const EXAMPLES: &[Example] = &[
    Example {
        file: "查询.sql",
        label: c"syntax-sql",
        source: "-- 订单统计 😀\nSELECT COUNT(*), 1.5e-4, '中''文', \"from\",\n  $txt$折行\n  继续 😀$txt$, CAST(2 AS DECIMAL)\nFROM orders /* 排除\n 草稿 */ WHERE active = 1;\n",
        checks: &[
            ("-- 订单统计 😀", 0),
            ("SELECT", 5),
            ("COUNT", 4),
            ("1.5e-4", 1),
            ("'中''文'", 2),
            ("\"from\"", PLAIN),
            ("继续 😀", 2),
            ("DECIMAL", 6),
            ("草稿", 0),
            ("FROM", 5),
        ],
    },
    Example {
        file: "列表.vue",
        label: c"syntax-vue",
        source: "<template>\n  <!-- 选中项 -->\n  <Item :key=\"id\" @click.prevent=\"save()\">{{ $t('你好') }}</Item>\n</template>\n<script setup>\nconst title = format('e\u{301} 💡')\n</script>\n",
        checks: &[
            ("<template", 6),
            ("<!-- 选中项 -->", 0),
            (":key", 3),
            ("prevent", 3),
            ("\"save()\"", 2),
            ("'你好'", 2),
            ("const", 5),
            ("title", PLAIN),
            ("format", 4),
            ("e\u{301} 💡", 2),
        ],
    },
    Example {
        file: "Example.java",
        label: c"syntax-java",
        source: "// 中文 😀\n@Deprecated\npublic class Example {\n    private final String label = \"菜单\";\n    int value() { return 0xff; }\n}\n",
        checks: &[
            ("// 中文 😀", 0),
            ("Deprecated", 3),
            ("public", 3),
            ("class", 5),
            ("Example", 6),
            ("String", 6),
            ("\"菜单\"", 2),
            ("value", 4),
            ("0xff", 1),
        ],
    },
    Example {
        file: "统计.js",
        label: c"syntax-js",
        source: "/* 中文 😀 */\nexport async function total(rows) {\n  const label = `统计 ${rows.length}`;\n  return Math.max(42, rows.length);\n}\n",
        checks: &[
            ("/* 中文 😀 */", 0),
            ("export", 5),
            ("async", 3),
            ("total", 4),
            ("统计", 2),
            ("rows.length", PLAIN),
            ("max", 4),
            ("42", 1),
        ],
    },
    Example {
        file: "项目.ts",
        label: c"syntax-ts",
        source: "// 文件名 e\u{301} 😀\ninterface Item { readonly title: string }\nexport function label(item: Item): string {\n  return item.title || '未命名';\n}\n",
        checks: &[
            ("e\u{301} 😀", 0),
            ("interface", 5),
            ("Item", 6),
            ("readonly", 3),
            ("string", 6),
            ("label", 4),
            ("'未命名'", 2),
        ],
    },
    Example {
        file: "详情.tsx",
        label: c"syntax-tsx",
        source: "type Props = { title: string };\nconst Detail = (p: Props) => (\n  <Card title={p.title} count={123} label=\"中文😀\" />\n);\n",
        checks: &[
            ("type", 5),
            ("Props", 6),
            ("Detail", 4),
            ("Card", 6),
            ("count", 3),
            ("123", 1),
            ("\"中文😀\"", 2),
        ],
    },
    Example {
        file: ".env.local",
        label: c"syntax-env",
        source: "# 本地示例\nexport TITLE=\"中文 😀\"\nHOST=localhost   # 地址\n",
        checks: &[
            ("# 本地示例", 0),
            ("export", 5),
            ("TITLE", 6),
            ("\"中文 😀\"", 2),
            ("HOST", 6),
            ("localhost", 2),
            ("# 地址", 0),
        ],
    },
    Example {
        file: "配置.json",
        label: c"syntax-json",
        source: "{\n  \"name\": \"示例😀\",\n  \"active\": true,\n  \"count\": 3\n}\n",
        checks: &[
            ("{", PLAIN),
            ("\"name\"", PLAIN),
            ("示例😀", PLAIN),
            ("true", PLAIN),
            ("3", PLAIN),
        ],
    },
];

fn location(s: &str, part: &str) -> usize {
    s[..s.find(part).unwrap()].encode_utf16().count()
}

impl Workbench {
    fn painted(&self, source: &str, part: &str, role: usize) -> bool {
        self.source
            .fixture_syntax_range(location(source, part), part.encode_utf16().count(), role)
    }
    fn syntax_loaded(&self, file: &str) -> bool {
        let path = Path::new(file);
        self.browser
            .document
            .as_ref()
            .is_some_and(|d| d.path == path)
            && !self.preview
            && self.source.fixture_attached()
            && (Syntax::detect(path).is_none()
                || self.syntax.revision == self.source.revision()
                    && self.syntax.parsed.as_ref().is_some_and(|(p, _)| p == path))
    }
    pub(crate) fn syntax_probe(
        &mut self,
        n: u32,
        retry: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let root = self.session.root.clone();
        if let Some(sample) = EXAMPLES.get((n as usize - 1) / 2) {
            if n % 2 == 1 {
                fs::write(root.join(sample.file), sample.source).unwrap();
                self.read_file(sample.file.into(), w, cx);
            } else {
                if !self.syntax_loaded(sample.file) {
                    return false;
                }
                assert_eq!(self.source.text().as_deref(), Some(sample.source));
                assert!(!self.unsaved());
                for &(part, role) in sample.checks {
                    if !self.painted(sample.source, part, role) {
                        if retry.is_multiple_of(15) {
                            eprintln!("Syntax waiting {} part={part:?} role={role}", sample.file);
                        }
                        return false;
                    }
                }
                if sample.file == ".env.local" {
                    let saved = self.source.selection_utf16().unwrap();
                    self.source.reveal(location(sample.source, "TITLE"), 0);
                    assert!(self.source.fixture_comment());
                    assert_eq!(
                        self.source.text().unwrap(),
                        sample.source.replace("export TITLE", "# export TITLE")
                    );
                    assert!(self.unsaved());
                    assert!(self.source.fixture_comment());
                    assert_eq!(self.source.text().as_deref(), Some(sample.source));
                    assert!(!self.unsaved());
                    assert_eq!(
                        fs::read_to_string(root.join(sample.file)).unwrap(),
                        sample.source
                    );
                    self.source.reveal(saved.0, saved.1 - saved.0);
                    eprintln!(
                        "Source comment env=true dirty=true restored=true disk_preserved=true"
                    );
                }
                eprintln!(
                    "Syntax verified {} ranges={} clean=true",
                    sample.file,
                    sample.checks.len()
                );
                crate::prepare_snapshot(w, cx);
                self.engine
                    .fixture_screenshot(&self.shells[0], sample.label);
            }
            return true;
        }
        const NAME: &str = "长查询.sql";
        let text = format!(
            "SELECT COUNT(*) FROM orders;\n/*\n{}尾行 😀\n*/\nSELECT 42 AS total;\n",
            "行内说明\n".repeat(240)
        );
        let end = text.encode_utf16().count();
        let entry = location(&text, "42");
        match n - 2 * EXAMPLES.len() as u32 {
            1 => {
                fs::write(root.join(NAME), &text).unwrap();
                self.read_file(NAME.into(), w, cx);
            }
            2 => {
                if !self.syntax_loaded(NAME) || !self.painted(&text, "COUNT", 4) {
                    return false;
                }
                assert!(self.painted(&text, "42", PLAIN));
                self.source.restore_position(end, end, 1_000_000.);
            }
            3 => {
                if !self.painted(&text, "42", 1)
                    || !self.painted(&text, "尾行 😀", 0)
                    || !self.painted(&text, "COUNT", PLAIN)
                {
                    return false;
                }
                assert!(self.source.scroll_offset() > 500.);
                crate::prepare_snapshot(w, cx);
                self.engine
                    .fixture_screenshot(&self.shells[0], c"syntax-scrolled");
            }
            4 => self.source.restore_position(0, 0, 0.),
            5 => {
                if !self.painted(&text, "COUNT", 4) || !self.painted(&text, "42", PLAIN) {
                    return false;
                }
                assert!(self.source.scroll_offset() < 1.);
                assert!(!self.unsaved());
                self.source.view.focus_handle(cx).focus(w, cx);
                self.source.restore_position(entry, entry, 1_000_000.);
            }
            6 => {
                if !self.painted(&text, "42", 1) {
                    return false;
                }
                assert!(self.source.replace_block(entry, "42", "'中文😀'"));
                assert!(self.source.replace_block(entry, "'中文😀'", "false"));
            }
            7 => {
                if !self.syntax_loaded(NAME)
                    || !self.painted(&text.replace("42", "false"), "false", 5)
                {
                    return false;
                }
                assert!(self.unsaved());
                assert_eq!(self.source.text().unwrap(), text.replace("42", "false"));
                assert_eq!(fs::read_to_string(root.join(NAME)).unwrap(), text);
                assert!(self.source.replace_block(entry, "false", "42"));
            }
            8 => {
                if !self.syntax_loaded(NAME) || !self.painted(&text, "42", 1) || self.unsaved() {
                    return false;
                }
                assert_eq!(self.source.text().unwrap(), text);
                assert_eq!(fs::read_to_string(root.join(NAME)).unwrap(), text);
                eprintln!(
                    "Syntax scroll=true offscreen=true restored=true edited=true latest=true disk_preserved=true"
                );
                w.remove_window();
            }
            _ => unreachable!(),
        }
        true
    }
}
