use super::*;
use workbench_services::workspace::ordinary::{QuickTerminal, Tab};

pub(crate) fn refresh_policy(enabled: bool, cx: &mut App) {
    if !cx.has_global::<QuickWindow>() {
        return;
    }
    cx.global_mut::<QuickWindow>().restore = enabled;
    if !enabled
        && let Some(store) = &cx.global::<fonts::SettingsStore>().0
        && let Err(error) = store.save_quick_terminal(None)
    {
        log::warn!("无法清除快速终端记录 {error}");
    }
}

/// Don't create PTYs on application startup. An unopened quick terminal
/// retains its previous snapshot across restarts.
pub(super) fn load(cx: &App) -> Option<Tab> {
    let quick = cx.global::<QuickWindow>();
    if !quick.restore || quick.window.is_some() {
        return None;
    }
    let store = cx.global::<fonts::SettingsStore>().0.as_ref()?;
    match store.load_quick_terminal() {
        Ok(Some(state)) => {
            ghostty_host::restore_quick_screens(state.screens);
            Some(state.tab)
        }
        Ok(None) => None,
        Err(error) => {
            log::warn!("无法读取快速终端记录 {error}");
            None
        }
    }
}

pub(crate) fn save_before_quit(cx: &mut App) {
    let Some(handle) = cx
        .try_global::<QuickWindow>()
        .filter(|state| state.restore && !state.saved)
        .and_then(|state| state.window)
    else {
        return;
    };
    let snapshot = handle
        .update(cx, |s, w, _| {
            let deck = s.shells.first()?;
            if !titles::quick_host(w) || deck.leaves().all(Pane::exited) {
                return None;
            }
            Some(QuickTerminal {
                tab: deck.capture_tab(&s.session.root, w),
                screens: ghostty_host::quick_screens(),
            })
        })
        .unwrap_or(None);
    if let Some(store) = &cx.global::<fonts::SettingsStore>().0 {
        match store.save_quick_terminal(snapshot.as_ref()) {
            Ok(()) => cx.global_mut::<QuickWindow>().saved = true,
            Err(error) => log::warn!("快速终端记录失败 {error}"),
        }
    }
}
