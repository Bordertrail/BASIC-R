use super::*;
use ghostty_host::titles;
use std::{fs, path::PathBuf};

const LIGHT: (&str, u32, u32, u32) = ("paper", 0xfaf3dc, 0x194012, 0xcc0033);
const DARK: (&str, u32, u32, u32) = ("ink", 0x102231, 0xfacdbc, 0xee2233);
fn reports(slot: usize) -> String {
    fs::read_to_string(
        PathBuf::from(std::env::var_os("WB_SCHEME_TEST").unwrap()).join(slot.to_string()),
    )
    .unwrap_or_default()
}

fn clear_reports() {
    for slot in 1..=2 {
        fs::write(
            PathBuf::from(std::env::var_os("WB_SCHEME_TEST").unwrap()).join(slot.to_string()),
            "",
        )
        .unwrap();
    }
}

impl Workbench {
    pub(crate) fn scheme_timeout(&self, n: u32) {
        eprintln!(
            "Terminal scheme timeout step={n} colors={:x?} effective={:x?} palette={:x?}",
            ghostty_host::terminal_colors(),
            theme::effective(),
            self.engine.git_palette()
        );
        for (index, p) in self.shells.iter().enumerate() {
            eprintln!(
                "Terminal scheme pane={} pid={} background={:06x} reports={:?}",
                p.ready(),
                p.fixture_pid(),
                p.surface_background(),
                reports(index + 1)
            );
        }
    }
    pub(crate) fn probe_scheme(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let file = Store::new(self.session.root.join(".git/prefs"))
            .terminal_config()
            .unwrap();
        let current = &self.shells[self.active];
        let other = &self.shells[1 - self.active];
        if current.fixture_pid() == 0
            || other.fixture_pid() == 0
            || current.fixture_pid() == other.fixture_pid()
            || other.ready()
        {
            return false;
        }
        match n {
            1 => {
                if (1..=2).any(|slot| !reports(slot).contains("\x1b[?997;")) {
                    return false;
                }
                for (name, bg, ink, red) in [LIGHT, DARK] {
                    fs::write(
                        file.with_file_name(name),
                        format!(
                            "background = {bg:06x}\nforeground = {ink:06x}\npalette = 1={red:06x}\n"
                        ),
                    )
                    .unwrap();
                }
                clear_reports();
                fs::write(
                    &file,
                    format!(
                        "window-theme = light\ntheme = light:{},dark:{}\n",
                        file.with_file_name(LIGHT.0).display(),
                        file.with_file_name(DARK.0).display()
                    ),
                )
                .unwrap();
                self.terminal_config(false, cx);
                assert_eq!(self.notice, "已重新载入终端配置");
                // Soft appearance changes must only use the last applied config.
                fs::write(&file, "background = 775544\nwindow-theme = dark\n").unwrap();
            }
            2..=6 => {
                let light = n.is_multiple_of(2);
                let (_, bg, ink, red) = if light { LIGHT } else { DARK };
                let expected = if light {
                    "\x1b[?997;2\n"
                } else {
                    "\x1b[?997;1\n"
                };
                let tag = match n {
                    2 | 6 => 0,
                    3 | 5 => 3,
                    _ => 2,
                };
                if ghostty_host::terminal_colors() != (bg, ink)
                    || !titles::fixture_theme(w, tag)
                    || theme::effective() != Some(bg)
                    || self.engine.git_palette()[0] != red
                    || !self.source.fixture_editor_colors(
                        if light { bg } else { PANEL },
                        if light { ink } else { INK },
                    )
                    || self
                        .shells
                        .iter()
                        .enumerate()
                        .any(|(i, p)| p.surface_background() != bg || reports(i + 1) != expected)
                {
                    return false;
                }
                eprintln!(
                    "Terminal scheme check={n} theme={tag} bg={bg:06x} pids={},{} reports={:?}/{:?}",
                    current.fixture_pid(),
                    other.fixture_pid(),
                    reports(self.active + 1),
                    reports(2 - self.active)
                );
                clear_reports();
                if n == 6 {
                    self.terminal_config(false, cx);
                    assert_eq!(self.notice, "已重新载入终端配置");
                    return true;
                }
                let op = match n {
                    2 | 4 => c"set_window_theme:dark",
                    3 => c"set_window_theme:light",
                    _ => c"set_window_theme:config",
                };
                assert!(current.fixture_binding(op));
            }
            7..=10 => {
                let (tag, expected) = if n == 8 {
                    (2, "\x1b[?997;2\n")
                } else {
                    (0, "\x1b[?997;1\n")
                };
                if !titles::fixture_theme(w, tag)
                    || theme::effective() != Some(0x775544)
                    || self.shells.iter().enumerate().any(|(i, p)| {
                        p.surface_background() != 0x775544 || reports(i + 1) != expected
                    })
                {
                    return false;
                }
                if n == 10 {
                    eprintln!(
                        "Terminal scheme single=true one_per_change=true explicit_reload=true"
                    );
                    eprintln!(
                        "Terminal scheme reports=true light=true dark=true hidden=true editor=true palette=true retained=true"
                    );
                    w.remove_window();
                    return true;
                }
                if n != 9 {
                    clear_reports();
                    assert!(current.fixture_binding(if n == 7 {
                        c"set_window_theme:light"
                    } else {
                        c"set_window_theme:config"
                    }));
                }
            }
            _ => return false,
        }
        crate::request_fixture_frame(w, cx);
        true
    }
}
