//! Window-scoped native wakeups and fallback polling. Attached sheets share
//! the entity, so all work must run on the original host window.
use super::*;

// Coalesce native changes without extending the timeout on every event.
pub(super) async fn wait_for_activity(rx: &async_channel::Receiver<()>, mut timer: gpui::Task<()>) {
    use std::{
        future::poll_fn,
        pin::{Pin, pin},
        task::Poll,
    };
    let mut next = pin!(rx.recv());
    let mut disconnected = false;
    poll_fn(|cx| {
        if !disconnected && let Poll::Ready(event) = next.as_mut().poll(cx) {
            if event.is_ok() {
                return Poll::Ready(());
            }
            disconnected = true;
        }
        Pin::new(&mut timer).poll(cx)
    })
    .await;
}

impl Workbench {
    pub(super) fn observe_activity(
        mode: Mode,
        window: &mut Window,
        host_window: WindowHandle<Self>,
        cx: &mut Context<Self>,
    ) {
        // The isolated Release metrics window uses Files for its temporary
        // session. It must exercise the same event routing as the workbench.
        let project_poll = mode == Mode::Interactive
            || (cfg!(all(feature = "startup-metrics", not(debug_assertions)))
                && mode == Mode::Files);
        let adaptive_poll = project_poll || mode == Mode::Ordinary;
        let (fast_wake, fast_events) = async_channel::bounded(1);
        let (slow_wake, slow_events) = async_channel::bounded(1);
        if adaptive_poll {
            let signal = fast_wake.clone();
            let host_action = slow_wake.clone();
            ghostty_host::titles::watch_activity(window, move |command| {
                let _ = signal.try_send(());
                if command {
                    let _ = host_action.try_send(());
                }
            });
        }
        cx.observe_window_activation(window, move |s, w, cx| {
            if adaptive_poll {
                let _ = fast_wake.try_send(());
                let _ = slow_wake.try_send(());
            }
            if !w.is_window_active() {
                if s.modal == Some(Modal::Palette) {
                    s.act(Op::Escape, w, cx);
                }
                s.end_grab(None, w, cx);
                let tree = s.files.drag.take().is_some();
                if s.cancel_tab_drag() || tree {
                    cx.notify();
                }
            }
            if !w.is_window_active()
                && ghostty_host::titles::quick_host(w)
                && ghostty_host::titles::quick_visible()
                && !updates::popup_visible(cx)
                && s.modal.is_none()
            {
                // Space changes and attached sheets can temporarily resign key.
                // Resolve the live window again after AppKit dispatches both events.
                cx.spawn_in(w, async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(90))
                        .await;
                    let _ = this.update_in(cx, |s, w, cx| {
                        if !w.is_window_active()
                            && s.modal.is_none()
                            && !updates::popup_visible(cx)
                            && ghostty_host::titles::quick_host(w)
                            && ghostty_host::titles::quick_autohide()
                        {
                            ghostty_host::titles::quick_present(w, false);
                            cx.defer(menu::refresh);
                        }
                    });
                })
                .detach();
            }
            // A background window can miss the frame that removes a modal.
            // Let GPUI reconcile its current focus handle with the visible native views.
            if w.is_window_active() {
                projects::activated(w, cx);
                s.quick.invalidate(false);
                cx.defer(menu::refresh);
                w.refresh();
                cx.notify();
            }
        })
        .detach();
        // An attached sheet reads the same entity. Keep periodic work anchored
        // to the owning window for focus, geometry, and native view lookups.
        let poll_editor_fast = project_poll || projects::window_find_probe(mode);
        cx.spawn(async move |_, cx| {
            #[cfg(debug_assertions)]
            let mut scenario = fixture::Scenario::new(mode);
            let mut inactive = false;
            loop {
                #[cfg(debug_assertions)]
                let interval = scenario.interval();
                #[cfg(not(debug_assertions))]
                let interval = if mode == Mode::Ordinary { 100 } else { 400 };
                let delay = if inactive { 800 } else { interval };
                wait_for_activity(
                    &slow_events,
                    cx.background_executor().timer(Duration::from_millis(delay)),
                )
                .await;
                if host_window
                    .update(cx, |s, w, cx| {
                        inactive = adaptive_poll
                            && !w.is_window_active()
                            && !w.is_visible()
                            && s.modal.is_none()
                            && !s.tools.busy()
                            && s.terminals.note_prompt.is_none();
                        #[cfg(debug_assertions)]
                        if projects::window_find_probe(mode)
                            && ghostty_host::titles::fixture_window_occluded(w)
                        {
                            // An occluded AppKit window can miss display ticks even
                            // when its native text input is the first responder.
                            if mode == Mode::Windows && scenario.starting() {
                                eprintln!("Window probe occluded=true requesting GPUI frames");
                            }
                            request_fixture_frame(w, cx);
                        }
                        if s.poll_codex_note(w, cx) {
                            return;
                        }
                        if matches!(s.modal, Some(Modal::FilePrompt(..))) {
                            s.poll_file_prompt(w, cx);
                            return;
                        }
                        if s.modal == Some(Modal::UpdateLinks) && s.poll_references(w, cx) {
                            return;
                        }
                        s.poll_readonly(cx);
                        if s.poll_quit(w, cx) || s.poll_window_close(w, cx) {
                            return;
                        }
                        if s.modal == Some(Modal::Unsaved)
                            && let Some(choice) = ghostty_host::titles::edit_choice(w)
                        {
                            use ghostty_host::titles::EditChoice;
                            s.act(
                                match choice {
                                    EditChoice::Save => Op::SaveAndContinue,
                                    EditChoice::Discard => Op::Discard,
                                    EditChoice::Cancel => Op::Escape,
                                },
                                w,
                                cx,
                            );
                            return;
                        }
                        if (s.git_prompt_open()
                            || matches!(
                                s.modal,
                                Some(
                                    Modal::NativeTabs(..)
                                        | Modal::ClosePages(_)
                                        | Modal::CloseTerminal(..)
                                        | Modal::CloseSplit(_)
                                        | Modal::Abort(..)
                                        | Modal::GitSave(_)
                                )
                            ))
                            && let Some(confirmed) = ghostty_host::titles::close_prompt(
                                w,
                                ghostty_host::titles::ClosePrompt::Poll,
                            )
                        {
                            s.act(if confirmed { Op::Confirm } else { Op::Escape }, w, cx);
                            return;
                        }
                        if ghostty_host::titles::sync_transparency(w, &mut s.transparency) {
                            w.refresh();
                            cx.notify();
                        }
                        if s.modal == Some(Modal::Moving) {
                            return;
                        }
                        if mode == Mode::Ordinary {
                            if !ghostty_host::titles::quick_host(w) {
                                ghostty_host::titles::restore_tabs(w);
                                s.poll_tab_style(w, cx);
                            }
                            updates::accessory(w, cx);
                            s.poll_split(w, cx);
                            s.poll_titles(w, cx);
                            if s.search_terminal == Some(true) && s.search.search_ended() {
                                let origin = s.search_origin.take();
                                let focused = s.search.view.focus_handle(cx).is_focused(w);
                                s.end_active_find();
                                if focused && let Some(origin) = origin {
                                    origin.focus(w, cx);
                                }
                                cx.notify();
                            }
                            s.watch_find(cx);
                            if s.shells[0].close_requested()
                                && !s.shells[0].multiple()
                                && s.modal.is_none()
                            {
                                s.close_authorized(w, cx)
                            }
                            return;
                        }
                        if s.modal == Some(Modal::Symbols) {
                            s.poll_symbols(w, cx);
                        }
                        let overview = s.poll_overview(w, cx);
                        if !overview {
                            s.poll_reunion(w, cx);
                        }
                        if !project_poll {
                            s.poll_project(w, cx);
                        }
                        s.poll_tools(w, cx);
                        if !poll_editor_fast {
                            s.poll_editor(cx);
                        }
                        if overview {
                            return;
                        }
                        if s.search_terminal == Some(true) && s.search.search_ended() {
                            let origin = s.search_origin.take();
                            let focused = s.search.view.focus_handle(cx).is_focused(w);
                            s.end_active_find();
                            if focused && let Some(origin) = origin {
                                origin.focus(w, cx);
                            }
                            cx.notify();
                        }
                        s.watch_find(cx);
                        if !project_poll {
                            s.poll_files(w, cx);
                        }
                        if matches!(s.mode, Mode::Files | Mode::RestoreFiles)
                            && let Some(deck) = s.shells.get(s.active)
                        {
                            deck.leftmost().sync_editor_faces(&[
                                &s.source,
                                &s.git.view,
                                &s.git.theirs,
                                &s.tools.view,
                            ]);
                        }
                        if s.mode.dynamic()
                            || s.mode == Mode::EditTest
                            || projects::window_find_probe(mode)
                        {
                            s.poll_split(w, cx);
                            s.poll_page_context(w, cx);
                            s.poll_page_history(w, cx);
                            s.poll_terminal_paths(w, cx);
                            s.poll_titles(w, cx);
                            s.poll_window_pages(w, cx);
                        }
                        if let Some(error) =
                            s.session.error().or_else(|| projects::catalog_error(cx))
                        {
                            s.notice = error;
                            cx.notify();
                        }
                        let terminal = &s.shells[s.active];
                        let size = terminal.metrics();
                        let exited = terminal.exited();
                        if size != s.metrics || s.exited != exited {
                            s.metrics = size;
                            s.exited = exited;
                            cx.notify();
                        }
                        let verified = if s.modal == Some(Modal::Draft) {
                            s.draft_tab(&Modal::Draft)
                                .zip(s.cli.as_deref())
                                .is_some_and(|(i, p)| s.shells[i].verified(p))
                        } else {
                            s.current_codex()
                                && s.cli.as_deref().is_some_and(|p| terminal.verified(p))
                        };
                        if s.verified != verified {
                            s.verified = verified;
                            cx.notify();
                        }
                        if s.pages.owner.is_some() {
                            return;
                        }
                        #[cfg(debug_assertions)]
                        scenario.poll(s, w, cx);
                        #[cfg(not(debug_assertions))]
                        s.capture_sessions(cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        if matches!(
            mode,
            Mode::Ordinary | Mode::Interactive | Mode::Files | Mode::EditTest
        ) || projects::window_find_probe(mode)
        {
            cx.spawn(async move |_, cx| {
                let mut delay = 40;
                loop {
                    wait_for_activity(
                        &fast_events,
                        cx.background_executor().timer(Duration::from_millis(delay)),
                    )
                    .await;
                    if host_window
                        .update(cx, |s, w, cx| {
                            if poll_editor_fast {
                                s.poll_editor(cx);
                            }
                            if project_poll {
                                // Consume completed holds without waiting for the slow status timer.
                                s.poll_project(w, cx);
                                s.poll_files(w, cx);
                                s.watch_preview_result(cx);
                            }
                            s.poll_query(w, cx);
                            delay = if !adaptive_poll
                                || s.modal.is_some()
                                || s.editor.composing
                                || s.drag.is_some()
                            {
                                40
                            } else if !w.is_window_active() && !w.is_visible() {
                                // Occluded previews and Git inspectors do not
                                // need input-speed fallback polling either.
                                400
                            } else if s.search_terminal.is_some() || s.preview || s.git.visible {
                                40
                            } else if !w.is_window_active() {
                                400
                            } else {
                                100
                            };
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
    }
}
