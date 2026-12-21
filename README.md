# caiw

<!-- ccid:security:begin (rendered by ccid render; do not edit by hand) -->
**Security and dependencies:** watched by Renovate (with OSV vulnerability alerts); an update is merged only when its tests pass. See the [security policy](SECURITY.md).
<!-- ccid:security:end -->

Weights: the letter `w` (Weights) of family `cai` in `corbet-ai`. Tools ask for a bucket (kind and tier), never a model; this repository declares model-weight sets (manifests with formats, digests and pointers to where the bytes live) so runtimes (`cair`) and the local hardware selector (`chws`, which keeps a common model store) can reference weights by digest instead of by loose path. No weights capability exists yet: this is the crate scaffold with CI and release declarations.

## Build and checks

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --all -- --check
```

## Releases

The release artifact is `caiw-v<version>-x86_64-unknown-linux-musl` (plus `SHA256SUMS` added by promotion).

Settings stay in the server repository's `configs/ai.nix`; the matching deployer `nixai` (`corbet-nix/nixai`) deploys the published release and never compiles — that deployment is a later slice once a release is published.
