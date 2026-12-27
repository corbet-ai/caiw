// SPDX-License-Identifier: LGPL-3.0-only WITH LGPL-3.0-linking-exception
//! Command implementations behind the `caiw` binary: `list`, `check`, `add`, `info`.
//!
//! Every command receives the store root from its caller: this module never
//! hard-codes a store path, a host name or a home directory, and it never
//! downloads weights.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, bail};
use serde_json::{Value, json};

use crate::manifest::WeightSet;

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Exit code returned when verification finds at least one mismatch.
pub const EXIT_VERIFY_FAILED: i32 = 3;

/// `caiw list --store DIR [--json]`: inventory the declared sets in a store.
pub fn list(store: &Path, json_output: bool) -> anyhow::Result<i32> {
    let sets = store_sets(store)?;
    if json_output {
        let entries: Vec<Value> = sets.iter().map(set_summary_json).collect();
        let doc = json!({
            "store": store.display().to_string(),
            "sets": entries,
        });
        println!("{}", serde_json::to_string_pretty(&doc)?);
    } else {
        let rows: Vec<Vec<String>> = sets
            .iter()
            .map(|set| {
                vec![
                    set.id.clone(),
                    set.model.clone(),
                    set.format.clone(),
                    set.quant.clone(),
                    set.files.len().to_string(),
                    set.total_bytes().to_string(),
                    presence(set).to_string(),
                ]
            })
            .collect();
        print!(
            "{}",
            render(
                &["id", "model", "format", "quant", "files", "bytes", "status"],
                &rows
            )
        );
    }
    Ok(0)
}

/// `caiw check --store DIR [--set ID] [--json]`: verify payloads. Exit 1 when a
/// manifest is broken (that set was not verified), else 3 on a mismatch.
pub fn check(store: &Path, set_id: Option<&str>, json_output: bool) -> anyhow::Result<i32> {
    let (sets, broken) = match set_id {
        Some(id) => (vec![find_set(store, id)?], Vec::new()),
        None => scan_store(store)?,
    };

    let mut results: Vec<(&WeightSet, Vec<crate::manifest::Mismatch>)> = Vec::new();
    let mut mismatched_sets = 0usize;
    let mut total_mismatches = 0usize;
    for set in &sets {
        let mismatches = set.verify();
        if !mismatches.is_empty() {
            mismatched_sets += 1;
            total_mismatches += mismatches.len();
        }
        results.push((set, mismatches));
    }
    let ok = total_mismatches == 0 && broken.is_empty();

    if json_output {
        let entries: Vec<Value> = results
            .iter()
            .map(|(set, mismatches)| {
                let mismatches: Vec<Value> = mismatches
                    .iter()
                    .map(|m| json!({"path": &m.path, "problem": &m.problem}))
                    .collect();
                json!({"id": &set.id, "mismatches": mismatches})
            })
            .collect();
        let mut doc = json!({"ok": ok, "sets": entries});
        if !broken.is_empty() {
            doc["broken"] = broken
                .iter()
                .map(|(id, error)| json!({"id": id, "error": error}))
                .collect();
        }
        println!("{}", serde_json::to_string_pretty(&doc)?);
    } else {
        for (set, mismatches) in &results {
            for m in mismatches {
                println!("MISMATCH {} {} {}", set.id, m.path, m.problem);
            }
        }
        if ok {
            println!("ok: {} set(s) verified", sets.len());
        } else {
            if total_mismatches > 0 {
                println!("failed: {total_mismatches} mismatch(es) across {mismatched_sets} set(s)");
            }
            if !broken.is_empty() {
                println!("failed: {} broken manifest(s)", broken.len());
            }
        }
    }

    Ok(if !broken.is_empty() {
        1
    } else if ok {
        0
    } else {
        EXIT_VERIFY_FAILED
    })
}

/// `caiw info --store DIR --set ID [--json]`: print one set's declared fields.
pub fn info(store: &Path, set_id: &str, json_output: bool) -> anyhow::Result<i32> {
    let set = find_set(store, set_id)?;
    if json_output {
        let files: Vec<Value> = set
            .files
            .iter()
            .map(|f| json!({"path": &f.path, "sha256": &f.sha256, "bytes": f.bytes}))
            .collect();
        let doc = json!({
            "id": &set.id,
            "model": &set.model,
            "vendor": &set.vendor,
            "format": &set.format,
            "quant": &set.quant,
            "license": &set.license,
            "private": set.private,
            "source": &set.source,
            "files": files,
            "bytes": set.total_bytes(),
        });
        println!("{}", serde_json::to_string_pretty(&doc)?);
    } else {
        println!("id = {}", set.id);
        println!("model = {}", set.model);
        println!("vendor = {}", set.vendor);
        println!("format = {}", set.format);
        println!("quant = {}", set.quant);
        println!("license = {}", set.license);
        println!("private = {}", set.private);
        println!("source = {}", set.source);
        println!("files = {}", set.files.len());
        println!("bytes = {}", set.total_bytes());
        for f in &set.files {
            println!("file.path = {}", f.path);
            println!("file.sha256 = {}", f.sha256);
            println!("file.bytes = {}", f.bytes);
        }
    }
    Ok(0)
}

/// `caiw add --store DIR --from DIR [--force]`: verify then copy a set into a store.
pub fn add(store: &Path, from: &Path, force: bool) -> anyhow::Result<i32> {
    let set =
        WeightSet::load(from).with_context(|| format!("load source set {}", from.display()))?;

    let mismatches = set.verify();
    if !mismatches.is_empty() {
        for m in &mismatches {
            eprintln!("MISMATCH {} {} {}", set.id, m.path, m.problem);
        }
        bail!(
            "set '{}' does not verify ({} mismatch(es)); not added",
            set.id,
            mismatches.len()
        );
    }

    // The manifest guarantees `id` is a plain `[a-z0-9_-]+` name, so the
    // destination is exactly one directory below the store root.
    let dest = store.join(&set.id);
    let canon_from = resolve_for_compare(from);
    let canon_dest = resolve_for_compare(&dest);
    if canon_dest == canon_from {
        bail!(
            "refusing to add set '{}': source and destination resolve to the same directory {}",
            set.id,
            from.display()
        );
    }
    if canon_dest.starts_with(&canon_from) {
        bail!(
            "refusing to add set '{}': destination {} is inside source {}",
            set.id,
            dest.display(),
            from.display()
        );
    }
    if canon_from.starts_with(&canon_dest) {
        bail!(
            "refusing to add set '{}': source {} is inside destination {}",
            set.id,
            from.display(),
            dest.display()
        );
    }

    fs::create_dir_all(store)
        .with_context(|| format!("create store directory {}", store.display()))?;
    let staging_root = store.join(".caiw-staging");
    fs::create_dir_all(&staging_root)
        .with_context(|| format!("create staging directory {}", staging_root.display()))?;

    let lock_path = staging_root.join(format!("{}.lock", set.id));
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .with_context(|| format!("open lock file {}", lock_path.display()))?;
    lock_file
        .lock()
        .with_context(|| format!("lock set '{}'", set.id))?;

    if dest.symlink_metadata().is_ok() && !force {
        bail!(
            "destination already exists: {} (use --force to replace)",
            dest.display()
        );
    }

    let staging = create_unique_dir(&staging_root, &format!("{}.new", set.id))?;
    if let Err(err) = copy_tree(from, &staging)
        .with_context(|| format!("copy {} to {}", from.display(), dest.display()))
    {
        let _ = fs::remove_dir_all(&staging);
        return Err(err);
    }

    if dest.symlink_metadata().is_ok() {
        let backup = unique_path(&staging_root, &format!("{}.old", set.id));
        if let Err(err) = fs::rename(&dest, &backup) {
            let _ = fs::remove_dir_all(&staging);
            return Err(err)
                .with_context(|| format!("move existing destination {} aside", dest.display()));
        }
        if let Err(err) = fs::rename(&staging, &dest) {
            let _ = fs::rename(&backup, &dest);
            let _ = fs::remove_dir_all(&staging);
            return Err(err)
                .with_context(|| format!("install staged set '{}' at {}", set.id, dest.display()));
        }
        remove_path(&backup)
            .with_context(|| format!("remove replaced destination {}", backup.display()))?;
    } else if let Err(err) = fs::rename(&staging, &dest) {
        let _ = fs::remove_dir_all(&staging);
        return Err(err)
            .with_context(|| format!("install staged set '{}' at {}", set.id, dest.display()));
    }

    println!(
        "added {} ({} bytes, {} files)",
        set.id,
        set.total_bytes(),
        set.files.len()
    );
    Ok(0)
}

/// Load every immediate subdirectory of `store` that holds a `weights.toml`,
/// sorted by id. A set whose manifest fails to parse is reported and skipped.
pub fn store_sets(store: &Path) -> anyhow::Result<Vec<WeightSet>> {
    Ok(scan_store(store)?.0)
}

/// Id and error of each set whose manifest does not load.
type Broken = Vec<(String, String)>;

/// Inspect `<dir>/weights.toml`. Returns `Ok(false)` only when the manifest
/// entry is absent (`NotFound`); returns `Ok(true)` when it resolves to a
/// regular file; returns `Err` for any other error (such as `EACCES`, dangling
/// or looping symlinks) or a non-regular file (such as a directory).
fn has_manifest(dir: &Path) -> anyhow::Result<bool> {
    let manifest = dir.join("weights.toml");
    match fs::symlink_metadata(&manifest) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => {
            return Err(err)
                .with_context(|| format!("inspect weights manifest {}", manifest.display()));
        }
    }
    let meta = fs::metadata(&manifest)
        .with_context(|| format!("inspect weights manifest {}", manifest.display()))?;
    if !meta.is_file() {
        bail!(
            "weights manifest {} is not a regular file",
            manifest.display()
        );
    }
    Ok(true)
}

fn scan_store(store: &Path) -> anyhow::Result<(Vec<WeightSet>, Broken)> {
    let entries =
        fs::read_dir(store).with_context(|| format!("read store directory {}", store.display()))?;
    let mut sets = Vec::new();
    let mut broken = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("read entry in {}", store.display()))?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let loaded = match has_manifest(&path) {
            Ok(false) => continue,
            Ok(true) => WeightSet::load(&path),
            Err(err) => Err(err),
        };
        match loaded {
            Ok(set) => sets.push(set),
            Err(err) => {
                let id = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("<invalid>");
                eprintln!("caiw: skip {id}: {err:#}");
                broken.push((id.to_string(), format!("{err:#}")));
            }
        }
    }
    sets.sort_by(|a, b| a.id.cmp(&b.id));
    broken.sort();
    Ok((sets, broken))
}

/// Load one set by id from the store; an unknown id is a plain error (exit 1).
pub fn find_set(store: &Path, id: &str) -> anyhow::Result<WeightSet> {
    if !is_plain_id(id) {
        bail!("unknown set {id}");
    }
    let dir = store.join(id);
    if dir.is_dir() && has_manifest(&dir)? {
        return WeightSet::load(&dir);
    }
    if !store.is_dir() {
        bail!("store directory {} does not exist", store.display());
    }
    bail!("unknown set {id}")
}

fn is_plain_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Stat-only presence: every declared payload file exists (no hashing).
fn presence(set: &WeightSet) -> &'static str {
    if set
        .files
        .iter()
        .all(|entry| set.dir.join(&entry.path).is_file())
    {
        "present"
    } else {
        "missing"
    }
}

fn set_summary_json(set: &WeightSet) -> Value {
    json!({
        "id": &set.id,
        "model": &set.model,
        "vendor": &set.vendor,
        "format": &set.format,
        "quant": &set.quant,
        "license": &set.license,
        "private": set.private,
        "source": &set.source,
        "files": set.files.len(),
        "bytes": set.total_bytes(),
        "status": presence(set),
    })
}

fn unique_path(root: &Path, prefix: &str) -> PathBuf {
    let pid = std::process::id();
    loop {
        let seq = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = root.join(format!("{prefix}.{pid}.{seq}"));
        if candidate.symlink_metadata().is_err() {
            return candidate;
        }
    }
}

fn create_unique_dir(root: &Path, prefix: &str) -> anyhow::Result<PathBuf> {
    let pid = std::process::id();
    loop {
        let seq = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = root.join(format!("{prefix}.{pid}.{seq}"));
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("create staging directory {}", candidate.display()));
            }
        }
    }
}

/// Remove a backup directory or file created under the staging area.
fn remove_path(path: &Path) -> anyhow::Result<()> {
    let meta =
        fs::symlink_metadata(path).with_context(|| format!("inspect path {}", path.display()))?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        fs::remove_dir_all(path).with_context(|| format!("remove directory {}", path.display()))?;
    } else {
        fs::remove_file(path).with_context(|| format!("remove file {}", path.display()))?;
    }
    Ok(())
}

/// Resolve `path` for overlap comparison. Existing components are canonicalized
/// to collapse symlinks and `.`/`..`; any missing tail is appended normalized so a
/// not-yet-created destination still compares by path.
fn resolve_for_compare(path: &Path) -> std::path::PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| std::path::PathBuf::from("."))
            .join(path)
    };
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut probe = abs.clone();
    loop {
        if let Ok(canon) = probe.canonicalize() {
            let mut out = canon;
            for comp in tail.iter().rev() {
                canon_push_normalized(&mut out, comp.as_os_str());
            }
            return out;
        }
        let Some(name) = probe.file_name() else {
            return normalize_lexically(&abs);
        };
        tail.push(name.to_os_string());
        if !probe.pop() {
            return normalize_lexically(&abs);
        }
    }
}

fn normalize_lexically(path: &Path) -> std::path::PathBuf {
    let mut out = std::path::PathBuf::new();
    for comp in path.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                let _ = out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn canon_push_normalized(base: &mut std::path::PathBuf, comp: &std::ffi::OsStr) {
    use std::ffi::OsStr;
    if comp == OsStr::new(".") {
        return;
    }
    if comp == OsStr::new("..") {
        let _ = base.pop();
        return;
    }
    base.push(comp);
}

/// Plain recursive copy: create directories, `fs::copy` each file.
fn copy_tree(from: &Path, to: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(to).with_context(|| format!("create directory {}", to.display()))?;
    for entry in fs::read_dir(from).with_context(|| format!("read directory {}", from.display()))? {
        let entry = entry.with_context(|| format!("read entry in {}", from.display()))?;
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy_tree(&path, &target)?;
        } else {
            fs::copy(&path, &target)
                .with_context(|| format!("copy {} to {}", path.display(), target.display()))?;
        }
    }
    Ok(())
}

/// A plain text table: left aligned columns separated by two spaces.
///
/// Copied from `cai`'s `src/table.rs` (corbet-ai/cai) to keep the house text
/// layout without adding a table crate.
pub fn render(header: &[&str], rows: &[Vec<String>]) -> String {
    let cols = header.len();
    let mut width: Vec<usize> = header.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate().take(cols) {
            width[i] = width[i].max(cell.chars().count());
        }
    }
    let mut out = String::new();
    let mut line = |cells: Vec<&str>| {
        let mut s = String::new();
        for (i, cell) in cells.iter().enumerate() {
            if i > 0 {
                s.push_str("  ");
            }
            s.push_str(cell);
            if i + 1 < cols {
                for _ in cell.chars().count()..width[i] {
                    s.push(' ');
                }
            }
        }
        out.push_str(s.trim_end());
        out.push('\n');
    };
    line(header.to_vec());
    for row in rows {
        line(row.iter().map(String::as_str).collect());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_aligns_columns_and_trims_the_end() {
        let t = render(
            &["a", "bb"],
            &[vec!["xxx".into(), "1".into()], vec!["y".into(), "".into()]],
        );
        assert_eq!(t, "a    bb\nxxx  1\ny\n");
    }
}
