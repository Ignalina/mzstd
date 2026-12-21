# Compatibility and validation

This page describes the contracts that the repository checks. Tests, fuzzing,
coverage, and memory tools provide bounded evidence. Lean proofs cover selected
format primitives, not the entire codec. For commands, see
[development](development.md).

## What is claimed

| Surface | Claim | Oracle |
| --- | --- | --- |
| Serial one-shot encoding, levels -131072–22 | Byte identity for equivalent input, parameters, and dictionary | zstd 1.6.0 `ZSTD_compress2` |
| Serial sessions | Byte identity with the same chunks, capacities, flushes, parameters, and pledged size | `ZSTD_compressStream2` |
| Decoding | Standard Zstandard frames, concatenated/skippable frames, raw/trained dictionaries, checksums, and configured limits | Independent Rust decoder, C differential tests, upstream golden vectors |
| Parallel encoding | Valid deterministic frames for fixed input/configuration/segment size, with no ZSTDMT byte identity | Rust API comparisons and reference decoding |
| Framing | Resources, metadata, directory, footer, seek table, and indexed reads | Round trips, independent wire fixtures, zstd regular and contrib seekable decoders |
| SIMD selection and output destinations | Equivalent observable results | Baseline/backend differential and output-capacity tests |

The development oracle is the vendored submodule at `zstd-ffi/vendor/zstd`.
It is not a production dependency of the main crate. The library forbids
`unsafe` in production code, but SIMD and uninitialized-output dependencies still
need memory-tool checks. The separate `mzstd-ffi` crate provides a C ABI.

## Output compatibility

Single-threaded one-shot compression is byte-identical to zstd **1.6.0**
`ZSTD_compress2` with equivalent input, parameters, and dictionary. Sessions
match `ZSTD_compressStream2` driven with the same chunks, output capacities,
flushes, and pledged size. Different schedules are not interchangeable byte
oracles. SIMD selection and workspace reuse preserve observable behavior.

Parallel compression writes valid, deterministic Zstandard frames, but its bytes
differ from serial compression and zstd's multithreaded mode. Framing is this
crate's container format built from Zstandard and skippable frames.

## Validation layers

- Encoder differential tests cover:
  - levels, random advanced parameters, and long distance matching
  - dictionaries, short destinations, and pledged sizes
  - target compressed block sizes
  - streaming schedules with flushes and window wrap
- The overflow-correction build forces index rescaling often on both sides.
- Decoder tests cover reference frames, golden vectors, truncation, corruption,
  limits, checksums, and all public input/output shapes.
- AFL++ and ClusterFuzzLite exercise byte-consuming and stateful boundaries.
  Minimized findings become committed regressions.
- Miri and AddressSanitizer exercise memory-sensitive paths, including SIMD
  and uninitialized destinations. A separate check measures function coverage.
- Lean 4 compares selected translated Rust functions with a transcription of
  RFC 8878. See [formal verification](../architecture/formal-verification.md)
  for the trusted base and coverage checklist.

## Scheduling and partial output

Serial session byte identity requires equivalent C and Rust call schedules.
A different chunk or flush schedule can produce different valid bytes.
Parallel output is not a serial or multithreaded C byte oracle. Performance
comparisons must validate the decoded bytes first, and must record size as well as
speed.

Streaming output delivered before an error is partial and may not have passed
checksum or structural validation. After a failure, use its consumed/produced
counts. Do not replay input that a writer already accepted. Read readers to EOF,
and explicitly finish writers and sessions.

## Scope and known gaps

The codecs do not support legacy zstd v0.x frames or external sequence
producers. Parallel compression and the C ABI do not accept dictionaries.
Only the ordinary codec APIs support magicless framing. The container layer
records resource checksum fields but does not verify them. For the current state, see:

- [architecture gaps](../architecture/README.md#known-gaps)
- [encoder verification](../architecture/encoder-verification.md)
- [decoder verification](../architecture/decoder-verification.md)
- [CI checks](../architecture/ci.md)
