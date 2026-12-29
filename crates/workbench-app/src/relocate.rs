use super::*;
use workbench_services::files::relocate::Plan;
#[derive(Clone)]
pub(super) struct DragFile {
    pub root: PathBuf,
    pub path: PathBuf,
}
mod gesture;
pub(super) use gesture::TreeDrag;
impl Workbench {
    pub(super) fn plan_drop(
        &mut self,
        file: &DragFile,
        folder: PathBuf,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if file.root != self.session.root
            || !self.tree_available()
            || self.editor.saving
            || self.source.composing()
            || file.path.parent() == Some(folder.as_path())
        {
            return;
        }
        self.begin_files(w, cx);
        self.browser.error = None;
        let root = self.session.root.clone();
        let path = file.path.clone();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { Plan::prepare(&root, &path, &folder) })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| match result {
                Ok(plan)
                    if s.unsaved()
                        && s.browser
                            .document
                            .as_ref()
                            .is_some_and(|d| plan.affected().any(|p| p == d.path)) =>
                {
                    s.browser.error = Some(tr("请先保存当前文件的修改，再移动并更新引用。").into());
                    s.end_move(w, cx);
                }
                Ok(plan) => {
                    if plan.affected().len() == 0 {
                        s.files.move_plan = Some(plan);
                        s.commit_drop(w, cx);
                        return;
                    }
                    let mut paths = plan
                        .affected()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>();
                    paths.sort();
                    let body = format!(
                        "{} → {}\n\n{} ({})",
                        plan.source().display(),
                        plan.destination().display(),
                        tr("将更新的文件"),
                        paths.len()
                    );
                    let Some(prompt) = ghostty_host::titles::FilePrompt::references(
                        w,
                        [
                            tr("移动文件并更新引用？"),
                            &body,
                            &paths.join("\n"),
                            tr("移动并更新"),
                            tr("取消"),
                        ],
                    ) else {
                        s.browser.error = Some(tr("无法打开文件操作对话框。").into());
                        s.end_move(w, cx);
                        return;
                    };
                    s.files.prompt = Some(prompt);
                    s.files.move_plan = Some(plan);
                    s.modal = Some(Modal::UpdateLinks);
                    cx.notify();
                }
                Err(e) => {
                    s.browser.error = Some(e.to_string());
                    s.end_move(w, cx);
                }
            });
        })
        .detach();
    }
    pub(super) fn poll_references(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(prompt) = &self.files.prompt else {
            self.end_move(w, cx);
            return true;
        };
        let Some(reply) = prompt.poll() else {
            return false;
        };
        self.files.prompt = None;
        if reply.is_some() {
            self.commit_drop(w, cx);
        } else {
            self.end_move(w, cx);
        }
        true
    }
    #[cfg(debug_assertions)]
    pub(crate) fn test_references(
        &self,
        expected: &str,
        label: Option<&std::ffi::CStr>,
        action: i32,
    ) {
        assert!(
            self.files
                .prompt
                .as_ref()
                .is_some_and(|p| p.fixture_references(expected, label, action))
        );
    }
    pub(super) fn end_move(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.files.move_plan = None;
        self.files.prompt = None;
        self.end_files(w, cx);
        self.refresh_tree(cx);
    }
    fn commit_drop(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = self.files.move_plan.take() else {
            return;
        };
        let source = plan.source().to_owned();
        let refresh = self
            .browser
            .document
            .as_ref()
            .filter(|doc| plan.affected().any(|path| path == doc.path))
            .map(|doc| {
                if doc.path == source {
                    plan.destination().to_owned()
                } else {
                    doc.path.clone()
                }
            });
        if refresh.is_some() && self.unsaved() {
            self.browser.error = Some(tr("请先保存当前文件的修改，再移动并更新引用。").into());
            return self.end_move(w, cx);
        }
        let root = self.session.root.clone();
        self.modal = Some(Modal::FileBusy);
        self.browser.reading += 1;
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let dest = plan.apply()?;
                    let current = refresh.map(|path| {
                        workbench_services::files::Document::open_for_view(&root, &path)
                    });
                    Ok::<_, std::io::Error>((dest, current))
                })
                .await;
            crate::sheet::update_origin(&this, cx, |s, w, cx| {
                s.end_files(w, cx);
                match result {
                    Ok((dest, current)) => {
                        s.apply_move(&source, Some(&dest), cx);
                        if let Some(incoming) = current {
                            s.apply_disk_read(incoming, cx);
                        }
                        s.select_destinations(vec![dest], cx);
                    }
                    Err(e) => {
                        s.browser.error = Some(e.to_string());
                        s.quick.invalidate(false);
                        s.refresh_tree(cx);
                    }
                }
            });
        })
        .detach();
    }
}

fn velocity(p: Point<Pixels>, view: Bounds<Pixels>) -> f32 {
    if view.size.height <= px(0.)
        || p.x < view.left()
        || p.x > view.right()
        || p.y < view.top() - px(5.)
        || p.y > view.bottom() + px(10.)
    {
        return 0.;
    }
    let band = f32::from(view.size.height).min(126.) / 3.;
    let distance = f32::from((p.y - view.top()).min(view.bottom() - p.y));
    if distance >= band {
        return 0.;
    }
    let depth = (1. - distance / band).min(1.);
    let sign = if p.y < view.center().y { -1. } else { 1. };
    sign * (90. + 540. * depth * depth)
}

#[::core::prelude::v1::test]
fn tree_velocity_tracks_edge_distance() {
    let view = Bounds::new(point(px(0.), px(50.)), size(px(250.), px(300.)));
    let speed = |y| velocity(point(px(120.), px(y)), view);
    assert!(speed(50.) < speed(80.) && speed(80.) < 0.);
    assert_eq!(speed(200.), 0.);
    assert!(speed(350.) > speed(320.) && speed(320.) > 0.);
    assert_eq!(velocity(point(px(260.), px(350.)), view), 0.);
    assert_eq!(speed(10.), 0.);
    assert_eq!(speed(45.), -630.);
    assert_eq!(speed(360.), 630.);
}
