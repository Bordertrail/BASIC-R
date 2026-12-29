use super::{Syntax::*, *};

fn tokens(a: &Analysis, text: &str, role: usize) -> Vec<String> {
    let utf16 = text.encode_utf16().collect::<Vec<_>>();
    a.spans
        .iter()
        .filter(|s| s[2] == role)
        .map(|&[start, len, _]| String::from_utf16(&utf16[start..start + len]).unwrap())
        .collect()
}
#[test]
fn outline_after_line_insert() {
    for (syntax, source, names) in [
        (
            Java,
            "class Demo { Demo() {} void run() { call(); } }",
            &["Demo", "Demo", "run"][..],
        ),
        (
            Js,
            "class Demo { run() { call(); } }\nconst main = () => run();",
            &["Demo", "run", "main"],
        ),
        (
            Ts,
            "interface Demo { run(): void }\nfunction main() { call(); }",
            &["Demo", "run", "main"],
        ),
        (
            Tsx,
            "type Demo = string;\nconst main = () => <Card />;",
            &["Demo", "main"],
        ),
    ] {
        let mut cache = ParseCache::default();
        for (i, text) in [source.to_owned(), format!("// 中文🙂\n{source}")]
            .iter()
            .enumerate()
        {
            let result = syntax.update(text, &mut cache);
            assert_eq!(
                result
                    .symbols
                    .iter()
                    .map(|v| v.name.as_str())
                    .collect::<Vec<_>>(),
                names
            );
            assert_eq!(result.symbols[0].line, i + 1);
            assert!(result.spans.iter().any(|r| r[0] < 5));
        }
    }
}
#[test]
fn filename_language() {
    for (syntax, files) in [
        (Js, &["a.js", "a.jsx", "a.mjs", "a.cjs"][..]),
        (Ts, &["a.ts", "a.mts", "a.cts"]),
        (Tsx, &["Component.TsX"]),
        (Java, &["Example.java"]),
        (Sql, &["Migration.SQL"]),
        (Env, &[".env", ".env.local", ".env.example", "service.ENV"]),
    ] {
        for file in files {
            assert_eq!(Syntax::detect(Path::new(file)), Some(syntax))
        }
    }
    assert_eq!(Syntax::detect(Path::new("README.md")), None);
}
#[test]
fn multiline_environment() {
    let text = [
        "  # Settings",
        "export SERVICE_URL=https://example.test/#section  # endpoint",
        r#"MESSAGE="中文🙂 # literal" # message"#,
        "MULTI='first",
        "LOOKS_LIKE_KEY=second # inside value",
        "last' # end",
        r"ESCAPED=word \#literal",
        "EMPTY= # no value",
    ]
    .join("\r\n");
    let a = Env.analyze(&text);
    assert_eq!(tokens(&a, &text, 5), ["export"]);
    assert_eq!(
        tokens(&a, &text, 6),
        ["SERVICE_URL", "MESSAGE", "MULTI", "ESCAPED", "EMPTY"]
    );
    assert_eq!(
        tokens(&a, &text, 2),
        [
            "https://example.test/#section",
            r#""中文🙂 # literal""#,
            "'first",
            "LOOKS_LIKE_KEY=second # inside value",
            "last'",
            r"word \#literal"
        ]
    );
    assert_eq!(
        tokens(&a, &text, 0),
        [
            "# Settings",
            "# endpoint",
            "# message",
            "# end",
            "# no value"
        ]
    );
    assert_eq!(
        a.symbols.iter().map(|k| k.line).collect::<Vec<_>>(),
        [2, 3, 4, 7, 8]
    );
    assert_eq!(
        a.symbols.iter().map(|k| k.location).collect::<Vec<_>>(),
        a.spans
            .iter()
            .filter(|s| s[2] == 6)
            .map(|s| s[0])
            .collect::<Vec<_>>()
    );
}
#[test]
fn sql_number_boundaries() {
    let s = "SELECT.01 1.2.3 1.2e+bad 0xffText 1e-4 1.e0 4.3foo 3+9";
    let a = Sql.analyze(s);
    assert_eq!(
        tokens(&a, s, 1),
        ["01", "1.2", "3", "1", "1e-4", "1.e0", "4", "3", "9"]
    );
    assert_eq!(tokens(&a, s, 5), ["SELECT"]);
}

#[test]
fn vue_suffixes_and_unicode_boundaries() {
    let s = "👨‍⚕️let key = $t('你好') const foo=abc() + foo-bar() -baz() if() a-const @call() @click.prevent=\"save()\"";
    let a = Vue.analyze(s);
    assert_eq!(a.spans[0], [5, 3, 5]);
    assert_eq!(tokens(&a, s, 5), ["let", "const", "if", "const"]);
    assert_eq!(tokens(&a, s, 3), ["foo", "prevent"]);
    assert_eq!(tokens(&a, s, 4), ["t", "abc", "bar", "baz", "call"]);
    assert_eq!(tokens(&a, s, 2), ["'你好'", "\"save()\""]);
    let s = "foo\u{301}bar() a\u{200c}let() a\u{301}-const() if-else $export= @foo= :x.y= skip ()";
    let a = Vue.analyze(s);
    assert_eq!(tokens(&a, s, 4), ["foo\u{301}bar", "a\u{200c}let", "skip"]);
    assert_eq!(tokens(&a, s, 5), ["const", "if", "else", "export"]);
    assert_eq!(tokens(&a, s, 3), ["@foo", "y"]);
}

#[test]
fn vue_unclosed_comment_does_not_hide_tokens_or_the_next_line() {
    let s = "<!--= <!--let x=6\n<!-- yes --> <tag :key=\"b\"/> // foo";
    let a = Vue.analyze(s);
    assert_eq!(tokens(&a, s, 0), ["<!-- yes -->", "// foo"]);
    assert_eq!(tokens(&a, s, 3), ["--", "x", ":key"]);
    assert_eq!(tokens(&a, s, 5), ["let"]);
    let s = format!("{} function run() {{}}\n<!-- ok -->", "<!--".repeat(64000));
    let a = Vue.analyze(&s);
    assert_eq!(tokens(&a, &s, 4), ["run"]);
    assert_eq!(tokens(&a, &s, 0), ["<!-- ok -->"]);
}

#[test]
fn sql_literals() {
    let text = r##"SeLeCt COUNT (1), CAST(.5e+2 AS DECIMAL), '中文🙂 -- SELECT ''quoted''',
  "FROM", `WHERE`, $tag$SELECT /* literal */$tag$ /* first
  SELECT second */ FROM sample # comment
-- final comment"##;
    let a = Sql.analyze(text);
    assert_eq!(tokens(&a, text, 5), ["SeLeCt", "AS", "FROM"]);
    assert_eq!(tokens(&a, text, 4), ["COUNT", "CAST"]);
    assert_eq!(tokens(&a, text, 6), ["DECIMAL"]);
    assert_eq!(tokens(&a, text, 1), ["1", ".5e+2"]);
    assert_eq!(
        tokens(&a, text, 2),
        [
            "'中文🙂 -- SELECT ''quoted'''",
            "$tag$SELECT /* literal */$tag$"
        ]
    );
    assert_eq!(
        tokens(&a, text, 0),
        [
            "/* first\n  SELECT second */",
            "# comment",
            "-- final comment"
        ]
    );
}
#[test]
fn java_declarations() {
    let text = r##"@Deprecated
public final class Example {
    /* class Fake {} */
    private static String run() { return "class"; }
    void invoke() { run(); }
}
record Result(int value) {}
interface Action { default Object next() { return Example::new; } }"##;
    let a = Java.analyze(text);
    assert_eq!(
        tokens(&a, text, 3),
        [
            "Deprecated",
            "public",
            "final",
            "private",
            "static",
            "default"
        ]
    );
    assert_eq!(
        tokens(&a, text, 6),
        ["Example", "String", "Result", "Action", "Object"]
    );
    assert_eq!(tokens(&a, text, 4), ["run", "invoke", "run", "next"]);
    assert_eq!(tokens(&a, text, 0), ["/* class Fake {} */"]);
    assert_eq!(tokens(&a, text, 2), [r#""class""#]);
}
#[test]
fn jsx_template() {
    let text = r##"class Formatter {
    static async render() { return `Value: ${this.#format(42)}`; }
    #format(value) { return String(value); }
}
const App = () => <Card title="Hello" />;"##;
    let a = Js.analyze(text);
    assert_eq!(tokens(&a, text, 6), ["Formatter", "Card"]);
    assert_eq!(tokens(&a, text, 3), ["static", "async", "title"]);
    assert_eq!(
        tokens(&a, text, 4),
        ["render", "#format", "#format", "String", "App"]
    );
    assert_eq!(tokens(&a, text, 1), ["42"]);
    assert_eq!(tokens(&a, text, 2), ["`", "Value: ", "`", r#""Hello""#]);
}
#[test]
fn typed_generic() {
    let text = r##"interface Item { id: number; }
type Items = ReadonlyArray<Item>;
class Store {
    private readonly items: Items = [];
    fetch<T>(value: T): T { return value; }
}
const value = new Store().fetch<Item>({ id: 1 });"##;
    let a = Ts.analyze(text);
    assert_eq!(tokens(&a, text, 3), ["private", "readonly"]);
    assert_eq!(tokens(&a, text, 4), ["fetch", "fetch"]);
    for (role, value) in [(5, "interface"), (6, "number"), (6, "ReadonlyArray")] {
        assert!(tokens(&a, text, role).iter().any(|s| s == value))
    }
}
#[test]
fn tsx_after_edit() {
    let text = r##"const wrap = <T,>(value: T) => <Panel title="标题">{format<T>(value)}<Icon /></Panel>;"##;
    let mut cache = ParseCache::default();
    Tsx.update(text, &mut cache);
    let changed = text.replace("Icon", "Badge");
    let text = changed.as_str();
    let a = Tsx.update(text, &mut cache);
    assert_eq!(
        tokens(&a, text, 6),
        ["T", "T", "Panel", "T", "Badge", "Panel"]
    );
    assert_eq!(tokens(&a, text, 4), ["wrap", "format"]);
    assert_eq!(tokens(&a, text, 3), ["title"]);
}

#[test]
fn visible_vue_roles() {
    let text = "const hidden = 42\n<main id=\"标题\">\nconst data = load() // refresh";
    let source = text.encode_utf16().collect::<Vec<_>>();
    let start = text.find("<main").unwrap();
    let spans = Vue.analyze(text).spans;
    let spans = spans
        .into_iter()
        .filter(|s| s[0] >= start)
        .collect::<Vec<_>>();
    assert_eq!(
        spans.iter().map(|s| s[2]).collect::<Vec<_>>(),
        [6, 3, 2, 5, 4, 0]
    );
    assert_eq!(
        spans
            .iter()
            .map(|v| String::from_utf16(&source[v[0]..v[0] + v[1]]).unwrap())
            .collect::<Vec<_>>(),
        ["<main", "id", "\"标题\"", "const", "load", "// refresh"]
    );
}
