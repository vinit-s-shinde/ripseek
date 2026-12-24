//! Explicit, user-scoped native grammar packs. Only install/update use HTTPS.
use crate::tools::{hash::hash_bytes, update::transport::Transport};
use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};
use tree_sitter::{Language, Parser};

const BASE: &str = "https://github.com/vinit-s-shinde/ripseek/releases/download/grammars-v1";
const LIMIT: u64 = 64 << 20;
const CATALOG: &str = "ripseek-lang-catalog.json";
type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, Args)]
pub struct LangArgs {
    #[command(subcommand)]
    action: Action,
}

#[derive(Debug, Clone, Subcommand)]
enum Action {
    /// List built-ins and optional packs offline
    List {
        #[arg(long, conflicts_with = "available")]
        installed: bool,
        #[arg(long)]
        available: bool,
    },
    /// Download a verified official grammar
    Install { language: String },
    /// Load a trusted offline pack with its release catalog
    Add {
        file: PathBuf,
        #[arg(long)]
        catalog: Option<PathBuf>,
    },
    /// Refresh an installed grammar or all installed grammars
    Update {
        #[arg(required_unless_present = "all")]
        language: Option<String>,
        #[arg(long, conflicts_with = "language")]
        all: bool,
    },
    /// Remove a user-installed grammar
    Remove { language: String },
    /// Show source, version, ABI and checksum
    Info { language: String },
}

#[derive(Deserialize, Debug)]
pub struct Spec {
    pub id: String,
    extensions: Vec<String>,
    symbol: String,
    repo: String,
    pub kind: String,
    pub name_path: Vec<u32>,
    pub node: String,
    sample: String,
}
static SPECS: LazyLock<Vec<Spec>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("grammars.json")).expect("built-in grammar registry")
});
const CORE: &[&str] = &[
    "rust",
    "java",
    "python",
    "typescript",
    "tsx",
    "javascript",
    "go",
    "c",
    "bash",
    "ruby",
    "php",
];
fn spec(id: &str) -> Result<&'static Spec> {
    let id = id.to_ascii_lowercase();
    let id = match id.as_str() {
        "c++" => "cpp",
        "c#" => "csharp",
        "shell" | "sh" => "bash",
        s => s,
    };
    if CORE.contains(&id) {
        return Err(format!("{id} is built in"));
    }
    SPECS
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| "unknown grammar. Run ripseek lang list".into())
}
fn for_path(path: &Path) -> Option<&'static Spec> {
    let ext = path.extension()?.to_str()?;
    SPECS
        .iter()
        .find(|s| s.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)))
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    target: String,
    version: String,
    asset: String,
    abi: usize,
    minimum: String,
    size: u64,
    sha256: String,
}
fn target() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok("x86_64-pc-windows-msvc"),
        ("linux", "x86_64") if cfg!(target_env = "gnu") => Ok("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") if cfg!(target_env = "gnu") => Ok("aarch64-unknown-linux-gnu"),
        ("macos", "aarch64") => Ok("aarch64-apple-darwin"),
        _ => Err("no official grammar packs for this target".into()),
    }
}
fn checked(entry: &Entry, s: &Spec) -> Result<()> {
    let hex = |v: &str, len| v.len() == len && v.bytes().all(|b| b.is_ascii_hexdigit());
    if entry.id != s.id
        || entry.target != target()?
        || entry.asset != format!("{}-{}.{}", s.id, target()?, std::env::consts::DLL_EXTENSION)
        || !(1..=LIMIT).contains(&entry.size)
        || !hex(&entry.sha256, 64)
        || !hex(&entry.version, 40)
    {
        return Err("invalid grammar catalog entry, target or size".into());
    }
    if !(tree_sitter::MIN_COMPATIBLE_LANGUAGE_VERSION..=tree_sitter::LANGUAGE_VERSION)
        .contains(&entry.abi)
        || semver::Version::parse(&entry.minimum).map_err(|e| e.to_string())?
            > semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap()
    {
        return Err("incompatible grammar ABI or minimum version. Run ripseek update".into());
    }
    Ok(())
}
fn cache() -> Result<PathBuf> {
    let env = |key| std::env::var_os(key).map(PathBuf::from);
    let home = env("HOME");
    let path = env("RIPSEEK_GRAMMAR_DIR")
        .or_else(|| {
            let data = match std::env::consts::OS {
                "windows" => env("LOCALAPPDATA"),
                "macos" => home.map(|p| p.join("Library/Application Support")),
                _ => env("XDG_DATA_HOME").or_else(|| home.map(|p| p.join(".local/share"))),
            };
            data.map(|p| p.join("ripseek/grammars"))
        })
        .ok_or("cannot locate user grammar directory")?;
    #[cfg(windows)]
    if !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)|std::path::Prefix::VerbatimDisk(_)))
    {
        return Err("grammar cache requires a local drive".into());
    }
    if !path.is_absolute()
        || path
            .components()
            .any(|c| c == std::path::Component::ParentDir)
        || path.ancestors().any(|p| {
            p.file_name()
                .is_some_and(|v| v.eq_ignore_ascii_case(".ripseek"))
                || p.is_symlink()
                || p.join(".git").exists()
        })
    {
        return Err(
            "grammar directory must be an absolute user path outside repositories and symlinks"
                .into(),
        );
    }
    Ok(path)
}
fn read(path: &Path, max: u64) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > max {
        return Err("expected a bounded regular file without symlinks".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(max + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err("oversized grammar file".into());
    }
    Ok(bytes)
}
fn marker(dir: &Path, s: &Spec) -> PathBuf {
    dir.join(format!("{}.json", s.id))
}
fn library(dir: &Path, e: &Entry) -> PathBuf {
    dir.join(format!(
        "{}-{}.{}",
        e.id,
        e.sha256,
        std::env::consts::DLL_EXTENSION
    ))
}
fn installed(dir: &Path, s: &Spec) -> Result<Entry> {
    let e = serde_json::from_slice(&read(&marker(dir, s), 4096)?).map_err(|e| e.to_string())?;
    checked(&e, s)?;
    Ok(e)
}
fn verify(bytes: &[u8], e: &Entry) -> Result<()> {
    if bytes.len() as u64 != e.size || hash_bytes(bytes) != e.sha256 {
        return Err("grammar size or SHA-256 mismatch".into());
    }
    Ok(())
}
fn open(path: &Path, s: &Spec, e: &Entry) -> Result<Language> {
    verify(&read(path, e.size)?, e)?;
    // SAFETY: only load verified, immutable native code from the trusted user
    // directory. Local add requires a trusted catalog just like a native installer.
    #[cfg(windows)]
    // LOAD_LIBRARY_SEARCH_SYSTEM32 excludes the current directory and PATH.
    let result = unsafe { libloading::os::windows::Library::load_with_flags(path, 0x800) }
        .map(libloading::Library::from);
    #[cfg(not(windows))]
    let result = unsafe { libloading::Library::new(path) };
    let lib = result.map_err(|err| {
        format!(
            "cannot load {} ({err}). Check architecture and noexec policy",
            s.id
        )
    })?;
    type Factory = unsafe extern "C" fn() -> *const tree_sitter::ffi::TSLanguage;
    // SAFETY: the symbol is fixed by the embedded registry. Retain the module
    // for the process lifetime so parsers and trees can outlive a pack update.
    let ptr = unsafe {
        lib.get::<Factory>(s.symbol.as_bytes())
            .map_err(|e| e.to_string())?()
    };
    if ptr.is_null() {
        return Err("null grammar".into());
    }
    std::mem::forget(lib);
    let lang = unsafe { Language::from_raw(ptr) };
    if lang.abi_version() != e.abi {
        return Err("grammar ABI mismatch".into());
    }
    let mut parser = Parser::new();
    parser.set_language(&lang).map_err(|e| e.to_string())?;
    let tree = parser
        .parse(&s.sample, None)
        .ok_or("grammar parse failed")?;
    if tree.root_node().has_error() {
        return Err(format!(
            "{} failed sample: {}",
            s.id,
            tree.root_node().to_sexp()
        ));
    }
    Ok(lang)
}
#[derive(Debug)]
pub struct Loaded {
    pub spec: &'static Spec,
    pub language: Language,
    pub digest: String,
}
impl PartialEq for Loaded {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}
impl Eq for Loaded {}
static WARM: LazyLock<Mutex<HashMap<PathBuf, &'static Loaded>>> = LazyLock::new(Default::default);
// Cache both hits and misses across parallel file walkers. Start a new
// lookup generation for every CLI/MCP request, retaining only loaded modules.
static GENERATION: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
type Lookup = Result<&'static Loaded>;
#[derive(Default)]
struct Lookups {
    generation: usize,
    entries: HashMap<&'static str, Lookup>,
}
thread_local! {
    static LOOKUPS: std::cell::RefCell<Lookups> = std::cell::RefCell::default();
}

pub(crate) fn begin_request() {
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
}

pub fn resolve(path: &Path) -> Result<Option<&'static Loaded>> {
    let Some(s) = for_path(path) else {
        return Ok(None);
    };
    let generation = GENERATION.load(std::sync::atomic::Ordering::Acquire);
    if generation == 0 {
        return load_spec(s).map(Some);
    }
    LOOKUPS.with_borrow_mut(|cache| {
        if cache.generation != generation {
            cache.entries.clear();
            cache.generation = generation;
        }
        cache
            .entries
            .entry(&s.id)
            .or_insert_with(|| load_spec(s))
            .clone()
            .map(Some)
    })
}

fn load_spec(s: &'static Spec) -> Lookup {
    let load = || {
        let dir = cache()?;
        let entry = installed(&dir, s)?;
        let path = library(&dir, &entry);
        let file = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if !file.is_file() || file.len() != entry.size {
            return Err("invalid cached library".into());
        }
        let mut warm = WARM.lock().map_err(|_| "grammar lock failed")?;
        if let Some(value) = warm.get(&path) {
            return Ok(*value);
        }
        let language = open(&path, s, &entry)?;
        let value = Box::leak(Box::new(Loaded {
            spec: s,
            language,
            digest: entry.sha256,
        }));
        warm.insert(path, value);
        Ok::<_, String>(value)
    };
    load().map_err(|err| {
        format!(
            "{} grammar unavailable ({err}). Run ripseek lang install {}",
            s.id, s.id
        )
    })
}
pub fn require(path: &Path) -> Result<()> {
    if path.is_file() {
        resolve(path)?;
    }
    Ok(())
}
/// An explicit AST request needs its grammar. Mixed workspaces still support
/// built-ins when unrelated optional grammars have never been installed.
pub fn missing_scope(root: &Path) -> Result<()> {
    let mut walk = ignore::WalkBuilder::new(root);
    walk.require_git(false).filter_entry(|entry| {
        entry.depth() == 0
            || !matches!(
                entry.file_name().to_str(),
                Some("target" | "node_modules" | "build" | "vendor" | "dist")
            )
    });
    let mut missing = None;
    for entry in walk.build().flatten() {
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        if crate::syntax::LanguageId::from_path(entry.path()).is_some() {
            return Ok(());
        }
        if missing.is_none() {
            missing = resolve(entry.path()).err();
        }
    }
    missing.map_or(Ok(()), Err)
}
fn publish(dir: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    temp.write_all(bytes)
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}
fn install(dir: &Path, s: &'static Spec, e: &Entry, bytes: &[u8]) -> Result<()> {
    checked(e, s)?;
    verify(bytes, e)?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = library(dir, e);
    let pointer = marker(dir, s);
    if pointer.is_symlink() || path.is_symlink() {
        return Err("refusing a symlink in grammar cache".into());
    }
    let previous = installed(dir, s).ok();
    if !read(&path, e.size).is_ok_and(|b| verify(&b, e).is_ok()) {
        publish(dir, &path, bytes)?;
    }
    let language = open(&path, s, e).map_err(|err| {
        if previous.as_ref().is_none_or(|old| old.sha256 != e.sha256) {
            let _ = fs::remove_file(&path);
        }
        format!("{err}. Run ripseek lang update {} or ripseek update", s.id)
    })?;
    let mut parser = Parser::new();
    parser.set_language(&language).map_err(|e| e.to_string())?;
    let tree = parser
        .parse(&s.sample, None)
        .ok_or("grammar parse failed")?;

    if !crate::syntax::pack_declarations(&tree, &s.sample, s)
        .iter()
        .any(|d| d.symbol.name.as_deref() == Some("example"))
    {
        return Err(format!(
            "{} extraction failed: {}",
            s.id,
            tree.root_node().to_sexp()
        ));
    }
    publish(
        dir,
        &pointer,
        &serde_json::to_vec(e).map_err(|e| e.to_string())?,
    )?;
    if let Some(old) = previous.filter(|old| old.sha256 != e.sha256) {
        let _ = fs::remove_file(library(dir, &old));
    }
    println!("Installed {} {}", s.id, e.version);
    Ok(())
}
fn catalog(bytes: &[u8]) -> Result<Vec<Entry>> {
    let entries: Vec<Entry> =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid grammar catalog: {e}"))?;
    let mut seen = std::collections::HashSet::new();
    if entries.iter().any(|e| !seen.insert((&e.id, &e.target))) {
        return Err("duplicate grammar catalog entry".into());
    }
    Ok(entries)
}
fn download(dir: &Path, specs: Vec<&'static Spec>) -> Result<()> {
    if specs.is_empty() {
        return Ok(());
    }
    let http = Transport::new();
    fetch(dir, specs, |url, max| http.metadata(url, max, true))
}

fn fetch(
    dir: &Path,
    specs: Vec<&'static Spec>,
    mut get: impl FnMut(&str, usize) -> Result<Vec<u8>>,
) -> Result<()> {
    let entries = catalog(&get(&format!("{BASE}/{CATALOG}"), 1 << 20)?)?;
    for s in specs {
        let target = target()?;
        let e = entries
            .iter()
            .find(|e| e.id == s.id && e.target == target)
            .ok_or_else(|| format!("no {} pack for {target}", s.id))?;
        checked(e, s)?;
        if installed(dir, s).is_ok_and(|old| old.sha256 == e.sha256)
            && read(&library(dir, e), e.size).is_ok_and(|data| verify(&data, e).is_ok())
        {
            open(&library(dir, e), s, e)?;
            println!("{} is up to date", s.id);
            continue;
        }
        let bytes = get(&format!("{BASE}/{}", e.asset), e.size as usize)?;
        install(dir, s, e, &bytes)?;
    }
    Ok(())
}
pub fn run(args: LangArgs) -> Result<i32> {
    let dir = cache()?;
    match args.action {
        Action::List {
            installed,
            available,
        } => {
            if !available {
                for id in CORE {
                    println!("{id}\tbuilt-in")
                }
            }
            for s in SPECS.iter() {
                let present = marker(&dir, s).exists();
                if (!installed || present) && (!available || !present) {
                    println!(
                        "{}\t{}\t{}",
                        s.id,
                        if present { "installed" } else { "available" },
                        s.extensions.join(",")
                    );
                }
            }
        }
        Action::Info { language } => {
            if CORE.contains(&language.as_str()) {
                println!("{language} built-in");
                return Ok(0);
            }
            let s = spec(&language)?;
            println!(
                "{} https://github.com/{} ({})",
                s.id,
                s.repo,
                s.extensions.join(", ")
            );
            if marker(&dir, s).exists() {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&installed(&dir, s)?).unwrap()
                )
            }
        }
        Action::Install { language } => download(&dir, vec![spec(&language)?])?,
        Action::Update { language, .. } => {
            let specs = if let Some(id) = language {
                let s = spec(&id)?;
                if !marker(&dir, s).exists() {
                    return Err(format!("Run ripseek lang install {}", s.id));
                }
                vec![s]
            } else {
                SPECS.iter().filter(|s| marker(&dir, s).exists()).collect()
            };
            download(&dir, specs)?;
        }
        Action::Add {
            file,
            catalog: local,
        } => {
            let entries = catalog(&read(
                &local.unwrap_or_else(|| file.with_file_name(CATALOG)),
                1 << 20,
            )?)?;
            let e = entries
                .iter()
                .find(|e| file.file_name() == Some(e.asset.as_ref()))
                .ok_or("pack filename missing from trusted catalog")?;
            let s = spec(&e.id)?;
            checked(e, s)?;
            install(&dir, s, e, &read(&file, e.size)?)?;
        }
        Action::Remove { language } => {
            let s = spec(&language)?;
            let old = installed(&dir, s).ok();
            fs::remove_file(marker(&dir, s)).map_err(|e| e.to_string())?;
            if let Some(e) = old {
                let _ = fs::remove_file(library(&dir, &e));
            }
            println!("Removed {}", s.id);
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser as _;

    #[test]
    fn commands_and_registry_are_closed() {
        for args in [
            "list",
            "list --available",
            "install cpp",
            "add pack.dll",
            "update --all",
            "update css",
            "remove cpp",
            "info kotlin",
        ] {
            assert!(crate::Cli::try_parse_from(
                ["ripseek", "lang"]
                    .into_iter()
                    .chain(args.split_ascii_whitespace())
            )
            .is_ok());
        }
        for args in ["update", "update cpp --all", "list --installed --available"] {
            assert!(crate::Cli::try_parse_from(
                ["ripseek", "lang"]
                    .into_iter()
                    .chain(args.split_ascii_whitespace())
            )
            .is_err());
        }
        for id in [
            "../cpp",
            "x/y",
            "https://example.org",
            "cpp\0",
            "rust",
            "tsx",
        ] {
            assert!(spec(id).is_err());
        }
        assert!(catalog(b"not json").is_err());
    }

    #[test]
    fn official_fetch_rejects_bad_bytes_before_publishing() {
        let Ok(target) = target() else { return };
        let dir = tempfile::tempdir().unwrap();
        let s = spec("c++").unwrap();
        let entry = Entry {
            id: s.id.clone(),
            target: target.into(),
            version: "a".repeat(40),
            asset: format!("cpp-{target}.{}", std::env::consts::DLL_EXTENSION),
            abi: tree_sitter::LANGUAGE_VERSION,
            minimum: "1.0.0".into(),
            size: 3,
            sha256: hash_bytes(b"abc"),
        };
        let mut calls = 0;
        let result = fetch(dir.path(), vec![s], |url, max| {
            calls += 1;
            if calls == 1 {
                assert_eq!(url, format!("{BASE}/{CATALOG}"));
                return Ok(serde_json::to_vec(&[&entry]).unwrap());
            }
            assert_eq!(url, format!("{BASE}/{}", entry.asset));
            assert_eq!(max, 3);
            Ok(b"bad".to_vec())
        });
        assert!(result.unwrap_err().contains("SHA-256"));
        assert_eq!(calls, 2);
        assert!(!marker(dir.path(), s).exists());
        assert!(!library(dir.path(), &entry).exists());
        assert!(install(dir.path(), s, &entry, b"abc").is_err());
        assert!(!marker(dir.path(), s).exists());
    }
}
