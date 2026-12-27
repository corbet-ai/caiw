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
    fs::remove_dir_all(store.join("broken-set")).expect("remove broken set");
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

    fs::remove_dir_all(store.join("broken-set")).expect("remove broken set");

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

#[cfg(unix)]
#[test]
fn add_force_preserves_existing_on_copy_failure() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().expect("tempdir");
    let dst = tmp.path().join("dst-store");
    let src1 = make_source_set(tmp.path());
    let out = run(&[
        "add",
        "--store",
        dst.to_str().unwrap(),
        "--from",
        src1.to_str().unwrap(),
    ]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));

    // Second source with a different valid payload plus an unreadable extra file
    // so load/verify pass and copy_tree fails partway through.
    let src2_parent = tmp.path().join("src2");
    fs::create_dir_all(&src2_parent).expect("create src2 parent");
    let src2 = src2_parent.join("demo-model-q4");
    fs::create_dir_all(&src2).expect("create src2 dir");
    let v2_payload = b"version-two-payload";
    let p2 = src2.join("model.gguf");
    fs::write(&p2, v2_payload).expect("write v2 payload");
    let (sha256, bytes) = WeightSet::digest_of(&p2).expect("digest_of");
    let files =
        format!("[[files]]\npath = \"model.gguf\"\nsha256 = \"{sha256}\"\nbytes = {bytes}\n");
    fs::write(
        src2.join("weights.toml"),
        manifest_toml("demo-model-q4", "gguf", &files),
    )
    .expect("write v2 manifest");
    let extra = src2.join("unreadable.tmp");
    fs::write(&extra, b"secret").expect("write extra file");
    let mut perms = fs::metadata(&extra).expect("metadata").permissions();
    perms.set_mode(0o000);
    fs::set_permissions(&extra, perms).expect("chmod 000");

    let out = run(&[
        "add",
        "--store",
        dst.to_str().unwrap(),
        "--from",
        src2.to_str().unwrap(),
        "--force",
    ]);

    // Restore permissions before assertions so TempDir can always clean up.
    let mut restore = fs::metadata(&extra).expect("metadata").permissions();
    restore.set_mode(0o644);
    let _ = fs::set_permissions(&extra, restore);

    assert_eq!(
        exit_code(&out),
        1,
        "stdout: {} stderr: {}",
        stdout(&out),
        stderr(&out)
    );
    assert_eq!(
        fs::read(dst.join("demo-model-q4").join("model.gguf")).expect("read existing payload"),
        PAYLOAD,
        "existing verified destination must survive a failed --force copy"
    );
    let check = run(&["check", "--store", dst.to_str().unwrap()]);
    assert_eq!(exit_code(&check), 0, "stderr: {}", stderr(&check));
}

#[test]
fn add_concurrent_same_id_without_force_allows_only_one() {
    let tmp = TempDir::new().expect("tempdir");
    let dst = tmp.path().join("dst-store");
    let src = tmp.path().join("demo-model-q4");
    fs::create_dir_all(&src).expect("create src");
    let mut files_toml = String::new();
    for i in 0..8 {
        let name = format!("shard-{i:02}.gguf");
        let p = src.join(&name);
        let data = vec![i as u8; 4096];
        fs::write(&p, &data).expect("write shard");
        let (sha256, bytes) = WeightSet::digest_of(&p).expect("digest_of");
        files_toml.push_str(&format!(
            "[[files]]\npath = \"{name}\"\nsha256 = \"{sha256}\"\nbytes = {bytes}\n"
        ));
    }
    fs::write(
        src.join("weights.toml"),
        manifest_toml("demo-model-q4", "gguf", &files_toml),
    )
    .expect("write manifest");

    let c1 = Command::new(env!("CARGO_BIN_EXE_caiw"))
        .args([
            "add",
            "--store",
            dst.to_str().unwrap(),
            "--from",
            src.to_str().unwrap(),
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn first add");
    let c2 = Command::new(env!("CARGO_BIN_EXE_caiw"))
        .args([
            "add",
            "--store",
            dst.to_str().unwrap(),
            "--from",
            src.to_str().unwrap(),
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn second add");

    let o1 = c1.wait_with_output().expect("wait first");
    let o2 = c2.wait_with_output().expect("wait second");
    let mut codes = [exit_code(&o1), exit_code(&o2)];
    codes.sort();
    assert_eq!(
        codes,
        [0, 1],
        "expected one ok and one refused, got {codes:?}"
    );
    let check = run(&["check", "--store", dst.to_str().unwrap()]);
    assert_eq!(exit_code(&check), 0, "stderr: {}", stderr(&check));
}

#[test]
fn check_fails_on_a_broken_manifest() {
    let tmp = TempDir::new().expect("tempdir");
    let store = tmp.path().join("store");
    make_store(&store);
    let dir = store.to_str().unwrap();

    let out = run(&["check", "--store", dir]);
    assert_eq!(exit_code(&out), 1, "stdout: {}", stdout(&out));
    assert!(!stdout(&out).contains("ok:"), "stdout: {}", stdout(&out));
    assert!(stderr(&out).contains("broken-set"));

    let out = run(&["check", "--store", dir, "--json"]);
    assert_eq!(exit_code(&out), 1);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("parse check json");
    assert_eq!(doc["ok"], false);
    assert_eq!(doc["broken"][0]["id"], "broken-set");
    assert_eq!(doc["sets"][0]["id"], "demo-model-q4");

    let out = run(&["check", "--store", dir, "--set", "broken-set"]);
    assert_eq!(exit_code(&out), 1);

    // A mismatch elsewhere does not hide that one set was never verified.
    fs::write(store.join("demo-model-q4").join("model.gguf"), b"x").expect("tamper");
    assert_eq!(exit_code(&run(&["check", "--store", dir])), 1);

    assert_eq!(exit_code(&run(&["check"])), 2, "wrong usage");
}

#[test]
fn check_skips_plain_subdirs_and_accepts_symlinked_manifest() {
    let tmp = TempDir::new().expect("tempdir");
    let store = tmp.path().join("store");
    make_store(&store);
    fs::remove_dir_all(store.join("broken-set")).expect("remove broken set");
    fs::create_dir_all(store.join("notes")).expect("create plain subdir");
    let dir = store.to_str().unwrap();

    let out = run(&["check", "--store", dir, "--json"]);
    assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("parse check json");
    assert_eq!(doc["ok"], true);
    assert_eq!(doc["sets"].as_array().unwrap().len(), 1);
    assert!(doc.get("broken").is_none(), "json: {doc}");

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let sym_dir = store.join("symlink-set");
        fs::create_dir_all(&sym_dir).expect("create symlink-set dir");
        let payload = sym_dir.join("model.gguf");
        fs::write(&payload, PAYLOAD).expect("write payload");
        let (sha256, bytes) = WeightSet::digest_of(&payload).expect("digest_of");
        let files =
            format!("[[files]]\npath = \"model.gguf\"\nsha256 = \"{sha256}\"\nbytes = {bytes}\n");
        let real_manifest = tmp.path().join("symlink-set.toml");
        fs::write(&real_manifest, manifest_toml("symlink-set", "gguf", &files))
            .expect("write real manifest");
        symlink(&real_manifest, sym_dir.join("weights.toml")).expect("symlink manifest");

        let out = run(&["check", "--store", dir]);
        assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
        assert!(
            stdout(&out).contains("ok: 2 set(s) verified"),
            "stdout: {}",
            stdout(&out)
        );
        let out = run(&["check", "--store", dir, "--set", "symlink-set"]);
        assert_eq!(exit_code(&out), 0, "stderr: {}", stderr(&out));
    }
}

#[test]
fn check_fails_on_uncheckable_manifests() {
    let assert_broken = |store: &Path, id: &str| {
        let dir = store.to_str().unwrap();
        let out = run(&["check", "--store", dir]);
        assert_eq!(exit_code(&out), 1, "{id}: stdout: {}", stdout(&out));
        assert!(
            !stdout(&out).contains("ok:"),
            "{id}: stdout: {}",
            stdout(&out)
        );
        assert!(stderr(&out).contains(id), "{id}: stderr: {}", stderr(&out));

        let out = run(&["check", "--store", dir, "--json"]);
        assert_eq!(exit_code(&out), 1, "{id}: stdout: {}", stdout(&out));
        let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("parse check json");
        assert_eq!(doc["ok"], false, "{id}: json: {doc}");
        assert_eq!(doc["broken"][0]["id"], id, "{id}: json: {doc}");

        let out = run(&["check", "--store", dir, "--set", id]);
        assert_eq!(exit_code(&out), 1, "{id}: stdout: {}", stdout(&out));
        assert!(
            !stderr(&out).contains("unknown set"),
            "{id}: stderr: {}",
            stderr(&out)
        );
    };

    // Case 1: weights.toml is a directory.
    {
        let tmp = TempDir::new().expect("tempdir");
        let store = tmp.path().join("store");
        make_store(&store);
        fs::remove_dir_all(store.join("broken-set")).expect("remove broken set");
        fs::create_dir_all(store.join("broken-dir").join("weights.toml"))
            .expect("create weights.toml dir");
        assert_broken(&store, "broken-dir");
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};

        // Case 2: weights.toml is a dangling symlink.
        {
            let tmp = TempDir::new().expect("tempdir");
            let store = tmp.path().join("store");
            make_store(&store);
            fs::remove_dir_all(store.join("broken-set")).expect("remove broken set");
            let bad = store.join("broken-dangling");
            fs::create_dir_all(&bad).expect("create broken-dangling dir");
            symlink(tmp.path().join("missing.toml"), bad.join("weights.toml"))
                .expect("create dangling symlink");
            assert_broken(&store, "broken-dangling");
        }

        // Case 3: weights.toml is a symlink loop.
        {
            let tmp = TempDir::new().expect("tempdir");
            let store = tmp.path().join("store");
            make_store(&store);
            fs::remove_dir_all(store.join("broken-set")).expect("remove broken set");
            let bad = store.join("broken-loop");
            fs::create_dir_all(&bad).expect("create broken-loop dir");
            symlink("weights.toml", bad.join("weights.toml")).expect("create looping symlink");
            assert_broken(&store, "broken-loop");
        }

        // Case 4: unsearchable subdirectory (EACCES).
        {
            let tmp = TempDir::new().expect("tempdir");
            let store = tmp.path().join("store");
            make_store(&store);
            fs::remove_dir_all(store.join("broken-set")).expect("remove broken set");
            let bad = store.join("broken-eacces");
            fs::create_dir_all(&bad).expect("create broken-eacces dir");
            let mut perms = fs::metadata(&bad).expect("metadata").permissions();
            perms.set_mode(0o000);
            fs::set_permissions(&bad, perms).expect("chmod 000");
            // Root reads a locked folder all the same, so there is nothing to show.
            if fs::read_dir(&bad).is_ok() {
                return;
            }

            let dir = store.to_str().unwrap();
            let out_text = run(&["check", "--store", dir]);
            let out_json = run(&["check", "--store", dir, "--json"]);
            let out_set = run(&["check", "--store", dir, "--set", "broken-eacces"]);

            // Restore permissions before assertions so TempDir can always clean up.
            let mut restore = fs::metadata(&bad).expect("metadata").permissions();
            restore.set_mode(0o755);
            let _ = fs::set_permissions(&bad, restore);

            assert_eq!(exit_code(&out_text), 1, "stdout: {}", stdout(&out_text));
            assert!(
                !stdout(&out_text).contains("ok:"),
                "stdout: {}",
                stdout(&out_text)
            );
            assert!(
                stderr(&out_text).contains("broken-eacces"),
                "stderr: {}",
                stderr(&out_text)
            );

            assert_eq!(exit_code(&out_json), 1, "stdout: {}", stdout(&out_json));
            let doc: serde_json::Value =
                serde_json::from_slice(&out_json.stdout).expect("parse check json");
            assert_eq!(doc["ok"], false, "json: {doc}");
            assert_eq!(doc["broken"][0]["id"], "broken-eacces", "json: {doc}");

            assert_eq!(exit_code(&out_set), 1, "stdout: {}", stdout(&out_set));
            assert!(
                !stderr(&out_set).contains("unknown set"),
                "stderr: {}",
                stderr(&out_set)
            );
        }
    }
}
