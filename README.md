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

## Build and checks

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --all -- --check
```

## Releases

The release artifact is `caiw-v<version>-x86_64-unknown-linux-musl` (plus `SHA256SUMS` added by promotion).

Settings stay in the server repository's `configs/ai.nix`; the matching deployer `nixai` (`corbet-nix/nixai`) deploys the published release and never compiles — that deployment is a later slice once a release is published.
