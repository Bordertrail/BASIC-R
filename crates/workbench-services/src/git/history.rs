use super::*;
use crate::collation::Needle;

#[derive(Clone, Debug, Default)]
pub struct History {
    pub entries: Vec<Revision>,
    pub more: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Revision {
    pub id: String,
    pub author: String,
    pub date: String,
    pub subject: String,
    pub refs: String,
    pub graph: Vec<Vec<Run>>,
    pub stash: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub lane: Option<usize>,
}
impl History {
    pub fn query(text: &str) -> &str {
        crate::collation::trim(text)
    }
}

fn graph(line: &str) -> Vec<Run> {
    if !line.is_ascii() {
        return Vec::new();
    }
    let mut runs = Vec::new();
    for (i, part) in line.split('\x1b').enumerate() {
        let (text, lane) = if i == 0 {
            (part, None)
        } else if let Some((color, text)) = part.strip_prefix('[').and_then(|p| p.split_once('m')) {
            (
                text,
                color
                    .parse::<usize>()
                    .ok()
                    .filter(|c| (31..=36).contains(c))
                    .map(|c| c - 31),
            )
        } else {
            continue;
        };
        if !text.is_empty() {
            runs.push(Run {
                text: text.into(),
                lane,
            });
        }
    }
    runs
}
use super::refs::valid_oid as valid;
// Decode fields independently. Some repositories contain a legacy encoding
// in only one field. Never turn malformed bytes into a searchable label.
fn record_fields<'a>(line: &'a [u8], query: &Needle) -> Option<[&'a str; 6]> {
    let mut fields = line.split(|b| *b == 0);
    let mut decoded = [""; 6];
    for field in &mut decoded {
        *field = std::str::from_utf8(fields.next()?).unwrap_or_default();
    }
    fields.next()?;
    (fields.next().is_none()
        && valid(decoded[1])
        && (query.is_empty() || decoded[1..].iter().any(|s| query.matches(s))))
    .then_some(decoded)
}
// Keep one record and the matching page, even if the full log is many
// times the normal command output budget. Once the next match proves
// there's another page, the process owner can stop this read-only log.
fn filter_log(
    stream: impl Read,
    query: &str,
    limit: usize,
    token: &file::ReadToken,
) -> Result<Vec<u8>> {
    use std::io::{BufRead, BufReader};
    let mut reader = BufReader::with_capacity(65536, stream);
    let mut out = vec![];
    let mut row = vec![];
    let query = Needle::new(query);
    let mut matches = 0;
    loop {
        row.clear();
        let n = reader
            .by_ref()
            .take(LIMIT as u64 + 1)
            .read_until(b'\n', &mut row)?;
        if n == 0 {
            break;
        }
        if n > LIMIT {
            return Err(Error::other("单条 Git 提交记录超过 32 MiB"));
        }
        if record_fields(&row, &query).is_some() {
            if out.len() + n > LIMIT {
                return Err(Error::other("Git 搜索结果超过 32 MiB，请缩小范围"));
            }
            out.extend_from_slice(&row);
            matches += 1;
            if matches > limit {
                token.finish_page();
                break;
            }
        }
    }
    Ok(out)
}
fn parse(bytes: &[u8], query: &str, limit: usize) -> History {
    let mut page = History::default();
    let query = Needle::new(query);
    let mut lanes = Vec::new();
    for line in bytes.split(|b| *b == b'\n').filter(|line| !line.is_empty()) {
        if !line.contains(&0) {
            if query.is_empty() {
                lanes.push(graph(std::str::from_utf8(line).unwrap_or_default()));
            }
            continue;
        }
        let Some([prefix, id, author, date, subject, refs]) = record_fields(line, &query) else {
            continue;
        };
        if page.entries.len() == limit {
            page.more = true;
            break;
        }
        if query.is_empty() {
            lanes.push(graph(prefix));
        }
        page.entries.push(Revision {
            id: id.to_string(),
            author: author.to_string(),
            date: date.to_string(),
            subject: subject.to_string(),
            refs: refs.to_string(),
            graph: std::mem::take(&mut lanes),
            stash: None,
        });
    }
    page
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RevisionAction {
    Pick,
    Revert,
    Apply,
    Drop,
}
impl Repository {
    pub fn history(&self, query: &str, limit: usize) -> Result<History> {
        self.history_with(query, limit, &file::ReadToken::default())
    }
    pub fn history_with(
        &self,
        query: &str,
        limit: usize,
        token: &file::ReadToken,
    ) -> Result<History> {
        let query = History::query(query);
        let max = format!("--max-count={}", limit.saturating_add(1));
        let mut args = vec![
            "-c",
            "log.graphColors=red,green,yellow,blue,magenta,cyan",
            "log",
            "--no-show-signature",
            "--no-notes",
            "--encoding=UTF-8",
            "--decorate=short",
            "--decorate-refs=HEAD",
            "--decorate-refs=refs/heads/*",
            "--decorate-refs=refs/remotes/*",
            "--decorate-refs=refs/tags/*",
            "--format=%x00%H%x00%an%x00%aI%x00%s%x00%D%x00",
        ];
        if query.is_empty() {
            args.extend(["--graph", "--topo-order", "--color=always", &max])
        } else {
            args.push("--no-color")
        }
        args.extend(["--branches", "--remotes", "--tags"]);
        if self.status.oid.is_some() {
            args.push("HEAD")
        }
        args.push("--");
        let bytes = if query.is_empty() {
            execute(&self.root, &args, None, &[0], Some(token), LIMIT)?
        } else {
            let needle = query.to_owned();
            let page = token.for_page();
            let reader = page.clone();
            execute_with(
                &self.root,
                &args,
                None,
                &[0],
                Some(&page),
                move |stdout| filter_log(stdout, &needle, limit, &reader),
                Vec::as_slice,
            )?
            .0
        };
        token.check()?;
        Ok(parse(&bytes, query, limit))
    }
    pub fn stashes(&self) -> Result<History> {
        self.stashes_with(None)
    }
    pub fn stashes_with(&self, token: Option<&file::ReadToken>) -> Result<History> {
        let data = value(execute(
            &self.root,
            &["stash", "list", "-z", "--format=%gd%x00%H%x00%gs"],
            None,
            &[0],
            token,
            LIMIT,
        )?)?;
        let mut entries = vec![];
        let mut fields = data.split_terminator('\0');
        while let Some(name) = fields.next() {
            let id = fields.next().filter(|id| valid(id)).ok_or_else(stale)?;
            let subject = fields.next().ok_or_else(stale)?;
            entries.push(Revision {
                id: id.into(),
                subject: subject.into(),
                stash: Some(name.into()),
                ..Default::default()
            });
        }
        Ok(History {
            entries,
            more: false,
        })
    }
    pub fn revision_paths(&self, r: &Revision) -> Result<Vec<String>> {
        self.revision_paths_with(r, None)
    }
    pub fn revision_paths_with(
        &self,
        r: &Revision,
        token: Option<&file::ReadToken>,
    ) -> Result<Vec<String>> {
        if !valid(&r.id) {
            return Err(stale());
        }
        if r.stash.is_some() {
            return Ok(Vec::new());
        }
        let paths = execute(
            &self.root,
            &[
                "show",
                "--format=",
                "--name-only",
                "-z",
                "--diff-merges=first-parent",
                &r.id,
                "--",
            ],
            None,
            &[0],
            token,
            LIMIT,
        )?;
        // The selector can only address UTF-8 names. Keep the original
        // bytes in the whole diff, never fabricate a replacement path.
        Ok(display_paths(&paths))
    }
    pub fn sync_diff(&self, r: &Revision, token: &file::ReadToken) -> Result<file::FileDiff> {
        if !valid(&r.id) || r.stash.is_some() {
            return Err(stale());
        }
        let bytes = execute(
            &self.root,
            &[
                "show",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--diff-merges=first-parent",
                "--format=",
                &r.id,
                "--",
            ],
            None,
            &[0],
            Some(token),
            PREVIEW,
        )?;
        Ok(file::FileDiff::from_bytes(&bytes))
    }
    pub fn revision_diff(&self, r: &Revision, path: Option<&str>) -> Result<String> {
        self.revision_bytes(r, path, None)
            .map(|bytes| preview_text(&bytes))
    }
    pub fn revision_preview(&self, r: &Revision, path: Option<&str>) -> Result<file::FileDiff> {
        self.revision_preview_with(r, path, None)
    }
    pub fn revision_preview_with(
        &self,
        r: &Revision,
        path: Option<&str>,
        token: Option<&file::ReadToken>,
    ) -> Result<file::FileDiff> {
        self.revision_bytes(r, path, token)
            .map(|bytes| file::FileDiff::from_bytes(&bytes))
    }
    fn revision_bytes(
        &self,
        r: &Revision,
        path: Option<&str>,
        token: Option<&file::ReadToken>,
    ) -> Result<Vec<u8>> {
        if !valid(&r.id) {
            return Err(stale());
        }
        let raw = if r.stash.is_some() {
            execute(
                &self.root,
                &[
                    "stash",
                    "show",
                    "--include-untracked",
                    "--patch",
                    "--no-color",
                    "--no-ext-diff",
                    "--no-textconv",
                    &r.id,
                ],
                None,
                &[0],
                token,
                PREVIEW,
            )?
        } else {
            let mut args = vec![
                "show",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--diff-merges=first-parent",
                "--format=fuller",
                &r.id,
                "--",
            ];
            args.extend(path);
            execute(&self.root, &args, None, &[0], token, PREVIEW)?
        };
        Ok(raw)
    }
    pub fn save_stash(&self, message: &str, untracked: bool) -> Result<()> {
        let now = self.ensure_current()?;
        let [staged, modified, new, conflicts] = self.status.counts();
        if now.index != self.index
            || now.status != self.status
            || conflicts > 0
            || (staged + modified == 0 && (!untracked || new == 0))
        {
            return Err(stale());
        }
        let mut args = vec!["stash", "push"];
        if untracked {
            args.push("--include-untracked");
        }
        args.extend(["--message", message]);
        git(&self.root, &args)?;
        Ok(())
    }
    pub fn apply_revision(&self, r: &Revision, action: RevisionAction) -> Result<()> {
        let now = self.ensure_current()?;
        if !valid(&r.id)
            || now.index != self.index
            || (!now.status.paths_complete() && action != RevisionAction::Drop)
        {
            return Err(stale());
        }
        use RevisionAction::*;
        match (action, &r.stash) {
            (Apply | Drop, Some(name)) => {
                // Apply addresses the reviewed object, so a new stash at
                // the top may renumber this entry without changing it. Drop
                // is positional and requires both the old name and object.
                if !self
                    .stashes()?
                    .entries
                    .iter()
                    .any(|s| s.id == r.id && (action == Apply || s.stash.as_ref() == Some(name)))
                {
                    return Err(Issue::StashListChanged.error());
                }
                if action == Drop {
                    git(&self.root, &["stash", "drop", "--", name])?;
                } else {
                    git(&self.root, &["stash", "apply", "--", &r.id])?;
                }
            }
            (Pick | Revert, None) => {
                if self.operation()?.is_some() {
                    return Err(stale());
                }
                git(
                    &self.root,
                    &[
                        if action == Pick {
                            "cherry-pick"
                        } else {
                            "revert"
                        },
                        "--no-edit",
                        &r.id,
                    ],
                )?;
            }
            _ => return Err(stale()),
        }
        Ok(())
    }
}

impl Repository {
    pub fn returning(&self, restored: &[String]) -> Result<Vec<Revision>> {
        self.ensure_current()?;
        let Some(branch) = self.status.branch.as_ref() else {
            return Ok(vec![]);
        };
        let mut seen = restored
            .iter()
            .cloned()
            .collect::<std::collections::HashSet<_>>();
        let prefixes = [
            format!("On {branch}: Ghostty branch switch to "),
            format!("On {branch}: Before switching to "),
        ];
        Ok(self
            .stashes()?
            .entries
            .into_iter()
            .filter(|r| {
                prefixes.iter().any(|p| r.subject.starts_with(p)) && seen.insert(r.id.clone())
            })
            .collect())
    }
    pub fn original_index(&self, rev: &Revision) -> Result<String> {
        self.original_index_bytes(rev).map(|raw| preview_text(&raw))
    }
    pub fn stash_preview(&self, rev: &Revision, staged: bool) -> Result<file::FileDiff> {
        if rev.stash.is_none() {
            return Err(stale());
        }
        if staged {
            return self
                .original_index_bytes(rev)
                .map(|raw| file::FileDiff::from_bytes(&raw));
        }
        self.revision_preview(rev, None)
    }
    fn original_index_bytes(&self, rev: &Revision) -> Result<Vec<u8>> {
        if rev.stash.is_none() || !valid(&rev.id) {
            return Err(stale());
        }
        execute(
            &self.root,
            &[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--full-index",
                &format!("{}^1", rev.id),
                &format!("{}^2", rev.id),
                "--",
            ],
            None,
            &[0],
            None,
            PREVIEW,
        )
    }
    pub fn apply_returning(&self, rev: &Revision, index: bool) -> Result<()> {
        if !valid(&rev.id) || !self.returning(&[])?.iter().any(|r| r.id == rev.id) {
            return Err(Issue::ReturningStashChanged.error());
        }
        let (now, _) = self.switching_state().map_err(|err| {
            if matches!(Issue::from_error(&err), Some(Issue::SwitchBusy)) {
                Issue::ReturningStashDirty.error()
            } else {
                err
            }
        })?;
        if now.branch != self.status.branch || now.oid != self.status.oid || !now.is_clean() {
            return Err(Issue::ReturningStashDirty.error());
        }
        git(
            &self.root,
            &[
                "stash",
                "apply",
                if index { "--index" } else { "--no-index" },
                "--",
                &rev.id,
            ],
        )?;
        Ok(())
    }
}

impl Repository {
    /// Rebase a pending working-tree operation on a single confirmed editor
    /// save. Never silently accept another checkout, new staged data, changed
    /// sibling entries, a moved worktree or a second save over the draft.
    pub fn after_editor_save(
        &self,
        workspace: &std::path::Path,
        saved: &crate::files::Document,
    ) -> Result<Self> {
        let now = self.ensure_current()?;
        if now.index != self.index || now.in_progress != self.in_progress {
            return Err(stale());
        }
        let file = workspace.join(&saved.path);
        let matches = |change: &Change| self.root.join(&change.path) == file;
        let mut expected = self.status.clone();
        let mut actual = now.status.clone();
        expected.changes.retain(|c| !matches(c));
        actual.changes.retain(|c| !matches(c));
        if actual != expected
            || !saved.same_baseline(&crate::files::Document::read(workspace, &saved.path)?)
        {
            return Err(stale());
        }
        Ok(now)
    }
}

#[cfg(test)]
mod history_parity {
    use super::*;
    fn record(id: &str, graph: &str, subject: &str, refs: &str) -> String {
        format!(
            "{graph}\0{}\0岑 Test\0{}\0{subject}\0{refs}\0\n",
            id.repeat(40),
            "2026-11-22T00:00:00+08:00"
        )
    }
    #[test]
    fn matches_after_normal_output_limit_and_retains_only_requested_page() {
        struct Lines {
            remaining: usize,
            row: Vec<u8>,
            pos: usize,
        }
        impl Read for Lines {
            fn read(&mut self, out: &mut [u8]) -> Result<usize> {
                if self.remaining == 0 {
                    return Ok(0);
                }
                let n = out.len().min(self.row.len() - self.pos);
                out[..n].copy_from_slice(&self.row[self.pos..self.pos + n]);
                self.pos += n;
                if self.pos == self.row.len() {
                    self.remaining -= 1;
                    self.pos = 0;
                }
                Ok(n)
            }
        }
        let row = record("a", "", "ignored", "").into_bytes();
        let input = Lines {
            remaining: LIMIT / row.len() + 1,
            row,
            pos: 0,
        };
        let matches = record("b", "", "late 提交", "")
            + &record("c", "", "late 提交", "")
            + &record("d", "", "late 提交", "");
        let filtered = filter_log(
            input.chain(matches.as_bytes()),
            "LATe",
            1,
            &file::ReadToken::default(),
        )
        .unwrap();
        assert_eq!(filtered.split(|&c| c == b'\n').count(), 3);
        let page = parse(&filtered, "late", 1);
        assert!(page.more && page.entries.len() == 1 && page.entries[0].id == "b".repeat(40));
    }
    #[test]
    fn filtered_page_stops_before_the_tail_without_cancelling_sibling_reads() {
        struct Unread;
        impl Read for Unread {
            fn read(&mut self, _: &mut [u8]) -> Result<usize> {
                panic!("read past the requested page")
            }
        }
        let bytes = record("b", "", "matches", "") + &record("c", "", "matches", "");
        let token = file::ReadToken::default();
        let page = token.for_page();
        let out = filter_log(bytes.as_bytes().chain(Unread), "matches", 1, &page).unwrap();
        assert_eq!(out, bytes.as_bytes());
        assert!(page.page_ready() && !token.page_ready() && !token.cancelled());
        token.cancel();
        assert!(page.cancelled());
    }
    #[test]
    fn merge_connectors_and_page_order() {
        let data = record("a", "*   ", "Merge feature", "HEAD -> main, origin/main")
            + "\x1b[31m|\x1b[m\x1b[32m\\\x1b[m  \n"
            + &record("b", "\x1b[31m|\x1b[m * ", "功能", "feature, tag: v2.0")
            + &record("c", "* \x1b[32m|\x1b[m ", "Update main", "");
        let first = parse(data.as_bytes(), "", 1);
        let full = parse(data.as_bytes(), "", 3);
        assert!(first.more && !full.more);
        assert_eq!(first.entries, full.entries[..1]);
        assert_eq!(
            full.entries
                .iter()
                .map(|r| r.subject.as_str())
                .collect::<Vec<_>>(),
            ["Merge feature", "功能", "Update main"]
        );
        assert_eq!(full.entries[0].refs, "HEAD -> main, origin/main");
        assert_eq!(full.entries[1].refs, "feature, tag: v2.0");
        let connector = &full.entries[1].graph[0];
        assert_eq!(
            connector
                .iter()
                .map(|r| r.text.as_str())
                .collect::<String>(),
            "|\\  "
        );
        assert_eq!(
            connector.iter().map(|r| r.lane).collect::<Vec<_>>(),
            [Some(0), Some(1), None]
        );
        assert_eq!(
            full.entries
                .iter()
                .flat_map(|r| &r.graph)
                .map(|line| line.iter().map(|r| r.text.len()).sum::<usize>())
                .max(),
            Some(4)
        );
    }
    #[test]
    fn history_skips_blank_lines_and_decodes_independent_fields() {
        assert_eq!(History::query("\u{200b}\t　\n"), "");
        assert_eq!(History::query(" \u{200b}文😀\n "), "文😀");
        let mut data = format!(
            "\n\nbroken\0id\0bad\n\n|  \n\n{}",
            record("a", "甲", "msg", "tag: 中文")
        )
        .into_bytes();
        let i = data.windows(3).position(|s| s == b"msg").unwrap();
        data[i + 1] = 255;
        let page = parse(&data, "", 100);
        assert_eq!(page.entries.len(), 1);
        let r = &page.entries[0];
        assert_eq!(r.graph.len(), 2);
        assert_eq!(r.graph[0][0].text, "|  ");
        assert!(r.graph[1].is_empty());
        assert!(r.subject.is_empty());
        assert_eq!(r.refs, "tag: 中文");
        assert_eq!(r.author, "岑 Test");
        assert!(
            filter_log(data.as_slice(), "�", 1, &file::ReadToken::default())
                .unwrap()
                .is_empty()
        );
        let matched = filter_log(data.as_slice(), "中文", 1, &file::ReadToken::default()).unwrap();
        assert_eq!(parse(&matched, "中文", 1).entries.len(), 1);
        assert!(record_fields(b"x\0bad\0a\0b\0c\0d\0", &Needle::new("")).is_none());
    }
    #[test]
    fn query_older_refs_hash_author_subject() {
        let data = record("a", "", "Merge feature", "HEAD -> main")
            + &record("b", "", "修正登录", "tag: v2.0");
        for query in ["v2.0", "修正", "BBBBBBBB"] {
            let page = parse(data.as_bytes(), query, 1);
            assert_eq!(page.entries.len(), 1);
            assert_eq!(page.entries[0].subject, "修正登录");
            assert!(page.entries[0].graph.is_empty() && !page.more);
        }
        let page = parse(data.as_bytes(), "岑", 1);
        assert!(page.entries.len() == 1 && page.more);
    }
}
