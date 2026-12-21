# Fuzzing

AFL++ targets live in `fuzz/afl`, a package excluded from the workspace
because its binaries link AFL's runtime. Target bodies are plain functions
in `src/targets.rs`. Each binary in `src/bin/` is a three-line `afl::fuzz!`
adapter. Thus committed inputs replay through the same bodies under
`cargo afl test` without instrumentation. A second excluded package,
`fuzz/libfuzzer`, runs the same bodies under libFuzzer for ClusterFuzzLite. See
[libFuzzer adapters and ClusterFuzzLite](#libfuzzer-adapters-and-clusterfuzzlite).

```mermaid
graph TD
    Seeds["prepare-seeds.sh: vendored golden-compression files and zstd.h behind parameter headers, benchmark text at one level per strategy"] --> AFL[cargo afl fuzz]
    AFL --> Bin["src/bin/<target>.rs: afl::fuzz!"]
    Bin --> Body["src/targets.rs: target body"]
    Body --> Decode["src/lib.rs: decode_config"]
    Body --> Mzstd[mzstd]
    Body --> Ref["zstd-ffi oracle"]
    Findings[findings/: crashes] -->|cargo afl tmin| Reg["regressions/<target>/*.bin"]
    Reg --> Replay["tests/regressions.rs (cargo afl test)"]
    Replay --> Body
    Bench["tests/benchmark_corpora.rs: the comparison benchmark's 8 inputs x 24 levels"] --> Body
    Framed["framed feature: src/framed_targets.rs, bins framed_*"] --> Mzstd
    Framed --> Ref
```

## Input layout

`decode_config` turns the first bytes into an `EncoderConfig` and the
equivalent reference `Params`, so every target compares like with like.

```mermaid
flowchart LR
    B0["byte 0: level (value % 40), target compressed block size (value / 40)"] --> B1["byte 1: flags"]
    B1 -->|0x10| W[window log byte]
    B1 -->|0x20| S[strategy + min match byte]
    B1 -->|0x40| H[search / hash / chain byte]
    B1 -->|"0x04/0x08"| L[LDM disable / enable + min match byte]
    B1 -->|0x80| Z[two size-hint bytes]
    Z --> P["payload, capped at 256 KiB"]
```

Flags `1` and `2` set the checksum and clear the content size. Targets that
need more bytes (capacity, schedule, task count) take them from the start of
the payload, so every target shares one seed corpus.

## Targets

| Target | Oracle |
| --- | --- |
| `differential_c` | `Compressor::compress` equals `ZSTD_compress2` with the same parameters, and the frame decodes. |
| `output_capacity` | `compress_to_slice` into an arbitrary capacity returns the reference's frame, or `OutputTooSmall` exactly when `ZSTD_compress2` fails. A reference write past the capacity counts as a failure (see [encoder verification](encoder-verification.md#destinations-the-reference-overruns)). `compress_to_uninit` into the same capacity returns the same result and frame. |
| `encoder_session` | Random chunks, flushes and output capacity drive a session, with calls alternating `process` and `process_uninit`. The session equals `ZSTD_compressStream2` driven the same way (`compress_stream_with_output`). |
| `compressor_lifecycle` | Reuse, `reconfigure` and `trim(ReleaseAll)` never change a frame. |
| `parallel` | Parallel frames decode with the reference and are identical for 1–8 tasks run in reverse order. This is true when the batch borrows the input. It is also true when the batch reads the input from a `SeekSource` through `prepare_source` with each task on a detached thread. A session has windows 1–4, an optional flush, and calls that alternate `process` and `process_uninit`. These calls must leave every byte past `produced` untouched. The `ParallelEncoderWriter`/`ParallelEncoderReader` adapters have one executor thread each. The frames from the session and from the adapters decode. These frames equal the batch frame when there is no flush and either the size is declared or the input is within one segment. The writer always equals the session driven with the same writes and flush. |
| `parameter_parsing` | Header decoding never panics. Window logs are accepted exactly in `10..=31`, and `0` restores the default. `CParameter::try_from((id, value))` agrees with `ZSTD_CCtx_setParameter` on acceptance. Accepted lists compress to the reference's bytes, except lists whose tables would dwarf the input: an explicit hash, chain or LDM hash log above 20. |
| `decompress` | The input is raw bytes. There is no panic. Anything mzstd accepts, `ZSTD_decompressStream` accepts with the same output. `decompress_to_slice` agrees with `decompress`. `decompress_to_uninit` returns the same result and bytes as `decompress_to_slice` and leaves every byte past the result untouched. |
| `decode_streaming` | The input is two piece sizes, then a frame. A session has calls that alternate `process` and `process_uninit`, which must leave every byte past `produced` untouched. The session agrees with one-shot decoding and never over-reports progress. `decode_roundtrip` and `decode_dictionary` drive their sessions the same way. |
| `decode_roundtrip` | The input starts with a parameter header. Frames that the reference writes with that configuration decode to the payload, one-shot and in pieces. |
| `decode_dictionary` | The input is a two-byte dictionary length, a content-type byte (`% 3`: auto, raw, Zstandard), the dictionary, then frames. mzstd accepts the dictionary exactly when `ZSTD_DCtx_loadDictionary_advanced` does. Whatever frames mzstd then decodes, `ZSTD_decompressDCtx` with that dictionary decodes to the same output. `decompress_with_dictionary_to_slice` and a session fed pieces agree with one-shot decoding. |
| `compress_dictionary` | The input is a parameter header, a two-byte dictionary length, one more byte, the dictionary and the payload. The one byte gives the content type (`% 3`) and the session's chunk size (`/ 3`). The dictionary is accepted exactly when the reference accepts it after `ZSTD_CCtx_loadDictionary_advanced`. `compress_with_dictionary` equals `ZSTD_compress2`, and a session fed chunks equals `ZSTD_compressStream2`. Frames decode with both decoders. |

Decoder targets cap output at 16 MiB, so a few run-length blocks cannot
exhaust memory. The decoder rejects some inputs that the reference accepts (see
[decompressor](decompressor.md#compatibility-with-the-reference-decoder)).
Thus a rejection by mzstd is not compared with the reference.

## Framed targets

The opt-in `framed` feature (`framed = ["mzstd/framed"]`) builds three more
targets from `src/framed_targets.rs`. Their binaries require the feature. The
feature also gates their module and their entries in `tests/regressions.rs`
together. In both configurations, `framed_targets_follow_feature_selection`
checks that each binary requires `framed` and has committed regressions. The
fuzz package's dependencies never enable the feature, so the stable
configuration builds and replays without these targets.

```mermaid
flowchart LR
    E["framed_encode: selector byte + payload (≤ 1 KiB)"] --> S1["native session schedule, chunk size 1-31, output width 1/2/7/31"]
    S1 --> Eq["= FramedWriter = compress = framed_reader"]
    Eq --> D1["FramedDecompressor, ZSTD_decompress (with the raw prefix for shared resources), contrib seekable reader"]
    R["framed_roundtrip: two settings bytes + payload (≤ 4 KiB)"] --> W[FramedWriter, repeated metadata, chunk size 1-63, five levels]
    W --> D2["decode, seek read, ZSTD_decompress, contrib seekable range"]
    D2 --> Dec
    Dec["framed_decode: arbitrary bytes (≤ 64 KiB)"] --> O["Auto mode one-shot, FramedOnly, Vec rollback"]
    Dec --> St["streaming on every backend: split input, outputs 0-32 bytes"]
    Dec --> Sk["seek reader over a Cursor"]
```

| Target | Oracle |
| --- | --- |
| `framed_encode` | Byte 0 selects the chunk size (`% 31 + 1`), flush at the middle (bit 0), and stored (bit 2) or prefix-dictionary (bit 3) encoding. It also selects hidden (bit 4), a checksum identity (bit 5), the output width (bits 6-7) and the backend. A native session equals `FramedWriter`. Without a flush, it also equals `compress` and `framed_reader`. The session also checks `OutputPending`, a rejected lowercase global field and a dangling internal reference. The container decodes back with a resolver. `ZSTD_decompress` outputs exactly the payload when visible and nothing when hidden. Without a dictionary the contrib seekable reader agrees. |
| `framed_decode` | The input is arbitrary bytes, in Auto mode with tight limits. There is no panic or zero-progress loop. Raw input decodes like `Decompressor`. A framed container without dictionaries decodes with `ZSTD_decompress` and the contrib seekable reader to its visible resources. `FramedOnly` accepts exactly the framed results. `decompress_into` rolls back. A session is fed `stride` input bytes and 0-32 output bytes per call on every backend. It agrees with one-shot decoding, never over-reports progress, and finishes with zero progress. A seek reader over the same bytes, when it opens, returns every resource and its metadata exactly as the sequential decode. |
| `framed_roundtrip` | Two settings bytes give the chunk size (`% 63 + 1`), the level (among 1, 3, 9, 19, -5) and the checksum. A payload goes through `FramedWriter` with resource metadata and repeated metadata. The decode, a seek read, `ZSTD_decompress` and a contrib seekable read from a third of the payload all return it. Then the container goes through `framed_decode`. |

The regressions of these targets hold two groups of inputs:

- Boundary inputs: empty, a lone selector, a bare container header, a
  dictionary magic, raw Zstandard frames, a truncated container.
- Containers, generated once with the encoder. They cover every chunk kind,
  hidden and stored resources, external and internal dictionary references and
  the single-resource profile.

`campaign.sh` builds with `--features framed` and seeds these targets from
their regressions.

## Corpora

`prepare-seeds.sh` builds two corpora. `seeds/params` holds these inputs:

- upstream's `tests/golden-compression` payloads and `lib/zstd.h`, each behind
  twelve parameter headers
- the first 64 KiB of `testdata/alice29.txt` (the comparison benchmark's text)
  at levels -5, 1, 3, 5, 6, 9, 13, 16, 19 and 22
- the committed `bench-*` regressions

`seeds/frames` comes from the golden decompression fixtures.

Campaigns use `seeds/frames` for `decompress`. They use the committed
regressions for `decode_streaming`, `decode_dictionary` and
`compress_dictionary`, and `seeds/params` for every other target. Seeds and
findings are local artifacts and are gitignored.

The committed `regressions/<target>/` hold boundary inputs (empty, truncated
header, all-ones header, every override) and minimized findings.

`regressions/decode_dictionary/` holds:

- frames that the reference wrote with a small trained dictionary and with raw
  text
- the trained bytes read as raw content
- a frame without a dictionary ID
- the rejections: a truncated dictionary, a zero repeat offset and the wrong
  dictionary ID

`regressions/compress_dictionary/` holds:

- payloads with a trained dictionary at several levels (also read as raw
  content, and with a 12-bit window at level 22)
- payloads with raw text
- payloads with an empty dictionary, which must behave as none (this seed
  caught the first encoder mismatch)
- the rejections: raw bytes as the Zstandard format and a truncated dictionary

`regressions/decompress/huffman-stream-end-*.bin` are frames whose Huffman
streams are not consumed exactly. zstd (1.5.7 and 1.6.0) accepts them through
its fast four-stream path. A downstream crate's fuzzer found them. Four of them
were reduced to their literals and zeroed byte by byte. The target now decodes
the frames and compares the bytes with the reference's.

The `decompress` target checks only one direction: what this decoder accepts,
the reference accepts identically. `tests/decoder_huffman_ends.rs` and
`tests/decoder_corruption.rs` check the other direction, because the documented
exceptions make that direction false for arbitrary input.

The [comparison benchmark](benchmarking.md)'s cases are regressions too.
`tests/benchmark_corpora.rs` generates its eight inputs with the
benchmark's own generators:

- `testdata/alice29.txt`
- Alice cycled to 1 MiB
- the structured 64 KiB binary
- xorshift data at 64 KiB and 1 MiB
- 1 MiB of `a`
- the 44-byte text
- empty input

The test puts each input behind the header for each of the benchmark's 24
levels (-5, -1 and 1 to 22, no flags). It then replays all 192 cases through two
targets. `differential_c` checks byte identity with `ZSTD_compress2`.
`decode_roundtrip` checks that the reference's frames decode one-shot and in
pieces. The 1 MiB inputs are cut to the targets' 256 KiB cap, as any payload is.

Two sets of inputs are also committed at every level:

- the 44-byte text, as
  `regressions/{differential_c,decode_roundtrip}/bench-tiny-text-l<level>.bin`
- empty input, as
  `regressions/differential_c/boundary-bench-empty-l<level>.bin`

## Campaigns

`campaign.sh [seconds] [targets…]` builds in release mode and runs one AFL
instance per target in parallel. It then reports crashes, hangs and AFL's
own statistics. Two 4-minute runs (the six encoder targets, then the three
decoder targets) found no crashes. They saved three timeouts, but each
replays in under 2 ms, including under `afl-showmap` with the same 20 s
limit. One was saved as AFL stopped the run at its time limit. The other two
were saved mid-run on a loaded macOS host, and are kept as regressions
named `afl-timeout-not-reproduced-*`.

The first decoder run also exposed a bug in the test oracle rather than in
mzstd. The bug occurred on an extra call after a frame that ends exactly at a
full output buffer. `oracle::decompress_stream` took the header hint that this
call returned as "truncated". The oracle now records only calls that made
progress, and `zstd-ffi/tests/oracle_stream_boundary.rs` covers both outcomes.

The ClusterFuzzLite cron of 2026-10-27 found another harness bug in
`framed_roundtrip`. With one-byte chunks a 4 KiB payload makes a chunk per
byte plus the metadata and seek table. That is more than the 4096 chunks that
the shared decode limits allowed, so the decoder rightly returned
`LimitExceeded { kind: Chunks }`. The limit is now twice the largest
round-trip payload. `regressions/framed_roundtrip/` keeps the CI input
and a 4096-byte payload with one-byte chunks.

A 10-minute run of `decode_dictionary` from its committed regressions
(2026-10-15) found no crashes or hangs. It found 952 new corpus items, with 40%
map coverage.

A 10-minute run of all eleven targets (2026-10-18) found no crashes or hangs.
The run was after the 0.2.7 encoder and decoder optimizations, and its seeds
included the benchmark inputs. The new corpus items per target were:

- `differential_c`: 1,470
- `output_capacity`: 605
- `encoder_session`: 1,731
- `compressor_lifecycle`: 3,365
- `parallel`: 185
- `parameter_parsing`: 3,683
- `decompress`: 387
- `decode_streaming`: 1,119
- `decode_roundtrip`: 226
- `decode_dictionary`: 1,174
- `compress_dictionary`: 2,746

The CI campaign for the 0.2.12 tag (2026-11-09) failed in
`output_capacity`, again on the oracle rather than mzstd. The cause was in zstd
1.5.7 with `ZSTD_c_targetCBlockSize`. Its `ZSTD_compressSubBlock_literal` and
`ZSTD_compressSubBlock_sequences` copy the Huffman and FSE table
descriptions without checking the room left. Thus `ZSTD_compress2` into a
destination somewhat smaller than the frame wrote past the
`compress2_capacity` buffer and corrupted the heap.

Persistent mode runs many inputs in one process, so the abort landed on a
later, innocent input. The CI crash does not reproduce alone. However, a short
local run from that crash found inputs that crash deterministically in
`ZSTD_freeCCtx`.

`compress2_capacity` now passes the capacity with a guard band behind it
and reports a write into the band as `CAPACITY_OVERRUN`. mzstd returns
`OutputTooSmall` at each such capacity. Both inputs are kept as
`regressions/output_capacity/{target-block-reference-overrun,ci-2026-11-09-after-reference-overrun}.bin`.
`zstd-ffi/tests/oracle_capacity_overrun.rs` covers the oracle.
`tests/compressor_target_block.rs` compares mzstd at every capacity of
such frames.

Afterwards, a 5-minute run from the findings found no crashes (2,420 new corpus
items), where 45 seconds had found 13 before. zstd 1.6.0 fixed the overrun
itself (#4981). The reference now fails at those capacities, and the guard band
remains as a check.

The ClusterFuzzLite run of 2026-11-13 reported two findings, neither in
mzstd.

**First finding.** `differential_c` failed on a level 6 `Lazy2` frame with
`ZSTD_c_targetCBlockSize` 1500, where the reference wrote 55,891 bytes and
mzstd 55,884. OSS-Fuzz images put `-DFUZZING_BUILD_MODE_UNSAFE_FOR_PRODUCTION`
in `CFLAGS`. With this macro, zstd's superblock encoder (1.5.7 and 1.6.0) drops
its two fallbacks to a raw block. Those fallbacks keep the encoder's output
readable by zstd 1.3.4 and 1.4.0 decoders. Thus the C oracle in CI was not the
release library that mzstd matches. The input reproduces locally only when built
with that `CFLAGS`.

zstd-ffi now force-includes `shim/production.h`, which undefines the macro
in every translation unit (see
[the oracle build under fuzzing toolchains](#the-oracle-build-under-fuzzing-toolchains)).
The input is kept as
`regressions/differential_c/superblock-fuzzing-build-mode.bin`.

**Second finding.** `parameter_parsing` ran out of memory in `ZSTD_compress2`.
The parameters were LDM with `ZSTD_c_ldmHashRateLog` 17 and no LDM hash log, on
a 256-byte input. The window of this input shrinks to 10, which makes
`windowLog - hashRateLog` wrap. The LDM hash log is then clamped to 30 (an 8 GiB
table). At that time mzstd reproduced that arithmetic to stay byte-identical, so
`reference_parameters` no longer compared such lists. The input is kept as
`regressions/parameter_parsing/ldm-hash-rate-above-window.bin`.

zstd 1.6.0 takes the smallest LDM table there instead
(`ZSTD_ldm_adjustParameters`, #4626), as mzstd now does. Thus these lists are
compared again, and the input replays as a byte-identity check.

## libFuzzer adapters and ClusterFuzzLite

`fuzz/libfuzzer` is a cargo-fuzz package excluded from the root workspace,
like `fuzz/afl`. It owns no target logic. Each of its 14 `fuzz_targets/*.rs`
files is a `libfuzzer_sys::fuzz_target!` adapter around the body that the AFL
binary of the same name runs. The adapter takes this body from the `mzstd-afl`
library by path. That library names no AFL symbol. Only `fuzz/afl/src/bin/`
calls `afl::fuzz!`, and nothing in the libFuzzer package links those binaries.
A libFuzzer finding therefore replays through `cargo afl test` once its input
is committed under `fuzz/afl/regressions/<target>/`.

```mermaid
graph TD
    subgraph afl["fuzz/afl"]
        aflbins["src/bin/ — afl::fuzz! adapters"]
        bodies["library: targets, framed_targets, decode_config"]
        regs["regressions/ and tests/regressions.rs"]
    end
    subgraph lf["fuzz/libfuzzer"]
        lfbins["fuzz_targets/ — fuzz_target! adapters<br/>11 stable, 3 framed"]
    end
    subgraph cflite[".clusterfuzzlite"]
        docker["Dockerfile: base-builder-rust"]
        build["build.sh"]
    end
    aflbins --> bodies
    regs --> bodies
    lfbins --> bodies
    docker --> build
    build -->|cargo fuzz build| lfbins
    build -->|prepare-seeds.sh, regressions| corpora["OUT/target_seed_corpus.zip"]
```

The bodies take only the input bytes, so the adapters hold no state. The
framed adapters carry `required-features = ["framed"]`, the gate their
bodies already share. The package's `framed` feature only forwards to
`mzstd-afl/framed`. The targets are exactly the AFL package's: all eleven
stable ones and `framed_decode`, `framed_encode` and `framed_roundtrip`.

### Build and corpora

`build.sh` runs inside ClusterFuzzLite's Rust image. It fetches the pinned
zstd submodule when the checkout left it empty, because every C oracle and the
seed script need it. It then builds twice, each time with
`-O --debug-assertions`, which also turns on overflow checks.

Under the coverage sanitizer, `build.sh` runs `cargo build --release
--target <host> --bins` in `fuzz/libfuzzer` instead of `cargo fuzz build`.
It adds `-Cdebug-assertions` to the image's `RUSTFLAGS`. `build.sh` avoids
`cargo fuzz build` here because the image's `cargo` wrapper rewrites it into
`cargo build --bins` run from `./fuzz`. The wrapper also drops `--fuzz-dir`,
`--target-dir` and `--features`. Here that would build the root crate, which has
no binaries, so `OUT` would stay empty.

The direct build writes to the same `<target-dir>/<host>/release` as
cargo fuzz, so both builds ship their binaries the same way. The direct build
also remaps `fuzz_targets` to an absolute path for the report, as the wrapper
does.

```mermaid
flowchart TD
    Start[build.sh] --> Sub{vendored zstd present?}
    Sub -->|no| Fetch[git submodule update at the pinned commit]
    Sub -->|yes| Mode
    Fetch --> Mode{SANITIZER}
    Mode -->|address| Stable[cargo fuzz build into WORK/stable]
    Mode -->|coverage| Stable2[cargo build --release --target host into WORK/stable]
    Stable --> ShipS[copy every built target to OUT]
    Stable2 --> ShipS
    ShipS --> Framed[same build with --features framed into WORK/framed]
    Framed --> ShipF[copy only targets not yet in OUT]
    ShipF --> Seeds[prepare-seeds.sh]
    Seeds --> Zip[per target: mapped seeds plus regressions, zipped]
```

The stable binaries come from a build without `framed`, so they fuzz the
default surface a dependant gets. The framed build's copies of the same
targets are not shipped. The two builds use separate target directories.

Seed selection follows `campaign.sh`:

- `decompress` takes `seeds/frames`.
- `decode_streaming`, `decode_dictionary`, `compress_dictionary` and the framed
  targets read their own layouts and take only their regressions.
- Every other target takes `seeds/params`.

Every target also gets its committed `regressions/<target>/` inputs. Files get
a `seeds-` or `regressions-` prefix so equal names cannot collide.

No size filter is applied, for these reasons:

- `prepare-seeds.sh` cuts payloads to 64 KiB.
- The largest regression is under the 256 KiB payload cap.
- libFuzzer guesses its default maximum input length from the corpus. If the
  larger regressions were dropped, libFuzzer would also stop generating inputs
  that span several blocks.

No target has a dictionary.

### The oracle build under fuzzing toolchains

The image's `CFLAGS` carry `-DFUZZING_BUILD_MODE_UNSAFE_FOR_PRODUCTION`,
which zstd reads to change behaviour:

- The superblock encoder skips its raw-block fallbacks.
- `ZSTD_WINDOW_OVERFLOW_CORRECT_FREQUENTLY` defaults to 1.
- The decoder stops checking dictionary IDs.

`cc` appends `CFLAGS` after every flag a build script sets, so
`zstd-ffi/build.rs` cannot cancel the macro with `-U`. It instead
force-includes `shim/production.h` (`-include`, or `/FI` for MSVC) into the
library, the seekable format and the shim. The preprocessor reads forced
includes after all command-line definitions, so the header's `#undef` wins.
As a result, all units agree on the layout of contexts whose fields depend on
the macro. `shim/zstd_shim.c` fails the build with `#error` if the macro is
still defined. Only `MZSTD_OVERFLOW_CORRECT_FREQUENTLY` turns on frequent
overflow correction, on both sides at once.

```mermaid
sequenceDiagram
    participant Img as ClusterFuzzLite image
    participant Cargo as cargo fuzz build
    participant BS as zstd-ffi build.rs
    participant CC as C compiler
    Img->>Cargo: CFLAGS with -DFUZZING_BUILD_MODE_UNSAFE_FOR_PRODUCTION
    Cargo->>BS: run build script
    BS->>CC: -include shim/production.h, -D..., then CFLAGS last
    CC->>CC: apply -D/-U in order: macro defined
    CC->>CC: forced include: #undef FUZZING_BUILD_MODE_UNSAFE_FOR_PRODUCTION
    CC->>CC: compile zstd as the release library
    Note over CC: zstd_shim.c: #error if the macro survived
```

[CI](ci.md#clusterfuzzlite) describes the workflows that run these binaries.

## Known gaps

- No target drives the `std::io` adapters or owned sessions with fuzzed
  input. The integration tests cover them.

The first 10-minute run of `compress_dictionary` (2026-10-15) found two
classes of crash, both kept as regressions:

- **An empty dictionary with the Zstandard content type.** The reference treats
  it as no dictionary. This crash is fixed.
- **Frames at levels 16-22 with a dictionary whose literal and match length
  tables omit their last symbols.** There the reference reads uninitialized
  memory and is not reproducible itself
  ([dictionaries](dictionaries.md#known-gaps)). The target now checks byte
  identity only for dictionaries with complete length tables.

A second 10-minute run of `compress_dictionary` and `decode_dictionary` found
no crashes or hangs (2093 and 922 new corpus items).
