// SPDX-License-Identifier: LGPL-3.0-only WITH LGPL-3.0-linking-exception
use std::process::Command;

#[test]
fn version_output() {
    let out = Command::new(env!("CARGO_BIN_EXE_caiw"))
        .arg("--version")
        .output()
        .expect("run caiw --version");
    assert!(out.status.success(), "status: {}", out.status);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.starts_with("caiw "),
        "--version stdout was: {stdout:?}"
    );
}

#[test]
fn help_mentions_weights() {
    let out = Command::new(env!("CARGO_BIN_EXE_caiw"))
        .arg("--help")
        .output()
        .expect("run caiw --help");
    assert!(out.status.success(), "status: {}", out.status);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Weights"), "--help stdout was: {stdout:?}");
}
