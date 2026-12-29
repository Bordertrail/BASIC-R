//! Service-only and full detection results captured with the local
//! ProjectWorkspaceSuggestions and ProjectStackDetector on synthetic folders.
//! Neither the fixtures nor the implementation run any suggested commands.
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path},
};
use workbench_services::modules::Suggestions;

#[derive(Deserialize)]
struct Case {
    name: String,
    files: BTreeMap<String, String>,
    services: Value,
    tasks: Value,
}

#[test]
fn reference_stacks() -> std::io::Result<()> {
    let mut differences = Vec::new();
    let mut count = 0;
    for line in include_str!("module-reference.jsonl").lines() {
        let case: Case = serde_json::from_str(line).unwrap();
        let folder = tempfile::tempdir()?;
        let root = folder.path().canonicalize()?.join("project");
        for (file, text) in &case.files {
            assert!(
                Path::new(file)
                    .components()
                    .all(|c| matches!(c, Component::Normal(_)))
            );
            let file = root.join(file);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, text)?;
        }
        for (scope, found, expected) in [
            ("services", Suggestions::services(&root), case.services),
            ("tasks", Suggestions::scan(&root), case.tasks),
        ] {
            count += 1;
            let actual = json!({
                "frontend":found.frontend,
                "backend":found.backend,
                "manual":found.manual_start,
                "tasks":found.tasks,
                "tools":found.tools,
            });
            for field in ["frontend", "backend", "manual", "tasks", "tools"] {
                if expected[field] != actual[field] {
                    differences.push(format!(
                        "{} {scope} {field}: expected {}, got {}",
                        case.name, expected[field], actual[field]
                    ));
                }
            }
        }
    }
    assert_eq!(count, 116);
    assert!(
        differences.is_empty(),
        "{} differences\n{}",
        differences.len(),
        differences.join("\n")
    );
    Ok(())
}
