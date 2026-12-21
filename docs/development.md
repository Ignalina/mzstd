# Development and checks

Before you change the implementation, read the
[contributing guide](../CONTRIBUTING.md) and the
[architecture index](../architecture/README.md). The main crate has no dependency
on another Zstandard implementation. Only development, tests, and benchmarks use
the C reference.

## Set up

You need Rust **1.89+**, a C compiler for the reference oracle, and Git:

```sh
git clone --recurse-submodules https://github.com/M-Compressors/mzstd.git
cd mzstd
```

For an existing clone, run `git submodule update --init --recursive`.

## Format, lint, and test

Differential tests run in release mode because debug execution is too slow:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --all-targets --features framed --locked -- -D warnings
cargo test --workspace --release --locked
cargo test --workspace --all-features --release --locked
cargo test --workspace --features framed --release --locked
```

`--all-features` enables `no_std`, which removes std-only APIs. Thus the default and
framed std configurations need separate runs. CI also checks each codec separately,
the MSRV, bare-metal compilation, rustdoc, packaging, and index overflow correction.

## Fuzzing, memory, and proofs

AFL and libFuzzer are excluded packages with their own feature checks and
regression commands. Follow the [contributing guide](../CONTRIBUTING.md#fuzzing)
and [fuzzing specification](../architecture/fuzzing.md). Never commit generated
findings or corpus output directories. Minimize failures into regression inputs.

After you change SIMD or uninitialized-output paths, use `scripts/miri.sh` and the
documented AddressSanitizer commands. Inspect function coverage with
`cargo llvm-cov`, and keep the generated reports local. If you change verified
format primitives, regenerate the Charon/Aeneas output and rebuild the Lean proofs.
See [CI memory checks](../architecture/ci.md#memory-checks) and
[formal verification](../architecture/formal-verification.md).

## Documentation and benchmarks

Keep architecture specifications and Mermaid diagrams current. Add new
specifications to the index. Record user-visible changes in the changelog. The
website publishes all guide and architecture pages together. Validate the book and
its runnable recipes:

```sh
python3 -m unittest discover -s scripts -p test_docs.py
python3 scripts/docs.py test-examples
python3 scripts/docs.py build
```

To install the pinned tools and preview the site, see
[documentation website](website.md). The [benchmarking guide](benchmarking.md)
describes cold comparisons, profiling, raw measurements, and chart generation.
Performance changes need representative measurements of throughput and output
size. Record the command, machine, input, and before/after results.
