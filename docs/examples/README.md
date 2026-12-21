# Examples

The recipes below include complete programs and round-trip assertions. Unless
stated otherwise, they use the default `std`, compression, and decompression
features. The documentation workflow compiles and runs their Rust code against
the current checkout.

| Task | Recipe | Features / extra dependency |
| --- | --- | --- |
| Compress and decompress bytes | [First round trip](../getting-started.md#compress-and-decompress) | Default |
| Reuse codec and destination memory | [Reuse the workspace](../getting-started.md#reuse-the-workspace-and-output) | Default |
| Pick a level and explicit parameters | [Choose a level first](../configuration.md#choose-a-level-first) | Default |
| Write into a caller-owned slice | [Output buffers](../memory.md#output-buffers) | Default |
| Decode untrusted input with limits | [Set limits for untrusted input](../decompression.md#set-limits-for-untrusted-input) | Default |
| Compress small records with a dictionary | [Prepared dictionaries](../dictionaries.md#prepared-dictionaries) | Default |
| Write a raw stream incrementally | [Stream through Write](../getting-started.md#stream-through-write) | Default |
| Drive a raw or framed encoder with tiny buffers | [Sans I/O compression](../sans-io-compression.md) | Default, plus `framed` for frames |
| Decode arriving chunks and resource events | [Sans I/O decompression](../sans-io-decompression.md) | Default, plus `framed` for frames |
| Read or write raw, parallel, and framed streams | [Read / Write I/O](../io.md) | Default, plus `framed` for frames |
| Use scoped CPU workers | [Compressing a slice](../parallel.md#compressing-a-slice) | Default |
| Reuse a Rayon thread pool | [Running tasks with Rayon](../parallel.md#running-tasks-with-rayon) | Default + `rayon` |
| Stream through parallel workers | [Reader and writer adapters](../parallel.md#reader-and-writer-adapters) | Default |
| Package compressed and stored resources | [One container, two resources](../frames.md#one-container-two-resources) | `framed` |
| Add resource names and write incrementally | [Write resources and metadata](../frames.md#write-resources-and-metadata) | `framed` |
| Read just the selected resource | [Indexed resource reads](../frames.md#indexed-resource-reads) | `framed` |

## Run from the repository

The runnable user recipes are complete programs embedded in the guides.
To compile and run all of them against this checkout:

```sh
python3 scripts/docs.py test-examples
```

The repository also provides a [profiling driver](../../examples/profile_compressor.rs):

```sh
git submodule update --init --recursive
cargo run --release --example profile_compressor -- testdata/alice29.txt
```

See [benchmarking](../benchmarking.md) for profiling options and the C comparison.

- For a parallel batch, run or drop all taken tasks before finalization.
- For a streaming adapter, keep workers running while the adapter blocks.
- For writers, explicitly finish each resource and the enclosing stream or
  container.

## Verify the documented recipes

```sh
python3 scripts/docs.py test-examples
```

This command creates a temporary Cargo consumer under `target/`. The consumer
depends on Rayon and on the local crate with `framed` enabled. The command then
runs each fenced Rust program from the recipe guides:

- getting started, configuration, buffers, and decompression
- streaming, parallel, and frames
- Sans I/O compression/decompression, the I/O guide, and dictionaries

The command does not exercise the codec with `--all-features`. That option would
also enable `no_std` and remove the std APIs that these recipes demonstrate.
