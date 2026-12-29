//! Local repeatable search profile. All files belong to this process's temp directory.
use std::{fs, io, sync::atomic::AtomicBool, time::Instant};
use workbench_services::search::Query;

fn scanner() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/ripgrep/rg")
}

fn main() -> io::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--large") {
        return large();
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let source = "let value = compute(settings, defaults); // no match\r\n".repeat(320);
    for n in 0..72 {
        let folder = root.join(format!("module{n}/src"));
        fs::create_dir_all(&folder)?;
        for file in 0..36 {
            fs::write(folder.join(format!("unit{file}.rs")), &source)?;
        }
    }
    fs::write(
        root.join("module6/src/中文.rs"),
        "// 中文👩‍💻\r\nfn UniqueNeedle() {}\r\n",
    )?;
    let cancel = AtomicBool::new(false);
    for (name, folder, regex, pattern) in [
        ("scope", "module6/src", false, "uniqueneedle"),
        ("scope-folded", "MODULE6/SRC", false, "uniqueneedle"),
        ("project", "", false, "uniqueneedle"),
        ("regex", "", true, "unique[nN]eedle"),
    ] {
        let q = Query {
            text: true,
            folder: folder.into(),
            pattern: pattern.into(),
            regex,
            ..Default::default()
        };
        let mut times = Vec::new();
        for _ in 0..5 {
            let t = Instant::now();
            let results = q.search_text_with(&scanner(), &root, &[], &cancel, |_| {})?;
            times.push(t.elapsed());
            assert_eq!(results.hits.len(), 1);
            assert_eq!(results.hits[0].line, 2);
            assert_eq!(
                results.hits[0].selection("x\nfn UniqueNeedle() {}"),
                (5, 12)
            );
        }
        times.sort_unstable();
        println!(
            "{name} median={:?} range={:?}..{:?}",
            times[2], times[0], times[4]
        );
    }
    Ok(())
}

fn stats(label: &str, mut samples: Vec<f64>) {
    samples.sort_by(f64::total_cmp);
    let n = samples.len();
    let median = (samples[(n - 1) / 2] + samples[n / 2]) / 2.;
    println!(
        "{label} n={n} median={median:.3} p95={:.3} max={:.3} ms",
        samples[(95 * n).div_ceil(100) - 1],
        samples[n - 1]
    );
}

// No cache purges. Report the first pass separately from warm repeats.
fn large() -> io::Result<()> {
    use workbench_services::search::FileIndex;
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let source = "let value = compute(settings, defaults); // no match\r\n".repeat(197);
    let mut bytes = 0;
    for n in 0..100 {
        let folder = root.join(format!("module{n:02}/src"));
        fs::create_dir_all(&folder)?;
        for file in 0..100 {
            let mut body = format!("// {n:02}-{file:02}\r\n");
            if (n, file) == (50, 50) {
                body.push_str("fn UniqueNeedle() {} // 中文👩‍💻\r\n");
            }
            body.push_str(&source);
            bytes += body.len();
            fs::write(folder.join(format!("unit{file:02}.rs")), body)?;
        }
    }
    let cancel = AtomicBool::new(false);
    let target = std::path::PathBuf::from("module50/src/unit50.rs");
    println!("10000 files, {bytes} bytes, target {}", target.display());
    for (name, pattern, expected) in [("match", "uniqueneedle", 1), ("miss", "absentneedle", 0)] {
        let query = Query {
            text: true,
            pattern: pattern.into(),
            ..Default::default()
        };
        let mut hits = Vec::new();
        let mut totals = Vec::new();
        for i in 0..=100 {
            let start = Instant::now();
            let mut first = None;
            let results = query.search_text_with(&scanner(), &root, &[], &cancel, |r| {
                if !r.hits.is_empty() {
                    first.get_or_insert_with(|| start.elapsed().as_secs_f64() * 1000.);
                }
            })?;
            let elapsed = start.elapsed().as_secs_f64() * 1000.;
            assert_eq!(results.hits.len(), expected);
            assert_eq!(first.is_some(), expected == 1);
            if let Some(hit) = results.hits.first() {
                assert_eq!(hit.path, target);
                assert_eq!(hit.line, 2);
            }
            if i == 0 {
                println!("{name} initial first_ms={first:?} total_ms={elapsed:.3}");
                continue;
            }
            if let Some(ms) = first {
                hits.push(ms);
            }
            totals.push(elapsed);
        }
        if expected == 1 {
            stats("first-result", hits);
        }
        stats(name, totals);
    }
    let start = Instant::now();
    let index = FileIndex::build(&root, &cancel)?;
    println!(
        "index build_ms={:.3}",
        start.elapsed().as_secs_f64() * 1000.
    );
    let mut times = Vec::new();
    for _ in 0..100 {
        let start = Instant::now();
        let results = index.lookup("unit50.rs", "module50/src", &cancel)?;
        times.push(start.elapsed().as_secs_f64() * 1000.);
        assert_eq!(results.hits.len(), 1);
        assert_eq!(results.hits[0].path, target);
    }
    stats("index-lookup", times);
    Ok(())
}
