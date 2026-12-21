# Contributing to mzstd

Thank you for your help. Bug reports, differential test cases, fuzz findings,
documentation fixes, and code are all welcome. When you participate, you agree to
follow the [Code of Conduct](CODE_OF_CONDUCT.md).

Report security issues privately. See [SECURITY.md](SECURITY.md).

## Before you start

- For anything larger than a small fix, open an issue first. Then we can agree on
  the approach before you spend time on it.
- Read [`architecture/README.md`](architecture/README.md). It describes how the
  code is organized, and every change keeps it current.
- The encoder's contract is **byte identity with zstd 1.6.0**. One-shot calls
  must match `ZSTD_compress2`. Sessions must match `ZSTD_compressStream2`
  driven with the same chunks, output capacities, and flushes.
- Changes to `compressor::core` port the reference's control flow. We will not
  merge a heuristic that compresses better but writes different bytes.
- Do not add a dependency on an existing zstd implementation.
- Do not edit `zstd-ffi/vendor/` unless the change is an upstream vendor update.

## Setting up

```sh
git clone --recurse-submodules https://github.com/M-Compressors/mzstd.git
cd mzstd
```

If you cloned the repository without submodules, run
`git submodule update --init --recursive`. The `zstd-ffi` crate builds zstd
1.6.0 from the vendored submodule as the test and benchmark oracle, so a C
compiler is required. The minimum supported Rust version is 1.89.

## Code guidelines

[`CLAUDE.md`](CLAUDE.md) contains the full rules. These are the most important ones:

- **Module shape.** A public module owns the ergonomic API. Its private
  `core` submodule owns the implementation. Never expose `core` types, SIMD
  types, FFI details, or low-level errors.
- **Small public APIs.** Prefer borrowed inputs and standard traits (`From`,
  `TryFrom`, `Default`, `Display`, `FromStr`, ...) over inherent constructors.
  Document every public item, with `# Examples`, `# Errors`, `# Panics`, and
  `# Safety` sections where they apply.
- **Errors.** Use `thiserror`. Library code returns `Result`. Do not use `unwrap`,
  `expect`, or panics for recoverable failures. Public errors keep the source
  chain and are `#[non_exhaustive]`.
- **No `unsafe`** in the `mzstd` crate.
- **Performance.** Measure before you optimize (the `hotpath` features). SIMD
  code uses `fearless_simd`, keeps a baseline implementation, and selects the
  level outside inner loops. Every SIMD level must produce the same output as the
  baseline.
- **Lints.** Fix warnings. Do not suppress them, and do not add `#[allow(..)]`.
  For a demonstrated false positive, use the narrowest
  `#[expect(clippy::lint)]` with a comment that explains why.

## Tests

- Every new or changed function needs tests. The project keeps **100% function
  coverage** of its own Rust code.
- Put unit tests beside private `core` logic. Put tests of public API and
  cross-module behavior in `tests/`. Write public examples as doc tests.
- Before you fix a bug, write a regression test that fails without the fix.
- Encoder changes need differential tests against the C implementation
  (`zstd_ffi::oracle`). Optimized paths need differential tests against the
  baseline.

## Checks to run before opening a pull request

The differential suites take over an hour without optimizations, so tests run
in release mode.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --release --locked
cargo test --workspace --all-features --release --locked
cargo test --workspace --features framed --release --locked
```

All three test runs are necessary, because `--all-features` enables `no_std`.
That feature removes `io`, `parallel`, and the framed `std` adapters.

After you change `compressor::core::window`, `cctx`, or `match_state`, also run:

```sh
MZSTD_OVERFLOW_CORRECT_FREQUENTLY=1 CARGO_TARGET_DIR=target-ocf \
  cargo test --release --lib compressor::core
```

Check the function coverage of the code that you changed:

```sh
CARGO_INCREMENTAL=1 cargo llvm-cov --workspace --release --summary-only \
  --ignore-filename-regex '/zstd-ffi/|/vendor/'
```

### Fuzzing

The AFL++ targets live in [`fuzz/afl/`](fuzz/afl/README.md), outside the
workspace. After you change anything there, or a public API that a fuzz target
calls, run these commands from `fuzz/afl/`:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --no-default-features -- -D warnings
cargo clippy --all-targets --no-default-features --features framed -- -D warnings
cargo afl test --release --no-default-features
cargo afl test --release --no-default-features --features framed
```

Before you fix a crash, minimize it and commit it as a regression input under
`fuzz/afl/regressions/`. Never commit AFL findings or output directories.

[`fuzz/libfuzzer/`](fuzz/libfuzzer/README.md) wraps the same target bodies for
ClusterFuzzLite. It is also outside the workspace. After you change it, or a
target body that it wraps, run these commands from `fuzz/libfuzzer/`:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo clippy --all-targets --locked --features framed -- -D warnings
```

A new AFL target needs a matching adapter in `fuzz/libfuzzer/fuzz_targets/`
and its `[[bin]]` entry. If the target reads a generated corpus, it also needs a
case in `.clusterfuzzlite/build.sh`'s `seeds_for`. ClusterFuzzLite attaches its
findings to the failed workflow run. Commit them as regressions, as you do for
AFL findings.

### Memory checks

Release tags run Miri and AddressSanitizer. See
[CI](architecture/ci.md#memory-checks). Both need a nightly toolchain. Miri also
needs its component (`rustup +nightly component add miri`). After you change a
SIMD kernel or uninitialized-output code, run both locally:

```sh
scripts/miri.sh
ASAN_OPTIONS=detect_leaks=1 RUSTFLAGS=-Zsanitizer=address RUSTDOCFLAGS=-Zsanitizer=address \
  cargo +nightly test --release --locked --target "$(rustc -vV | sed -n 's/host: //p')" \
  --features framed --test '*' -- \
  --skip forgotten_readers_keep_the_owner_protected_until_recovery \
  --skip batches_with_leaked_tasks_report_invalid_state
```

LeakSanitizer is on by default on Linux but not on macOS, so the command sets
`detect_leaks=1`. Tests must not leak. Keep a `&'static` value in a
`static OnceLock` instead of `Box::leak`. The two skipped tests forget an
owning guard on purpose. CI runs them without leak detection.

`scripts/miri.sh` contains the exact names of its tests. When you add a kernel or
a `BorrowedBuf` user, add its tests to the script. These tests must not use the C
reference, because Miri cannot call it.

### Formal verification

`verification/lean/` contains Lean 4 proofs that a few Rust items implement RFC
8878. `START` in `scripts/extract_lean.py` lists these items. The proofs compare
the code with a transcription of the RFC, never with the C library. If you change
one of these items, or code that they call, regenerate the translation and
rebuild the proofs:

```sh
python3 scripts/extract_lean.py
cd verification/lean && lake exe cache get && lake build
```

Never edit the generated `verification/lean/Mzstd/Code/Types.lean` and
`Code/Funs.lean` by hand. If the script reports a new unmodelled
standard-library item, model it in `Code/FunsExternal.lean` and add it to
`EXTERNALS`.

If a proof fails after your change, there are two possible causes. Either the
change broke the behaviour that the RFC prescribes, or the proof needs an update.
State the cause in the pull request. Change `Mzstd/Rfc.lean` only to correct a
transcription error, and quote the RFC section.

### Benchmarks

Performance claims need evidence. Criterion benchmarks compare mzstd with the
C implementation on identical inputs and parameters. See
[`docs/benchmarking.md`](docs/benchmarking.md). Report the command, corpus,
machine, and before/after numbers for both speed and compressed size.

## Documentation and changelog

The [documentation website guide](docs/website.md) describes local mdBook
builds, recipe checks, and GitHub Pages publishing.

- Some changes add, remove, or reshape a module, public API, state machine, data
  flow, or dispatch boundary. With each such change, update the specifications
  and Mermaid diagrams in `architecture/`, and its `README.md` index. A change
  that leaves the documentation out of date is incomplete.
- Add an entry to [`CHANGELOG.md`](CHANGELOG.md) for user-visible changes.

## Pull requests

- Keep each pull request focused on one change.
- Fill in the pull request template, including which checks you ran.
- CI must pass before merging. It runs:
  - formatting, Clippy, docs, and `no_std` checks
  - tests on Linux (x86-64 and Arm) and macOS
  - the overflow-correction suite
  - the fuzz regression corpus and the libFuzzer adapter lint
- For pull requests that touch code, ClusterFuzzLite also fuzzes the changed code
  for ten minutes.

## License

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in this work by you, as defined in the Apache-2.0
license, shall be dual licensed under the MIT and Apache-2.0 licenses, without
any additional terms or conditions.
