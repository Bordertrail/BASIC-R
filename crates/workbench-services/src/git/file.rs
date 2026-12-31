use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default, Clone)]
pub struct ReadToken {
    cancelled: Arc<AtomicBool>,
    page: Option<Arc<AtomicBool>>,
}
impl ReadToken {
    // Completion is local to one stdout reader. A caller may reuse its
    // cancellation token for subsequent lookups and previews.
    pub(super) fn for_page(&self) -> Self {
        Self {
            cancelled: self.cancelled.clone(),
            page: Some(Arc::default()),
        }
    }
    pub(super) fn finish_page(&self) {
        if let Some(done) = &self.page {
            done.store(true, Ordering::Release)
        }
    }
    pub(super) fn page_ready(&self) -> bool {
        self.page
            .as_ref()
            .is_some_and(|done| done.load(Ordering::Acquire))
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release)
    }
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
    pub(super) fn check(&self) -> Result<()> {
        if self.cancelled() {
            Err(std::io::ErrorKind::Interrupted.into())
        } else {
            Ok(())
        }
    }
}
#[derive(Default)]
pub struct FileDiff {
    pub text: String,
    pub truncated: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    root: PathBuf,
    pub path: String,
}
#[derive(Clone, Debug)]
pub struct Entry {
    pub commit: Revision,
    pub paths: Vec<String>,
}
#[derive(Clone, Debug)]
pub enum Attribution {
    None,
    Uncommitted,
    Commit(Revision),
}
// Git -z emits one empty field before each commit. The first four metadata
// fields may themselves be empty, and file names may contain line breaks.
fn parse_record(bytes: &[u8]) -> Result<Entry> {
    let text = std::str::from_utf8(bytes).map_err(Error::other)?;
    let mut fields = text.split_terminator('\0');
    if fields.next() != Some("") {
        return Err(stale());
    }
    let id = fields
        .next()
        .filter(|s| refs::valid_oid(s))
        .ok_or_else(stale)?;
    let author = fields.next().ok_or_else(stale)?;
    let date = fields.next().ok_or_else(stale)?;
    let subject = fields.next().ok_or_else(stale)?;
    let mut paths = vec![];
    while let Some(raw) = fields.next() {
        let status = raw.trim_start_matches('\n');
        let count = if status.starts_with(['R', 'C']) { 2 } else { 1 };
        for _ in 0..count {
            paths.push(
                fields
                    .next()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(stale)?
                    .to_owned(),
            );
        }
    }
    Ok(Entry {
        commit: Revision {
            id: id.into(),
            author: author.into(),
            date: date.into(),
            subject: subject.into(),
            ..Default::default()
        },
        paths,
    })
}
fn stream_records(
    stream: impl Read,
    query: &str,
    limit: usize,
    token: &ReadToken,
) -> Result<Vec<Entry>> {
    use std::io::{BufRead, BufReader};
    let mut reader = BufReader::with_capacity(65536, stream);
    let query = crate::collation::Needle::new(query);
    let mut entries = vec![];
    let mut bytes = vec![];
    let mut fields = 0;
    let mut kept = 0;
    loop {
        let n = reader
            .by_ref()
            .take((LIMIT + 1 - bytes.len()) as u64)
            .read_until(0, &mut bytes)?;
        if n == 0 || (n == 1 && bytes.last() == Some(&0) && fields >= 5) {
            token.check()?;
            if n != 0 {
                bytes.pop();
            }
            if bytes.is_empty() {
                break;
            }
            let entry = parse_record(&bytes)?;
            let c = &entry.commit;
            if query.is_empty()
                || [&c.id, &c.author, &c.subject, &entry.paths.join(" ")]
                    .iter()
                    .any(|v| query.matches(v))
            {
                kept += bytes.len();
                if kept > LIMIT {
                    return Err(Error::other("文件历史匹配结果超过 32 MiB，请缩小范围"));
                }
                entries.push(entry);
                if entries.len() >= limit {
                    token.finish_page();
                    break;
                }
            }
            if n == 0 {
                break;
            }
            bytes.clear();
            bytes.push(0);
            fields = 1;
        } else {
            if bytes.len() > LIMIT {
                return Err(Error::other("单条文件历史记录超过 32 MiB"));
            }
            fields += 1;
        }
    }
    Ok(entries)
}

impl File {
    pub fn resolve(file: &Path) -> Result<Option<Self>> {
        let file = file.canonicalize()?;
        let parent = file.parent().ok_or_else(stale)?;
        let root = match git(parent, &["rev-parse", "--show-toplevel"]) {
            Err(e) if e.to_string().contains("not a git repository") => return Ok(None),
            raw => PathBuf::from(value(raw?)?).canonicalize()?,
        };
        let path = file
            .strip_prefix(&root)
            .ok()
            .and_then(Path::to_str)
            .filter(|v| !v.is_empty())
            .ok_or_else(stale)?
            .to_string();
        Ok(Some(Self { root, path }))
    }
    fn head(&self, token: &ReadToken) -> Result<bool> {
        Ok(!execute(
            &self.root,
            &["rev-parse", "--verify", "--quiet", "HEAD"],
            None,
            &[0, 1],
            Some(token),
            LIMIT,
        )?
        .is_empty())
    }
    pub fn revisions(&self, query: &str, limit: usize) -> Result<Vec<Entry>> {
        self.revisions_with(query, limit, &ReadToken::default())
    }
    pub fn revisions_with(
        &self,
        query: &str,
        limit: usize,
        token: &ReadToken,
    ) -> Result<Vec<Entry>> {
        if !self.head(token)? {
            return Ok(vec![]);
        }
        let count = format!("--max-count={limit}");
        let mut args = vec![
            "log",
            "--encoding=UTF-8",
            "--no-show-signature",
            "--no-notes",
            "--no-color",
            "--follow",
            "--find-renames",
            "--name-status",
            "-z",
            "--format=%x00%H%x00%an%x00%aI%x00%s",
        ];
        if query.is_empty() {
            args.push(&count);
        }
        args.extend(["--", &self.path]);
        if limit == 0 {
            return Ok(vec![]);
        }
        let page = token.for_page();
        let reader_token = page.clone();
        let query = query.to_owned();
        execute_with(
            &self.root,
            &args,
            None,
            &[0],
            Some(&page),
            move |stdout| stream_records(stdout, &query, limit, &reader_token),
            |_| &[],
        )
        .map(|(data, _)| data)
    }
    pub fn diff(&self, entry: &Entry) -> Result<String> {
        let diff = self.preview(entry, &ReadToken::default())?;
        Ok(if diff.truncated {
            format!("{}\n… 差异预览已截断", diff.text)
        } else {
            diff.text
        })
    }
    pub fn preview(&self, entry: &Entry, token: &ReadToken) -> Result<FileDiff> {
        if !refs::valid_oid(&entry.commit.id) {
            return Err(stale());
        }
        let mut args = vec![
            "show",
            "--format=",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--find-renames",
            "--diff-merges=first-parent",
            &entry.commit.id,
            "--",
        ];
        args.extend(entry.paths.iter().map(String::as_str));
        let bytes = execute(&self.root, &args, None, &[0], Some(token), PREVIEW)?;
        Ok(FileDiff::from_bytes(&bytes))
    }
    pub fn blame(&self, line: usize, text: &str) -> Result<Attribution> {
        if line == 0 || text.lines().count() < line || !self.head(&ReadToken::default())? {
            return Ok(Attribution::None);
        }
        let range = format!("{line},{line}");
        let bytes = match run(
            &self.root,
            &[
                "blame",
                "--encoding=UTF-8",
                "--line-porcelain",
                "-L",
                &range,
                "--contents",
                "-",
                "--",
                &self.path,
            ],
            Some(text.as_bytes()),
            &[0],
        ) {
            Err(e) if e.to_string().contains("no such path") => return Ok(Attribution::None),
            raw => raw?,
        };
        let raw = String::from_utf8_lossy(&bytes);
        let id = raw
            .split_whitespace()
            .next()
            .filter(|v| refs::valid_oid(v))
            .ok_or_else(stale)?;
        if id.bytes().all(|b| b == b'0') {
            return Ok(Attribution::Uncommitted);
        }
        let get = |prefix: &str| {
            raw.lines()
                .find_map(|line| line.strip_prefix(prefix))
                .unwrap_or_default()
                .to_string()
        };
        Ok(Attribution::Commit(Revision {
            id: id.into(),
            author: get("author "),
            subject: get("summary "),
            date: get("author-time "),
            ..Default::default()
        }))
    }
}

impl FileDiff {
    pub(super) fn from_bytes(bytes: &[u8]) -> Self {
        // Git readers keep only one extra byte. It can be a continuation
        // byte, so decoding even that extra byte can invent a replacement
        // character at the cutoff. Discard only the incomplete final scalar.
        let mut prefix = &bytes[..bytes.len().min(PREVIEW)];
        if bytes.len() > PREVIEW {
            let tail = prefix.len() - 3;
            if let Some(i) = prefix[tail..].iter().rposition(|b| b & 0xc0 != 0x80)
                && let Err(error) = std::str::from_utf8(&prefix[tail + i..])
                && error.error_len().is_none()
            {
                prefix = &prefix[..tail + i];
            }
        }
        let mut text = String::from_utf8_lossy(prefix).into_owned();
        if text.contains('\0') {
            text = text.replace('\0', "�");
        }
        let truncated = bytes.len() > PREVIEW || text.len() > PREVIEW;
        text.truncate(text.floor_char_boundary(PREVIEW));
        Self { text, truncated }
    }
}
