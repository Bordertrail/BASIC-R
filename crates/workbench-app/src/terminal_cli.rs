//! Keep terminal arguments, LaunchServices file events and project requests separate.
use std::{
    cell::RefCell,
    collections::HashSet,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

/// # Safety
/// Call at process entry, before any other threads use the environment.
pub(super) unsafe fn normalize_roots() {
    for key in [
        "HOME",
        "XDG_CONFIG_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
        "CFFIXED_USER_HOME",
    ] {
        if std::env::var_os(key).is_some_and(|p| !Path::new(&p).is_absolute()) {
            unsafe { std::env::remove_var(key) };
        }
    }
    // Without HOME, use the same absolute XDG fallback in Zig and in the
    // Rust file validator. Never resolve config relative to a project.
    if std::env::var_os("HOME").is_none()
        && let Some(home) = std::env::home_dir()
    {
        unsafe { std::env::set_var("HOME", home) };
    }
}

pub(super) fn bundle_resources(exe: &Path) -> std::io::Result<Option<PathBuf>> {
    let Some(dir) = exe
        .parent()
        .filter(|p| p.file_name() == Some(OsStr::new("MacOS")))
    else {
        return Ok(None);
    };
    let root = dir.parent().unwrap().join("Resources");
    let resources = root.join("ghostty");
    for folder in [
        &root,
        &resources,
        &resources.join("shell-integration"),
        &resources.join("themes"),
        &root.join("terminfo"),
    ] {
        if !folder.symlink_metadata()?.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                folder.display().to_string(),
            ));
        }
    }
    Ok(Some(resources))
}

#[test]
fn reject_incomplete_and_redirected_resource_directories() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("BASIC-R.app/Contents");
    let exe = root.join("MacOS/BASIC-R");
    assert!(
        bundle_resources(&root.join("other/BASIC-R"))
            .unwrap()
            .is_none()
    );
    let resources = root.join("Resources/ghostty");
    std::fs::create_dir_all(resources.join("shell-integration")).unwrap();
    std::fs::create_dir(resources.join("themes")).unwrap();
    assert!(bundle_resources(&exe).is_err());
    std::fs::create_dir(root.join("Resources/terminfo")).unwrap();
    assert_eq!(bundle_resources(&exe).unwrap(), Some(resources.clone()));
    std::fs::rename(&resources, temp.path().join("other")).unwrap();
    std::os::unix::fs::symlink(temp.path().join("other"), &resources).unwrap();
    assert!(bundle_resources(&exe).is_err());
}

fn loads_config(args: &[OsString]) -> bool {
    let mut action = None;
    let mut defaults = false;
    let mut explicit = false;
    for value in args {
        let Some(arg) = value.to_str() else {
            continue;
        };
        match arg {
            "-e" if action.is_none() => return false,
            "--version" | "--help" | "-h" => return false,
            "--default" | "--default=true" | "--default=1" => defaults = true,
            _ if arg.starts_with("--default=") => defaults = false,
            _ if arg.starts_with("--config-file=") && !arg.ends_with('=') => explicit = true,
            _ if arg.starts_with('+') && action.is_some() => return false,
            _ if arg.starts_with('+') => action = Some(arg),
            _ => {}
        }
    }
    match action {
        Some("+show-config" | "+list-keybinds") => !defaults,
        Some("+show-face" | "+edit-config") => true,
        Some("+validate-config") => !explicit,
        _ => false,
    }
}

pub(super) struct Invocation {
    pub terminal: bool,
    pub forwarded: Vec<OsString>,
    pending: RefCell<HashSet<PathBuf>>,
}

fn command_path(value: &OsStr, cwd: &Path) -> Option<PathBuf> {
    if value.is_empty() {
        return None;
    }
    let path = Path::new(value);
    let absolute = if let (Ok(rest), Some(home)) = (path.strip_prefix("~"), std::env::home_dir()) {
        home.join(rest)
    } else {
        cwd.join(path)
    };
    // Normalize lexical components without resolving symlinks. An alias and
    // its target are separate Finder events even when their file IDs match.
    let mut result = PathBuf::new();
    for component in absolute.components() {
        match component {
            std::path::Component::ParentDir => {
                result.pop();
            }
            std::path::Component::CurDir => {}
            other => result.push(other.as_os_str()),
        }
    }
    Some(result)
}

impl Invocation {
    pub fn new(mut arguments: Vec<OsString>, desktop: bool, cwd: &Path) -> Self {
        let skip = arguments
            .iter()
            .take_while(|arg| arg.as_encoded_bytes().starts_with(b"-psn_"))
            .count();
        arguments.drain(..skip);
        let terminal = arguments.first().map_or(!desktop, |arg| {
            let bytes = arg.as_encoded_bytes();
            bytes.starts_with(b"+") || bytes.starts_with(b"--") || bytes == b"-e" || bytes == b"-h"
        });
        let forwarded = if terminal { arguments } else { Vec::new() };
        let pending =
            forwarded
                .iter()
                .position(|arg| arg == "-e")
                .map_or_else(HashSet::new, |index| {
                    forwarded[index + 1..]
                        .iter()
                        .filter_map(|arg| command_path(arg, cwd))
                        .filter(|path| path.exists())
                        .collect()
                });
        Self {
            terminal,
            forwarded,
            pending: RefCell::new(pending),
        }
    }

    pub fn prepare_action(&self) -> std::io::Result<()> {
        if loads_config(&self.forwarded) {
            crate::projects::store()
                .ok_or_else(|| std::io::Error::other("无法访问终端配置目录"))?
                .terminal_config()?;
        }
        Ok(())
    }

    pub fn consume(&self, raw: &str) -> bool {
        if self.pending.borrow().is_empty() {
            return false;
        }
        let Some(path) = url::Url::parse(raw)
            .ok()
            .filter(|url| {
                url.scheme() == "file"
                    && url.host().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
            })
            .and_then(|url| url.to_file_path().ok())
        else {
            return false;
        };
        self.pending.borrow_mut().remove(&path)
    }
}

#[cfg(debug_assertions)]
pub(super) fn probe(cx: &mut gpui::App) {
    cx.spawn(async move |cx| {
        for n in 0..75 {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(80))
                .await;
            if cx.update(|cx| {
                let windows = crate::projects::all_windows(cx);
                let ok = windows.len() == 1
                    && windows[0]
                        .update(cx, |s, _, _| {
                            if matches!(n, 8 | 73) && !s.shells.is_empty() {
                                let p = &s.shells[0];
                                eprintln!("Terminal command font={:?} dir={:?} ran={} literal={} suffix={} cwd={} exited={}",
                                    p.surface_font(), p.restore_directory(), p.probe(c"ARGV-START",c"NOT-EXPECTED",false),
                                    p.probe(c"ARGV-LITERAL",c"NOT-EXPECTED",false),
                                    p.probe(c"ARGV-SUFFIX",c"NOT-EXPECTED",false),
                                    p.probe(c"ARGV-CWD",c"NOT-EXPECTED",false),p.exited());
                            }
                            s.mode == crate::Mode::Ordinary
                                && s.shells.len() == 1
                                && s.shells[0]
                                    .surface_font()
                                    .is_some_and(|(_, size)| size == 16.0)
                                && s.shells[0].probe(c"ARGV-OK", c"ARGV-ERROR", false)
                        })
                        .unwrap_or(false);
                if ok {
                    eprintln!("Terminal command direct=true literal=true font=true cwd=true");
                    let _=windows[0].update(cx,|s,w,cx|{
                        let root=PathBuf::from(std::env::var_os("WB_TEST_STATE").unwrap());
                        let profile=root.join("Library/Application Support/dev.rustworkbench.app/config.ghostty");
                        let path=cx.global::<crate::fonts::SettingsStore>().0.as_ref().unwrap().terminal_config().unwrap();
                        let skip=std::env::var_os("WB_SKIP_DEFAULTS").is_some();
                        let initial=crate::theme::effective()==Some(if skip {0x582130}else{0x303040}) && path.canonicalize().unwrap()==profile.canonicalize().unwrap();
                        std::fs::write(root.join("basic-r/config"),"background = 292939\n").unwrap();
                        let result=crate::fonts::reload_config(&s.engine,&path,cx);
                        if skip && initial && crate::theme::effective()==Some(0x582130) && result=="已重新载入终端配置"{
                            eprintln!("Terminal defaults disabled=true reload=true");
                        }else if !skip && initial && crate::theme::effective()==Some(0x292939) && result=="已重新载入终端配置"{
                            eprintln!("Terminal profile layers=true recursive=true reload=true inherited_clean=true resources=true");
                        }else{
                            eprintln!("Terminal profile initial={initial} reload={result} bg={:?}",crate::theme::effective());
                        }
                        s.close_authorized(w,cx);
                    });
                    return true;
                }
                if n == 74 {
                    eprintln!("Terminal command failed windows={}", windows.len());
                    cx.quit();
                }
                false
            }) {
                break;
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_routes_and_command_suffix() {
        let cwd = Path::new("/");
        for (argv, desktop, terminal) in [
            (vec![], true, false),
            (vec!["-psn_0_107"], true, false),
            (vec![], false, true),
            (vec!["项目"], false, false),
            (vec!["+help"], false, true),
            (vec!["--version"], true, true),
            (
                vec!["--font-size=17", "-e", "/bin/echo", "--help"],
                true,
                true,
            ),
        ] {
            let args: Vec<_> = argv.iter().map(OsString::from).collect();
            let route = Invocation::new(args.clone(), desktop, cwd);
            assert_eq!(route.terminal, terminal, "{args:?}");
            if terminal {
                assert_eq!(route.forwarded, args);
            }
        }
    }

    #[test]
    fn only_actions_reading_standard_configs_need_a_profile() {
        for (args, expected) in [
            ("+show-config --no-pager", true),
            ("+list-keybinds --default=false", true),
            ("+list-keybinds --default", false),
            ("+show-face", true),
            ("+edit-config --help", false),
            ("+validate-config --config-file=standalone", false),
            ("+validate-config", true),
            ("+not-valid +show-config", false),
            ("-e echo +show-config", false),
        ] {
            assert_eq!(
                loads_config(
                    &args
                        .split_whitespace()
                        .map(OsString::from)
                        .collect::<Vec<_>>()
                ),
                expected,
                "{args}"
            );
        }
    }

    #[test]
    fn consumes_one_existing_path_after_e() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path();
        let script = cwd.join("命令 #1");
        let unknown = cwd.join("new");
        let other = cwd.join("other");
        std::fs::write(&script, "").unwrap();
        std::fs::write(&other, "").unwrap();
        let invocation = Invocation::new(
            ["-e", "/bin/echo", "./命令 #1", "命令 #1", "new"]
                .map(OsString::from)
                .to_vec(),
            false,
            cwd,
        );
        std::fs::write(&unknown, "").unwrap();
        let consume = |p| invocation.consume(url::Url::from_file_path(p).unwrap().as_str());
        assert!(!consume(&other));
        assert!(!consume(&unknown));
        assert!(!invocation.consume("https://example.com/"));
        assert!(consume(&script));
        assert!(!consume(&script));
    }
}
