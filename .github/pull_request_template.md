## Summary

<!-- What does this change and why? Link the issue it addresses (Fixes #...). -->

## Byte identity

<!-- For changes to compression: confirm that the output still matches zstd 1.6.0,
     or explain why this path is outside the guarantee. Otherwise write "N/A". -->

## Performance

<!-- For performance-sensitive changes: give the command, corpus, machine, and
     before/after numbers for both speed and compressed size.
     Otherwise write "N/A". -->

## Checklist

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`
- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings`
- [ ] `cargo test --workspace --release --locked`
- [ ] `cargo test --workspace --all-features --release --locked`
- [ ] `cargo test --workspace --features framed --release --locked`
- [ ] Overflow-correction suite, if `compressor::core::window`, `cctx` or `match_state` changed
- [ ] Tests cover new and changed functions (`cargo llvm-cov`), and bug fixes include a regression test
- [ ] `fuzz/afl` checks, if fuzz targets or the public APIs they call changed
- [ ] `architecture/` specifications, diagrams and index updated
- [ ] `CHANGELOG.md` updated for user-visible changes
- [ ] No new `#[allow(..)]` and no edits to `zstd-ffi/vendor/`
