//! Workspace path confinement for MCP tool arguments.
//!
//! Every path supplied over MCP is resolved against the canonical workspace
//! root, lexically normalized, and checked through the filesystem so symlinks
//! cannot escape the workspace. Engine calls receive normalized root-relative
//! paths using `/` separators (`.` for the workspace root itself).

use crate::recovery::{Failure, Recovery};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// A canonical workspace root used to validate and normalize tool paths.
#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
}

impl Workspace {
    /// Canonicalize `root` and verify that it is a directory.
    pub fn new(root: &Path) -> Result<Self, String> {
        let canonical = fs::canonicalize(root)
            .map_err(|err| format!("failed to resolve workspace root {}: {err}", root.display()))?;
        if !canonical.is_dir() {
            return Err(format!(
                "workspace root is not a directory: {}",
                canonical.display()
            ));
        }
        Ok(Self { root: canonical })
    }

    /// Canonical workspace root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a tool path to a normalized root-relative path string.
    ///
    /// Rejects empty paths and paths whose existing target (or nearest existing
    /// ancestor for new paths) escapes the canonical workspace root.
    pub fn resolve(&self, raw: &str) -> Result<String, String> {
        self.resolve_parameter(raw, "path")
            .map_err(|error| error.message)
    }

    pub(crate) fn resolve_parameter(&self, raw: &str, parameter: &str) -> Result<String, Failure> {
        let invalid_path = |message: String| {
            Failure::with(
                message,
                Recovery::new(
                    "invalid_path",
                    parameter,
                    format!("Use a non-empty workspace-relative path in `{parameter}`."),
                ),
            )
        };
        if raw.is_empty() || raw.trim().is_empty() {
            return Err(invalid_path("path must not be empty".to_string()));
        }
        if raw.contains('\0') {
            return Err(invalid_path("path must not contain a NUL byte".to_string()));
        }

        let input = Path::new(raw);
        let candidate = if input.is_absolute() {
            input.to_path_buf()
        } else {
            self.root.join(input)
        };
        let normalized = normalize_lexical(&candidate);

        match fs::symlink_metadata(&normalized) {
            Ok(_) => {
                let canonical = fs::canonicalize(&normalized).map_err(|err| {
                    format!("failed to resolve path '{}': {err}", normalized.display())
                })?;
                self.relative_path(&canonical)
                    .ok_or_else(|| invalid_path(self.escape_error(raw)))
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                let (ancestor, suffix) = self.nearest_existing_ancestor(&normalized, raw)?;
                let canonical_ancestor = fs::canonicalize(&ancestor).map_err(|err| {
                    format!("failed to resolve path '{}': {err}", ancestor.display())
                })?;
                let base = self
                    .relative_path(&canonical_ancestor)
                    .ok_or_else(|| invalid_path(self.escape_error(raw)))?;
                let mut parts = Vec::new();
                if base != "." {
                    parts.push(base);
                }
                for part in suffix.into_iter().rev() {
                    parts.push(part);
                }
                if parts.is_empty() {
                    Ok(".".to_string())
                } else {
                    Ok(parts.join("/"))
                }
            }
            Err(err) => {
                Err(format!("failed to inspect path '{}': {err}", normalized.display()).into())
            }
        }
    }

    fn nearest_existing_ancestor(
        &self,
        path: &Path,
        raw: &str,
    ) -> Result<(PathBuf, Vec<String>), String> {
        let mut current = path.to_path_buf();
        let mut suffix = Vec::new();
        loop {
            match fs::symlink_metadata(&current) {
                Ok(_) => return Ok((current, suffix)),
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    let Some(name) = current.file_name() else {
                        return Err(format!("path '{raw}' does not exist"));
                    };
                    suffix.push(name.to_string_lossy().into_owned());
                    if !current.pop() {
                        return Err(format!("path '{raw}' does not exist"));
                    }
                }
                Err(err) => {
                    return Err(format!(
                        "failed to inspect path '{}': {err}",
                        current.display()
                    ))
                }
            }
        }
    }

    fn relative_path(&self, canonical: &Path) -> Option<String> {
        let relative = canonical.strip_prefix(&self.root).ok()?;
        let mut parts = Vec::new();
        for component in relative.components() {
            match component {
                Component::CurDir => {}
                Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
                _ => return None,
            }
        }
        if parts.is_empty() {
            Some(".".to_string())
        } else {
            Some(parts.join("/"))
        }
    }

    fn escape_error(&self, raw: &str) -> String {
        format!(
            "path '{raw}' escapes the workspace root {}",
            self.root.display()
        )
    }
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(Path::new(std::path::MAIN_SEPARATOR_STR)),
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::Normal(part) => normalized.push(part),
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_workspace() -> (PathBuf, Workspace) {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("ripseek-mcp-paths-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/lib.rs"), "pub fn demo() {}\n").unwrap();
        let workspace = Workspace::new(&root).unwrap();
        (root, workspace)
    }

    #[test]
    fn resolves_existing_and_nonexistent_paths_under_root() {
        let (root, workspace) = temp_workspace();
        assert_eq!(workspace.resolve(".").unwrap(), ".");
        assert_eq!(
            workspace.resolve("./src/../src/lib.rs").unwrap(),
            "src/lib.rs"
        );
        assert_eq!(
            workspace.resolve("src/new/../new/file.rs").unwrap(),
            "src/new/file.rs"
        );
        let absolute = root.join("src").join("lib.rs");
        assert_eq!(
            workspace.resolve(&absolute.to_string_lossy()).unwrap(),
            "src/lib.rs"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_escapes_and_empty_paths() {
        let (root, workspace) = temp_workspace();
        for bad in [
            "",
            "   ",
            "../outside.txt",
            "src/../../outside.txt",
            "does/not/exist/../../../../outside",
            "/definitely/outside/ripseek",
        ] {
            assert!(workspace.resolve(bad).is_err(), "should reject {bad:?}");
        }
        let outside = root.parent().unwrap().join("ripseek-mcp-outside-test");
        assert!(workspace.resolve(&outside.to_string_lossy()).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn rejects_windows_escapes() {
        let (root, workspace) = temp_workspace();
        for bad in [r"..\outside.txt", r"C:\Windows\System32", r"\Windows"] {
            assert!(workspace.resolve(bad).is_err(), "should reject {bad:?}");
        }
        let _ = fs::remove_dir_all(root);
    }
}
