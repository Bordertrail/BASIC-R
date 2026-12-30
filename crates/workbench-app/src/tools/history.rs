use super::*;

impl Tools {
    pub(super) fn replace_history(&mut self, history: Vec<Record>) {
        self.history_epoch += 1;
        self.history = if self.history_visible {
            history.into_iter().map(Record::summary).collect()
        } else {
            vec![]
        };
    }
    pub(super) fn clear_archive(&mut self) {
        self.selection_revision += 1;
        if self.archive.take().is_some() {
            self.context_status = None;
        }
        self.show_selected_output();
    }
}

impl Workbench {
    pub(super) fn poll_task_history(&mut self, w: &Window, cx: &mut Context<Self>) {
        let t = &mut self.tools;
        let visible =
            t.visible && t.tasks_visible && (self.mode == Mode::EditTest || w.is_window_active());
        if t.history_visible == visible {
            return;
        }
        t.history_visible = visible;
        t.history_epoch += 1;
        if !visible {
            t.clear_archive();
            t.history.clear();
            cx.notify();
            return;
        }
        let epoch = t.history_epoch;
        let Some(store) = self.history_store() else {
            return;
        };
        let root = self.session.root.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { store.task_history(&root) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.tools.history_epoch != epoch {
                    return;
                }
                match result {
                    Ok(history) => s.tools.replace_history(history),
                    Err(error) => s.tools.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn open_task_archive(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(store) = self.history_store() else {
            return;
        };
        let t = &mut self.tools;
        let Some(summary) = t.history.get(index) else {
            return;
        };
        if !t
            .commands
            .tasks
            .get(t.selected)
            .is_some_and(|task| task_key(&task.name) == task_key(&summary.task.name))
        {
            return;
        }
        if t.archive == Some(index) {
            t.clear_archive();
            return;
        }
        let id = summary.id.clone();
        let revision = t.selection_revision;
        let root = self.session.root.clone();
        t.loading = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let history = store.task_history(&root)?;
                    let run = history.iter().find(|r| r.id == id).map(|r| {
                        let dir = r.task.directory_in(&root).unwrap_or_else(|_| root.clone());
                        (
                            r.id.clone(),
                            r.error.clone(),
                            Log::parse(&r.output, &root, &dir),
                        )
                    });
                    Ok::<_, std::io::Error>((history, run))
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                let t = &mut s.tools;
                t.loading = false;
                if t.selection_revision == revision {
                    t.clear_archive();
                    match result {
                        Err(e) => t.error = Some(e.to_string()),
                        Ok((history, run)) => {
                            t.replace_history(history);
                            if let Some((id, error, log)) = run
                                && let Some(i) = t.history.iter().position(|r| r.id == id)
                            {
                                t.context_status = None;
                                t.history[i].error = error;
                                t.archive = Some(i);
                                t.show(Arc::new(log));
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
