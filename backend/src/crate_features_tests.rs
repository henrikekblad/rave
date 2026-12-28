//! The crates' cargo features follow the server's (#241): a crate with code
//! behind `matrix`, `ocr`, `heic` or `stickers` declares the feature, the
//! server's feature turns it on, and a build has it in both or in neither.
//! A crate whose code had `cfg(feature = "matrix")` without the feature
//! would compile that code out, and nothing else would notice.

/// The features the server forwards to its crates.
const FORWARDED: &[&str] = &["matrix", "ocr", "heic", "stickers"];

/// Every crate with code behind one of them, and what its build has.
const CRATES: &[(&str, &[(&str, bool)])] = &[
    ("rave-boards", rave_boards::FEATURES),
    ("rave-chat", rave_chat::FEATURES),
    ("rave-core", rave_core::FEATURES),
    ("rave-db", rave_db::FEATURES),
    ("rave-mcp", rave_mcp::FEATURES),
    ("rave-decode", rave_decode::FEATURES),
    ("rave-prefs", rave_prefs::FEATURES),
    ("rave-search", rave_search::FEATURES),
    ("rave-push", rave_push::FEATURES),
    ("rave-files-app", rave_files_app::FEATURES),
    ("rave-calendar-app", rave_calendar_app::FEATURES),
    ("rave-notebook", rave_notebook::FEATURES),
];

fn server_has(feature: &str) -> bool {
    match feature {
        "matrix" => cfg!(feature = "matrix"),
        "ocr" => cfg!(feature = "ocr"),
        "heic" => cfg!(feature = "heic"),
        "stickers" => cfg!(feature = "stickers"),
        other => panic!("unknown feature {other}"),
    }
}

#[test]
fn crate_features_match() {
    for (name, features) in CRATES {
        for (feature, on) in *features {
            assert_eq!(*on, server_has(feature), "{name}'s `{feature}` is {} but the server's is not", if *on { "on" } else { "off" });
        }
    }
}

fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The `[features]` table's entry `name = [...]` of a manifest, if any.
fn feature_entry(manifest: &str, name: &str) -> Option<String> {
    let table = manifest.split("\n[features]\n").nth(1)?;
    let table = table.split("\n[").next().unwrap_or(table);
    let start = table.find(&format!("\n{name} = ["))
        .map(|i| i + 1)
        .or_else(|| table.starts_with(&format!("{name} = [")).then_some(0))?;
    let rest = &table[start..];
    Some(rest[..rest.find(']')? + 1].to_string())
}

/// Each crate with code behind a forwarded feature declares it, is in
/// [`CRATES`] with it, and the server's feature turns it on.
#[test]
fn crate_features_are_declared_and_forwarded() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let server = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let mut problems = Vec::new();
    let mut dirs: Vec<_> = std::fs::read_dir(root.join("crates")).unwrap().flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        let Ok(manifest) = std::fs::read_to_string(dir.join("Cargo.toml")) else { continue };
        let name = manifest
            .lines()
            .find_map(|l| l.strip_prefix("name = \"").and_then(|r| r.strip_suffix('"')))
            .expect("a crate's name")
            .to_string();
        let mut files = Vec::new();
        rust_files(&dir.join("src"), &mut files);
        let code: String = files.iter().map(|f| std::fs::read_to_string(f).unwrap()).collect();
        for feature in FORWARDED {
            if !code.contains(&format!("feature = \"{feature}\"")) {
                continue;
            }
            if feature_entry(&manifest, feature).is_none() {
                problems.push(format!("{name} has code behind `{feature}` but no such feature"));
            }
            if !CRATES.iter().any(|(n, fs)| *n == name && fs.iter().any(|(f, _)| f == feature)) {
                problems.push(format!("{name}'s `{feature}` is not in CRATES (and its FEATURES)"));
            }
            if !feature_entry(&server, feature).is_some_and(|e| e.contains(&format!("\"{name}/{feature}\""))) {
                problems.push(format!("the server's `{feature}` does not turn on {name}/{feature}"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
