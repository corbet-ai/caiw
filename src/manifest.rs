// SPDX-License-Identifier: LGPL-3.0-only WITH LGPL-3.0-linking-exception
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Supported weight container formats.
pub const FORMATS: [&str; 4] = ["gguf", "safetensors", "onnx", "raw"];

const CHUNK_SIZE: usize = 64 * 1024;

/// A single payload file declared inside a weights manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileEntry {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
}

/// A declared model-weight set loaded from a `weights.toml` manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightSet {
    #[serde(skip)]
    pub dir: PathBuf,
    pub id: String,
    pub model: String,
    pub vendor: String,
    pub format: String,
    pub license: String,
    pub private: bool,
    pub source: String,
    #[serde(default)]
    pub quant: String,
    pub files: Vec<FileEntry>,
}

/// A verification mismatch found for a declared payload file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    pub path: String,
    pub problem: String,
}

impl WeightSet {
    /// Parse and strictly validate a `weights.toml` manifest for `dir`.
    pub fn parse(dir: &Path, text: &str) -> anyhow::Result<WeightSet> {
        let dir_label = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("<invalid>");
        let mut set: WeightSet = toml::from_str(text)
            .with_context(|| format!("parse weights manifest for set '{dir_label}'"))?;
        set.dir = dir.to_path_buf();
        set.validate(dir)?;
        Ok(set)
    }

    /// Read `<dir>/weights.toml` and parse it strictly.
    pub fn load(dir: &Path) -> anyhow::Result<WeightSet> {
        let manifest_path = dir.join("weights.toml");
        let text = fs::read_to_string(&manifest_path)
            .with_context(|| format!("read weights manifest {}", manifest_path.display()))?;
        Self::parse(dir, &text)
    }

    /// Verify every declared payload file on disk by streaming size and SHA-256.
    pub fn verify(&self) -> Vec<Mismatch> {
        let mut mismatches = Vec::new();
        for entry in &self.files {
            let file_path = self.dir.join(&entry.path);
            let Ok((digest, bytes)) = Self::digest_of(&file_path) else {
                mismatches.push(Mismatch {
                    path: entry.path.clone(),
                    problem: "missing".to_string(),
                });
                continue;
            };
            if bytes != entry.bytes {
                mismatches.push(Mismatch {
                    path: entry.path.clone(),
                    problem: "size".to_string(),
                });
            } else if digest != entry.sha256 {
                mismatches.push(Mismatch {
                    path: entry.path.clone(),
                    problem: "digest".to_string(),
                });
            }
        }
        mismatches
    }

    /// Compute `(lowercase_hex_sha256, byte_count)` for `path` by streaming.
    pub fn digest_of(path: &Path) -> anyhow::Result<(String, u64)> {
        let mut file =
            File::open(path).with_context(|| format!("open payload file {}", path.display()))?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; CHUNK_SIZE];
        let mut total_bytes: u64 = 0;
        loop {
            let n = file
                .read(&mut buf)
                .with_context(|| format!("read payload file {}", path.display()))?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            total_bytes = total_bytes
                .checked_add(n as u64)
                .context("payload byte count overflow")?;
        }
        let digest = hasher.finalize();
        Ok((encode_hex_lower(&digest), total_bytes))
    }

    /// Sum of declared payload sizes in bytes.
    pub fn total_bytes(&self) -> u64 {
        self.files
            .iter()
            .fold(0u64, |acc, entry| acc.saturating_add(entry.bytes))
    }

    fn validate(&self, dir: &Path) -> anyhow::Result<()> {
        if !is_valid_id(&self.id) {
            bail!(
                "weight set '{}': invalid field 'id' (must be non-empty lowercase ASCII [a-z0-9_-]+)",
                self.id
            );
        }

        let dir_name = dir.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
            anyhow::anyhow!(
                "weight set '{}': directory has no valid UTF-8 file name for 'id' check",
                self.id
            )
        })?;
        if self.id != dir_name {
            bail!(
                "weight set '{}': field 'id' ('{}') does not match directory name '{}'",
                self.id,
                self.id,
                dir_name
            );
        }

        validate_non_empty(&self.id, "model", &self.model)?;
        if self.model.starts_with('/') {
            bail!(
                "weight set '{}': field 'model' must not be a local absolute path",
                self.id
            );
        }
        validate_non_empty(&self.id, "vendor", &self.vendor)?;
        if !FORMATS.contains(&self.format.as_str()) {
            bail!(
                "weight set '{}': invalid field 'format' (expected one of {})",
                self.id,
                FORMATS.join(", ")
            );
        }
        validate_non_empty(&self.id, "license", &self.license)?;
        validate_non_empty(&self.id, "source", &self.source)?;
        if self.source.starts_with('/') {
            bail!(
                "weight set '{}': field 'source' must not be a local absolute path",
                self.id
            );
        }

        if self.files.is_empty() {
            bail!("weight set '{}': field 'files' must not be empty", self.id);
        }

        let mut seen = HashSet::with_capacity(self.files.len());
        for entry in &self.files {
            validate_entry_path(&self.id, &entry.path)?;
            if !seen.insert(entry.path.as_str()) {
                bail!("weight set '{}': duplicate entry in 'files.path'", self.id);
            }
            if !is_valid_sha256(&entry.sha256) {
                bail!(
                    "weight set '{}': invalid field 'files.sha256' (expected 64 lowercase hex characters)",
                    self.id
                );
            }
        }

        Ok(())
    }
}

fn validate_non_empty(id: &str, field: &str, value: &str) -> anyhow::Result<()> {
    if value.trim().is_empty() {
        bail!("weight set '{id}': field '{field}' must not be empty");
    }
    Ok(())
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn validate_entry_path(id: &str, path: &str) -> anyhow::Result<()> {
    if path.is_empty() {
        bail!("weight set '{id}': field 'files.path' must not be empty");
    }
    if path.contains('\\') {
        bail!("weight set '{id}': field 'files.path' must not contain backslashes");
    }
    if path.contains("//") {
        bail!("weight set '{id}': field 'files.path' must not contain '//'");
    }
    if path.starts_with('/') || path.ends_with('/') || Path::new(path).is_absolute() {
        bail!("weight set '{id}': field 'files.path' must be a relative file path");
    }
    for component in Path::new(path).components() {
        match component {
            Component::Normal(_) => {}
            Component::ParentDir => {
                bail!("weight set '{id}': field 'files.path' must not contain '..'");
            }
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {
                bail!("weight set '{id}': field 'files.path' must be a normalized relative path");
            }
        }
    }
    if path == "weights.toml" {
        bail!("weight set '{id}': field 'files.path' must not reference weights.toml");
    }
    Ok(())
}

fn is_valid_sha256(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}
