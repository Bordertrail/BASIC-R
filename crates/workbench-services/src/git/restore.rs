use super::*;
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader},
    sync::Arc,
};

/// The modal and the underlying workbench share the exact preview that
/// produced this review. Only the service can supply a patch or fingerprint.
#[derive(Debug, PartialEq, Eq)]
pub struct RestoreReview {
    root: PathBuf,
    branch: Option<String>,
    head: Option<String>,
    preview: Arc<Preview>,
    text: String,
    hunk: Option<usize>,
    patch: Option<Vec<u8>>,
    fingerprint: [u8; 32],
}
impl RestoreReview {
    pub fn preview(&self) -> &Arc<Preview> {
        &self.preview
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn hunk(&self) -> Option<usize> {
        self.hunk
    }
    pub fn affects(&self, path: &Path) -> bool {
        let path = if path.starts_with(&self.root) {
            path.to_owned()
        } else {
            // macOS may expose the same folder via /var and /private/var.
            // Resolve only the directory, since the selected path can be deleted.
            let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
                return false;
            };
            let Ok(parent) = parent.canonicalize() else {
                return false;
            };
            parent.join(name)
        };
        path.strip_prefix(&self.root)
            .is_ok_and(|relative| self.preview.change.affects_document(relative))
    }
}

#[derive(Default)]
struct Diff {
    prefix: Vec<u8>,
    digest: [u8; 32],
    review: Option<String>,
}
impl Diff {
    fn read(input: impl Read, full_review: Option<bool>) -> Result<Self> {
        let mut reader = BufReader::with_capacity(64 * 1024, input);
        let mut prefix = Vec::new();
        let mut digest = Sha256::new();
        let mut consume = |bytes: &[u8]| {
            digest.update(bytes);
            let remaining = PREVIEW + 1 - prefix.len();
            prefix.extend_from_slice(&bytes[..bytes.len().min(remaining)]);
        };
        let review = if let Some(english) = full_review {
            // Do not retain or display base85-encoded binary patches. The
            // digest includes the original bytes, including skipped lines.
            let mut bytes = Vec::new();
            let mut binary = false;
            loop {
                // Append directly to the review. A minified file can be one
                // very long line and should not need a second full-size Vec.
                let start = bytes.len();
                if reader.read_until(b'\n', &mut bytes)? == 0 {
                    break;
                }
                let line = &bytes[start..];
                consume(line);
                if binary && line.starts_with(b"diff --git ") {
                    binary = false;
                }
                if binary {
                    bytes.truncate(start);
                } else if line.strip_suffix(b"\n").unwrap_or(line) == b"GIT binary patch" {
                    let label = if english {
                        "Binary content differs\n"
                    } else {
                        "二进制内容存在差异\n"
                    };
                    bytes.truncate(start);
                    bytes.extend_from_slice(label.as_bytes());
                    binary = true;
                }
            }
            if binary {
                // The separator is only needed if another file follows.
                bytes.pop();
            }
            Some(
                String::from_utf8(bytes)
                    .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
            )
        } else {
            // Ordinary previews and the final recheck have bounded memory
            // even for a single line larger than the usual Git output limit.
            loop {
                let bytes = reader.fill_buf()?;
                if bytes.is_empty() {
                    break;
                }
                consume(bytes);
                let n = bytes.len();
                reader.consume(n);
            }
            None
        };
        Ok(Self {
            prefix,
            digest: digest.finalize().into(),
            review,
        })
    }
}

#[derive(Clone, Copy)]
enum Capture {
    Selection,
    FullReview(bool),
    Verify,
}
impl Repository {
    pub fn preview(&self, change: &Change, staged: bool) -> Result<Preview> {
        self.preview_with(change, staged, None)
    }
    pub fn preview_with(
        &self,
        change: &Change,
        staged: bool,
        token: Option<&file::ReadToken>,
    ) -> Result<Preview> {
        self.read_preview(change, staged, Capture::Selection, token)
            .map(|(preview, _)| preview)
    }
    fn read_preview(
        &self,
        change: &Change,
        staged: bool,
        capture: Capture,
        token: Option<&file::ReadToken>,
    ) -> Result<(Preview, Option<String>)> {
        if !self.status.changes.contains(change)
            || if staged {
                !change.staged()
            } else {
                !change.unstaged()
            }
        {
            return Err(stale());
        }
        let mut args = vec![
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--full-index",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--no-relative",
        ];
        if !matches!(capture, Capture::Selection) {
            args.push("--binary");
        }
        let full_review = match capture {
            Capture::FullReview(english) => Some(english),
            _ => None,
        };
        let Diff {
            prefix: raw,
            digest,
            review,
        } = if change.conflict {
            // Conflict previews display index stages, never a combined patch.
            Diff::default()
        } else {
            let accepted: &[i32] = if change.untracked {
                args.extend(["--no-index", "--", "/dev/null", &change.path]);
                &[0, 1]
            } else {
                if staged {
                    args.push("--cached");
                }
                args.push("--");
                args.extend(change.paths(staged));
                &[0]
            };
            execute_with(
                &self.root,
                &args,
                None,
                accepted,
                token,
                move |stdout| Diff::read(stdout, full_review),
                |diff| &diff.prefix,
            )?
            .0
        };
        let file::FileDiff {
            mut text,
            truncated,
        } = file::FileDiff::from_bytes(&raw);
        if truncated {
            text.push_str("\n… 差异预览已截断");
        }
        Ok((
            Preview {
                file_exists: self.root.join(&change.path).exists(),
                sides: change
                    .conflict
                    .then(|| self.preview_versions(&change.path, token))
                    .transpose()?,
                change: change.clone(),
                staged,
                text,
                truncated,
                raw,
                digest,
            },
            review,
        ))
    }

    fn restorable(&self, path: &str) -> Option<&Change> {
        self.status
            .changes
            .iter()
            .find(|change| change.path == path && change.restorable())
    }

    /// An entire file may have changed since selection. Show exactly what
    /// would now be discarded. A previously selected hunk, however, must
    /// match its original full patch, including the index and header.
    pub fn review_restore(
        &self,
        original: &Preview,
        hunk: Option<usize>,
        english: bool,
    ) -> Result<RestoreReview> {
        if original.staged || !original.change.restorable() {
            return Err(Issue::NoRestore.error());
        }
        let now = self.ensure_current()?;
        let change = now
            .restorable(&original.change.path)
            .ok_or_else(|| Issue::NoRestore.error())?;
        let capture = if hunk.is_none() {
            Capture::FullReview(english)
        } else {
            Capture::Verify
        };
        let (fresh, full) = now.read_preview(change, false, capture, None)?;
        let fingerprint = fresh.digest;
        // The change list uses Git's normal binary summary, even when
        // cancelling a review. Do not put encoded bytes into a text pane.
        let fresh = if fresh.text.contains("\nGIT binary patch\n") {
            let normal = now.preview(change, false)?;
            if normal
                .text
                .lines()
                .filter(|line| line.starts_with("index "))
                .ne(fresh.text.lines().filter(|line| line.starts_with("index ")))
            {
                return Err(Issue::RestoreChanged.error());
            }
            normal
        } else {
            fresh
        };
        if fresh.raw.is_empty() {
            return Err(Issue::NoRestore.error());
        }
        let (text, patch, hunk) = if let Some(index) = hunk {
            let patch = original
                .patch(index)
                .map_err(|_| Issue::RestoreChanged.error())?;
            let found = fresh
                .matching_patch(&patch)
                .ok_or_else(|| Issue::RestoreChanged.error())?;
            (
                fresh.excerpt(Some(found)).to_owned(),
                Some(patch),
                Some(found),
            )
        } else {
            (full.ok_or_else(|| Issue::NoRestore.error())?, None, None)
        };
        Ok(RestoreReview {
            root: now.root,
            branch: now.status.branch,
            head: now.status.oid,
            preview: Arc::new(fresh),
            fingerprint,
            text,
            hunk,
            patch,
        })
    }

    pub fn restore_reviewed(&self, review: &RestoreReview) -> Result<()> {
        let changed = || Issue::RestoreChanged.error();
        if self.root != review.root
            || self.status.oid != review.head
            || self.status.branch != review.branch
        {
            return Err(changed());
        }
        let now = Self::open(&self.root)?.ok_or_else(changed)?;
        let old = &review.preview.change;
        let fresh = now.restorable(&old.path).ok_or_else(changed)?;
        if now.root != review.root
            || now.status.branch != review.branch
            || now.status.oid != review.head
            || fresh.paths(false) != old.paths(false)
            || now
                .read_preview(fresh, false, Capture::Verify, None)?
                .0
                .digest
                != review.fingerprint
        {
            return Err(changed());
        }
        if let Some(patch) = &review.patch {
            run(
                &now.root,
                &["apply", "--reverse", "--whitespace=nowarn", "-"],
                Some(patch),
                &[0],
            )?;
        } else {
            let mut args = vec!["restore", "--worktree", "--"];
            args.extend(fresh.paths(false));
            git(&now.root, &args)?;
        }
        Ok(())
    }
}

#[test]
fn binary_filter_resumes_at_the_next_file_and_never_translates_user_text() {
    let bytes=b"diff --git a/a b/a\nGIT binary patch\nliteral 3\npacked\n\ndiff --git a/b b/b\n@@ -0,0 +1 @@\n+GIT binary patch\n+Binary content differs\n";
    let text = Diff::read(&bytes[..], Some(false)).unwrap();
    let verification = Diff::read(&bytes[..], None).unwrap();
    assert_eq!(text.digest, verification.digest);
    assert_eq!(text.prefix, bytes);
    assert_eq!(
        text.review.as_deref(),
        Some(
            "diff --git a/a b/a\n二进制内容存在差异\ndiff --git a/b b/b\n@@ -0,0 +1 @@\n+GIT binary patch\n+Binary content differs\n"
        )
    );
}

#[test]
fn final_binary_patch_has_no_extra_newline_and_keeps_full_identity() {
    let raw = b"diff --git a/x b/x\nGIT binary patch\nliteral 1\nX\n";
    let found = Diff::read(&raw[..], Some(true)).unwrap();
    assert_eq!(
        found.review.as_deref(),
        Some("diff --git a/x b/x\nBinary content differs")
    );
    assert_eq!(found.digest, Diff::read(&raw[..], None).unwrap().digest);
    let mut other = raw.to_vec();
    other.extend_from_slice(b"changed payload");
    let changed = Diff::read(&other[..], Some(true)).unwrap();
    assert_eq!(changed.review, found.review);
    assert_ne!(changed.digest, found.digest);
}
