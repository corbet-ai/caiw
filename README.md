# caiw

<!-- ccid:security:begin (rendered by ccid render; do not edit by hand) -->
**Security and dependencies:** watched by Renovate (with OSV vulnerability alerts); an update is merged only when its tests pass. See the [security policy](SECURITY.md).
<!-- ccid:security:end -->

Weights: the letter `w` (Weights) of family `cai` in `corbet-ai`. Tools ask for a bucket (kind and tier), never a model; this repository declares model-weight sets (manifests with formats, digests and pointers to where the bytes live) so runtimes (`cair`) and the local hardware selector (`chws`, which keeps a common model store) can reference weights by digest instead of by loose path.

## Weights manifest

Each weight set is a directory containing `weights.toml` and its declared payload files. The directory name must equal `id`, and the caller passes the store root directory (`caiw` holds no store path and no weight bytes).

`weights.toml` fields:

| Field | Required | Notes |
|---|---|---|
| `id` | yes | Lowercase ASCII `[a-z0-9_-]+`; must equal the directory name |
| `model` | yes | Non-empty descriptive model token (never a local path or credential) |
| `vendor` | yes | Non-empty vendor name |
| `format` | yes | Closed enum: `gguf`, `safetensors`, `onnx`, `raw` |
| `license` | yes | Non-empty SPDX-style licence identifier |
| `private` | yes | Boolean (`true` = not for publication/redistribution) |
| `source` | yes | Non-empty origin name or `https://` URL (never a local path or credential) |
| `quant` | no | Optional quantisation label (defaults to `""`) |
| `[[files]]` | yes (≥1) | `{ path, sha256, bytes }` per relative payload file (64-char lowercase SHA-256 hex) |

Verification (`WeightSet::verify`) is offline and streams each payload file to check byte size and SHA-256 digest without loading weights into memory.

## Commands

The binary is `caiw`. The store root is always declared by the caller (`--store DIR`): the tool hard-codes no store path, host name or home directory, and it never downloads weights. Paths are echoed as given, never canonicalised or home-expanded.

| Command | Flags | What it does |
|---|---|---|
| `caiw list` | `--store DIR [--json]` | Inventories the immediate subdirectories of `DIR` holding a `weights.toml`. A set whose manifest does not parse is reported on stderr (`caiw: skip <id>: <error>`) and omitted. The `status` column is a stat-only check: `present` when every declared payload file exists, else `missing` (no hashing). Text table columns: `id model format quant files bytes status`; `--json` gives `{"store", "sets": [...]}` sorted by `id`. |
| `caiw check` | `--store DIR [--set ID] [--json]` | Verifies one set (or every set, sorted by id) with `WeightSet::verify`. One `MISMATCH <id> <path> <problem>` line per mismatch (problem ∈ `missing`/`size`/`digest`). An unknown `--set` id is an error. A set with a broken manifest cannot be verified: the check fails with exit `1`. `--json` gives `{"ok", "sets": [{"id", "mismatches": [{"path", "problem"}]}]}`, and without `--set` also `"broken": [{"id", "error"}]` when a manifest is broken. |
| `caiw info` | `--store DIR --set ID [--json]` | Prints one set's declared fields (`key = value` lines, per-file `file.path`/`file.sha256`/`file.bytes`, declared total). No hashing. |
| `caiw add` | `--store DIR --from DIR [--force]` | Registers an existing set directory: it must parse and its files must verify clean (otherwise refused, with the mismatch lines on stderr). The whole directory is copied to `<store>/<id>/` (plain recursive file copy). Refused if the destination exists, unless `--force` replaces only that destination. The store is created if missing. |

Exit codes: `0` success; `1` error (missing store, unknown set, refused add, and `check` meeting a broken manifest, also when another set has a mismatch); `2` wrong usage (bad or missing arguments; no subcommand prints help to stderr); `3` verification failed (`check` found a mismatch). Errors go to stderr as `caiw: <error>`.

## Build and checks

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --all -- --check
```

## Releases

The release artifact is `caiw-v<version>-x86_64-unknown-linux-musl` (plus `SHA256SUMS` added by promotion).

Settings stay in the server repository's `configs/ai.nix`; the matching deployer `nixai` (`corbet-nix/nixai`) deploys the published release and never compiles — that deployment is a later slice once a release is published.
