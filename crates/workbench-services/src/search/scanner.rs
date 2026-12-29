use super::process::{Format, check, stream};
use super::*;
use serde::{
    Deserialize, Deserializer,
    de::{IgnoredAny, SeqAccess, Visitor},
};
use std::{
    process::Command,
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_millis(25);
const PRIORITY: usize = 32;
const EXPANDING: &str = concat!(
    "ßİŉǰΐΰևẖẗẘẙẚẞὐὒὔὖ",
    "ᾀᾁᾂᾃᾄᾅᾆᾇᾈᾉᾊᾋᾌᾍᾎᾏ",
    "ᾐᾑᾒᾓᾔᾕᾖᾗᾘᾙᾚᾛᾜᾝᾞᾟ",
    "ᾠᾡᾢᾣᾤᾥᾦᾧᾨᾩᾪᾫᾬᾭᾮᾯ",
    "ᾲᾳᾴᾶᾷᾼῂῃῄῆῇῌῒΐῖῗῢΰῤῦῧῲῳῴῶῷῼ",
    "ﬀﬁﬂﬃﬄﬅﬆﬓﬔﬕﬖﬗ"
);

// Unicode full-fold candidates (Unicode 17.0, status F). A candidate
// need only identify the file. Verify the complete query against its bytes.
fn candidates(pattern: &str, case: bool) -> Vec<String> {
    let first = |s: &str| s.chars().take(256).collect::<String>();
    let mut terms = vec![first(pattern)];
    if !case {
        let folded = literal::fold(pattern);
        let prefix = first(&folded);
        if prefix != terms[0] {
            terms.push(prefix);
        }
        static FOLDS: std::sync::LazyLock<Vec<(char, String)>> = std::sync::LazyLock::new(|| {
            EXPANDING
                .chars()
                .map(|c| (c, literal::fold(&c.to_string())))
                .collect()
        });
        for (c, expansion) in FOLDS.iter() {
            if folded.contains(expansion) {
                terms.push(c.to_string());
            }
        }
    }
    terms
}
fn exclusion(path: &Path) -> Option<String> {
    let path = path.to_str()?;
    let last = path.chars().last()?;
    if path.chars().any(char::is_control) || (last != ' ' && last.is_whitespace()) {
        return None;
    }
    let mut glob = String::from("!/");
    for c in path.chars() {
        if "\\*?[]{} ".contains(c) {
            glob.push('\\');
        }
        glob.push(c);
    }
    Some(glob)
}
fn relative(path: &str) -> Option<&Path> {
    let path = Path::new(path);
    let path = path.strip_prefix(".").unwrap_or(path);
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some(path)
}
fn allowed(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|dir| path.starts_with(dir))
        && path.parent().is_some_and(|p| {
            !p.iter()
                .any(|part| part == ".git" || part == "node_modules")
        })
}

#[derive(Deserialize)]
struct Record {
    #[serde(rename = "type")]
    kind: String,
    data: Data,
}
#[derive(Deserialize)]
struct Data {
    path: Option<Text>,
    lines: Option<Text>,
    line_number: Option<usize>,
    absolute_offset: Option<usize>,
    #[serde(default, deserialize_with = "first_span")]
    submatches: Option<Span>,
}
#[derive(Deserialize)]
struct Text {
    text: Option<String>,
}
#[derive(Deserialize)]
struct Span {
    start: usize,
    end: usize,
}

fn first_span<'de, D: Deserializer<'de>>(decoder: D) -> Result<Option<Span>, D::Error> {
    struct First;
    impl<'de> Visitor<'de> for First {
        type Value = Option<Span>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("ripgrep submatches")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let first = seq.next_element::<Span>()?;
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(first)
        }
    }
    decoder.deserialize_seq(First)
}

struct Sink<'a, F> {
    cancel: &'a AtomicBool,
    progress: F,
    published: usize,
    last: Option<Instant>,
    out: Results,
}
impl<F: FnMut(&Results)> Sink<'_, F> {
    fn publish(&mut self, force: bool) -> io::Result<()> {
        check(self.cancel)?;
        if self.published != self.out.hits.len()
            && (force || self.last.is_none_or(|t| t.elapsed() >= INTERVAL))
        {
            (self.progress)(&self.out);
            self.last = Some(Instant::now());
            self.published = self.out.hits.len();
        }
        check(self.cancel)
    }
    fn hit(
        &mut self,
        path: &Path,
        number: usize,
        line: &str,
        span: std::ops::Range<usize>,
        regex: bool,
        folded: bool,
    ) -> io::Result<bool> {
        if self.out.hits.len() == LIMIT {
            self.out.more = true;
            return Ok(false);
        }
        let Some(value) = line.get(span.clone()) else {
            return Ok(true);
        };
        self.out.hits.push(Hit {
            path: path.to_owned(),
            line: number,
            column: line[..span.start].encode_utf16().count(),
            width: value.encode_utf16().count(),
            snippet: snippet(line, span.start),
            regex,
            folded,
            signature: signature(value, folded),
            diagnostic: None,
        });
        self.publish(false)?;
        Ok(true)
    }
}

struct Scan<'a> {
    program: &'a Path,
    root: &'a Path,
    roots: &'a [PathBuf],
    pattern: &'a str,
    case: bool,
    cancel: &'a AtomicBool,
}
impl Scan<'_> {
    fn command(&self, paths: &[PathBuf], skipped: &HashSet<PathBuf>, regex: bool) -> Command {
        let mut cmd = Command::new(self.program);
        cmd.current_dir(self.root)
            .args([
                "--no-config",
                "--no-messages",
                "--line-buffered",
                "--no-mmap",
                "--no-encoding",
                "--no-ignore",
                "--hidden",
                "--glob",
                "!.git/",
                "--glob",
                "!node_modules/",
                "--max-filesize",
            ])
            .arg(files::MAX_TEXT.to_string())
            .arg("--threads")
            .arg(
                std::thread::available_parallelism()
                    .map_or(1, usize::from)
                    .min(6)
                    .to_string(),
            )
            .arg(if self.case {
                "--case-sensitive"
            } else {
                "--ignore-case"
            });
        if regex {
            cmd.args(["--engine", "default", "--crlf", "--json", "--max-count"])
                .arg((LIMIT + 1).to_string())
                .arg("--regexp")
                .arg(self.pattern);
        } else {
            cmd.args([
                "--count",
                "--max-count",
                "1",
                "--with-filename",
                "--null",
                "--fixed-strings",
            ]);
            for term in candidates(self.pattern, self.case) {
                cmd.arg("--regexp").arg(term);
            }
        }
        for path in skipped {
            if let Some(glob) = exclusion(path) {
                cmd.arg("--glob").arg(glob);
            }
        }
        cmd.arg("--");
        for path in paths {
            cmd.arg(Path::new(".").join(path));
        }
        cmd
    }
    fn literal<F: FnMut(&Results)>(
        &self,
        priority: &[PathBuf],
        sink: &mut Sink<F>,
    ) -> io::Result<()> {
        let mut checked = HashSet::new();
        let mut folded = (!self.case).then(|| literal::Folded::new(self.pattern));
        let prefix = folded.as_ref().and_then(literal::Folded::ascii_prefix);
        let mut bytes = Vec::new();
        let mut scan = |path: &Path, preferred: bool, sink: &mut Sink<F>| -> io::Result<bool> {
            check(self.cancel)?;
            let Ok(raw) = files::search_text(self.root, path, preferred, &mut bytes) else {
                return Ok(false);
            };
            let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
            if self.case && !text.contains(self.pattern)
                || prefix
                    .as_ref()
                    .is_some_and(|p| text.is_ascii() && !p.is_match(text))
            {
                return Ok(true);
            }
            for (i, (_, line)) in lines(text, false).enumerate() {
                if i % 128 == 0 {
                    check(self.cancel)?;
                }
                let found = if let Some(m) = folded.as_mut() {
                    m.find(line)
                } else {
                    line.find(self.pattern)
                        .map(|pos| pos..pos + self.pattern.len())
                };
                if let Some(span) = found
                    && !sink.hit(path, i + 1, line, span, false, !self.case)?
                {
                    break;
                }
            }
            Ok(true)
        };
        let deadline = Instant::now() + INTERVAL;
        for path in priority {
            if !checked.is_empty() && Instant::now() >= deadline {
                break;
            }
            if scan(path, true, sink)? {
                checked.insert(path.clone());
            }
            if sink.out.more {
                return Ok(());
            }
        }
        sink.publish(true)?;
        sink.last = None;
        let cmd = self.command(self.roots, &checked, false);
        stream(cmd, Format::Count, self.cancel, |record| {
            let Some(end) = record.iter().position(|&v| v == 0) else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "无效的搜索路径记录",
                ));
            };
            if let Ok(name) = std::str::from_utf8(&record[..end])
                && let Some(path) = relative(name)
                && allowed(path, self.roots)
                && !checked.contains(path)
            {
                scan(path, false, sink)?;
            }
            Ok(!sink.out.more)
        })
    }

    fn regex(
        &self,
        paths: &[PathBuf],
        skipped: &HashSet<PathBuf>,
        sink: &mut Sink<impl FnMut(&Results)>,
    ) -> io::Result<()> {
        let mut bytes = Vec::new();
        let mut current: Option<PathBuf> = None;
        let mut valid = false;
        let cmd = self.command(paths, skipped, true);
        stream(cmd, Format::Json, self.cancel, |record| {
            let event = serde_json::from_slice::<Record>(record)?;
            if event.kind != "match" {
                return Ok(true);
            }
            let data = event.data;
            let (Some(file), Some(line), Some(span), Some(number), Some(offset)) = (
                data.path.and_then(|p| p.text),
                data.lines.and_then(|l| l.text),
                data.submatches,
                data.line_number,
                data.absolute_offset,
            ) else {
                return Ok(true);
            };
            let Some(path) = relative(&file) else {
                return Ok(true);
            };
            if !allowed(path, self.roots) || skipped.contains(path) || number == 0 {
                return Ok(true);
            }
            if current.as_deref() != Some(path) {
                valid = files::search_text(self.root, path, true, &mut bytes).is_ok();
                current = Some(path.to_owned());
            }
            // A record can predate an atomic file replacement. Only use a
            // line that actually occurs at this byte offset in a readable
            // UTF-8 document. rg counts through the BOM-stripped text.
            let src = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
            if !valid
                || !src
                    .get(offset..)
                    .is_some_and(|s| s.starts_with(line.as_bytes()))
            {
                return Ok(true);
            }
            sink.hit(path, number, &line, span.start..span.end, true, false)
        })
    }
}

pub(super) fn run(
    program: &Path,
    root: &Path,
    query: &Query,
    recent: &[PathBuf],
    cancel: &AtomicBool,
    progress: impl FnMut(&Results),
) -> io::Result<Results> {
    let pattern = if query.regex {
        query.pattern.as_str()
    } else {
        query.pattern.trim()
    };
    if pattern.is_empty()
        || pattern.contains(['\n', '\0'])
        || (!query.regex && pattern.len() > files::MAX_TEXT * 3)
    {
        return Ok(Results::default());
    }
    check(cancel)?;
    if !program.is_absolute() || !program.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "缺少项目搜索程序。",
        ));
    }
    let roots = search_roots(root, &query.folder, &scope_parts(&query.folder), cancel)?;
    if roots.is_empty() {
        return Ok(Results::default());
    }
    let mut seen = HashSet::new();
    let priority = recent
        .iter()
        .take(PRIORITY)
        .filter(|path| {
            allowed(path, &roots)
                && seen.insert(*path)
                && files::checked(root, path)
                    .and_then(|p| p.symlink_metadata())
                    .is_ok_and(|m| m.is_file() && m.len() <= files::MAX_TEXT as u64)
        })
        .cloned()
        .collect::<Vec<_>>();
    let scan = Scan {
        root,
        program,
        roots: &roots,
        pattern,
        case: query.case,
        cancel,
    };
    let mut sink = Sink {
        cancel,
        progress,
        out: Results::default(),
        last: None,
        published: 0,
    };
    if query.regex {
        if !priority.is_empty() {
            scan.regex(&priority, &HashSet::new(), &mut sink)?;
            if sink.out.more {
                return Ok(sink.out);
            }
            sink.publish(true)?;
            sink.last = None;
        }
        scan.regex(&roots, &priority.into_iter().collect(), &mut sink)?;
    } else {
        scan.literal(&priority, &mut sink)?;
    }
    check(cancel)?;
    Ok(sink.out)
}
