use std::{fs, path::Path};

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn comments_are_safety_notes_only() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![root.join("build.rs")];
    for dir in ["src", "crates", "tests"] {
        sources(&root.join(dir), &mut files);
    }
    let mut found = Vec::new();
    for file in files {
        let mut in_safety = false;
        for (n, line) in fs::read_to_string(&file).unwrap().lines().enumerate() {
            let line = line.trim_start();
            let comment = line.starts_with("//") || line.starts_with("/*");
            in_safety = comment && (line.starts_with("// SAFETY:") || in_safety);
            if comment && !in_safety {
                found.push(format!("{}:{}", file.display(), n + 1));
            }
        }
    }
    assert!(found.is_empty(), "only // SAFETY: comments: {found:#?}");
}

#[test]
fn every_event_kind_is_documented() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let diag = fs::read_to_string(root.join("src/diag/mod.rs")).unwrap();
    let docs = fs::read_to_string(root.join("docs/DEBUGGING.md")).unwrap();
    let body = &diag[diag.find("fn kind(").unwrap()..diag.find("fn fields(").unwrap()];
    let kinds: Vec<_> = body
        .split("=> \"")
        .skip(1)
        .map(|rest| &rest[..rest.find('"').unwrap()])
        .collect();
    assert!(kinds.len() > 20);
    let missing: Vec<_> = kinds
        .iter()
        .filter(|kind| !docs.contains(&format!("| `{kind}` |")))
        .collect();
    assert!(
        missing.is_empty(),
        "add rows to docs/DEBUGGING.md: {missing:?}"
    );
}
