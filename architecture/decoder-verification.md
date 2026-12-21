# Decoder verification

This document describes how the [decompressor](decompressor.md) is checked
against RFC 8878 and the zstd 1.6.0 reference. Unit tests sit beside each
private `core` module. Integration tests in `tests/decoder_*.rs` drive the
public API against the reference through the `zstd-ffi` oracle
(`zstd_ffi::oracle`).

```mermaid
graph TD
    subgraph unit[Unit tests in decompressor::core]
        Bits[bits: marker, padding, overflow, wide reads]
        Fse[fse: distributions, repeat flags, Appendix A tables, weight decoder]
        Huf[huffman: RFC example tree, 1 and 4 streams, invalid weights, 12-bit trees]
        HufRef["huffman::reference: exact sections, fast-path stream ends, last pairs, BIT_DStream_t model, pair rows"]
        Lit[literals: all size formats, RLE, treeless reuse]
        Seq[sequences: baselines, overlapping copies, repeat-offset rules, invalid sequences, dictionary reach]
        DictU[dictionary: entropy section, repeat-offset limits, truncation]
        Frame[frame / block / history / stream]
    end
    subgraph integration[tests/decoder_*.rs]
        Oracle[decoder_oracle: reference frames, every entry point, chunkings, windows, limits]
        Golden[decoder_golden: golden-decompression and golden-decompression-errors]
        Corrupt[decoder_corruption: every truncation, bit flips, random damage]
        Ends[decoder_huffman_ends: fuzz finds, damaged variants, synthetic sections]
        Api[decoder_api: modes, Finish contract, budgets, typed errors, retention]
        Io[decoder_io: Read / Write adapters, deferred and sink errors]
        Uninit[decoder_uninit: process_uninit and decompress_to_uninit against the initialized methods, sentinels]
        Dict[decoder_dictionary: raw and trained dictionaries, IDs, entropy reuse, dictionary acceptance]
    end
    Ref --> Dict
    Ref[zstd 1.6.0 via zstd-ffi] --> Oracle
    Ref --> Golden
    Ref --> Corrupt
    Ref --> Ends
    Spec[format spec Appendix A, vendored copy] --> Fse
```

## What each suite establishes

- **`decoder_oracle`** compresses generated corpora (text, random, records,
  runs, mixed) with `ZSTD_compress2` at levels -5 to 19 and sizes 0 to
  140 KB. It varies the checksum and content-size flags.
  - It requires byte equality through `decompress`, `decompress_into` (after
    a prefix) and `decompress_to_slice` (suffix untouched). It also requires
    agreement with `ZSTD_decompress`.
  - It checks streaming with 1-, 7-, 13- and 4096-byte input pieces against
    1-, 3- and 64-byte output buffers. It also checks random pieces, and
    streaming through an owned session.
  - Frames from `ZSTD_compressStream2` with random flushes cover unknown
    content sizes and small blocks. Window logs 10, 12 and 17 on 1.2 MB
    force history compaction and 1 KiB blocks.
  - It compares three things with the reference's streaming limit:
    concatenated frames that include skippable frames, `Single` mode, and
    window limits. The window limits include a header patched to a `2^28`
    window.
  - It also splits `Single` mode into members, one session each. It compares
    them with `ZSTD_decompressStream` run until that function reports a frame
    complete (`oracle::decompress_first_frame`). Leading, trailing and lone
    skippable frames each form a member.
  - A release-only matrix covers every level from -7 to 22 on 3 MB corpora.
    It also covers 20 MB inputs with long-distance matching and `2^27`
    windows.
- **`decoder_golden`** decodes the reference's golden vectors one-shot and
  in 1/7/whole-input pieces, and compares the results with the reference. It
  requires every golden error vector to be rejected as invalid data.
- **`decoder_corruption`** requires every proper prefix of sample frames to
  fail with `UnexpectedEndOfInput`, one-shot and streaming. For every
  single-bit flip of the first 64 bytes and for random byte damage, it
  requires:
  - No panic.
  - One-shot and streaming verdicts and outputs that agree.
  - Identical output whenever both decoders accept.
  - The reference's verdict for every damaged frame, including Huffman
    streams that are not consumed exactly.
- **`decoder_huffman_ends`** decodes the frames in
  `testdata/huffman-stream-ends` on every backend, one-shot, into a slice and
  streaming, and requires the reference's bytes.
  - These frames are fuzz finds that `ZSTD_decompress` accepts although their
    streams are not consumed exactly. Two are as found. Four are cut down to
    their literals and zeroed byte by byte.
  - 2400 damaged variants of these frames, and 3000 synthetic frames, must
    get the reference's verdict and output.
  - The synthetic frames have random complete trees of up to 12 bits and
    mostly valid one- or four-stream sections. The other sections have a few
    symbols more or fewer per stream, or contain cut, damaged or random
    streams. Optionally, a treeless block that inherits the decoder type
    follows the section.
  - Unit tests in `huffman::reference` pin each lenient case by hand:
    - Streams with bits left.
    - Streams that read into the jump table.
    - A stream that reads more than a word past its start after the fast
      loop.
    - A last pair read past the stream.
  - The `literals` tests check that treeless blocks keep the decoder type.
    The `dictionary` tests check that a dictionary's tree is read for pairs.
- **`decoder_dictionary`** compresses with `ZSTD_compress2` and a dictionary.
  The dictionary is trained by `ZDICT_trainFromBuffer` on JSON-like records,
  or is 48 KB of raw text.
  - It uses every level from -5 to 22 (five levels in debug builds). The
    inputs range from one record to more than 128 KiB, so the reference both
    attaches and copies the dictionary. The suite also checks forced attach,
    copy and load modes.
  - It covers checksums, unknown sizes, small windows and long-distance
    matching.
  - On every backend, every frame must decode through each of these entry
    points:
    - `decompress_with_dictionary` and its `_into` and `_to_slice` twins.
    - A borrowed session and an owned session (`Arc`) fed random pieces.
    - The reader and writer adapters.
  - Concatenations with skippable and dictionary-less frames must decode.
  - It checks dictionary IDs against the reference's verdicts (missing, other
    trained, raw and empty dictionaries).
  - The suite parses frames to find those whose first block uses treeless
    literals or repeated tables. As in the reference, these frames must fail
    when the same bytes are loaded as raw content.
  - The decoder must accept or reject damaged dictionaries exactly as
    `ZSTD_DCtx_loadDictionary_advanced` does. The damage is every truncation
    of the entropy section, zero and oversized repeat offsets, and 2000
    random corruptions. A frame decoded with an accepted corrupt dictionary
    must equal the reference's output.
- **`decoder_api`** and **`decoder_io`** pin the public contract:
  - Frame modes, the `Finish` suffix rule and `InvalidState`.
  - Failure progress and byte budgets.
  - Typed errors, with reference agreement where it applies.
  - Retention and owned sessions.
  - The adapters' deferred errors, retries, `into_parts` and `FinishError`
    round trips.
- **`decoder_uninit`** checks that the uninitialized methods match their
  initialized counterparts byte for byte, count for count and error for
  error. It also checks that no byte past the reported output is written. See
  [uninitialized output](decoder-uninit-output.md#verification).

## Running

```sh
CARGO_TARGET_DIR=target-dec cargo test --no-default-features --features std,decompression \
    --lib --test 'decoder_*'
CARGO_TARGET_DIR=target-dec cargo test --release --no-default-features \
    --features std,decompression --test decoder_oracle
```

Function coverage of `src/decompressor` with
`cargo llvm-cov --no-default-features --features std,decompression --lib --test 'decoder_*'`
is 100%.

## Magicless frames and header queries

`tests/openzl_binding.rs` decodes magicless frames in every frame shape,
chunking and frame mode. It compares the results with
`ZSTD_decompress_usingDDict` (`mzstd_shim_openzl_decode`). For both formats,
it also compares `FrameHeaderInfo::parse` with `ZSTD_getFrameHeader_advanced`
on every prefix of generated frames and on random bytes.
