//! Read-only project command discovery. Loading a project never executes a command.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::OpenOptions,
    io::{self, Error, ErrorKind, Read},
    os::unix::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf},
};
use url::Url;

mod review;
pub use review::Review;
pub const FILENAME: &str = "basic-workspace.json";
pub const LEGACY_FILENAME: &str = ".ghostty-workspace.json";

// Only absence permits fallback. An unreadable or invalid primary file must
// never cause different service commands to be selected silently.
fn preferred<T>(
    mut read: impl FnMut(&'static str) -> io::Result<Option<T>>,
) -> (&'static str, io::Result<Option<T>>) {
    match read(FILENAME) {
        Ok(None) => (LEGACY_FILENAME, read(LEGACY_FILENAME)),
        result => (FILENAME, result),
    }
}
pub const MAX_BYTES: usize = 65536;
pub const MAX_TASKS: usize = 64;

/// Keep the selected directory alive until review finishes. An unchanged
/// pathname alone does not identify the project the user saw.
#[derive(Clone)]
pub struct ProjectFolder(std::sync::Arc<std::fs::File>);

impl ProjectFolder {
    pub fn capture(path: &Path) -> io::Result<Self> {
        if !path.is_absolute() {
            return Err(invalid("项目文件夹已不可用。"));
        }
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY)
            .open(path)
            .map(|file| Self(std::sync::Arc::new(file)))
            .map_err(|_| invalid("项目文件夹已不可用。"))
    }

    pub fn verify(&self, path: &Path) -> io::Result<()> {
        use std::os::unix::fs::MetadataExt;
        let selected = self.0.metadata()?;
        let present = Self::capture(path)?.0.metadata()?;
        if selected.dev() != present.dev() || selected.ino() != present.ino() {
            return Err(invalid("项目文件夹已不可用。"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Commands {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frontend: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    #[serde(rename = "serviceURLs", skip_serializing_if = "Option::is_none")]
    pub endpoints: Option<Endpoints>,
    #[serde(
        default,
        deserialize_with = "optional_tasks",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub tasks: Vec<Task>,
}

// BASIC decodes tasks as [ProjectWorkspaceTask]?. A generated service-only
// configuration can contain JSON null, while malformed task rows still fail.
fn optional_tasks<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Vec<Task>, D::Error> {
    Ok(Option::<Vec<Task>>::deserialize(input)?.unwrap_or_default())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Endpoints {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frontend: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Task {
    pub name: String,
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifacts: Option<Vec<String>>,
}

fn invalid(message: &str) -> Error {
    Error::new(ErrorKind::InvalidData, message)
}

// Foundation's .whitespaces includes TAB, Zs and U+200B. Newline
// characters must survive trimming so a multi-line command still fails.
pub(crate) fn single_line_trim(text: &str) -> &str {
    text.trim_matches(|ch: char| {
        matches!(ch, '\t' | '\u{200b}')
            || (ch.is_whitespace() && !ch.is_control() && !matches!(ch, '\u{2028}' | '\u{2029}'))
    })
}

fn control(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

/// Swift's String equality uses canonical Unicode equivalence. Compare keys
/// only, leaving the task's displayed spelling, paths and shell text intact.
pub fn task_key(value: &str) -> String {
    crate::collation::display_key(value)
}

pub fn validate_pair(commands: &[String; 2]) -> io::Result<[String; 2]> {
    if commands
        .iter()
        .any(|s| s.len() > MAX_BYTES || control(single_line_trim(s)))
    {
        return Err(invalid("服务命令必须是单行文本且不超过 64 KiB"));
    }
    Ok(commands.each_ref().map(|s| single_line_trim(s).to_owned()))
}
impl Commands {
    pub fn pair(&self) -> [String; 2] {
        [
            self.frontend.clone().unwrap_or_default(),
            self.backend.clone().unwrap_or_default(),
        ]
    }
    pub fn detected(
        root: &Path,
        store: Option<&crate::workspace::Store>,
        suggestions: &crate::modules::Suggestions,
    ) -> io::Result<Self> {
        let mut commands = suggestions.defaults();
        if let Some(pair) = store
            .map(|s| s.project_commands(root))
            .transpose()?
            .flatten()
        {
            [commands.frontend, commands.backend] = pair.map(|s| (!s.is_empty()).then_some(s));
        }
        Ok(commands)
    }
}
pub fn endpoint(raw: &str) -> io::Result<Url> {
    let error = || invalid("服务地址必须为本机 HTTP 或 HTTPS 地址");
    if raw.contains('\\') || control(raw) || raw.trim() != raw {
        return Err(error());
    }
    let (_, rest) = raw.split_once("://").ok_or_else(error)?;
    let authority = rest.split(['/', '?', '#']).next().ok_or_else(error)?;
    let host = if let Some((host, port)) = authority.rsplit_once(':')
        && !authority.ends_with(']')
    {
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(error());
        }
        host
    } else {
        authority
    };
    if !matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "[::1]"
    ) {
        return Err(error());
    }
    let parsed = Url::parse(raw).map_err(|_| error())?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.port_or_known_default().unwrap_or_default() == 0
    {
        return Err(error());
    }
    Ok(parsed)
}

impl Task {
    pub fn directory_in(&self, root: &Path) -> io::Result<PathBuf> {
        let relative = Path::new(self.directory.as_deref().unwrap_or("."));
        let error = || invalid("任务目录必须在项目内，且不能是符号链接");
        if relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
        {
            return Err(error());
        }
        let root = root.canonicalize()?;
        let mut path = root;
        for part in relative.components() {
            if let Component::Normal(name) = part {
                path.push(name);
                if !path.symlink_metadata()?.is_dir() {
                    return Err(error());
                }
            }
        }
        Ok(path)
    }
}

impl Commands {
    pub fn read(root: &Path) -> io::Result<Option<Self>> {
        Self::read_with_source(root).1
    }

    pub fn read_with_source(root: &Path) -> (&'static str, io::Result<Option<Self>>) {
        preferred(|name| Self::read_file(&root.join(name)))
    }

    fn read_file(path: &Path) -> io::Result<Option<Self>> {
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
            .open(path)
        {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() > MAX_BYTES as u64 {
            return Err(invalid("项目配置必须为不超过 64 KiB 的普通文件"));
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        Self::decode(&bytes).map(Some)
    }

    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        Self::parse(bytes, true)
    }
    fn parse(bytes: &[u8], require: bool) -> io::Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid("项目配置超过 64 KiB"));
        }
        // JSONDecoder accepts an initial UTF-8 BOM. Count it in the size cap.
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let mut data: Self = serde_json::from_slice(bytes).map_err(|e| {
            invalid(&format!(
                "配置格式错误，第 {} 行第 {} 列",
                e.line(),
                e.column()
            ))
        })?;
        for command in [&mut data.frontend, &mut data.backend] {
            if let Some(raw) = command {
                *raw = single_line_trim(raw).to_owned();
                if control(raw) {
                    return Err(invalid("服务命令必须是单行文本"));
                }
                if raw.is_empty() {
                    *command = None;
                }
            }
        }
        if let Some(urls) = &mut data.endpoints {
            for slot in [&mut urls.frontend, &mut urls.backend] {
                if let Some(raw) = slot {
                    if raw.is_empty() {
                        *slot = None;
                    } else {
                        endpoint(raw)?;
                    }
                }
            }
            if urls.frontend.is_none() && urls.backend.is_none() {
                data.endpoints = None;
            }
        }
        if require && data.frontend.is_none() && data.backend.is_none() && data.tasks.is_empty() {
            return Err(invalid("请提供前端、后端或任务命令"));
        }
        let mut names = HashSet::new();
        if data.tasks.len() > MAX_TASKS
            || data.tasks.iter().any(|t| {
                single_line_trim(&t.name).is_empty()
                    || single_line_trim(&t.command).is_empty()
                    || [&t.name, &t.command].iter().any(|v| control(v))
                    || t.directory.as_deref().is_some_and(control)
                    || !names.insert(task_key(&t.name))
            })
        {
            return Err(invalid("最多允许 64 个名称唯一且命令为单行的任务"));
        }
        Ok(data)
    }
}

/// TCP readiness for one explicitly configured development service. No DNS,
/// redirects, HTTP requests, or process lookup by port.
pub fn accepts_connections(raw: &str) -> io::Result<bool> {
    use std::{
        net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream},
        time::Duration,
    };
    let url = endpoint(raw)?;
    let v4 = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let v6 = IpAddr::V6(Ipv6Addr::LOCALHOST);
    let hosts: &[IpAddr] = match url.host_str() {
        Some("localhost") => &[v4, v6],
        Some("[::1]") => &[v6],
        Some("127.0.0.1") => &[v4],
        _ => return Err(invalid("仅检查本机服务")),
    };
    let port = url
        .port_or_known_default()
        .ok_or_else(|| invalid("无效端口"))?;
    let timeout = Duration::from_millis(450 / hosts.len() as u64);
    Ok(hosts
        .iter()
        .any(|host| TcpStream::connect_timeout(&SocketAddr::new(*host, port), timeout).is_ok()))
}

#[test]
fn service_listener_on_ipv6_loopback() {
    let listener = std::net::TcpListener::bind("[::1]:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let url = format!("http://[::1]:{port}/path");
    assert!(accepts_connections(&url).unwrap());
    assert!(accepts_connections(&format!("https://localhost:{port}")).unwrap());
    drop(listener);
    assert!(!accepts_connections(&url).unwrap());
}
#[test]
fn configured_loopback_only() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!(
        "http://localhost:{}/index",
        listener.local_addr().unwrap().port()
    );
    assert!(accepts_connections(&address).unwrap());
    assert!(accepts_connections("https://example.invalid").is_err());
    drop(listener);
    assert!(!accepts_connections(&address).unwrap());
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn primary_workspace_is_authoritative_even_when_invalid() -> io::Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let primary = root.join("basic-workspace.json");
        let legacy = root.join(".ghostty-workspace.json");
        fs::write(&legacy, r#"{"backend":"legacy"}"#)?;
        assert_eq!(Commands::read(&root)?.unwrap().pair(), ["", "legacy"]);
        assert!(!primary.exists());
        fs::write(&primary, r#"{"frontend":"primary"}"#)?;
        assert_eq!(Commands::read(&root)?.unwrap().pair(), ["primary", ""]);
        fs::write(&primary, "{")?;
        assert!(Commands::read(&root).is_err() && Review::prepare(&root).is_err());
        fs::remove_file(&primary)?;
        symlink("missing", &primary)?;
        assert!(Commands::read(&root).is_err() && Review::prepare(&root).is_err());
        fs::remove_file(&primary)?;
        assert_eq!(Commands::read(&root)?.unwrap().pair(), ["", "legacy"]);
        Ok(())
    }

    #[test]
    fn only_literal_local_endpoints() {
        for (raw, port) in [
            ("https://localhost/docs", 443),
            ("http://[::1]", 80),
            ("HTTP://127.0.0.1:5173/", 5173),
        ] {
            assert_eq!(endpoint(raw).unwrap().port_or_known_default(), Some(port));
        }
        for raw in [
            "http://localhost:0",
            "http://localhost:65536",
            "http://127.1",
            "http://0x7f000001",
            "file:///tmp",
            "http://user@localhost",
            "https://localhost.example",
            "http://localhost\\@remote",
            "http://[::2]",
        ] {
            assert!(endpoint(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn command_edges_match_foundation_and_keep_task_spelling() {
        for c in [
            '\t', ' ', '\u{a0}', '\u{2002}', '\u{200b}', '\u{202f}', '\u{3000}',
        ] {
            let frontend = format!("{c}npm run dev{c}");
            let bytes = serde_json::to_vec(
                &serde_json::json!({"frontend":frontend,"backend":c.to_string()}),
            )
            .unwrap();
            let pair = validate_pair(&[frontend, c.to_string()]).unwrap();
            assert_eq!(pair, ["npm run dev", ""]);
            assert_eq!(Commands::decode(&bytes).unwrap().pair(), pair);
        }
        for c in [
            '\n', '\r', '\0', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
        ] {
            let raw = format!(" {c}run{c} ");
            let bytes = serde_json::to_vec(&serde_json::json!({"frontend":raw})).unwrap();
            assert!(validate_pair(&[raw, String::new()]).is_err());
            assert!(Commands::decode(&bytes).is_err());
        }
        for raw in [
            r#"{"frontend":"npm\trun dev"}"#,
            r#"{"tasks":[{"name":" \u200b","command":"echo test"}]}"#,
            r#"{"tasks":[{"name":"测试","command":"\u200b  "}]}"#,
            r#"{"tasks":[{"name":"测试","command":"\ttrue"}]}"#,
        ] {
            assert!(Commands::decode(raw.as_bytes()).is_err());
        }
        let raw = r#"{"tasks":[{"name":" 编译 ","command":"  echo 编译  "}]}"#;
        let t = &Commands::decode(raw.as_bytes()).unwrap().tasks[0];
        assert_eq!(t.name, " 编译 ");
        assert_eq!(t.command, "  echo 编译  ");
    }

    #[test]
    fn limits_names_and_controls() {
        for raw in [
            r#"{}"#,
            r#"{"tasks":null}"#,
            r#"{"frontend":"run","tasks":[null]}"#,
            r#"{"frontend":"run","tasks":{}}"#,
            r#"{"frontend":"run","serviceURLs":{"frontend":" "}}"#,
            r#"{"frontend":"  "}"#,
            r#"{"backend":"a\nb"}"#,
            r#"{"tasks":[{"name":"x","command":"a"},{"name":"x","command":"b"}]}"#,
            r#"{"tasks":[{"name":"Café","command":"a"},{"name":"Cafe\u0301","command":"b"}]}"#,
        ] {
            assert!(Commands::decode(raw.as_bytes()).is_err());
        }
        let mut bytes = br#"{"frontend":"  npm run dev "}"#.to_vec();
        bytes.resize(MAX_BYTES, b' ');
        assert_eq!(
            Commands::decode(&bytes).unwrap().frontend.as_deref(),
            Some("npm run dev")
        );
        bytes.push(b' ');
        assert!(Commands::decode(&bytes).is_err());
        let tasks: Vec<_> = (0..65)
            .map(|n| serde_json::json!({"name":n.to_string(),"command":"true"}))
            .collect();
        for n in [64, 65] {
            let data = serde_json::to_vec(&serde_json::json!({"tasks":&tasks[..n]})).unwrap();
            assert_eq!(Commands::decode(&data).is_ok(), n == 64);
        }
    }

    #[test]
    fn loading_is_passive_and_links_are_rejected() -> io::Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let file = root.join(FILENAME);
        assert!(Commands::read(&root)?.is_none());
        fs::create_dir(root.join("模块"))?;
        symlink(root.join("模块"), root.join("link"))?;
        fs::write(
            &file,
            r#"{"tasks":[{"name":"测试","command":"touch should-not-exist","directory":"模块"}]}"#,
        )?;
        let mut task = Commands::read(&root)?.unwrap().tasks.remove(0);
        assert_eq!(task.directory_in(&root)?, root.join("模块"));
        assert!(!root.join("模块/should-not-exist").exists());
        for invalid in ["../", "/tmp", "link", "模块/..", ""] {
            task.directory = Some(invalid.into());
            assert!(task.directory_in(&root).is_err());
        }
        fs::rename(&file, root.join("elsewhere"))?;
        symlink(root.join("elsewhere"), &file)?;
        assert!(Commands::read(&root).is_err());
        Ok(())
    }

    #[test]
    fn refuses_service_config_after_project_root_is_replaced_by_link() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let parent = temp.path().canonicalize()?;
        let root = parent.join("project");
        let other = parent.join("other");
        fs::create_dir(&root)?;
        fs::create_dir(&other)?;
        fs::write(other.join(FILENAME), r#"{"frontend":"echo unexpected"}"#)?;
        fs::rename(&root, parent.join("moved"))?;
        symlink(&other, &root)?;
        assert!(Commands::read(&root).is_err());
        assert!(Review::prepare(&root).is_err());
        Ok(())
    }
}
