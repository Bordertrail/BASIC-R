use super::*;
use crate::configuration::{Commands, MAX_TASKS, single_line_trim, task_key};
use regex::Regex;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    io::Read,
    os::unix::fs::OpenOptionsExt,
};

// Only fields used by ProjectWorkspaceSuggestions are decoded. Invalid
// entries in a script or dependency map invalidate the whole manifest.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackageManifest {
    scripts: Option<HashMap<String, String>>,
    package_manager: Option<String>,
    dependencies: Option<HashMap<String, String>>,
    dev_dependencies: Option<HashMap<String, String>>,
}
impl PackageManifest {
    fn load(dir: &Path) -> Option<Self> {
        let raw = read(&dir.join("package.json"));
        serde_json::from_str(raw.strip_prefix('\u{feff}').unwrap_or(&raw)).ok()
    }
    fn manager(&self) -> Option<String> {
        self.package_manager
            .as_deref()?
            .split('@')
            .find(|s| !s.is_empty())
            .filter(|s| matches!(*s, "bun" | "yarn" | "npm" | "pnpm"))
            .map(str::to_owned)
    }
    fn script(&self, name: &str) -> Option<&str> {
        self.scripts
            .as_ref()?
            .get(name)
            .map(String::as_str)
            .filter(|v| !trim_manifest(v).is_empty())
    }
}
// Only append arguments to a direct dev-server invocation. A dependency on
// Vite alone doesn't mean that the project's dev script forwards Vite flags.
fn vite_server(script: &str) -> bool {
    if script.contains([';', '&', '|', '>', '<', '\n', '\r', '`', '#']) || script.contains("$(") {
        return false;
    }
    let Some(words) = shlex::split(script) else {
        return false;
    };
    let mut args = words.iter().map(String::as_str).peekable();
    while args.peek().is_some_and(|v| {
        matches!(*v, "env" | "cross-env")
            || v.split_once('=')
                .is_some_and(|(key, _)| !key.is_empty() && !key.starts_with('-'))
    }) {
        args.next();
    }
    if !matches!(
        args.next(),
        Some("vite" | "./node_modules/.bin/vite" | "node_modules/.bin/vite")
    ) {
        return false;
    }
    !matches!(
        args.peek(),
        Some(&("build" | "preview" | "optimize" | "help"))
    ) && !args.any(|arg| {
        matches!(arg, "--host" | "--" | "--help" | "--version") || arg.starts_with("--host=")
    })
}

#[derive(Clone, Default)]
pub struct Suggestions {
    pub manual_start: bool,
    pub paths: HashMap<String, String>,
    pub raw_tasks: Vec<Task>,
    pub tasks: Vec<Task>,
    pub frontend: Vec<String>,
    pub backend: Vec<String>,
    pub tools: BTreeSet<String>,
}
fn trim_manifest(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_whitespace() || c == '\u{200b}')
}

// Swift's sets compare canonically equivalent names as equal but launch the
// spelling from the manifest. Keep the original for the actual command.
fn add_name(names: &mut BTreeMap<String, String>, value: &str) {
    names
        .entry(crate::collation::display_key(value))
        .or_insert_with(|| value.to_owned());
}

// The three anchored source patterns use Swift's Unicode line boundaries.
// Normalize the search view only. Commands never contain line boundaries.
fn multiline(text: String) -> String {
    const BREAKS: [char; 6] = ['\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'];
    if !text.contains(BREAKS) {
        return text;
    }
    text.replace("\r\n", "\n").replace(BREAKS, "\n")
}

fn quote(text: &str) -> String {
    static UNSAFE: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"[^\w@%+=:,./-]").unwrap());
    if !text.is_empty() && !UNSAFE.is_match(text) {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', "'\"'\"'"))
}
fn read(file: &Path) -> String {
    let limit = if file
        .file_name()
        .is_some_and(|n| n == "pom.xml" || n == "package.json")
    {
        2_000_000
    } else {
        96 * 1024
    };
    let Ok(f) = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(file)
    else {
        return String::new();
    };
    if !f
        .metadata()
        .is_ok_and(|m| m.is_file() && (limit != 2_000_000 || m.len() <= limit))
    {
        return String::new();
    }
    let mut data = vec![];
    let _ = f.take(limit).read_to_end(&mut data);
    String::from_utf8_lossy(&data).into_owned()
}
// Many modules in a workspace use the same manifest grammar. Compile each
// literal once and keep order and duplicate handling local to the detector.
macro_rules! pattern {
    ($expr:literal) => {{
        static RE: std::sync::LazyLock<Regex> =
            std::sync::LazyLock::new(|| Regex::new($expr).unwrap());
        &*RE
    }};
}

fn table_lines<'s>(
    text: &'s str,
    tables: &'static [&'static str],
) -> impl Iterator<Item = &'s str> {
    let mut selected = false;
    text.split([
        '\r', '\n', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
    ])
    .map(single_line_trim)
    .filter(move |line| {
        if line.starts_with('[') {
            selected = tables.contains(line);
        }
        selected && !line.is_empty()
    })
}
impl Suggestions {
    pub fn scan(root: &Path) -> Self {
        Self::scan_scope(root, Scope::Tasks, false)
    }
    pub fn services(root: &Path) -> Self {
        Self::scan_scope(root, Scope::Services, false)
    }
    pub(crate) fn workspace(root: &Path) -> Self {
        Self::scan_scope(root, Scope::Tasks, true)
    }
    fn scan_scope(root: &Path, scope: Scope, workspace: bool) -> Self {
        let tasks = matches!(scope, Scope::Tasks);
        let mut all = Self::default();
        walk(scope, root, std::iter::empty(), |m| {
            let rel = m.dir.strip_prefix(root).unwrap().to_string_lossy();
            let mut module = Self::default();
            module.detect(&m, rel.as_ref(), tasks, workspace);
            if !tasks {
                module.tasks.clear();
            }
            if module.frontend.is_empty() && module.backend.is_empty() && module.tasks.is_empty() {
                return true;
            }
            all.manual_start |= module.manual_start;
            all.tools.extend(module.tools);
            all.raw_tasks
                .extend(module.tasks.into_iter().take(MAX_TASKS));
            for (out, starts) in [
                (&mut all.frontend, module.frontend),
                (&mut all.backend, module.backend),
            ] {
                for cmd in starts.into_iter().take(64) {
                    if cmd.chars().any(char::is_control) {
                        continue;
                    }
                    let launch = if rel.is_empty() {
                        cmd
                    } else {
                        format!("cd {} && {cmd}", quote(&format!("./{rel}")))
                    };
                    all.paths.insert(
                        launch.clone(),
                        if rel.is_empty() {
                            ".".to_owned()
                        } else {
                            rel.to_string()
                        },
                    );
                    out.push(launch);
                }
            }
            true
        });
        let mut counts = HashMap::new();
        for t in &all.raw_tasks {
            *counts.entry(task_key(&t.name)).or_insert(0) += 1;
        }
        // The default run list is capped. The review sheet must still let
        // users select later modules instead of the first 64 suggestions.
        all.tasks = all.raw_tasks.iter().take(MAX_TASKS).cloned().collect();
        for t in &mut all.tasks {
            if counts[&task_key(&t.name)] > 1 {
                t.name = format!("{} ({})", t.name, t.directory.as_deref().unwrap_or("."));
            }
        }
        all
    }
    pub fn defaults(&self) -> Commands {
        let one = |items: &[String]| (items.len() == 1).then(|| items[0].clone());
        Commands {
            frontend: one(&self.frontend),
            backend: one(&self.backend),
            tasks: self.tasks.clone(),
            endpoints: None,
        }
    }
    fn tool(&mut self, name: &str) {
        self.tools.insert(name.into());
    }
    fn start(&mut self, command: String, frontend: bool) {
        if self.backend.len() + self.frontend.len() >= 64 || command.chars().any(char::is_control) {
            return;
        }
        if frontend {
            self.frontend.push(command);
        } else {
            self.backend.push(command);
        }
        self.manual_start = true;
    }
    fn backend_command(&mut self, command: String) {
        self.start(command, false);
    }
    fn frontend_command(&mut self, command: String) {
        self.start(command, true);
    }
    fn task(&mut self, name: &str, command: &str) {
        if self.tasks.len() < MAX_TASKS && !command.chars().any(char::is_control) {
            self.tasks.push(Task {
                name: name.into(),
                command: command.into(),
                directory: None,
                artifacts: None,
            });
        }
    }
    fn pair(&mut self, role: &str, build: &str, test: &str) {
        self.task(&format!("{role} Build"), build);
        self.task(&format!("{role} Test"), test)
    }
    fn detect(&mut self, m: &Listing, relative: &str, tasks: bool, workspace: bool) {
        let d = &m.dir;
        let depth = Path::new(relative).components().count();
        let exists = |path: &str| d.join(path).canonicalize().is_ok_and(|p| p.starts_with(d));
        let script = |name: &str| read(&d.join(name));
        let wrapper = |name: &str, fallback: &str| {
            for (level, dir) in d.ancestors().take(depth + 1).enumerate() {
                let file = dir.join(name);
                if file.symlink_metadata().is_ok_and(|v| v.is_file()) {
                    return format!(
                        "{}{}{name}",
                        if executable(&file) { "" } else { "/bin/sh " },
                        if level == 0 {
                            "./".to_owned()
                        } else {
                            "../".repeat(level)
                        }
                    );
                }
            }
            fallback.to_string()
        };
        if m.has("package.json")
            && let Some(pkg) = PackageManifest::load(d)
        {
            let folder = d
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            let dep = |names: &[&str]| {
                [&pkg.dependencies, &pkg.dev_dependencies]
                    .into_iter()
                    .flatten()
                    .any(|map| names.iter().any(|n| map.contains_key(*n)))
            };
            let back = matches!(folder.as_str(), "api" | "backend" | "server")
                || dep(&["@hapi/hapi", "@nestjs/core", "express", "fastify", "koa"]);
            let front = !back
                && (matches!(folder.as_str(), "client" | "frontend" | "ui" | "web")
                    || dep(&[
                        "@angular/core",
                        "@sveltejs/kit",
                        "@vue/cli-service",
                        "astro",
                        "next",
                        "nuxt",
                        "parcel",
                        "react",
                        "react-dom",
                        "react-scripts",
                        "solid-js",
                        "svelte",
                        "vite",
                        "vue",
                    ]));
            let manager = d
                .ancestors()
                .take(depth + 1)
                .enumerate()
                .find_map(|(level, dir)| {
                    let declared = if level == 0 {
                        pkg.manager()
                    } else {
                        PackageManifest::load(dir).and_then(|m| m.manager())
                    };
                    if declared.is_some() {
                        return declared;
                    }
                    [
                        ("pnpm-lock.yaml", "pnpm"),
                        ("yarn.lock", "yarn"),
                        ("bun.lock", "bun"),
                        ("bun.lockb", "bun"),
                        ("package-lock.json", "npm"),
                    ]
                    .into_iter()
                    .find(|(file, _)| dir.join(file).exists())
                    .map(|(_, n)| n.to_string())
                })
                .unwrap_or_else(|| "npm".into());
            if let Some(start) = ["dev", "serve", "start"]
                .into_iter()
                .find(|s| pkg.script(s).is_some())
            {
                let vite = workspace && !back && pkg.script(start).is_some_and(vite_server);
                let front = front || vite;
                self.manual_start |= !front && !back;
                self.tool(&manager);
                let mut cmd = format!("{manager} run {start}");
                if vite {
                    if manager == "npm" {
                        cmd.push_str(" --");
                    }
                    cmd.push_str(" --host 0.0.0.0");
                }
                if front {
                    self.frontend.push(cmd)
                } else {
                    self.backend.push(cmd)
                }
            }
            if tasks
                && ["build", "test"]
                    .iter()
                    .any(|name| pkg.script(name).is_some())
            {
                self.tool(&manager);
            }
            for (cmd, title) in [("build", "Build"), ("test", "Test")] {
                if tasks
                    && let Some(script) = pkg.script(cmd)
                    && !(cmd == "test" && script.contains("Error: no test specified"))
                {
                    self.task(
                        &format!("{} {title}", if front { "Frontend" } else { "Node" }),
                        &format!("{manager} run {cmd}"),
                    );
                }
            }
        }
        if m.has("pom.xml") {
            let manifest = script("pom.xml");
            if let Ok(doc) = roxmltree::Document::parse(&manifest) {
                let project = doc.root_element();
                fn child<'a, 'b>(
                    node: roxmltree::Node<'a, 'b>,
                    tag: &str,
                ) -> Option<roxmltree::Node<'a, 'b>> {
                    node.children().find(|v| v.has_tag_name(tag))
                }
                let parent = child(project, "packaging").and_then(|v| v.text()) == Some("pom");
                let spring_boot = !parent
                    && child(project, "build")
                        .and_then(|n| child(n, "plugins"))
                        .is_some_and(|plugins| {
                            plugins.children().any(|p| {
                                p.has_tag_name("plugin")
                                    && child(p, "artifactId").and_then(|n| n.text())
                                        == Some("spring-boot-maven-plugin")
                                    && child(p, "configuration")
                                        .and_then(|n| child(n, "skip"))
                                        .and_then(|n| n.text())
                                        != Some("true")
                            })
                        });
                let builds = !parent
                    || child(project, "modules")
                        .and_then(|n| child(n, "module"))
                        .is_some();
                if project.has_tag_name("project") && (spring_boot || tasks && builds) {
                    self.tool("java");
                    let mut runner = wrapper("mvnw", "mvn");
                    if runner == "mvn" {
                        self.tool("mvn");
                    }
                    if tasks && let Some(props) = child(project, "properties") {
                        for key in [
                            "maven.compiler.release",
                            "java.version",
                            "maven.compiler.target",
                            "maven.compiler.source",
                        ] {
                            if let Some(ver) =
                                child(props, key).and_then(|n| n.text()).map(trim_manifest)
                            {
                                let digits = ver.strip_prefix("1.").unwrap_or(ver);
                                if (1..=2).contains(&digits.len())
                                    && digits.bytes().all(|b| b.is_ascii_digit())
                                {
                                    runner = format!(
                                        "JAVA_HOME=\"$(/usr/libexec/java_home -F -v {ver})\" && export JAVA_HOME && {runner}"
                                    );
                                    break;
                                }
                            }
                        }
                    }
                    if spring_boot {
                        self.backend.push(format!("{runner} spring-boot:run"));
                    }
                    self.task("Maven Package", &format!("{runner} -B -DskipTests package"));
                    self.task("Maven Test", &format!("{runner} -B test"));
                }
            }
        }
        if let Some(name) = ["build.gradle.kts", "build.gradle"]
            .into_iter()
            .find(|n| m.has(n))
        {
            self.tool("java");
            let runner = wrapper("gradlew", "gradle");
            if runner == "gradle" {
                self.tool("gradle");
            }
            let build = script(name);
            if build.contains("org.springframework.boot") || build.contains("bootRun") {
                self.backend_command(format!("{runner} bootRun"));
            } else if build.contains("application") || build.contains("mainClass") {
                self.backend_command(format!("{runner} run"));
            }
            self.pair(
                "Gradle",
                &format!("{runner} build"),
                &format!("{runner} test"),
            );
        }
        if m.has("Cargo.toml") {
            self.tool("cargo");
            let manifest = script("Cargo.toml");
            let mut bins = BTreeMap::new();
            for line in table_lines(&manifest, &["[[bin]]"]) {
                if bins.len() >= 32 {
                    break;
                }
                if let Some(name) = pattern!(r#"^name\s*=\s*["']([\w.-]+)["']"#).captures(line) {
                    add_name(&mut bins, &name[1]);
                }
            }
            if exists("src/bin")
                && let Ok(entries) = fs::read_dir(d.join("src/bin"))
            {
                for e in entries.flatten() {
                    if bins.len() >= 32 {
                        break;
                    }
                    let Ok(name) = e.file_name().into_string() else {
                        continue;
                    };
                    if name.starts_with('.') || !visible(&e) {
                        continue;
                    }
                    if let Some(stem) = name.strip_suffix(".rs") {
                        add_name(&mut bins, stem);
                    } else if exists(&format!("src/bin/{name}/main.rs")) {
                        add_name(&mut bins, &name);
                    }
                }
            }
            if exists("src/main.rs")
                && !bins.is_empty()
                && let Some(package) =
                    pattern!(r#"\[package\][^\[]*?\bname\s*=\s*["']([\w.-]+)["']"#)
                        .captures(&manifest)
            {
                add_name(&mut bins, &package[1]);
            }
            if bins.len() > 1 && !manifest.contains("default-run") {
                for bin in bins.into_values().take(32) {
                    self.backend_command(format!("cargo run --bin {}", quote(&bin)));
                }
            } else if !bins.is_empty() || exists("src/main.rs") || manifest.contains("default-run")
            {
                self.backend_command("cargo run".into());
            }
            self.pair("Cargo", "cargo build --release", "cargo test");
        }
        if m.has("go.mod") {
            self.tool("go");
            let mut entries = vec![];
            if script("main.go").contains("package main") {
                entries.push(quote("."));
            }
            if exists("cmd")
                && let Ok(dirs) = fs::read_dir(d.join("cmd"))
            {
                let mut folders = dirs
                    .flatten()
                    .filter_map(|entry| {
                        let name = entry.file_name().into_string().ok()?;
                        let ext = name.rsplit_once('.').map_or("", |v| v.1);
                        (!name.starts_with('.')
                            && !name.chars().any(char::is_control)
                            && child_directory(&name, ext)
                            && entry.file_type().is_ok_and(|kind| kind.is_dir())
                            && visible(&entry))
                        .then_some(name)
                    })
                    .take(32)
                    .collect::<Vec<_>>();
                objc2::rc::autoreleasepool(|_| {
                    folders.sort_by_cached_key(|name| crate::collation::Name::new(name))
                });
                for name in folders {
                    let path = format!("./cmd/{name}");
                    if script(&format!("{path}/main.go")).contains("package main") {
                        entries.push(quote(&path));
                    }
                }
            }
            for entry in &entries {
                self.backend_command(format!("go run {entry}"));
            }
            let build = if entries.is_empty() {
                "go build ./...".into()
            } else {
                format!("mkdir -p bin && go build -o ./bin/ {}", entries.join(" "))
            };
            self.pair("Go", &build, "go test ./...");
        }
        self.additional(m);
        if !relative.is_empty() {
            for task in &mut self.tasks {
                task.directory = Some(relative.into());
            }
        }
    }
}
impl Suggestions {
    fn additional(&mut self, m: &Listing) {
        let d = &m.dir;
        let exists = |path: &str| d.join(path).canonicalize().is_ok_and(|p| p.starts_with(d));
        let script = |name: &str| read(&d.join(name));
        if m.any(&[
            "pyproject.toml",
            "requirements.txt",
            "setup.py",
            "Pipfile",
            "manage.py",
            "app.py",
            "main.py",
        ]) {
            let py = [".venv/bin/python", "venv/bin/python"]
                .into_iter()
                .find(|p| executable(&d.join(p)))
                .unwrap_or("python3");
            if py == "python3" {
                self.tool(py);
            }
            if m.has("manage.py") {
                self.backend_command(format!("{py} manage.py runserver"));
            }
            let pyproject = if m.has("pyproject.toml") {
                script("pyproject.toml")
            } else {
                String::new()
            };
            for line in table_lines(&pyproject, &["[project.scripts]", "[tool.poetry.scripts]"]) {
                if let Some(found) = pattern!(r#"^["']?([a-zA-Z_][\w.-]*)["']?\s*="#).captures(line)
                {
                    let name = &found[1];
                    let binary = py.replace("/python", &format!("/{name}"));
                    if py != "python3" && executable(&d.join(&binary)) {
                        self.backend_command(binary);
                    } else if exists("poetry.lock") {
                        self.tool("poetry");
                        self.backend_command(format!("poetry run {name}"));
                    } else if exists("uv.lock") {
                        self.tool("uv");
                        self.backend_command(format!("uv run {name}"));
                    }
                }
            }
            for stem in ["main", "app"] {
                let name = format!("{stem}.py");
                if !m.has(&name) {
                    continue;
                }
                let contents = multiline(script(&name));
                if let Some(instance) =
                    pattern!(r"(?m)^\s*([A-Za-z_]\w*)\s*=\s*(?:fastapi\.)?FastAPI\s*\(")
                        .captures(&contents)
                {
                    self.backend_command(format!(
                        "{py} -m uvicorn {stem}:{} --reload",
                        &instance[1]
                    ));
                } else if contents.contains("Flask(") {
                    self.backend_command(format!("{py} -m flask --app {stem} run"));
                } else if !m.has("manage.py") {
                    self.backend_command(format!("{py} {name}"));
                }
            }
            if m.any(&["pyproject.toml", "setup.py"]) {
                self.task("Python Build", &format!("{py} -m build"));
            }
            self.task(
                "Python Test",
                &format!(
                    "{py} {}",
                    if m.has("manage.py") {
                        "manage.py test"
                    } else {
                        "-m pytest"
                    }
                ),
            );
        }
        if m.has("pubspec.yaml") && pattern!(r"sdk:\s*flutter\b").is_match(&script("pubspec.yaml"))
        {
            self.tool("flutter");
            if exists("lib/main.dart") {
                self.frontend_command("flutter run".into());
            }
            for (dir, target) in [
                ("macos", "macos"),
                ("web", "web"),
                ("android", "apk"),
                ("ios", "ios"),
            ] {
                if exists(dir) {
                    self.task(
                        &format!("Flutter Build {target}"),
                        &format!("flutter build {target}"),
                    );
                }
            }
            self.task("Flutter Test", "flutter test");
        }
        for f in [".csproj", ".sln", ".slnx"]
            .into_iter()
            .flat_map(|ext| m.names.iter().filter(move |name| name.ends_with(ext)))
        {
            self.tool("dotnet");
            let target = quote(&format!("./{f}"));
            if f.ends_with(".csproj") {
                let source = script(f);
                if !source.contains("Microsoft.NET.Test.Sdk")
                    && !source.contains("<IsTestProject>true")
                    && (source.contains("Sdk.Web")
                        || source.contains("Sdk.Worker")
                        || source.contains(">Exe<")
                        || exists("Program.cs"))
                {
                    self.backend_command(format!("dotnet run --project {target}"));
                }
            }
            self.pair(
                &format!(".NET {f}"),
                &format!("dotnet build {target}"),
                &format!("dotnet test {target}"),
            );
        }
        if m.has("CMakeLists.txt") {
            self.tool("cmake");
            self.tool("ctest");
            for found in pattern!(r"(?im)^\s*add_executable\s*\(\s*([a-z0-9_][\w.+-]*)[\s)]")
                .captures_iter(&multiline(script("CMakeLists.txt")))
                .take(32)
            {
                self.backend_command(format!("./build/{}", &found[1]));
            }
            self.pair(
                "CMake",
                "cmake -S . -B build && cmake --build build",
                "ctest --test-dir build --output-on-failure",
            );
        } else if m.has("Makefile") {
            self.tool("make");
            let makefile = multiline(script("Makefile"));
            let targets = pattern!(r"(?m)^(run|start|test|check|build|all)\s*:")
                .captures_iter(&makefile)
                .map(|c| c.get(1).unwrap().as_str())
                .collect::<BTreeSet<_>>();
            for target in ["run", "start"] {
                if targets.contains(target) {
                    self.backend_command(format!("make {target}"));
                }
            }
            self.task(
                "Make Build",
                if targets.contains("build") {
                    "make build"
                } else {
                    "make"
                },
            );
            if targets.contains("test") {
                self.task("Make Test", "make test");
            } else if targets.contains("check") {
                self.task("Make Test", "make check");
            }
        }
        if m.has("Package.swift") {
            self.tool("swift");
            let manifest = script("Package.swift");
            let mut products = BTreeMap::new();
            for product in
                pattern!(r#"\.executable\s*\(\s*name:\s*"([\w.-]+)""#).captures_iter(&manifest)
            {
                add_name(&mut products, &product[1]);
            }
            if products.is_empty()
                && (manifest.contains(".executableTarget") || exists("Sources/main.swift"))
            {
                let targets = pattern!(r#"\.executableTarget\s*\(\s*name:\s*"([\w.-]+)""#)
                    .captures_iter(&manifest)
                    .take(32)
                    .map(|c| c.get(1).unwrap().as_str())
                    .collect::<Vec<_>>();
                if targets.len() <= 1 {
                    self.backend_command("swift run".into());
                } else {
                    for target in targets {
                        self.backend_command(format!("swift run {target}"));
                    }
                }
            } else {
                for name in products.into_values().take(32) {
                    self.backend_command(format!("swift run {name}"));
                }
            }
            self.pair("Swift", "swift build -c release", "swift test");
        }
        for file in m.names.iter().filter(|f| f.ends_with(".xcodeproj")) {
            self.tool("xcodebuild");
            let name = file.strip_suffix(".xcodeproj").unwrap();
            let cmd = format!(
                "xcodebuild -project {} -scheme {} -derivedDataPath build",
                quote(&format!("./{file}")),
                quote(name)
            );
            self.pair(
                &format!("Xcode {name}"),
                &format!("{cmd} build"),
                &format!("{cmd} test"),
            );
            if script(&format!("{file}/project.pbxproj"))
                .contains("com.apple.product-type.application")
            {
                self.frontend_command(format!(
                    "open {}",
                    quote(&format!("./build/Build/Products/Debug/{name}.app"))
                ));
            }
        }
        if m.has("composer.json") {
            self.tool("php");
            self.tool("composer");
            let input = script("composer.json");
            let data =
                serde_json::from_str::<Value>(input.strip_prefix('\u{feff}').unwrap_or(&input))
                    .unwrap_or_default();
            let has = |n: &str| data["scripts"].get(n).is_some();
            if m.has("artisan") {
                self.backend_command("php artisan serve".into());
            } else if has("start") {
                self.backend_command("composer run start".into());
            } else if exists("public/index.php") {
                self.backend_command("php -S localhost:8000 -t public".into());
            } else if m.has("index.php") {
                self.backend_command("php -S localhost:8000".into());
            }
            self.task(
                "Composer Build",
                if has("build") {
                    "composer run build"
                } else {
                    "mkdir -p dist && composer archive --format=zip --dir=dist"
                },
            );
            if has("test") {
                self.task("PHP Test", "composer run test");
            } else if m.has("artisan") {
                self.task("PHP Test", "php artisan test");
            } else if data["require-dev"].get("phpunit/phpunit").is_some()
                || m.any(&["phpunit.xml", "phpunit.xml.dist"])
            {
                self.task("PHP Test", "vendor/bin/phpunit");
            }
        }
        if m.has("Gemfile") || m.suffix(".gemspec") {
            self.tool("ruby");
            let prefix = if m.has("Gemfile") {
                self.tool("bundle");
                "bundle exec "
            } else {
                ""
            };
            let rails = exists("bin/rails") || exists("config/application.rb");
            if rails {
                self.backend_command(format!("{prefix}rails server"));
            } else if m.has("config.ru") {
                self.backend_command(format!("{prefix}rackup"));
            }
            for spec in m.names.iter().filter(|v| v.ends_with(".gemspec")) {
                self.task(
                    &format!("Gem Build {spec}"),
                    &format!("gem build {}", quote(&format!("./{spec}"))),
                );
            }
            if rails {
                self.task("Rails Assets", &format!("{prefix}rails assets:precompile"));
            } else if script("Rakefile").contains("build") {
                self.task("Ruby Build", &format!("{prefix}rake build"));
            }
            if exists("spec") || script("Gemfile").contains("rspec") {
                self.task("Ruby Test", &format!("{prefix}rspec"));
            } else if rails {
                self.task("Rails Test", &format!("{prefix}rails test"));
            } else if m.has("Rakefile") {
                self.task("Ruby Test", &format!("{prefix}rake test"));
            }
        }
    }
}
