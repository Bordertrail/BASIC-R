//! Offline oracle from the reference Swift implementations. Each gzip JSONL
//! record is a tag, synthetic input, and observed output. No project contents,
//! settings, or executable code from the old application are required.
//!
//! ProjectSQLSyntax / ProjectVueSyntax: entire UTF-16 range, palette role IDs.
//! ProjectFileColors: normalizedExtension (empty for nil).
//! ProjectWindowBackground: hex(Contrast(background).readable(foreground)).
use flate2::read::GzDecoder;
use serde::Deserialize;
use std::io::{BufRead, BufReader};
use workbench_services::{
    appearance::{Colors, display_color, parse_hex, to_hex},
    syntax::Syntax,
};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Vue,
    Sql,
    Extension,
    Color,
}

#[test]
fn reference_captures_and_colors() {
    let mut counts = [0; 4];
    let bytes = &include_bytes!("reference.jsonl.gz")[..];
    let records = BufReader::new(GzDecoder::new(bytes));
    for (index, raw) in records.lines().enumerate() {
        let line = raw.unwrap();
        let (kind, input, expected): (Kind, serde_json::Value, serde_json::Value) =
            serde_json::from_str(&line).unwrap();
        let row = index + 1;
        match kind {
            Kind::Vue | Kind::Sql => {
                let lang = if matches!(kind, Kind::Vue) {
                    counts[0] += 1;
                    Syntax::Vue
                } else {
                    counts[1] += 1;
                    Syntax::Sql
                };
                let text = input.as_str().unwrap();
                let expected: Vec<[usize; 3]> = serde_json::from_value(expected).unwrap();
                assert_eq!(lang.analyze(text).spans, expected, "row {row} {text:?}");
            }
            Kind::Extension => {
                counts[2] += 1;
                let [ext]: [String; 1] = serde_json::from_value(input).unwrap();
                assert_eq!(
                    Colors::normalize(&ext).unwrap_or_default(),
                    expected.as_str().unwrap(),
                    "row {row} {ext:?}"
                );
            }
            Kind::Color => {
                counts[3] += 1;
                let colors: [String; 2] = serde_json::from_value(input).unwrap();
                let [fg, bg] = colors.map(|s| parse_hex(&s).unwrap());
                let display = to_hex(display_color(fg, bg));
                assert_eq!(
                    format!("#{display:06X}"),
                    expected.as_str().unwrap(),
                    "row {row} {fg:06X} on {bg:06X}"
                );
            }
        }
    }
    assert_eq!(counts, [27568, 25495, 1147, 10096]);
}
