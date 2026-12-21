// SPDX-License-Identifier: LGPL-3.0-only WITH LGPL-3.0-linking-exception
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use caiw::manifest::WeightSet;
use tempfile::TempDir;

const PAYLOAD: &[u8] = b"synthetic-gguf-header-and-weights-payload";

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_caiw"))
        .args(args)
        .output()
        .expect("run caiw")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn exit_code(out: &Output) -> i32 {
    out.status.code().expect("process exited with a code")
}

fn manifest_toml(id: &str, format: &str, files_toml: &str) -> String {
    format!(
        "id = \"{id}\"\n\
         model = \"demo-org/demo-model\"\n\
         vendor = \"demo-vendor\"\n\
         format = \"{format}\"\n\
         license = \"Apache-2.0\"\n\
         private = false\n\
         source = \"https://example.invalid/demo/model\"\n\
         quant = \"Q4_K_M\"\n\
         {files_toml}"
    )
}

/// Write one valid set `demo-model-q4` and one broken set `broken-set` into `store`.
fn make_store(store: &Path) {
    let set_dir = store.join("demo-model-q4");
    fs::create_dir_all(&set_dir).expect("create set dir");
    let payload = set_dir.join("model.gguf");
    fs::write(&payload, PAYLOAD).expect("write payload");
    let (sha256, bytes) = WeightSet::digest_of(&payload).expect("digest_of");
    let files =
        format!("[[files]]\npath = \"model.gguf\"\nsha256 = \"{sha256}\"\nbytes = {bytes}\n");
    fs::write(
        set_dir.join("weights.toml"),
        manifest_toml("demo-model-q4", "gguf", &files),
    )
    .expect("write valid manifest");

    let broken_dir = store.join("broken-set");
    fs::create_dir_all(&broken_dir).expect("create broken dir");
    let broken_files = format!(
        "[[files]]\npath = \"model.gguf\"\nsha256 = \"{}\"\nbytes = 4\n",
        "a".repeat(64)
    );
    let mut broken = manifest_toml("broken-set", "gguf", &broken_files);
    broken.push_str("unexpected_top_level = true\n");
    fs::write(broken_dir.join("weights.toml"), broken).expect("write broken manifest");
}

/// Write a standalone valid set directory named `demo-model-q4` under `parent`.
fn make_source_set(parent: &Path) -> PathBuf {
    let set_dir = parent.join("demo-model-q4");
    fs::create_dir_all(&set_dir).expect("create source set dir");
    let payload = set_dir.join("model.gguf");
    fs::write(&payload, PAYLOAD).expect("write source payload");
    let (sha256, bytes) = WeightSet::digest_of(&payload).expect("digest_of");
    let files =
        format!("[[files]]\npath = \"model.gguf\"\nsha256 = \"{sha256}\"\nbytes = {bytes}\n");
    fs::write(
        set_dir.join("weights.toml"),
        manifest_toml("demo-model-q4", "gguf", &files),
    )
    .expect("write source manifest");
    set_dir
}

#[test]
fn list_shows_valid_and_skips_broken() {
    let tmp = TempDir::new().expect("tempdir");
    let store = tmp.path().join("store");
    make_store(&store);

    let out = run(&["list", "--store", store.to_str().unwrap()]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("demo-model-q4"),
        "stdout: {}",
        stdout(&out)
    );
    assert!(
        stderr(&out).contains("broken-set"),
        "stderr: {}",
        stderr(&out)
    );

    let out = run(&["list", "--store", store.to_str().unwrap(), "--json"]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("parse list json");
    let sets = doc["sets"].as_array().expect("sets array");
    assert_eq!(sets.len(), 1, "json: {doc}");
    assert_eq!(sets[0]["id"], "demo-model-q4");
    assert_eq!(sets[0]["status"], "present");
    assert_eq!(doc["store"], store.to_str().unwrap());
}

#[test]
fn check_ok_then_tamper_fails() {
    let tmp = TempDir::new().expect("tempdir");
    let store = tmp.path().join("store");
    make_store(&store);
    let payload = store.join("demo-model-q4").join("model.gguf");

    let out = run(&["check", "--store", store.to_str().unwrap()]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));

    // Flip one byte: same length, different digest.
    let mut flipped = fs::read(&payload).expect("read payload");
    flipped[0] ^= 0xff;
    fs::write(&payload, &flipped).expect("write tampered payload");
    let out = run(&["check", "--store", store.to_str().unwrap()]);
    assert_eq!(exit_code(&out), 3, "stdout: {}", stdout(&out));
    assert!(
        stdout(&out).contains("digest") || stderr(&out).contains("digest"),
        "stdout: {} stderr: {}",
        stdout(&out),
        stderr(&out)
    );

    // Truncate: size mismatch is checked before digest.
    fs::write(&payload, &PAYLOAD[..5]).expect("truncate payload");
    let out = run(&["check", "--store", store.to_str().unwrap()]);
    assert_eq!(exit_code(&out), 3, "stdout: {}", stdout(&out));
    assert!(
        stdout(&out).contains("size") || stderr(&out).contains("size"),
        "stdout: {} stderr: {}",
        stdout(&out),
        stderr(&out)
    );
}

#[test]
fn add_roundtrip() {
    let tmp = TempDir::new().expect("tempdir");
    let src_set = make_source_set(tmp.path());
    let dst = tmp.path().join("dst-store");

    let out = run(&[
        "add",
        "--store",
        dst.to_str().unwrap(),
        "--from",
        src_set.to_str().unwrap(),
    ]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("added demo-model-q4"),
        "stdout: {}",
        stdout(&out)
    );

    // Same add again: destination exists, refused.
    let out = run(&[
        "add",
        "--store",
        dst.to_str().unwrap(),
        "--from",
        src_set.to_str().unwrap(),
    ]);
    assert_eq!(exit_code(&out), 1, "stdout: {}", stdout(&out));

    // --force replaces it.
    let out = run(&[
        "add",
        "--store",
        dst.to_str().unwrap(),
        "--from",
        src_set.to_str().unwrap(),
        "--force",
    ]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));

    let out = run(&["check", "--store", dst.to_str().unwrap()]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
}

#[test]
fn add_refuses_unverifiable() {
    let tmp = TempDir::new().expect("tempdir");
    let src_set = make_source_set(tmp.path());
    let payload = src_set.join("model.gguf");
    let mut tampered = fs::read(&payload).expect("read payload");
    tampered[0] ^= 0xff;
    fs::write(&payload, &tampered).expect("write tampered payload");
    let dst = tmp.path().join("dst-store");

    let out = run(&[
        "add",
        "--store",
        dst.to_str().unwrap(),
        "--from",
        src_set.to_str().unwrap(),
    ]);
    assert_eq!(exit_code(&out), 1, "stdout: {}", stdout(&out));
    assert!(
        !dst.join("demo-model-q4").exists(),
        "destination must not exist"
    );
}

#[test]
fn info_and_unknown_set() {
    let tmp = TempDir::new().expect("tempdir");
    let store = tmp.path().join("store");
    make_store(&store);

    let out = run(&[
        "info",
        "--store",
        store.to_str().unwrap(),
        "--set",
        "demo-model-q4",
    ]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("format = gguf"),
        "stdout: {}",
        stdout(&out)
    );

    let out = run(&["info", "--store", store.to_str().unwrap(), "--set", "nope"]);
    assert_eq!(exit_code(&out), 1);
}

#[test]
fn add_refuses_same_directory_source_and_dest() {
    let tmp = TempDir::new().expect("tempdir");
    // Store root contains the set directory named by its id, so
    // `store.join(id) == from` — the data-loss case from review.
    let store = tmp.path().join("store");
    let src_set = store.join("demo-model-q4");
    fs::create_dir_all(&src_set).expect("create source set dir");
    let payload = src_set.join("model.gguf");
    fs::write(&payload, PAYLOAD).expect("write source payload");
    let (sha256, bytes) = WeightSet::digest_of(&payload).expect("digest_of");
    let files =
        format!("[[files]]\npath = \"model.gguf\"\nsha256 = \"{sha256}\"\nbytes = {bytes}\n");
    fs::write(
        src_set.join("weights.toml"),
        manifest_toml("demo-model-q4", "gguf", &files),
    )
    .expect("write source manifest");

    let out = run(&[
        "add",
        "--store",
        store.to_str().unwrap(),
        "--from",
        src_set.to_str().unwrap(),
        "--force",
    ]);
    assert_eq!(
        exit_code(&out),
        1,
        "stdout: {} stderr: {}",
        stdout(&out),
        stderr(&out)
    );
    let combined = format!("{}{}", stdout(&out), stderr(&out));
    assert!(
        combined.contains("same directory") || combined.contains("source and destination"),
        "combined: {combined}"
    );
    // The source must be intact (no silent data loss).
    assert_eq!(
        fs::read(&payload).expect("read payload after refused add"),
        PAYLOAD
    );
    assert!(
        src_set.join("weights.toml").is_file(),
        "manifest must remain after refused add"
    );
}

#[test]
fn add_refuses_dest_inside_source() {
    let tmp = TempDir::new().expect("tempdir");
    let src_set = make_source_set(tmp.path());
    // Placing the store inside the source would make copy_tree recurse forever.
    let nested_store = src_set.join("nested-store");

    let out = run(&[
        "add",
        "--store",
        nested_store.to_str().unwrap(),
        "--from",
        src_set.to_str().unwrap(),
    ]);
    assert_eq!(
        exit_code(&out),
        1,
        "stdout: {} stderr: {}",
        stdout(&out),
        stderr(&out)
    );
    let combined = format!("{}{}", stdout(&out), stderr(&out));
    assert!(
        combined.contains("inside source") || combined.contains("source and destination"),
        "combined: {combined}"
    );
    // Source must still be intact.
    assert_eq!(
        fs::read(src_set.join("model.gguf")).expect("read payload"),
        PAYLOAD
    );
}

#[cfg(unix)]
#[test]
fn add_force_replaces_dangling_symlink_dest() {
    use std::os::unix::fs::symlink;
    let tmp = TempDir::new().expect("tempdir");
    let src_set = make_source_set(tmp.path());
    let dst = tmp.path().join("dst-store");
    fs::create_dir_all(&dst).expect("create store");
    // Dangling symlink at the destination path.
    let dangling = dst.join("demo-model-q4");
    symlink(dst.join("no-such-target"), &dangling).expect("create dangling symlink");
    assert!(dangling.symlink_metadata().is_ok());
    assert!(!dangling.exists());

    let out = run(&[
        "add",
        "--store",
        dst.to_str().unwrap(),
        "--from",
        src_set.to_str().unwrap(),
        "--force",
    ]);
    assert_eq!(
        exit_code(&out),
        0,
        "stdout: {} stderr: {}",
        stdout(&out),
        stderr(&out)
    );
    let out = run(&["check", "--store", dst.to_str().unwrap()]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
}

#[test]
fn check_set_json_and_info_json() {
    let tmp = TempDir::new().expect("tempdir");
    let store = tmp.path().join("store");
    make_store(&store);

    // check --set valid
    let out = run(&[
        "check",
        "--store",
        store.to_str().unwrap(),
        "--set",
        "demo-model-q4",
    ]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
    assert!(stdout(&out).contains("ok:"), "stdout: {}", stdout(&out));

    // check --set unknown
    let out = run(&["check", "--store", store.to_str().unwrap(), "--set", "nope"]);
    assert_eq!(exit_code(&out), 1, "stdout: {}", stdout(&out));

    // check --json
    let out = run(&["check", "--store", store.to_str().unwrap(), "--json"]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("parse check json");
    assert_eq!(doc["ok"], true);
    let sets = doc["sets"].as_array().expect("sets array");
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0]["id"], "demo-model-q4");
    assert_eq!(sets[0]["mismatches"].as_array().unwrap().len(), 0);

    // info --json
    let out = run(&[
        "info",
        "--store",
        store.to_str().unwrap(),
        "--set",
        "demo-model-q4",
        "--json",
    ]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
    let info: serde_json::Value = serde_json::from_slice(&out.stdout).expect("parse info json");
    assert_eq!(info["id"], "demo-model-q4");
    assert_eq!(info["format"], "gguf");
    assert_eq!(info["private"], false);
    assert_eq!(info["files"].as_array().unwrap().len(), 1);
    assert_eq!(info["files"][0]["path"], "model.gguf");
}

#[test]
fn list_reports_missing_payload_status() {
    let tmp = TempDir::new().expect("tempdir");
    let store = tmp.path().join("store");
    make_store(&store);
    // Remove the payload but leave the manifest: list is stat-only.
    fs::remove_file(store.join("demo-model-q4").join("model.gguf")).expect("remove payload");

    let out = run(&["list", "--store", store.to_str().unwrap()]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("demo-model-q4"), "stdout: {text}");
    assert!(text.contains("missing"), "stdout: {text}");

    let out = run(&["list", "--store", store.to_str().unwrap(), "--json"]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("parse list json");
    let sets = doc["sets"].as_array().expect("sets array");
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0]["status"], "missing");
}
