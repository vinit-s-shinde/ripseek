mod common;

use common::{ripseek, stderr, stdout, TestDir};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::process::Output;
use std::thread;
use std::time::Duration;

fn edit_patch(dir: &TestDir, edits: Value) -> Output {
    dir.write("patch.json", serde_json::to_string(&edits).unwrap());
    ripseek(dir.path(), &["edit", "--patch-file", "patch.json"])
}

fn edit_one(dir: &TestDir, file: &str, search: &str, replace: &str) -> Output {
    edit_patch(
        dir,
        json!([{"file": file, "search": search, "replace": replace}]),
    )
}

fn checkpoint_ids(dir: &TestDir) -> Vec<String> {
    let undo = dir.path().join(".ripseek").join("undo");
    let Ok(entries) = fs::read_dir(&undo) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("batch-"))
        .collect();
    ids.sort();
    ids
}

fn only_checkpoint(dir: &TestDir) -> String {
    let ids = checkpoint_ids(dir);
    assert_eq!(ids.len(), 1, "expected one checkpoint, found {ids:?}");
    ids[0].clone()
}

fn checkpoint_dir(dir: &TestDir, id: &str) -> PathBuf {
    dir.path().join(".ripseek").join("undo").join(id)
}

fn manifest(dir: &TestDir, id: &str) -> Value {
    let text = fs::read_to_string(checkpoint_dir(dir, id).join("manifest.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn edit_writes_manifest_and_undo_restores_files() {
    let dir = TestDir::new();
    dir.write("src/main.rs", "fn main() {\n    old_call();\n}\n");
    dir.write("notes.txt", "original\n");
    let output = edit_patch(
        &dir,
        json!([
            {"file": "src/main.rs", "search": "old_call()", "replace": "new_call()"},
            {"file": "notes.txt", "search": "original", "replace": "updated"}
        ]),
    );
    assert!(output.status.success(), "{}", stderr(&output));

    let id = only_checkpoint(&dir);
    let manifest = manifest(&dir, &id);
    assert_eq!(manifest["version"], 2);
    assert_eq!(manifest["status"], "prepared");
    assert_eq!(manifest["id"].as_str(), Some(id.as_str()));
    let created_at = manifest["created_at"].as_str().unwrap();
    assert!(created_at.starts_with("20"), "{created_at}");
    assert!(created_at.ends_with('Z'), "{created_at}");
    assert!(manifest["created_at_unix_ms"].as_u64().unwrap() > 0);
    let journal = fs::read_to_string(checkpoint_dir(&dir, &id).join("journal.ndjson")).unwrap();
    assert!(journal.contains("\"status\":\"committed\""), "{journal}");
    assert!(journal.contains("\"replaced\""), "{journal}");

    let files = manifest["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    let mut paths: Vec<&str> = files
        .iter()
        .map(|file| file["path"].as_str().unwrap())
        .collect();
    paths.sort_unstable();
    assert_eq!(paths, vec!["notes.txt", "src/main.rs"]);
    for file in files {
        let hash = file["hash"].as_str().unwrap();
        assert_eq!(hash.len(), 64, "{hash}");
        assert!(hash.chars().all(|ch| ch.is_ascii_hexdigit()), "{hash}");
        let after_hash = file["after_hash"].as_str().unwrap();
        assert_eq!(after_hash.len(), 64, "{after_hash}");
        assert!(
            after_hash.chars().all(|ch| ch.is_ascii_hexdigit()),
            "{after_hash}"
        );
        assert_ne!(after_hash, hash);
        assert_eq!(file["outcome"], "pending");
        assert!(file["size"].as_u64().unwrap() > 0);
        assert_eq!(file["readonly"].as_bool(), Some(false));
        let snapshot = file["snapshot"].as_str().unwrap();
        assert!(snapshot.starts_with("files/"), "{snapshot}");
        assert!(
            checkpoint_dir(&dir, &id).join(snapshot).is_file(),
            "missing snapshot {snapshot}"
        );
        let after_snapshot = file["after_snapshot"].as_str().unwrap();
        assert!(after_snapshot.starts_with("files/"), "{after_snapshot}");
        assert!(
            checkpoint_dir(&dir, &id).join(after_snapshot).is_file(),
            "missing after snapshot {after_snapshot}"
        );
    }
    let notes = files
        .iter()
        .find(|file| file["path"] == "notes.txt")
        .unwrap();
    assert_eq!(
        notes["hash"].as_str(),
        Some("25718360e05d3c2d0963d1381e9dd4dae5fca789244ee4b9f861adcc0cc96218")
    );
    assert_eq!(notes["size"].as_u64(), Some(9));

    let list = ripseek(dir.path(), &["undo", "--list"]);
    assert!(list.status.success(), "{}", stderr(&list));
    let listed = stdout(&list);
    assert!(listed.contains("edit checkpoints (1):"), "{listed}");
    assert!(listed.contains(&id), "{listed}");
    assert!(listed.contains("2 file(s)"), "{listed}");
    assert!(listed.contains("src/main.rs @"), "{listed}");
    assert!(listed.contains("notes.txt @25718360e05d"), "{listed}");

    let dry_run = ripseek(dir.path(), &["undo", "--dry-run"]);
    assert!(dry_run.status.success(), "{}", stderr(&dry_run));
    let preview = stdout(&dry_run);
    assert!(
        preview.contains(&format!(
            "dry-run: would restore checkpoint {id} (2 file(s)):"
        )),
        "{preview}"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
        "updated\n"
    );
    assert!(checkpoint_dir(&dir, &id).exists());

    let restored = ripseek(dir.path(), &["undo"]);
    assert!(restored.status.success(), "{}", stderr(&restored));
    let restored_out = stdout(&restored);
    assert!(
        restored_out.contains(&format!("restored checkpoint {id} (2 file(s)):")),
        "{restored_out}"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
        "original\n"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("src/main.rs")).unwrap(),
        "fn main() {\n    old_call();\n}\n"
    );
    assert!(!checkpoint_dir(&dir, &id).exists());

    let empty = ripseek(dir.path(), &["undo", "--list"]);
    assert!(empty.status.success(), "{}", stderr(&empty));
    assert!(
        stdout(&empty).contains("no edit checkpoints"),
        "{}",
        stdout(&empty)
    );

    let again = ripseek(dir.path(), &["undo"]);
    assert_eq!(again.status.code(), Some(2));
    assert!(
        stderr(&again).contains("no edit checkpoints available to undo"),
        "{}",
        stderr(&again)
    );
}

#[test]
fn undo_restores_latest_checkpoint_then_previous_one() {
    let dir = TestDir::new();
    dir.write("a.txt", "v1\n");

    let first_edit = edit_one(&dir, "a.txt", "v1", "v2");
    assert!(first_edit.status.success(), "{}", stderr(&first_edit));
    let first = only_checkpoint(&dir);
    thread::sleep(Duration::from_millis(50));

    let second_edit = edit_one(&dir, "a.txt", "v2", "v3");
    assert!(second_edit.status.success(), "{}", stderr(&second_edit));
    let ids = checkpoint_ids(&dir);
    assert_eq!(ids.len(), 2, "{ids:?}");
    let second = ids
        .iter()
        .find(|id| **id != first)
        .expect("second checkpoint id")
        .clone();

    let list = ripseek(dir.path(), &["undo", "--list"]);
    assert!(list.status.success(), "{}", stderr(&list));
    let listed = stdout(&list);
    let second_pos = listed.find(&second).expect("second checkpoint in list");
    let first_pos = listed.find(&first).expect("first checkpoint in list");
    assert!(
        second_pos < first_pos,
        "newest checkpoint must be first:\n{listed}"
    );

    let latest = ripseek(dir.path(), &["undo"]);
    assert!(latest.status.success(), "{}", stderr(&latest));
    assert!(stdout(&latest).contains(&format!("restored checkpoint {second}")));
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "v2\n"
    );
    assert!(!checkpoint_dir(&dir, &second).exists());
    assert!(checkpoint_dir(&dir, &first).exists());

    let previous = ripseek(dir.path(), &["undo"]);
    assert!(previous.status.success(), "{}", stderr(&previous));
    assert!(stdout(&previous).contains(&format!("restored checkpoint {first}")));
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "v1\n"
    );
    assert!(checkpoint_ids(&dir).is_empty());
}

#[test]
fn undo_id_restores_a_specific_checkpoint() {
    let dir = TestDir::new();
    dir.write("a.txt", "v1\n");

    let first_edit = edit_one(&dir, "a.txt", "v1", "v2");
    assert!(first_edit.status.success(), "{}", stderr(&first_edit));
    let first = only_checkpoint(&dir);
    thread::sleep(Duration::from_millis(50));

    let second_edit = edit_one(&dir, "a.txt", "v2", "v3");
    assert!(second_edit.status.success(), "{}", stderr(&second_edit));
    let ids = checkpoint_ids(&dir);
    assert_eq!(ids.len(), 2, "{ids:?}");
    let second = ids
        .iter()
        .find(|id| **id != first)
        .expect("second checkpoint id")
        .clone();

    let blocked = ripseek(dir.path(), &["undo", "--id", &first]);
    assert_eq!(blocked.status.code(), Some(2));
    let err = stderr(&blocked);
    assert!(err.contains(&first), "{err}");
    assert!(err.contains("conflict"), "{err}");
    assert!(err.contains("expected after"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "v3\n"
    );
    assert!(checkpoint_dir(&dir, &first).exists());

    let restored = ripseek(dir.path(), &["undo", "--id", &first, "--force"]);
    assert!(restored.status.success(), "{}", stderr(&restored));
    assert!(stdout(&restored).contains(&format!("restored checkpoint {first}")));
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "v1\n"
    );
    assert!(!checkpoint_dir(&dir, &first).exists());
    assert!(checkpoint_dir(&dir, &second).exists());

    let remaining = ripseek(dir.path(), &["undo", "--list"]);
    assert!(remaining.status.success(), "{}", stderr(&remaining));
    let listed = stdout(&remaining);
    assert!(listed.contains(&second), "{listed}");
    assert!(!listed.contains(&first), "{listed}");

    let restore_remaining = ripseek(dir.path(), &["undo", "--force"]);
    assert!(
        restore_remaining.status.success(),
        "{}",
        stderr(&restore_remaining)
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "v2\n"
    );
    assert!(checkpoint_ids(&dir).is_empty());
}

#[test]
fn undo_rejects_invalid_and_missing_ids() {
    let dir = TestDir::new();

    let invalid = ripseek(dir.path(), &["undo", "--id", "../escape"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(
        stderr(&invalid).contains("invalid checkpoint id"),
        "{}",
        stderr(&invalid)
    );

    let missing = ripseek(dir.path(), &["undo", "--id", "batch-missing"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        stderr(&missing).contains("not found"),
        "{}",
        stderr(&missing)
    );

    let empty = ripseek(dir.path(), &["undo"]);
    assert_eq!(empty.status.code(), Some(2));
    assert!(
        stderr(&empty).contains("no edit checkpoints available to undo"),
        "{}",
        stderr(&empty)
    );
}

#[test]
fn undo_rejects_tampered_snapshot_and_leaves_files_untouched() {
    let dir = TestDir::new();
    dir.write("a.txt", "original\n");
    let output = edit_one(&dir, "a.txt", "original", "updated");
    assert!(output.status.success(), "{}", stderr(&output));
    let id = only_checkpoint(&dir);
    let snapshot = checkpoint_dir(&dir, &id)
        .join("files")
        .join("0000.snapshot");
    fs::write(&snapshot, "tampered\n").unwrap();

    let tampered = ripseek(dir.path(), &["undo"]);
    assert_eq!(tampered.status.code(), Some(2));
    let err = stderr(&tampered);
    assert!(err.contains("hash mismatch"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "updated\n"
    );
    assert!(checkpoint_dir(&dir, &id).exists());

    fs::remove_file(&snapshot).unwrap();
    let missing = ripseek(dir.path(), &["undo"]);
    assert_eq!(missing.status.code(), Some(2));
    let err = stderr(&missing);
    assert!(err.contains("snapshot"), "{err}");
    assert!(err.contains("unavailable"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "updated\n"
    );
}

#[test]
fn undo_rejects_manifest_path_traversal() {
    let dir = TestDir::new();
    dir.write("a.txt", "original\n");
    let output = edit_one(&dir, "a.txt", "original", "updated");
    assert!(output.status.success(), "{}", stderr(&output));
    let id = only_checkpoint(&dir);

    let manifest_path = checkpoint_dir(&dir, &id).join("manifest.json");
    let mut manifest: Value =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    let escape_name = format!("ripseek-undo-escape-{}-{id}.txt", std::process::id());
    manifest["files"][0]["path"] = json!(format!("../{escape_name}"));
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let outside = dir.path().parent().unwrap().join(&escape_name);
    let _ = fs::remove_file(&outside);
    let restored = ripseek(dir.path(), &["undo"]);
    assert_eq!(restored.status.code(), Some(2));
    assert!(
        stderr(&restored).contains("invalid relative path"),
        "{}",
        stderr(&restored)
    );
    assert!(!outside.exists(), "traversal target was created");
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "updated\n"
    );
    assert!(checkpoint_dir(&dir, &id).exists());
}

#[test]
fn edit_rejects_checkpoint_for_files_outside_workspace() {
    let dir = TestDir::new();
    let outside =
        std::env::temp_dir().join(format!("ripseek-outside-edit-{}.txt", std::process::id()));
    fs::write(&outside, "outside\n").unwrap();
    let edits = json!([{
        "file": outside.to_string_lossy(),
        "search": "outside",
        "replace": "changed"
    }]);
    dir.write("patch.json", serde_json::to_string(&edits).unwrap());

    let output = ripseek(dir.path(), &["edit", "--patch-file", "patch.json"]);
    assert_eq!(output.status.code(), Some(2));
    let err = stderr(&output);
    assert!(err.contains("outside workspace root"), "{err}");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "outside\n");
    assert!(checkpoint_ids(&dir).is_empty());
    let _ = fs::remove_file(&outside);
}

#[cfg(unix)]
#[test]
fn undo_restores_unix_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TestDir::new();
    dir.write("script.sh", "#!/bin/sh\necho old\n");
    let path = dir.path().join("script.sh");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();

    let output = edit_one(&dir, "script.sh", "old", "new");
    assert!(output.status.success(), "{}", stderr(&output));
    let id = only_checkpoint(&dir);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();

    let restored = ripseek(dir.path(), &["undo"]);
    assert!(restored.status.success(), "{}", stderr(&restored));
    assert_eq!(fs::read_to_string(&path).unwrap(), "#!/bin/sh\necho old\n");
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o640);
    assert!(!checkpoint_dir(&dir, &id).exists());
}

#[test]
fn undo_preserves_intervening_edits_and_restores_only_expected_files() {
    let dir = TestDir::new();
    dir.write("a.txt", "original-a\n");
    dir.write("b.txt", "original-b\n");
    let output = edit_patch(
        &dir,
        json!([
            {"file": "a.txt", "search": "original-a", "replace": "edited-a"},
            {"file": "b.txt", "search": "original-b", "replace": "edited-b"}
        ]),
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let id = only_checkpoint(&dir);

    fs::write(dir.path().join("a.txt"), "intervening-a\n").unwrap();
    let blocked = ripseek(dir.path(), &["undo"]);
    assert_eq!(blocked.status.code(), Some(2));
    let err = stderr(&blocked);
    assert!(err.contains(&id), "{err}");
    assert!(err.contains("a.txt: conflict"), "{err}");
    assert!(err.contains("b.txt: restored"), "{err}");
    assert!(err.contains("checkpoint kept"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "intervening-a\n"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("b.txt")).unwrap(),
        "original-b\n"
    );
    assert!(checkpoint_dir(&dir, &id).exists());

    let forced = ripseek(dir.path(), &["undo", "--force"]);
    assert!(forced.status.success(), "{}", stderr(&forced));
    assert!(stdout(&forced).contains(&format!("restored checkpoint {id}")));
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "original-a\n"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("b.txt")).unwrap(),
        "original-b\n"
    );
    assert!(checkpoint_ids(&dir).is_empty());
}
