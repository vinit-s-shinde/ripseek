//! Package and test-framework metadata for indexed linked-test files.
//!
//! Package roots are derived from indexed workspace-relative paths and,
//! when available, the nearest package manifest. Framework selection reads
//! bounded manifest/config files without executing project code.

use super::schema::rust_package;
use serde_json::Value;
use std::fs;
use std::path::Path;

const MAX_MANIFEST_BYTES: u64 = 512 * 1024;

/// Package and framework metadata attached to a linked test file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestMetadata {
    /// Workspace-relative package directory, or `.` for the workspace root.
    pub package: String,
    /// Package name declared by the nearest manifest, when present.
    pub package_name: Option<String>,
    /// Adapter-friendly framework identifier (`cargo`, `vitest`, `pytest`, ...).
    pub framework: String,
}

impl TestMetadata {
    fn new(package: String, package_name: Option<String>, framework: &str) -> Self {
        Self {
            package,
            package_name,
            framework: framework.to_string(),
        }
    }
}

/// Detect package and framework metadata for one indexed relative path.
pub fn detect(root: Option<&Path>, path: &str) -> TestMetadata {
    let extension = Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match extension.as_str() {
        "rs" => rust_metadata(root, path),
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" => js_metadata(root, path),
        "py" | "pyi" => python_metadata(root, path),
        "go" => go_metadata(root, path),
        "java" => java_metadata(root, path),
        "rb" | "rake" | "gemspec" => ruby_metadata(root, path),
        "php" | "phtml" => php_metadata(root, path),
        _ => TestMetadata::new(".".to_string(), None, "unknown"),
    }
}

fn rust_metadata(root: Option<&Path>, path: &str) -> TestMetadata {
    let package = normalize_package(rust_package(path));
    let package_name = root
        .and_then(|root| read_manifest(root, &package, "Cargo.toml"))
        .and_then(|content| toml_section_value(&content, "package", "name"));
    TestMetadata::new(package, package_name, "cargo")
}

fn js_metadata(root: Option<&Path>, path: &str) -> TestMetadata {
    let package = nearest_manifest(root, path, &["package.json"]).unwrap_or_else(|| {
        fallback_package(
            path,
            &["src", "tests", "test", "__tests__", "spec", "specs"],
        )
    });
    let package_json = root
        .and_then(|root| read_manifest(root, &package, "package.json"))
        .and_then(|content| serde_json::from_str::<Value>(&content).ok());
    let package_name = package_json
        .as_ref()
        .and_then(|value| value.get("name"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let framework = js_framework(root, path);
    TestMetadata::new(package, package_name, framework)
}

fn js_framework(root: Option<&Path>, path: &str) -> &'static str {
    if let Some(root) = root {
        for dir in parent_dirs(path) {
            if dir_has_config_prefix(root, &dir, "vitest.config") {
                return "vitest";
            }
            if dir_has_config_prefix(root, &dir, "jest.config") {
                return "jest";
            }
            if let Some(content) = read_manifest(root, &dir, "package.json") {
                if let Ok(value) = serde_json::from_str::<Value>(&content) {
                    if let Some(framework) = package_json_js_framework(&value) {
                        return framework;
                    }
                }
            }
            if dir == "." {
                break;
            }
        }
    }
    let extension = Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if matches!(extension.as_str(), "ts" | "tsx" | "mts" | "cts") {
        "vitest"
    } else {
        "node"
    }
}

fn package_json_js_framework(value: &Value) -> Option<&'static str> {
    for section in [
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ] {
        let Some(deps) = value.get(section).and_then(Value::as_object) else {
            continue;
        };
        if deps.contains_key("vitest") {
            return Some("vitest");
        }
        if deps.contains_key("jest") || deps.contains_key("@jest/core") {
            return Some("jest");
        }
    }
    let scripts = value.get("scripts").and_then(Value::as_object);
    if let Some(test) = scripts
        .and_then(|scripts| scripts.get("test"))
        .and_then(Value::as_str)
    {
        let test = test.to_ascii_lowercase();
        if test.contains("vitest") {
            return Some("vitest");
        }
        if test.contains("jest") {
            return Some("jest");
        }
        if test.contains("node --test") || test.contains("node --test-only") {
            return Some("node");
        }
    }
    None
}

fn python_metadata(root: Option<&Path>, path: &str) -> TestMetadata {
    let package = nearest_manifest(
        root,
        path,
        &["pyproject.toml", "setup.py", "setup.cfg", "pytest.ini"],
    )
    .unwrap_or_else(|| fallback_package(path, &["src", "tests", "test"]));
    let package_name = root
        .and_then(|root| read_manifest(root, &package, "pyproject.toml"))
        .and_then(|content| {
            toml_section_value(&content, "project", "name")
                .or_else(|| toml_section_value(&content, "tool.poetry", "name"))
        });
    TestMetadata::new(package, package_name, "pytest")
}

fn go_metadata(_root: Option<&Path>, path: &str) -> TestMetadata {
    let package = Path::new(path)
        .parent()
        .map(|parent| normalize_package(&parent.to_string_lossy().replace('\\', "/")))
        .unwrap_or_else(|| ".".to_string());
    TestMetadata::new(package, None, "go")
}

fn java_metadata(root: Option<&Path>, path: &str) -> TestMetadata {
    let maven = nearest_manifest(root, path, &["pom.xml"]);
    let gradle = nearest_manifest(root, path, &["build.gradle", "build.gradle.kts"]);
    let (package, framework, package_name) = match (maven, gradle) {
        (Some(maven), Some(gradle)) => {
            if maven.len() >= gradle.len() {
                let name = root
                    .and_then(|root| read_manifest(root, &maven, "pom.xml"))
                    .and_then(|content| pom_artifact_id(&content));
                (maven, "maven", name)
            } else {
                (gradle, "gradle", None)
            }
        }
        (Some(maven), None) => {
            let name = root
                .and_then(|root| read_manifest(root, &maven, "pom.xml"))
                .and_then(|content| pom_artifact_id(&content));
            (maven, "maven", name)
        }
        (None, Some(gradle)) => (gradle, "gradle", None),
        (None, None) => (
            fallback_package(path, &["src", "test", "tests"]),
            "java",
            None,
        ),
    };
    TestMetadata::new(package, package_name, framework)
}

fn ruby_metadata(root: Option<&Path>, path: &str) -> TestMetadata {
    let package = nearest_manifest(root, path, &["Gemfile"])
        .unwrap_or_else(|| fallback_package(path, &["lib", "app", "spec", "test", "src"]));
    let framework = if path
        .split('/')
        .any(|segment| segment == "spec" || segment == "specs")
        || path.ends_with("_spec.rb")
    {
        "rspec"
    } else {
        "minitest"
    };
    TestMetadata::new(package, None, framework)
}

fn php_metadata(root: Option<&Path>, path: &str) -> TestMetadata {
    let package = nearest_manifest(root, path, &["composer.json"])
        .unwrap_or_else(|| fallback_package(path, &["src", "tests", "test"]));
    let package_name = root
        .and_then(|root| read_manifest(root, &package, "composer.json"))
        .and_then(|content| serde_json::from_str::<Value>(&content).ok())
        .and_then(|value| {
            value
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
    TestMetadata::new(package, package_name, "phpunit")
}

fn normalize_package(package: &str) -> String {
    let trimmed = package.trim_matches('/');
    if trimmed.is_empty() || trimmed == "." {
        ".".to_string()
    } else {
        trimmed.to_string()
    }
}

fn parent_dirs(path: &str) -> Vec<String> {
    let normalized = path.replace('\\', "/");
    let mut dirs = Vec::new();
    let mut current = Path::new(&normalized).parent();
    while let Some(parent) = current {
        let raw = parent.to_string_lossy().replace('\\', "/");
        let dir = if raw.is_empty() || raw == "." {
            ".".to_string()
        } else {
            raw
        };
        let done = dir == ".";
        dirs.push(dir);
        if done {
            break;
        }
        current = parent.parent();
    }
    dirs
}

fn nearest_manifest(root: Option<&Path>, path: &str, names: &[&str]) -> Option<String> {
    let root = root?;
    for dir in parent_dirs(path) {
        if names
            .iter()
            .any(|name| manifest_path(root, &dir, name).is_file())
        {
            return Some(dir);
        }
        if dir == "." {
            break;
        }
    }
    None
}

fn manifest_path(root: &Path, dir: &str, name: &str) -> std::path::PathBuf {
    if dir == "." {
        root.join(name)
    } else {
        root.join(dir).join(name)
    }
}

fn read_manifest(root: &Path, dir: &str, name: &str) -> Option<String> {
    let path = manifest_path(root, dir, name);
    let metadata = fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_MANIFEST_BYTES {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn dir_has_config_prefix(root: &Path, dir: &str, prefix: &str) -> bool {
    let path = if dir == "." {
        root.to_path_buf()
    } else {
        root.join(dir)
    };
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry.file_type().is_ok_and(|kind| kind.is_file())
            && entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(prefix))
    })
}

fn fallback_package(path: &str, markers: &[&str]) -> String {
    let normalized = path.replace('\\', "/");
    let segments: Vec<_> = normalized.split('/').collect();
    if segments.len() > 1 {
        for (index, segment) in segments[..segments.len() - 1].iter().enumerate() {
            if markers
                .iter()
                .any(|marker| segment.eq_ignore_ascii_case(marker))
            {
                return if index == 0 {
                    ".".to_string()
                } else {
                    segments[..index].join("/")
                };
            }
        }
    }
    let parent = Path::new(&normalized)
        .parent()
        .map(|parent| parent.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    normalize_package(&parent)
}

fn toml_section_value(content: &str, section: &str, key: &str) -> Option<String> {
    let mut current = String::new();
    for raw_line in content.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(header) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            current = header
                .trim()
                .trim_matches('[')
                .trim_matches(']')
                .to_string();
            continue;
        }
        if current != section {
            continue;
        }
        let Some((candidate, value)) = line.split_once('=') else {
            continue;
        };
        if candidate.trim() != key {
            continue;
        }
        let value = value.trim();
        if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            let inner = &value[1..value.len() - 1];
            if !inner.is_empty() {
                return Some(inner.to_string());
            }
        }
    }
    None
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_single && !in_double => return &line[..index],
            _ => {}
        }
    }
    line
}

fn pom_artifact_id(content: &str) -> Option<String> {
    let content = match content.find("</parent>") {
        Some(index) => &content[index + "</parent>".len()..],
        None => content,
    };
    let start = content.find("<artifactId>")? + "<artifactId>".len();
    let rest = &content[start..];
    let end = rest.find("</artifactId>")?;
    let value = rest[..end].trim();
    (!value.is_empty()).then(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_root(label: &str) -> std::path::PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "ripseek-test-meta-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn package_roots_cover_nested_crate_targets() {
        assert_eq!(rust_package("src/lib.rs"), "");
        assert_eq!(rust_package("tests/smoke.rs"), "");
        assert_eq!(rust_package("crates/a/src/lib.rs"), "crates/a");
        assert_eq!(rust_package("crates/a/tests/smoke.rs"), "crates/a");
        assert_eq!(rust_package("crates/a/src/tests/mod.rs"), "crates/a");
        assert_eq!(
            super::super::schema::rust_module_path("crates/a/tests/smoke.rs"),
            "tests/smoke.rs"
        );
        assert_eq!(
            super::super::schema::rust_module_path("crates/a/src/io/mod.rs"),
            "io/mod.rs"
        );
    }

    #[test]
    fn cargo_metadata_reads_nested_package_names() {
        let root = temp_root("cargo");
        fs::create_dir_all(root.join("crates/a/src")).unwrap();
        fs::write(
            root.join("crates/a/Cargo.toml"),
            "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        let metadata = detect(Some(&root), "crates/a/tests/smoke.rs");
        assert_eq!(metadata.package, "crates/a");
        assert_eq!(metadata.package_name.as_deref(), Some("alpha"));
        assert_eq!(metadata.framework, "cargo");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn js_metadata_detects_vitest_jest_and_node() {
        let root = temp_root("js");
        fs::create_dir_all(root.join("packages/a/src")).unwrap();
        fs::write(
            root.join("packages/a/package.json"),
            r#"{"name":"alpha","devDependencies":{"vitest":"^1"}}"#,
        )
        .unwrap();
        let vitest = detect(Some(&root), "packages/a/src/foo.test.ts");
        assert_eq!(vitest.package, "packages/a");
        assert_eq!(vitest.package_name.as_deref(), Some("alpha"));
        assert_eq!(vitest.framework, "vitest");

        fs::create_dir_all(root.join("packages/b/src")).unwrap();
        fs::write(
            root.join("packages/b/package.json"),
            r#"{"name":"beta","scripts":{"test":"jest"}}"#,
        )
        .unwrap();
        assert_eq!(
            detect(Some(&root), "packages/b/src/foo.test.js").framework,
            "jest"
        );

        fs::create_dir_all(root.join("packages/c/src")).unwrap();
        fs::write(root.join("packages/c/package.json"), r#"{"name":"gamma"}"#).unwrap();
        assert_eq!(
            detect(Some(&root), "packages/c/src/foo.test.js").framework,
            "node"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn python_and_go_metadata_use_package_roots() {
        let root = temp_root("polyglot");
        fs::create_dir_all(root.join("packages/py/tests")).unwrap();
        fs::write(
            root.join("packages/py/pyproject.toml"),
            "[project]\nname = \"py-service\"\n",
        )
        .unwrap();
        let python = detect(Some(&root), "packages/py/tests/test_app.py");
        assert_eq!(python.package, "packages/py");
        assert_eq!(python.package_name.as_deref(), Some("py-service"));
        assert_eq!(python.framework, "pytest");

        let go = detect(Some(&root), "services/api/foo_test.go");
        assert_eq!(go.package, "services/api");
        assert_eq!(go.framework, "go");
        let _ = fs::remove_dir_all(root);
    }
}
