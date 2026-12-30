//! Layout evidence never authorizes a paste. Unknown or transient foreground
//! processes do not replace a restored session during startup.
use super::{Deck, TerminalTab};
use std::path::{Path, PathBuf};
#[derive(Debug, PartialEq)]
pub(super) enum Job {
    Codex {
        identity: [u64; 3],
        directory: PathBuf,
        footer: Option<String>,
    },
    Shell,
    Unknown,
}
fn shell(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|p| p.to_str()),
        Some("sh" | "bash" | "zsh" | "dash" | "fish" | "ksh" | "tcsh" | "csh" | "nu")
    )
}
pub(super) fn observe(deck: &Deck, cli: &Path, fallback: &Path, known: Option<[u64; 3]>) -> Job {
    let mut all_shell = true;
    for p in deck.checkpoint_order() {
        if let Some(identity) = p.observed_process(cli) {
            let directory = p.restore_directory().unwrap_or_else(|| fallback.to_owned());
            let footer = if known == Some(identity) && directory == fallback {
                None
            } else {
                p.session_footer()
            };
            if p.observed_process(cli) == Some(identity) {
                return Job::Codex {
                    identity,
                    directory,
                    footer,
                };
            }
            return Job::Unknown;
        }
        all_shell &= p.foreground_executable().is_some_and(|path| shell(&path));
    }
    if all_shell { Job::Shell } else { Job::Unknown }
}
/// A restored exact launch may still have a shell in front of it. Require
/// a previously observed CLI process before retiring its saved identifier.
pub(super) fn reconcile(
    tab: &mut TerminalTab,
    previous: Option<[u64; 3]>,
    job: &Job,
) -> Option<[u64; 3]> {
    match job {
        Job::Unknown => previous,
        Job::Shell if previous.is_none() && tab.session.is_some() => None,
        Job::Shell => {
            tab.codex = false;
            tab.session = None;
            None
        }
        Job::Codex {
            identity,
            directory,
            footer,
        } => {
            // Release obsolete reservations before applying any lookup in
            // the batch. Two running tabs can exchange threads in one tick.
            // Absence of a footer by itself is not negative evidence.
            if previous.is_some_and(|prior| prior != *identity || tab.directory != *directory)
                || matches!((&tab.session, footer), (Some(old), Some(now)) if old != now)
            {
                tab.session = None;
            }
            tab.directory.clone_from(directory);
            tab.codex = true;
            Some(*identity)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn directory_and_thread_switch_retire_the_old_reservation() {
        let mut tab = TerminalTab {
            codex: true,
            session: Some("A".into()),
            directory: "/project".into(),
            ..Default::default()
        };
        let observe = |directory: &str, footer: Option<&str>| Job::Codex {
            identity: [78, 32, 41],
            directory: directory.into(),
            footer: footer.map(str::to_owned),
        };
        let p = reconcile(&mut tab, None, &observe("/project", Some("A")));
        assert_eq!(reconcile(&mut tab, p, &observe("/project", None)), p);
        assert_eq!(tab.session.as_deref(), Some("A"));
        assert_eq!(reconcile(&mut tab, p, &observe("/project", Some("B"))), p);
        assert_eq!(tab.session, None);
        tab.session = Some("B".into());
        assert_eq!(reconcile(&mut tab, p, &observe("/other", Some("B"))), p);
        assert_eq!(tab.directory, Path::new("/other"));
        assert_eq!(tab.session, None);
        assert!(tab.codex);
    }
    #[test]
    fn restored_launch_and_process_reuse() {
        let mut tab = TerminalTab {
            codex: true,
            session: Some("A".into()),
            ..Default::default()
        };
        let launch = |start| Job::Codex {
            identity: [45, start, 1],
            directory: "/tmp".into(),
            footer: None,
        };
        assert_eq!(reconcile(&mut tab, None, &Job::Shell), None);
        let prior = reconcile(&mut tab, None, &launch(1));
        assert_eq!(reconcile(&mut tab, prior, &Job::Unknown), prior);
        assert_eq!(tab.session.as_deref(), Some("A"));
        let next = reconcile(&mut tab, prior, &launch(2));
        assert!(tab.session.is_none() && tab.codex);
        tab.session = Some("B".into());
        assert_eq!(reconcile(&mut tab, next, &Job::Shell), None);
        assert!(!tab.codex && tab.session.is_none());
        assert!(reconcile(&mut tab, None, &launch(3)).is_some());
        assert!(tab.codex);
    }
}
