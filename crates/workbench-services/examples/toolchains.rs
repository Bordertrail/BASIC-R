//! Opt-in, offline check for a Mac with Xcode, Rust, Node/npm, Go, Ruby
//! and Maven installed. Only the temporary, embedded projects run commands.
use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use workbench_services::{
    configuration::Task,
    modules::{Artifacts, Suggestions},
    tasks::{Execution, Record},
    workspace::Store,
};

const FILES: &[(&str, &str)] = &[
    (
        "Rust 客户端/Cargo.toml",
        "[package]\nname='rust-fixture'\nversion='0.1.0'\nedition='2021'\n",
    ),
    (
        "Rust 客户端/src/main.rs",
        r#"fn main() { println!("编译成功"); }
#[test] fn value() { assert_eq!("应用".chars().count(),2); }
"#,
    ),
    ("Go 后端/go.mod", "module example.test/worker\n\ngo 1.20\n"),
    (
        "Go 后端/cmd/worker/main.go",
        "package main\nfunc double(n int) int { return n+n }\nfunc main(){println(double(21))}\n",
    ),
    (
        "Go 后端/cmd/worker/main_test.go",
        r#"package main
import "testing"
func TestWorker(t *testing.T) { if double(21)!=42 { t.Fatal("result") } }
"#,
    ),
    (
        "web/package.json",
        r#"{"name":"sample","private":true,"dependencies":{},"scripts":{"build":"node build.js","test":"node check.js"}}"#,
    ),
    (
        "web/build.js",
        r#"const fs = require('node:fs')
fs.mkdirSync('dist',{recursive:true})
fs.writeFileSync('dist/index.html', '<p>中文😀</p>')
console.log('build ok')
"#,
    ),
    (
        "web/check.js",
        r#"require('node:assert/strict').equal(require('node:fs').readFileSync('dist/index.html','utf8'),'<p>中文😀</p>')
console.log('test ok')
"#,
    ),
    (
        "脚本/manage.py",
        r#"import sys, unittest
class Example(unittest.TestCase):
    def test_text(self):
        self.assertEqual(len('测试😀'), 3)
if __name__ == "__main__" and sys.argv[1:] == ["test"]:
    unittest.main(argv=[sys.argv[0]])
"#,
    ),
    (
        "原生/Makefile",
        "build:\n\tmkdir -p build\n\tcc -o build/probe main.c\ntest:\n\t./build/probe\n",
    ),
    (
        "原生/main.c",
        "#include <stdio.h>\nint main(void){puts(\"real clang build\");return 0;}\n",
    ),
    (
        "Swift/Package.swift",
        r#"// swift-tools-version: 5.9
import PackageDescription
let package = Package(name: "Greeting", targets: [
  .executableTarget(name: "Greeting"),
  .testTarget(name: "GreetingTests", dependencies: ["Greeting"])
])
"#,
    ),
    (
        "Swift/Sources/Greeting/main.swift",
        "print(\"Swift 运行成功\")\n",
    ),
    (
        "Swift/Tests/GreetingTests/Test.swift",
        "import XCTest\nfinal class Demo: XCTestCase { func testValue() { XCTAssertEqual(21 * 2, 42) } }\n",
    ),
    (
        "Ruby/demo.gemspec",
        r#"Gem::Specification.new do |s|
  s.name = "workbench-demo"
  s.version = "0.1.0"
  s.summary = "Local package"
  s.authors = ["Test"]
  s.files = ["hello.rb"]
  s.license = "MIT"
end
"#,
    ),
    ("Ruby/hello.rb", "puts '本地测试'\n"),
    (
        "Ruby/Rakefile",
        "task :test do\n  raise unless File.exist?('workbench-demo-0.1.0.gem')\n  puts 'local gem verified'\nend\n",
    ),
    (
        "Java/pom.xml",
        r#"<project><modelVersion>4.0.0</modelVersion><groupId>local.test</groupId><artifactId>demo</artifactId><version>1.0</version><packaging>pom</packaging><modules><module>core</module></modules></project>"#,
    ),
    (
        "Java/core/pom.xml",
        r#"<project><modelVersion>4.0.0</modelVersion><groupId>local.test</groupId><artifactId>core</artifactId><version>1.0</version><packaging>pom</packaging></project>"#,
    ),
    ("Java/.mvn/maven.config", "--offline\n"),
];

fn quote(p: &Path) -> String {
    format!("'{}'", p.to_str().unwrap().replace('\'', "'\"'\"'"))
}
fn environment() -> String {
    let cargo = Path::new(env!("CARGO")).parent().unwrap();
    let developer = std::env::var_os("DEVELOPER_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/Applications/Xcode.app/Contents/Developer"));
    format!(
        r#"export PATH={}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
export DEVELOPER_DIR={} CFFIXED_USER_HOME="$HOME" TMPDIR="$HOME/.tmp" XDG_CACHE_HOME="$HOME/.cache"
export CARGO_NET_OFFLINE=true CARGO_HOME="$HOME/.cargo" CARGO_BUILD_JOBS=2
export GOMAXPROCS=2 GOCACHE="$HOME/.cache/go" GOTELEMETRY=off GOPROXY=off GOSUMDB=off
export npm_config_offline=true npm_config_update_notifier=false npm_config_audit=false
export CLANG_MODULE_CACHE_PATH="$HOME/.cache/clang" SWIFTPM_MODULECACHE_OVERRIDE="$HOME/.cache/swift"
export MAVEN_OPTS="-Duser.home=$HOME -Dmaven.repo.local=$HOME/.m2/repository" MAVEN_ARGS=--offline
"#,
        quote(cargo),
        quote(&developer)
    )
}

fn execute(root: &Path, store: &Store, task: &Task) -> io::Result<bool> {
    let start = Instant::now();
    let mut isolated = task.clone();
    isolated.command = format!(
        "{} && {}",
        environment().lines().collect::<Vec<_>>().join(" && "),
        task.command
    );
    let mut execution = Execution::isolated(root, &isolated)?;
    while !execution.finished() {
        if start.elapsed() > Duration::from_secs(180) {
            execution.cancel();
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    let status = execution.join()?;
    let log = execution.output().map(|l| l.text).unwrap_or_default();
    let record = Record::new(task.clone(), start.elapsed(), Ok(status), &log);
    let id = record.id.clone();
    store.record_task(root, record)?;
    let latest = store
        .task_history(root)?
        .into_iter()
        .find(|row| row.id == id)
        .unwrap();
    assert_eq!(latest.task, *task);
    assert_eq!(latest.status, Some(status.status));
    assert_eq!(latest.stopped, status.stopped);
    assert!(log.ends_with(&latest.output));
    let ok = status.status == 0 && !status.stopped;
    eprintln!(
        "{} [{}] status={} elapsed={:.2}s history=true",
        task.name,
        task.command,
        status.status,
        start.elapsed().as_secs_f32()
    );
    if !ok {
        eprintln!(
            "{}\n",
            log.lines()
                .rev()
                .take(12)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    Ok(ok)
}

fn main() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let base = directory.path().canonicalize()?;
    let root = base.join("fixture");
    fs::create_dir_all(root.join(".tmp"))?;
    fs::create_dir_all(root.join(".cache"))?;
    for &(file, source) in FILES {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, source)?;
    }
    let store = Store::new(base.join("history"));
    let plan = Suggestions::scan(&root);
    assert!(plan.manual_start);
    assert_eq!(plan.tasks.len(), 15);
    assert!(Artifacts::scan(&root, &plan.tasks).items.is_empty());
    let mut failed = vec![];
    for task in &plan.tasks {
        if !execute(&root, &store, task)? {
            failed.push(task.name.clone());
        }
    }
    let recorded = store.task_history(&root)?;
    assert_eq!(recorded.len(), plan.tasks.len());
    let artifacts = Artifacts::scan(&root, &plan.tasks);
    assert!(!artifacts.limited);
    let mut missing = vec![];
    for (module, item, is_dir) in [
        ("Rust 客户端", "target/release/rust-fixture", false),
        ("Go 后端", "bin", true),
        ("web", "dist", true),
        ("原生", "build", true),
        ("Swift", "release/Greeting", false),
        ("Ruby", "workbench-demo-0.1.0.gem", false),
    ] {
        let found = artifacts.items.iter().any(|a| {
            a.path.starts_with(module)
                && a.path.ends_with(item)
                && a.directory == is_dir
                && a.modified.is_some()
        });
        eprintln!("Artifact {module} {item} present={found}");
        if !found {
            missing.push(module);
        }
    }
    if !failed.is_empty() || !missing.is_empty() {
        return Err(io::Error::other(format!(
            "Failed {failed:?}, missing {missing:?}"
        )));
    }
    assert!(root.join("Go 后端/bin/worker").is_file());
    assert!(root.join("原生/build/probe").is_file());
    assert_eq!(
        fs::read_to_string(root.join("web/dist/index.html"))?,
        "<p>中文😀</p>"
    );
    eprintln!(
        "Offline toolchains tasks={} history={} outputs=6",
        plan.tasks.len(),
        recorded.len()
    );
    Ok(())
}
