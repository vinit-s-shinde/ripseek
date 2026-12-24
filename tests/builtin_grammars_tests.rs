mod common;

use common::{ripseek, stderr, stdout, TestDir};
use ripseek::ast::syntax::LanguageId;
use ripseek::index::extract::extract_file;
use std::path::Path;
use tree_sitter::Parser;

#[path = "common/builtin_grammars.rs"]
mod builtin_grammars;
use builtin_grammars::FIXTURES;

#[test]
fn new_grammars_resolve_extensions_extract_declarations_and_report_errors() {
    for &(path, language, source, name, kind, signature) in FIXTURES {
        assert_eq!(LanguageId::from_path(Path::new(path)), Some(language));
        assert!(language.error_lines(source).is_empty(), "{path}");
        assert!(
            !language.error_lines(&format!("{source}\n)\n")).is_empty(),
            "{path}"
        );
        let file = extract_file(source, language, &mut Parser::new());
        assert_eq!(file.imports.len(), 1, "{path}: {:?}", file.imports);
        let symbol = file
            .symbols
            .iter()
            .find(|symbol| symbol.name == name)
            .unwrap_or_else(|| panic!("{path}: {:?}", file.symbols));
        assert_eq!(symbol.kind, kind, "{path}");
        assert_eq!(symbol.signature, signature, "{path}");
        assert!(
            symbol.raw_calls.iter().any(|call| call == "helper"),
            "{path}: {symbol:?}"
        );
    }
    for (path, language) in [
        ("HEADER.H", LanguageId::C),
        ("x.bash", LanguageId::Bash),
        ("x.rake", LanguageId::Ruby),
        ("x.gemspec", LanguageId::Ruby),
        ("x.phtml", LanguageId::Php),
    ] {
        assert_eq!(LanguageId::from_path(Path::new(path)), Some(language));
    }
    for path in ["x.cpp", "x.hpp", "x.cs", "x.fish", "x.zsh"] {
        assert_eq!(LanguageId::from_path(Path::new(path)), None);
    }
}

#[test]
fn new_grammars_work_with_disk_and_incremental_index_commands() {
    for &(path, _, source, name, _, _) in FIXTURES {
        let dir = TestDir::new();
        dir.write(path, source);
        let run = |args: &[&str]| {
            let output = ripseek(dir.path(), args);
            assert!(
                output.status.success(),
                "{path} {args:?}: {}",
                stderr(&output)
            );
            stdout(&output)
        };
        let map = run(&["map", ".", "--json"]);
        let sym = run(&["sym", name, "--path", ".", "--json"]);
        let shape = run(&["--shape", "--json", "helper", path]);
        assert!(
            map.contains(name) && sym.contains(name) && shape.contains(name),
            "{path}"
        );
        assert!(run(&["pack", "--query", name]).contains(name), "{path}");
        run(&["index", "."]);
        run(&["index", "."]);
        run(&["index", ".", "--check"]);
        assert_eq!(run(&["map", ".", "--json"]), map, "{path}");
        assert_eq!(run(&["sym", name, "--path", ".", "--json"]), sym, "{path}");
        assert_eq!(run(&["--shape", "--json", "helper", path]), shape, "{path}");
        assert!(run(&["impact", "helper"]).contains(name), "{path}");
        assert!(run(&["pack", "--query", name]).contains(name), "{path}");
        dir.write(
            "patch.json",
            serde_json::json!([{
                "file": path,
                "search": source,
                "replace": format!("{source}\n)\n"),
            }])
            .to_string(),
        );
        let edit = ripseek(dir.path(), &["edit", "--patch-file", "patch.json"]);
        assert!(edit.status.success(), "{path}: {}", stderr(&edit));
        let messages = format!("{}{}", stdout(&edit), stderr(&edit));
        assert!(
            messages.to_lowercase().contains("syntax"),
            "{path}: {messages}"
        );
    }
}

#[test]
fn incremental_index_keeps_existing_stubs_when_new_language_files_are_added() {
    let dir = TestDir::new();
    dir.write("lib.rs", "pub fn original() {}\n");
    let build = |flags: &[&str]| {
        let args: Vec<_> = ["index", "."]
            .into_iter()
            .chain(flags.iter().copied())
            .collect();
        ripseek(dir.path(), &args)
    };
    assert!(build(&[]).status.success());
    for &(path, _, source, _, _, _) in FIXTURES {
        dir.write(path, source);
    }
    assert!(!build(&["--check"]).status.success());
    let updated = build(&["--json"]);
    assert!(updated.status.success(), "{}", stderr(&updated));
    let summary: serde_json::Value = serde_json::from_str(&stdout(&updated)).unwrap();
    assert_eq!(summary["files_reused"], 1);
    assert_eq!(summary["files_added"], FIXTURES.len());
    assert!(build(&["--check"]).status.success());
}
