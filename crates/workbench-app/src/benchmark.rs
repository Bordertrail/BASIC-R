// Same load and main-process measurement intervals as ProjectWorkspaceMemoryBenchmark.
use super::*;
use std::{fs, path::Path, process::Command, time::Instant};

pub(crate) struct Running;
impl Global for Running {}

fn fixture(root: &Path, name: &str) -> std::io::Result<PathBuf> {
    let dir = root.join(name);
    fs::create_dir(&dir)?;
    let text = (1..=120)
        .map(|i| {
            format!("## Section {i}\n\nA short development note and an inline `code` example.\n")
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(dir.join("README.md"), text)?;
    fs::write(
        dir.join("basic-workspace.json"),
        r#"{"tasks":[{"name":"Maven test","command":"/bin/echo test"},{"name":"Frontend build","command":"/bin/echo build"}]}"#,
    )?;
    if !Command::new("/usr/bin/git")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .current_dir(&dir)
        .args(["init", "--template=", "-qb", "main"])
        .status()?
        .success()
    {
        return Err(std::io::Error::other("git init"));
    }
    Ok(dir)
}

async fn pause(cx: &AsyncApp, ms: u64) {
    cx.background_executor()
        .timer(Duration::from_millis(ms))
        .await;
}
async fn sample(
    cx: &mut AsyncApp,
    label: &str,
    start: Option<Instant>,
    expected: usize,
) -> Result<(), String> {
    let elapsed = start.map_or(0., |s| s.elapsed().as_secs_f64() * 1000.);
    pause(cx, 800).await;
    let mut samples = [0; 5];
    let mut live = [0; 5];
    for value in &mut samples {
        (*value, live) = ghostty_host::workspace_footprint();
        pause(cx, 120).await;
    }
    let windows = cx.update(|cx| projects::windows(cx).len());
    samples.sort();
    if samples[0] == 0 || windows != expected {
        return Err(format!("{label} samples={samples:?} windows={windows}"));
    }
    eprintln!(
        "workspace-performance {label} {:.2} MiB {elapsed:.2} ms windows={windows}",
        samples[2] as f64 / 1048576.
    );
    let [native, terminals, previews, views, layers] = live;
    eprintln!(
        "workspace-live {label} windows={native} terminals={terminals} previews={previews} views={views} layers={layers}"
    );
    Ok(())
}
type Handle = WindowHandle<Workbench>;
async fn open(
    cx: &mut AsyncApp,
    engine: &Engine,
    store: &Store,
    dir: &Path,
) -> Result<Handle, String> {
    let session = Session::open(Some(dir.to_owned()), PathBuf::new(), Some(store.clone()))
        .map_err(|e| e.to_string())?
        .prepare(false, None);
    projects::launch(session, engine.clone(), Mode::Files, cx).await?;
    cx.update(|cx| {
        projects::windows(cx)
            .into_iter()
            .find(|h| h.read(cx).is_ok_and(|s| s.session.root == dir))
    })
    .ok_or_else(|| format!("missing {}", dir.display()))
}
async fn check(cx: &mut AsyncApp, engine: Engine) -> Result<(), String> {
    let (tmp, alpha, beta) = cx
        .background_executor()
        .spawn(async {
            let tmp = tempfile::tempdir()?;
            let root = tmp.path().canonicalize()?;
            Ok::<_, std::io::Error>((tmp, fixture(&root, "Alpha")?, fixture(&root, "Beta")?))
        })
        .await
        .map_err(|e| e.to_string())?;
    let store = Store::new(tmp.path().join("state"));
    sample(cx, "idle-baseline", None, 0).await?;
    let start = Instant::now();
    let main = open(cx, &engine, &store, &alpha).await?;
    sample(cx, "first-workspace", Some(start), 1).await?;
    let start = Instant::now();
    main.update(cx, |s, w, cx| s.workspace_key(true, w, cx))
        .map_err(|e| e.to_string())?;
    loop {
        let ready = main
            .update(cx, |s, w, cx| {
                if s.tools.commands.tasks.len() != 2 {
                    return false;
                }
                s.task_action(tools::Action::Select(0), w, cx);
                s.tools.visible && s.tools.tasks_visible
            })
            .map_err(|e| e.to_string())?;
        if ready {
            break;
        }
        if start.elapsed() > Duration::from_secs(6) {
            return Err("tasks".to_owned());
        }
        pause(cx, 35).await;
    }
    sample(cx, "tasks", Some(start), 1).await?;
    let start = Instant::now();
    main.update(cx, |s, w, cx| {
        s.workspace_key(false, w, cx);
        s.read_file("README.md".into(), w, cx);
    })
    .map_err(|e| e.to_string())?;
    loop {
        if main
            .update(cx, |s, _, cx| {
                if s.browser.document.is_some() && !s.preview {
                    s.render_preview(cx);
                }
                s.preview && s.web.as_ref().is_some_and(Pane::markdown_rendered)
            })
            .map_err(|e| e.to_string())?
        {
            break;
        }
        if start.elapsed() > Duration::from_secs(6) {
            return Err("markdown".to_owned());
        }
        pause(cx, 35).await;
    }
    sample(cx, "markdown", Some(start), 1).await?;
    main.update(cx, |s, w, cx| s.close_authorized(w, cx))
        .map_err(|e| e.to_string())?;
    sample(cx, "after-close", None, 0).await?;
    store
        .record_at_quit(&[beta.clone(), alpha.clone()])
        .map_err(|e| e.to_string())?;
    let start = Instant::now();
    let restored = store.restore().map_err(|e| e.to_string())?;
    if restored != [beta.clone(), alpha.clone()] {
        return Err("order".to_owned());
    }
    for dir in &restored {
        open(cx, &engine, &store, dir).await?;
    }
    sample(cx, "restore-two", Some(start), 2).await?;
    for (dir, label) in [(&beta, "activate-second"), (&alpha, "switch-back")] {
        let start = Instant::now();
        open(cx, &engine, &store, dir).await?;
        sample(cx, label, Some(start), 2).await?;
    }
    for h in cx.update(|cx| projects::windows(cx)) {
        h.update(cx, |s, w, cx| s.close_authorized(w, cx))
            .map_err(|e| e.to_string())?;
    }
    sample(cx, "after-closing-multiple", None, 0).await?;
    Ok(())
}
pub(crate) fn run(cx: &mut App, engine: Engine) {
    cx.activate(true);
    cx.spawn(async move |cx| {
        let cycles = std::env::var("WB_BENCH_CYCLES")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, 50);
        for cycle in 1..=cycles {
            eprintln!("Workspace benchmark cycle {cycle}/{cycles}");
            if let Err(e) = check(cx, engine.clone()).await {
                eprintln!("Workspace benchmark failed {e}");
                cx.update(|cx| cx.quit());
                return;
            }
        }
        let settle = std::env::var("WB_BENCH_SETTLE")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            .min(180);
        for second in 1..=settle {
            pause(cx, 1000).await;
            if second == 1 || second % 5 == 0 || second == settle {
                let (bytes, [native, terminals, previews, views, layers]) =
                    ghostty_host::workspace_footprint();
                eprintln!(
                    "workspace-settle {second}s {:.2} MiB windows={native} terminals={terminals} previews={previews} views={views} layers={layers}",
                    bytes as f64 / 1048576.
                );
            }
        }
        eprintln!("Workspace benchmark complete");
        cx.update(|cx| cx.quit());
    })
    .detach();
}
