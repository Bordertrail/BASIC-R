use super::*;
use std::os::unix::fs::symlink;
fn write(root: &Path, name: &str, value: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, value).unwrap();
}
fn verify_suffixes(s: &Suggestions, expected: &[&str]) {
    let missing = expected
        .iter()
        .filter(|suffix| {
            !s.backend
                .iter()
                .chain(&s.frontend)
                .any(|v| v.ends_with(**suffix))
        })
        .collect::<Vec<_>>();
    assert!(
        missing.is_empty(),
        "missing {missing:?}, got {:?} {:?}",
        s.frontend,
        s.backend
    );
}
#[test]
fn mixed_stacks_require_explicit_start() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    for (name, value) in [
        ("gradlew", ""),
        (
            "java/build.gradle.kts",
            "plugins { id(\"org.springframework.boot\") }",
        ),
        ("worker/Cargo.toml", "[package]\nname='worker'"),
        ("worker/src/main.rs", ""),
        ("go/go.mod", "module demo"),
        ("go/cmd/first/main.go", "package main"),
        ("go/cmd/second/main.go", "package main"),
        ("py/pyproject.toml", "[project]"),
        ("py/main.py", "api = FastAPI()"),
        (
            "mobile/pubspec.yaml",
            "dependencies:\n  flutter:\n    sdk: flutter",
        ),
        ("mobile/lib/main.dart", ""),
        ("mobile/web/index.html", ""),
        (
            "src/Dot Net/Api Server.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk.Web\"/>",
        ),
        ("native/CMakeLists.txt", "add_executable(server server.cpp)"),
        ("cli/Makefile", "run:\ncheck:"),
        ("swift/Package.swift", ".executableTarget(name: \"tool\")"),
        (
            "apple/Demo.xcodeproj/project.pbxproj",
            "com.apple.product-type.application",
        ),
        ("php/composer.json", "{}"),
        ("php/artisan", ""),
        ("ruby/Gemfile", ""),
        ("ruby/bin/rails", ""),
        (
            "api/package.json",
            r#"{"scripts":{"start":"node index.js","test":"node --test","build":"tsc"}}"#,
        ),
    ] {
        write(root, name, value)
    }
    let s = Suggestions::scan(root);
    let cfg = s.defaults();
    assert!(cfg.frontend.is_none() && cfg.backend.is_none());
    verify_suffixes(
        &s,
        &[
            "../gradlew bootRun",
            "cargo run",
            "go run ./cmd/first",
            "go run ./cmd/second",
            "python3 -m uvicorn main:api --reload",
            "flutter run",
            "dotnet run --project './Api Server.csproj'",
            "./build/server",
            "make run",
            "swift run",
            "Debug/Demo.app",
            "php artisan serve",
            "rails server",
            "npm run start",
        ],
    );
    let commands = cfg
        .tasks
        .iter()
        .map(|t| t.command.as_str())
        .collect::<Vec<_>>();
    let missing = [
        "cargo build --release",
        "cargo test",
        "go test ./...",
        "python3 -m build",
        "python3 -m pytest",
        "flutter build web",
        "flutter test",
        "dotnet build './Api Server.csproj'",
        "make check",
        "ctest --test-dir build --output-on-failure",
        "swift test",
        "php artisan test",
        "bundle exec rails test",
        "npm run build",
        "npm run test",
    ]
    .into_iter()
    .filter(|item| !commands.contains(item))
    .collect::<Vec<_>>();
    assert!(missing.is_empty(), "missing {missing:?}, got {commands:?}");
    assert!(
        commands
            .iter()
            .any(|c| c.contains("xcodebuild") && c.ends_with(" test"))
    );
    assert!(commands.iter().any(|c| c.ends_with("gradlew test")));
}
#[test]
fn build_products_stay_scoped() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    let pairs = [
        ("java/build.gradle", "java/build/libs/api.jar"),
        ("rust/Cargo.toml", "rust/target/release/libdemo.rlib"),
        ("go/go.mod", "go/bin"),
        ("native/CMakeLists.txt", "native/build"),
        ("swift/Package.swift", "swift/.build/release/libcli.dylib"),
        (
            "mobile/pubspec.yaml",
            "mobile/build/app/outputs/flutter-apk/app-release.apk",
        ),
        ("dotnet/Demo.csproj", "dotnet/bin/Debug"),
        (
            "apple/App.xcodeproj/project.pbxproj",
            "apple/build/Build/Products",
        ),
        ("ruby/Gemfile", "ruby/demo.gem"),
        ("php/composer.json", "php/dist"),
        ("py/pyproject.toml", "py/dist"),
    ];
    for (file, output) in pairs {
        write(root, file, "");
        if output.contains('.') {
            write(root, output, "")
        } else {
            write(root, &format!("{output}/demo"), "")
        }
    }
    write(root, "rust/target/release/deps/noise.rlib", "");
    symlink(root, root.join("go/linked")).unwrap();
    symlink(tmp.path().parent().unwrap(), root.join("rust/target/debug")).unwrap();
    let items = Artifacts::scan(root, &[]).items;
    assert_eq!(
        items.into_iter().map(|v| v.path).collect::<BTreeSet<_>>(),
        pairs.into_iter().map(|(_, p)| PathBuf::from(p)).collect()
    );
}
#[test]
fn swift_build_alias_stays_in_build() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    let expected = ".build/arm64-apple-macosx/release/libDemo.dylib";
    for name in ["Package.swift", expected, "outside/libOther.dylib"] {
        write(root, name, "")
    }
    symlink("arm64-apple-macosx/release", root.join(".build/release")).unwrap();
    symlink("../outside", root.join(".build/debug")).unwrap();
    let items = Artifacts::scan(root, &[]).items;
    assert_eq!(
        items.into_iter().map(|v| v.path).collect::<Vec<_>>(),
        [PathBuf::from(expected)]
    );
}
#[test]
fn entrypoints_and_task_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    for (p, v) in [
        ("django/manage.py", ""),
        ("flask/app.py", "app = Flask(__name__)"),
        (
            "cli/pyproject.toml",
            "[project.scripts]\nworker = 'worker:main'",
        ),
        ("cli/uv.lock", ""),
        ("demo/build.gradle.kts", "plugins { application }"),
        ("csharp/Test.sln", ""),
        ("cargo/Cargo.toml", "[package]\nname='demo'"),
        ("cargo/src/bin/one.rs", ""),
        ("cargo/src/bin/two.rs", ""),
    ] {
        write(root, p, v)
    }
    for i in 0..40 {
        write(root, &format!("libraries/{i}/Cargo.toml"), "[package]")
    }
    let s = Suggestions::scan(root);
    verify_suffixes(
        &s,
        &[
            "manage.py runserver",
            "flask --app app run",
            "uv run worker",
            "gradle run",
            "cargo run --bin one",
            "cargo run --bin two",
        ],
    );
    assert_eq!(s.tasks.len(), 64);
    assert_eq!(
        s.tasks
            .iter()
            .map(|t| &t.name)
            .collect::<HashSet<_>>()
            .len(),
        64
    );
    assert!(
        s.tasks
            .iter()
            .any(|t| t.command == "dotnet test ./Test.sln")
    );
}
const SPRING: &str = "<project><build><plugins><plugin><artifactId>spring-boot-maven-plugin</artifactId></plugin></plugins></build></project>";
const WEB: &str = r#"{"scripts":{"dev":"vite","build":"vite build"},"dependencies":{"vite":"5"}}"#;
use crate::configuration::{Commands, Review};
#[test]
fn wraps_nested_quoted_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    write(root, "pnpm-lock.yaml", "");
    write(root, "apps/Web Client/package.json", WEB);
    write(root, "modules/Server's API/pom.xml", SPRING);
    write(root, "mvnw", "#!/bin/sh\n");
    fs::set_permissions(root.join("mvnw"), fs::Permissions::from_mode(0o755)).unwrap();
    let defaults = Suggestions::scan(root).defaults();
    assert_eq!(
        defaults.frontend.unwrap(),
        "cd './apps/Web Client' && pnpm run dev"
    );
    assert_eq!(
        defaults.backend.unwrap(),
        r#"cd './modules/Server'"'"'s API' && ../../mvnw spring-boot:run"#
    );
}
#[test]
fn default_tools() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    write(
        root,
        "frontend/package.json",
        r#"{"scripts":{"dev":"vite"}}"#,
    );
    write(root, "backend/pom.xml", SPRING);
    let defaults = Suggestions::scan(root).defaults();
    assert_eq!(defaults.frontend.unwrap(), "cd ./frontend && npm run dev");
    assert_eq!(
        defaults.backend.unwrap(),
        "cd ./backend && mvn spring-boot:run"
    );
}
#[test]
fn generated_and_aggregator_modules_ignored() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    for dir in ["apps/customer", "apps/admin", "node_modules/example"] {
        write(
            root,
            &format!("{dir}/package.json"),
            r#"{"packageManager":"yarn@4.5.0","scripts":{"serve":"vite"},"dependencies":{"vue":"3"}}"#,
        );
    }
    write(
        root,
        "pom.xml",
        "<project><packaging>pom</packaging><build><pluginManagement><plugins><plugin><artifactId>spring-boot-maven-plugin</artifactId></plugin></plugins></pluginManagement></build></project>",
    );
    let s = Suggestions::scan(root);
    assert_eq!(
        s.frontend,
        [
            "cd ./apps/admin && yarn run serve",
            "cd ./apps/customer && yarn run serve"
        ]
    );
    assert!(s.backend.is_empty() && s.defaults().frontend.is_none() && s.tasks.is_empty());
}
#[test]
fn chosen_toolchain() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    for dir in ["apps/Customer Web", "apps/admin"] {
        write(root, &format!("{dir}/package.json"), WEB)
    }
    write(root, "pnpm-lock.yaml", "");
    write(
        root,
        "apps/api/pom.xml",
        &SPRING.replace(
            "<build>",
            "<properties><java.version>17</java.version></properties><build>",
        ),
    );
    write(root, "mvnw", "#!/bin/sh\n");
    let mut review = Review::prepare(root).unwrap();
    assert_eq!(
        review.choices[0]
            .iter()
            .map(|c| c.0.as_str())
            .collect::<Vec<_>>(),
        ["apps/admin", "apps/Customer Web"]
    );
    let backend = &review.choices[1][0].1;
    assert!(
        backend.contains("/usr/libexec/java_home -F -v 17")
            && backend.ends_with("/bin/sh ../../mvnw spring-boot:run")
    );
    review.selected = ["apps/Customer Web".into(), "apps/api".into()].into();
    let saved = review.write().unwrap();
    assert_eq!(
        saved.frontend.as_deref(),
        Some("cd './apps/Customer Web' && pnpm run dev --host 0.0.0.0")
    );
    assert_eq!(saved.tasks.len(), 3);
    for (name, suffix) in [
        ("Frontend Build", "pnpm run build"),
        ("Maven Package", " -B -DskipTests package"),
        ("Maven Test", " -B test"),
    ] {
        assert!(
            saved
                .tasks
                .iter()
                .any(|t| t.name == name && t.command.ends_with(suffix)),
            "{name}"
        );
    }
    assert_eq!(Commands::read(root).unwrap().unwrap().pair(), saved.pair());
}
#[test]
fn separate_same_folder_services() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    write(
        root,
        "package.json",
        r#"{"scripts":{"dev":"vite"},"dependencies":{"vite":"1"}}"#,
    );
    write(root, "pubspec.yaml", "sdk: flutter");
    write(root, "lib/main.dart", "");
    for dir in [
        "one",
        "two",
        "node_modules/dependency",
        ".venv/lib",
        "build/cache",
    ] {
        write(root, &format!("{dir}/Cargo.toml"), "[package]")
    }
    let s = Suggestions::scan(root);
    assert_eq!(s.frontend, ["npm run dev", "flutter run"]);
    assert!(s.backend.is_empty() && s.defaults().frontend.is_none());
    assert_eq!(
        s.tasks
            .iter()
            .filter(|t| t.name.starts_with("Cargo"))
            .count(),
        4
    );
    assert_eq!(
        s.tasks
            .iter()
            .map(|t| &t.name)
            .collect::<HashSet<_>>()
            .len(),
        s.tasks.len()
    );
    let mut review = Review::prepare(root).unwrap();
    review.prefer(["flutter run".into(), "".into()]).unwrap();
    review.selected = ["one".into(), "two".into()].into();
    let saved = review.write().unwrap();
    assert_eq!(saved.tasks.len(), 4);
    assert_eq!(saved.frontend.as_deref(), Some("flutter run"));
    assert_eq!(
        Review::prepare(root)
            .unwrap()
            .modules
            .keys()
            .collect::<Vec<_>>(),
        ["."]
    );
}
use crate::configuration::FILENAME;
#[test]
fn explicit_commands_take_precedence() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    write(root, "backend/pom.xml", SPRING);
    let pair = [
        "cd 'Web App' && pnpm dev",
        r#"JAVA_HOME="$(/usr/libexec/java_home -v 17)" mvn spring-boot:run"#,
    ];
    write(
        root,
        FILENAME,
        &serde_json::json!({"frontend":pair[0],"backend":pair[1]}).to_string(),
    );
    assert_eq!(Commands::read(root).unwrap().unwrap().pair(), pair);
}
#[test]
fn invalid_configs_are_not_commands() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    for text in [r#"{"backend":42}"#, r#"{"frontend":"pnpm dev\nls"}"#, "{}"] {
        write(root, FILENAME, text);
        assert!(Commands::read(root).is_err());
    }
}
#[test]
fn merge_reopen_preserves_mode_and_skips_duplicate_tasks() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    for dir in ["frontend", "web"] {
        write(
            root,
            &format!("{dir}/package.json"),
            r#"{"scripts":{"build":"vite build"}}"#,
        )
    }
    write(root, "api/pom.xml", SPRING);
    write(
        root,
        FILENAME,
        r#"{"frontend":"custom dev","backend":"","tasks":[{"name":"Maven Test","command":"custom test","directory":"api","annotation":"keep"}],"extra":{"name":"keep","enabled":true}}"#,
    );
    let file = root.join(FILENAME);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let mut review = Review::prepare(root).unwrap();
    assert!(review.keeps(0) && !review.keeps(1));
    review.selection[1] = Some(0);
    review.selected = ["frontend".into(), "web".into(), "api".into()].into();
    let merged = review.write().unwrap();
    assert_eq!(merged.pair(), ["custom dev", ""]);
    assert_eq!(
        merged
            .tasks
            .iter()
            .map(|t| t.name.as_str())
            .collect::<HashSet<_>>(),
        HashSet::from([
            "Maven Test",
            "Maven Package",
            "Frontend Build (frontend)",
            "Frontend Build (web)"
        ])
    );
    assert_eq!(merged.tasks[0].command, "custom test");
    let saved = fs::read(&file).unwrap();
    let fields: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(fields["extra"]["name"], "keep");
    assert_eq!(fields["tasks"][0]["annotation"], "keep");
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let mut reopened = Review::prepare(root).unwrap();
    assert!(reopened.modules.is_empty());
    reopened.selection[1] = Some(0);
    assert_eq!(reopened.write().unwrap().tasks.len(), 4);
    assert_eq!(fs::read(&file).unwrap(), saved);
    write(root, FILENAME, r#"{"frontend":"new"}"#);
    assert!(reopened.write().is_err());
}
#[test]
fn suggest_from_selected_and_existing_modules() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    for dir in ["admin", "client"] {
        write(root, &format!("apps/{dir}/package.json"), WEB)
    }
    write(root, "apps/api/pom.xml", SPRING);
    write(
        root,
        FILENAME,
        r#"{"frontend":"","backend":null,"tasks":[{"name":"Custom web build","command":"npm run build","directory":"./apps/client/"}],"custom":true}"#,
    );
    let mut review = Review::prepare(root).unwrap();
    review.selected.clear();
    let expected = [
        "cd ./apps/client && npm run dev -- --host 0.0.0.0",
        "cd ./apps/api && mvn spring-boot:run",
    ];
    assert_eq!(review.suggested(0), Some(expected[0]));
    assert_eq!(review.suggested(1), Some(expected[1]));
    review.selected.insert("apps/admin".into());
    assert_eq!(
        review.suggested(0),
        Some("cd ./apps/admin && npm run dev -- --host 0.0.0.0")
    );
    review.selected.insert("apps/client".into());
    assert!(review.suggested(0).is_none());
    review.selected.clear();
    let written = review.write().unwrap();
    assert_eq!(written.pair(), expected);
    assert_eq!(written.tasks.len(), 1);
    let mut reopened = Review::prepare(root).unwrap();
    assert!(reopened.keeps(0) && reopened.keeps(1));
    reopened.selected.clear();
    assert_eq!(reopened.write().unwrap().pair(), expected);
}
#[test]
fn concurrent_creation_invalid_and_symlink_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    write(root, "pom.xml", SPRING);
    let initial = Review::prepare(root).unwrap();
    let changed = r#"{"backend":"other","keep":true}"#;
    write(root, FILENAME, changed);
    assert!(initial.write().is_err());
    let file = root.join(FILENAME);
    assert_eq!(fs::read_to_string(&file).unwrap(), changed);
    write(root, FILENAME, "{broken}");
    assert!(Review::prepare(root).is_err());
    fs::rename(&file, root.join("broken")).unwrap();
    symlink("missing.json", &file).unwrap();
    assert!(Review::prepare(root).is_err());
}

#[test]
fn detection_scopes_bound_depth_and_visits() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for depth in 1..=6 {
        let dir = "m/".repeat(depth);
        write(
            &root,
            &format!("{dir}package.json"),
            r#"{"scripts":{"dev":"demo","build":"build"},"dependencies":{"vite":"*"}} "#,
        );
    }
    for name in [
        "D.app",
        "docs",
        "vendor",
        "hidden.bundle",
        ".skip",
        "target",
    ] {
        write(
            &root,
            &format!("{name}/package.json"),
            r#"{"scripts":{"dev":"excluded"}}"#,
        );
    }
    let light = Suggestions::services(&root);
    assert_eq!(light.frontend.len(), 3);
    assert!(light.backend.is_empty() && light.tasks.is_empty() && !light.manual_start);
    let full = Suggestions::scan(&root);
    assert_eq!((full.frontend.len(), full.tasks.len()), (5, 5));
    assert!(full.backend.is_empty() && !full.manual_start);
    let wide = root.join("wide");
    for i in 0..605 {
        write(&wide, &format!("p{i}/Makefile"), "");
    }
    for (scope, n) in [(Scope::Services, 249), (Scope::Tasks, 599)] {
        let mut visits = 0;
        assert!(walk(scope, &wide, std::iter::empty(), |_| {
            visits += 1;
            true
        }));
        assert_eq!(visits, n);
    }
}

#[test]
fn launch_policy_and_service_only_java_runner() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    write(
        &root,
        "package.json",
        r#"{"packageManager":"pnpm@9","scripts":{"dev":"serve","serve":"ignored","start":"ignored","test":"echo Error: no test specified"}}"#,
    );
    let generic = Suggestions::scan(&root);
    assert!(generic.manual_start && generic.tasks.is_empty());
    assert_eq!(generic.backend, ["pnpm run dev"]);
    write(&root, "package.json", r#"{"packageManager":"pnpm@9"}"#);
    write(
        &root,
        "client/package.json",
        r#"{"scripts":{"serve":"serve","start":"ignored","build":"build"}}"#,
    );
    write(&root, "mvnw", "not executable");
    write(
        &root,
        "api/pom.xml",
        r#"<project><properties><java.version>17</java.version></properties><build><plugins><plugin><artifactId>spring-boot-maven-plugin</artifactId></plugin></plugins></build></project>"#,
    );
    let full = Suggestions::scan(&root);
    assert!(!full.manual_start && full.frontend[0].ends_with("pnpm run serve"));
    assert!(full.backend[0].contains("java_home -F -v 17"));
    let light = Suggestions::services(&root);
    assert!(!light.manual_start && light.tasks.is_empty());
    assert!(
        !light.backend[0].contains("JAVA_HOME")
            && light.backend[0].ends_with("/bin/sh ../mvnw spring-boot:run")
    );
    write(&root, "other/Cargo.toml", "[package]\nname='example'");
    write(&root, "other/src/main.rs", "fn main(){}");
    assert!(Suggestions::scan(&root).manual_start);
}

#[test]
fn vite_workspace_arguments_are_only_added_to_direct_dev_servers() {
    for (manager, script, suffix) in [
        ("npm", "vite", " -- --host 0.0.0.0"),
        ("pnpm", "vite --port 5190", " --host 0.0.0.0"),
        ("yarn", "cross-env MODE=local vite dev", " --host 0.0.0.0"),
        ("bun", "vite serve", " --host 0.0.0.0"),
        ("npm", "vite --host", ""),
        ("pnpm", "vite --host 127.0.0.1", ""),
        ("npm", "vite '--host=localhost'", ""),
        ("npm", "vite build", ""),
        ("npm", "vite preview", ""),
        ("pnpm", "vite && echo done", ""),
        ("pnpm", "next dev", ""),
        ("bun", "vitest", ""),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let manifest = serde_json::json!({"scripts":{"dev":script,"build":"vite build"},"packageManager":format!("{manager}@1"),"devDependencies":{"vite":"5"}});
        write(&root, "apps/web/package.json", &manifest.to_string());
        let local = format!("cd ./apps/web && {manager} run dev");
        let expected = format!("{local}{suffix}");
        assert_eq!(Suggestions::scan(&root).frontend, [local.as_str()]);
        let mut review = Review::prepare(&root).unwrap();
        review.prefer([local.clone(), String::new()]).unwrap();
        assert_eq!(review.suggested(0), Some(expected.as_str()), "{script}");
        let saved = review.write().unwrap();
        assert_eq!(saved.frontend.as_deref(), Some(expected.as_str()));
        assert_eq!(saved.tasks[0].command, format!("{manager} run build"));
        write(
            &root,
            FILENAME,
            &serde_json::json!({"frontend":local}).to_string(),
        );
        let mut review = Review::prepare(&root).unwrap();
        review.prefer([local.clone(), String::new()]).unwrap();
        assert_eq!(review.write().unwrap().frontend, Some(local));
    }
}
