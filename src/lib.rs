//! caiw: weights — declared model-weight sets, their formats, digests and pointers.
//!
//! [`manifest`] defines the `weights.toml` schema, strict parser and streaming SHA-256 verifier.
//! [`cli`] implements the `list`, `check`, `add` and `info` commands over a declared store root.

pub mod cli;
pub mod manifest;

pub const CRATE_NAME: &str = "caiw";
