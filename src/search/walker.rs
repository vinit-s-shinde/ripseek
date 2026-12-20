use ignore::overrides::{Override, OverrideBuilder};
use ignore::{DirEntry, WalkBuilder, WalkState};
use std::path::{Path, PathBuf};

/// Build glob overrides rooted at the search directory.
pub fn build_overrides(root: &Path, globs: &[String]) -> Result<Option<Override>, String> {
    if globs.is_empty() {
        return Ok(None);
    }

    let mut builder = OverrideBuilder::new(root);
    // Windows filesystems are case-insensitive, so globs should be too.
    if cfg!(windows) {
        builder
            .case_insensitive(true)
            .map_err(|err| format!("Invalid glob configuration: {err}"))?;
    }
    for glob in globs {
        builder
            .add(glob)
            .map_err(|err| format!("Invalid glob '{glob}': {err}"))?;
    }
    builder
        .build()
        .map(Some)
        .map_err(|err| format!("Invalid glob: {err}"))
}

/// Configure traversal: hidden/ignored files, globs, symlinks, and ignore-file handling.
pub fn build_walker(
    roots: &[PathBuf],
    globs: &[String],
    hidden: bool,
    no_ignore: bool,
    follow: bool,
) -> Result<WalkBuilder, String> {
    let default_root = PathBuf::from(".");
    let first = roots.first().unwrap_or(&default_root);
    let mut builder = WalkBuilder::new(first);
    for root in roots.iter().skip(1) {
        builder.add(root);
    }
    builder.hidden(!hidden);
    builder.follow_links(follow);

    if no_ignore {
        builder
            .ignore(false)
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false)
            .parents(false);
    } else {
        builder.git_ignore(true);
    }

    if let Some(overrides) = build_overrides(first, globs)? {
        builder.overrides(overrides);
    }
    Ok(builder)
}

/// Run the traversal, either sorted and single-threaded or parallel.
///
/// `make_state` is called once per worker so each thread owns reusable scan
/// buffers. The sorted path gets exactly one state because it uses one thread.
pub fn run_walk<S, M, F>(
    mut builder: WalkBuilder,
    sort: bool,
    threads: usize,
    make_state: M,
    visit: F,
) where
    S: Send,
    M: Fn() -> S + Sync,
    F: Fn(Result<DirEntry, ignore::Error>, &mut S) -> WalkState + Sync,
{
    if sort {
        // Sorting requires a single-threaded walk; directory entries are sorted
        // so traversal (and therefore --max-results) is deterministic.
        builder.sort_by_file_path(|a, b| a.cmp(b));
        let mut state = make_state();
        for entry in builder.build() {
            if let WalkState::Quit = visit(entry, &mut state) {
                break;
            }
        }
    } else {
        builder.threads(threads).build_parallel().run(|| {
            let mut state = make_state();
            let visit = &visit;
            Box::new(move |entry| visit(entry, &mut state))
        });
    }
}
