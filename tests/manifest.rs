// SPDX-License-Identifier: LGPL-3.0-only WITH LGPL-3.0-linking-exception
use std::fs;
use std::path::{Path, PathBuf};

use caiw::manifest::{Mismatch, WeightSet};
use tempfile::TempDir;

fn make_set_dir(id: &str) -> (TempDir, PathBuf) {
    let root = TempDir::new().expect("create tempdir");
    let dir = root.path().join(id);
    fs::create_dir_all(&dir).expect("create set dir");
    (root, dir)
}

fn manifest_toml(
    id: &str,
    model: &str,
    format: &str,
    quant: Option<&str>,
    files_toml: &str,
) -> String {
    let quant_line = match quant {
        Some(q) => format!("quant = \"{q}\"\n"),
        None => String::new(),
    };
    format!(
        "id = \"{id}\"\n\
         model = \"{model}\"\n\
         vendor = \"demo-vendor\"\n\
         format = \"{format}\"\n\
         license = \"Apache-2.0\"\n\
         private = false\n\
         source = \"https://example.invalid/demo/model\"\n\
         {quant_line}\
         {files_toml}"
    )
}

fn dummy_digest() -> String {
    "a".repeat(64)
}

fn write_and_load(dir: &Path, toml_text: &str) -> anyhow::Result<WeightSet> {
    fs::write(dir.join("weights.toml"), toml_text).expect("write weights.toml");
    WeightSet::load(dir)
}

fn assert_err_names_id(res: anyhow::Result<WeightSet>, id: &str, case: &str) {
    let err = res.expect_err(case);
    let msg = format!("{err:#}");
    assert!(
        msg.contains(id),
        "{case}: expected error mentioning '{id}', got: {msg}"
    );
}

#[test]
fn parses_valid_manifest() {
    let (_root, dir) = make_set_dir("demo-model-q4");
    let payload_path = dir.join("model.gguf");
    let payload_bytes = b"synthetic-gguf-header-and-weights-payload";
    fs::write(&payload_path, payload_bytes).expect("write payload");

    let (sha256, bytes) = WeightSet::digest_of(&payload_path).expect("digest_of");
    assert_eq!(bytes, payload_bytes.len() as u64);
    assert_eq!(sha256.len(), 64);

    let files =
        format!("[[files]]\npath = \"model.gguf\"\nsha256 = \"{sha256}\"\nbytes = {bytes}\n");
    let text = manifest_toml(
        "demo-model-q4",
        "demo-org/demo-model",
        "gguf",
        Some("Q4_K_M"),
        &files,
    );

    let parsed = WeightSet::parse(&dir, &text).expect("parse valid manifest");
    assert!(parsed.verify().is_empty());
    assert_eq!(parsed.total_bytes(), bytes);
    assert_eq!(parsed.quant, "Q4_K_M");

    let loaded = write_and_load(&dir, &text).expect("load valid manifest");
    assert!(loaded.verify().is_empty());
    assert_eq!(loaded.total_bytes(), bytes);
    assert_eq!(loaded.dir, dir);

    // Omitting optional quant defaults to empty string.
    let without_quant = manifest_toml("demo-model-q4", "demo-org/demo-model", "gguf", None, &files);
    let parsed_no_quant = WeightSet::parse(&dir, &without_quant).expect("parse without quant");
    assert_eq!(parsed_no_quant.quant, "");
}

#[test]
fn rejects_unknown_field() {
    let id = "unknown-field-set";
    let (_root, dir) = make_set_dir(id);
    let files = format!(
        "[[files]]\npath = \"model.gguf\"\nsha256 = \"{}\"\nbytes = 4\n",
        dummy_digest()
    );
    let text = format!(
        "unexpected_top_level = true\n{}",
        manifest_toml(id, "demo/model", "gguf", None, &files)
    );

    assert_err_names_id(WeightSet::parse(&dir, &text), id, "unknown top-level field");

    let bad_entry_files = format!(
        "[[files]]\npath = \"model.gguf\"\nsha256 = \"{}\"\nbytes = 4\nextra = 1\n",
        dummy_digest()
    );
    let bad_entry_text = manifest_toml(id, "demo/model", "gguf", None, &bad_entry_files);
    assert_err_names_id(
        write_and_load(&dir, &bad_entry_text),
        id,
        "unknown file entry field",
    );
}

#[test]
fn rejects_id_directory_mismatch() {
    let id = "declared-set";
    let (_root, dir) = make_set_dir("actual-dir");
    let files = format!(
        "[[files]]\npath = \"model.gguf\"\nsha256 = \"{}\"\nbytes = 4\n",
        dummy_digest()
    );
    let text = manifest_toml(id, "demo/model", "gguf", None, &files);
    assert_err_names_id(write_and_load(&dir, &text), id, "id directory mismatch");
}

#[test]
fn rejects_unknown_format() {
    let id = "bad-format-set";
    let (_root, dir) = make_set_dir(id);
    let files = format!(
        "[[files]]\npath = \"model.bin\"\nsha256 = \"{}\"\nbytes = 4\n",
        dummy_digest()
    );
    let text = manifest_toml(id, "demo/model", "pytorch", None, &files);
    assert_err_names_id(write_and_load(&dir, &text), id, "unknown format");
}

#[test]
fn rejects_absolute_and_parent_paths() {
    let id = "bad-paths-set";
    let (_root, dir) = make_set_dir(id);

    for bad_path in [
        "/etc/model.gguf",
        "../escape.gguf",
        r"sub\model.gguf",
        "sub//a.gguf",
    ] {
        let files = format!(
            "[[files]]\npath = '{bad_path}'\nsha256 = \"{}\"\nbytes = 4\n",
            dummy_digest()
        );
        let text = manifest_toml(id, "demo/model", "gguf", None, &files);
        assert_err_names_id(
            WeightSet::parse(&dir, &text),
            id,
            &format!("bad path {bad_path}"),
        );
    }
}

#[test]
fn rejects_bad_digest_shape() {
    let id = "bad-digest-set";
    let (_root, dir) = make_set_dir(id);
    let upper = "A".repeat(64);
    let short = "a".repeat(63);

    for bad_digest in [upper, short] {
        let files =
            format!("[[files]]\npath = \"model.gguf\"\nsha256 = \"{bad_digest}\"\nbytes = 4\n");
        let text = manifest_toml(id, "demo/model", "gguf", None, &files);
        assert_err_names_id(
            WeightSet::parse(&dir, &text),
            id,
            &format!("bad digest length {}", bad_digest.len()),
        );
    }
}

#[test]
fn rejects_duplicate_paths() {
    let id = "dup-paths-set";
    let (_root, dir) = make_set_dir(id);
    let d = dummy_digest();
    let files = format!(
        "[[files]]\npath = \"model.gguf\"\nsha256 = \"{d}\"\nbytes = 4\n\
         [[files]]\npath = \"model.gguf\"\nsha256 = \"{d}\"\nbytes = 4\n"
    );
    let text = manifest_toml(id, "demo/model", "gguf", None, &files);
    assert_err_names_id(write_and_load(&dir, &text), id, "duplicate paths");
}

#[test]
fn rejects_itself_as_payload() {
    let id = "self-payload-set";
    let (_root, dir) = make_set_dir(id);
    let files = format!(
        "[[files]]\npath = \"weights.toml\"\nsha256 = \"{}\"\nbytes = 4\n",
        dummy_digest()
    );
    let text = manifest_toml(id, "demo/model", "raw", None, &files);
    assert_err_names_id(write_and_load(&dir, &text), id, "weights.toml as payload");
}

#[test]
fn rejects_empty_files() {
    let id = "empty-files-set";
    let (_root, dir) = make_set_dir(id);
    let text = manifest_toml(id, "demo/model", "onnx", None, "files = []\n");
    assert_err_names_id(write_and_load(&dir, &text), id, "empty files array");
}

#[test]
fn rejects_uppercase_id() {
    let id = "Demo-Upper";
    let (_root, dir) = make_set_dir(id);
    let files = format!(
        "[[files]]\npath = \"model.safetensors\"\nsha256 = \"{}\"\nbytes = 4\n",
        dummy_digest()
    );
    let text = manifest_toml(id, "demo/model", "safetensors", None, &files);
    assert_err_names_id(write_and_load(&dir, &text), id, "uppercase id");
}

#[test]
fn rejects_empty_model() {
    let id = "empty-model-set";
    let (_root, dir) = make_set_dir(id);
    let files = format!(
        "[[files]]\npath = \"model.gguf\"\nsha256 = \"{}\"\nbytes = 4\n",
        dummy_digest()
    );
    let text = manifest_toml(id, "", "gguf", None, &files);
    assert_err_names_id(write_and_load(&dir, &text), id, "empty model");
}

#[test]
fn verify_detects_tamper() {
    let (_root, dir) = make_set_dir("tamper-check");
    let payload_path = dir.join("shard-01.safetensors");
    let original = b"synthetic-safetensors-payload-0123456789";
    fs::write(&payload_path, original).expect("write original payload");

    let (sha256, bytes) = WeightSet::digest_of(&payload_path).expect("digest_of");
    let files = format!(
        "[[files]]\npath = \"shard-01.safetensors\"\nsha256 = \"{sha256}\"\nbytes = {bytes}\n"
    );
    let text = manifest_toml("tamper-check", "demo/tamper", "safetensors", None, &files);
    let set = write_and_load(&dir, &text).expect("load clean set");
    assert!(set.verify().is_empty());

    // Stage 1: flip one byte (same length, different digest).
    let mut flipped = original.to_vec();
    flipped[0] ^= 0xff;
    fs::write(&payload_path, &flipped).expect("write tampered payload");
    assert_eq!(
        set.verify(),
        vec![Mismatch {
            path: "shard-01.safetensors".to_string(),
            problem: "digest".to_string(),
        }]
    );

    // Stage 2: truncate the file (size mismatch checked before digest).
    fs::write(&payload_path, &original[..5]).expect("truncate payload");
    assert_eq!(
        set.verify(),
        vec![Mismatch {
            path: "shard-01.safetensors".to_string(),
            problem: "size".to_string(),
        }]
    );

    // Stage 3: delete the file (missing).
    fs::remove_file(&payload_path).expect("remove payload");
    assert_eq!(
        set.verify(),
        vec![Mismatch {
            path: "shard-01.safetensors".to_string(),
            problem: "missing".to_string(),
        }]
    );
}
