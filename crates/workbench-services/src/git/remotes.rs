use super::*;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub fetch: Vec<String>,
    pub push: Vec<String>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Add,
    Rename,
    Fetch,
    Push,
    Reset,
    Remove,
}
fn validate_url(url: &str) -> Result<()> {
    if crate::collation::trim(url).is_empty()
        || url
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err(Issue::RemoteUrl.error());
    }
    Ok(())
}
impl Repository {
    pub(super) fn config_values(&self, key: &str, local: bool) -> Result<Vec<String>> {
        let mut args = vec!["config"];
        if local {
            args.push("--local");
        }
        args.extend(["--null", "--get-all", key]);
        let data = run(&self.root, &args, None, &[0, 1])?;
        Ok(std::str::from_utf8(&data)
            .map_err(|_| Issue::RemoteEncoding.error())?
            .split_terminator('\0')
            .map(str::to_string)
            .collect())
    }
    fn remote(&self, name: &str) -> Result<Remote> {
        Ok(Remote {
            name: name.into(),
            fetch: self.config_values(&format!("remote.{name}.url"), false)?,
            push: self.config_values(&format!("remote.{name}.pushurl"), false)?,
        })
    }
    pub fn configured_remotes(&self) -> Result<Vec<Remote>> {
        use std::collections::HashMap;
        let names = self.remotes()?;
        if names.is_empty() {
            return Ok(vec![]);
        }
        // One config pass instead of two subprocesses for every row.
        // --null separates records, the first LF separates key and value.
        // Keep embedded newlines and repeated entries exactly as configured.
        let entries = run(
            &self.root,
            &[
                "config",
                "--null",
                "--get-regexp",
                r"^remote\..*\.(url|pushurl)$",
            ],
            None,
            &[0, 1],
        )?;
        let values = std::str::from_utf8(&entries).map_err(|_| Issue::RemoteEncoding.error())?;
        let mut urls: HashMap<&str, [Vec<String>; 2]> = HashMap::new();
        for record in values.split_terminator('\0') {
            let (key, url) = record.split_once('\n').unwrap_or((record, ""));
            let Some((name, kind)) = key.strip_prefix("remote.").and_then(|k| k.rsplit_once('.'))
            else {
                return Err(Issue::RemoteEncoding.error());
            };
            let index = usize::from(kind == "pushurl");
            urls.entry(name).or_default()[index].push(url.to_owned());
        }
        Ok(names
            .into_iter()
            .map(|name| {
                let [fetch, push] = urls.remove(name.as_str()).unwrap_or_default();
                Remote { name, fetch, push }
            })
            .collect())
    }
    pub fn edit_remote(
        &self,
        edit: Edit,
        previous: Option<&Remote>,
        name: &str,
        url: &str,
    ) -> Result<()> {
        use Edit::*;
        if matches!(edit, Add | Rename) {
            if name.is_empty() || name.starts_with('-') || name.chars().any(char::is_control) {
                return Err(Issue::RemoteName.error());
            }
            git(
                &self.root,
                &["check-ref-format", &format!("refs/remotes/{name}/branch")],
            )?;
        }
        if matches!(edit, Add | Fetch | Push) {
            validate_url(url)?;
        }
        if edit == Add {
            git(&self.root, &["remote", "add", "--", name, url])?;
            return Ok(());
        }
        let old = previous.ok_or_else(stale)?;
        if !self.remotes()?.contains(&old.name) || self.remote(&old.name)? != *old {
            return Err(Issue::RemoteChanged.error());
        }
        let args = match edit {
            Rename => vec!["remote", "rename", "--", &old.name, name],
            Remove => vec!["remote", "remove", "--", &old.name],
            Fetch | Push | Reset => {
                let (field, urls) = if edit == Fetch {
                    ("url", &old.fetch)
                } else {
                    ("pushurl", &old.push)
                };
                let key = format!("remote.{}.{field}", old.name);
                let inherited = self.config_values(&key, true)? != *urls;
                if edit == Reset && (inherited || urls.len() != 1) {
                    return Err(Issue::PushOverride.error());
                }
                if inherited || urls.first().is_some_and(|first| urls[1..].contains(first)) {
                    return Err(Issue::SharedUrl.error());
                }
                match (edit, urls.as_slice()) {
                    (Reset, [only]) => git(
                        &self.root,
                        &[
                            "config",
                            "--local",
                            "--fixed-value",
                            "--unset-all",
                            &key,
                            only,
                        ],
                    )?,
                    (Reset, _) => return Err(Issue::PushOverride.error()),
                    (_, []) => git(&self.root, &["config", "--local", "--add", &key, url])?,
                    (_, [primary, ..]) => git(
                        &self.root,
                        &[
                            "config",
                            "--local",
                            "--fixed-value",
                            "--replace-all",
                            &key,
                            url,
                            primary,
                        ],
                    )?,
                };
                return Ok(());
            }
            Add => unreachable!(),
        };
        git(&self.root, &args)?;
        Ok(())
    }
}

#[test]
fn remote_list_matches_individual_queries_with_includes_and_multiline_values() -> Result<()> {
    let project = super::tests::project();
    let root = project.path();
    let mut config = String::new();
    for n in 0..50 {
        config.push_str(&format!("[Remote \"mirror.{n:02}/仓库\"]\n    URL = ./地址/{n} path\n    pushURL = ./push/{n}\n    pushurl = ./push/{n}/two\n    url = ./one\\nsecond\n"));
    }
    config.push_str("[remote \"extra\"]\n    fetch = +refs/heads/*:refs/remotes/extra/*\n");
    std::fs::write(root.join(".git/extra-remotes"), &config)?;
    git(
        root,
        &["config", "--local", "include.path", "extra-remotes"],
    )?;
    git(
        root,
        &[
            "config",
            "--local",
            "--add",
            "remote.mirror.09/仓库.url",
            "last",
        ],
    )?;
    let repo = Repository::open(root)?.unwrap();
    let start = std::time::Instant::now();
    let all = repo.configured_remotes()?;
    let batch = start.elapsed();
    assert_eq!(all.len(), 51);
    let start = std::time::Instant::now();
    let one_by_one = repo
        .remotes()?
        .into_iter()
        .map(|name| repo.remote(&name))
        .collect::<Result<Vec<_>>>()?;
    eprintln!(
        "Remote list count={} batch={batch:?} individual={:?}",
        all.len(),
        start.elapsed()
    );
    assert_eq!(all, one_by_one);
    Ok(())
}
