# Decoder output into uninitialized memory

Decoder sessions and the one-shot slice methods have `*_uninit` siblings
that write into `&mut [MaybeUninit<u8>]`. This slice can be spare `Vec`
capacity, a foreign buffer, or C memory that was never initialized. The
siblings produce the same bytes, counts, statuses and errors as the
initialized methods.

The crate stays free of `unsafe` (`src/lib.rs` forbids it outside tests).
Only one path reads back what it wrote: the one-shot direct path. It does so
through `borrowed_buf::BorrowedBuf`, whose filled prefix is safe to view as
`&mut [u8]`. [Encoder core](encoder-core.md#destinations) describes the
encoder side.

## Public API surface

| Initialized | Uninitialized | Owner |
| --- | --- | --- |
| `DecoderSession::process` | `DecoderSession::process_uninit` | `decompressor::session` |
| `DecoderSessionOwned::process` | `DecoderSessionOwned::process_uninit` | `decompressor::session` |
| `Decompressor::decompress_to_slice` | `Decompressor::decompress_to_uninit` | `decompressor::decoder` |
| `Decompressor::decompress_with_dictionary_to_slice` | `Decompressor::decompress_with_dictionary_to_uninit` | `decompressor::decoder` |

`flush` and `finish` have no uninitialized siblings, because they are
shorthands for `process`. Sessions with a dictionary use `process_uninit`
unchanged.

Every method keeps this contract:

- On success, exactly `output[..produced]` (or `dst[..written]`) is
  initialized, and no byte after it has been written.
- A session's `DecodeFailure` reports `produced`. Exactly that prefix was
  written, as on success.
- After a one-shot `OutputTooSmall`, all of `dst` holds the output's prefix,
  as with `decompress_to_slice`. After any other one-shot error, the caller
  treats `dst` as uninitialized.
- The caller may mix calls of `process` and `process_uninit` on one
  operation.

```mermaid
classDiagram
    class DecoderSession {
        +process(input, &mut [u8], op) DecodeProgress
        +process_uninit(input, &mut [MaybeUninit u8], op) DecodeProgress
    }
    class DecoderSessionOwned~D~ {
        +process(..)
        +process_uninit(..)
    }
    class Decompressor {
        +decompress_to_slice(src, &mut [u8]) usize
        +decompress_to_uninit(src, &mut [MaybeUninit u8]) usize
        +decompress_with_dictionary_to_uninit(dict, src, dst) usize
    }
    class Stream {
        <<private, core::stream>>
        +process(.., &mut [u8], ..)
        +process_uninit(.., &mut [MaybeUninit u8], ..)
        -process_into~O: Sink~(..)
        -run~O: Sink~(..)
        +decode_to_slice(src, &mut [u8]) Option usize
        +decode_to_uninit(src, &mut [MaybeUninit u8]) Option usize
        -walk~O: Output~(..)
    }
    DecoderSession ..> Stream : process_on
    DecoderSessionOwned ..> Stream : process_on
    Decompressor ..> Stream : one-shot
```

## Streaming: a write-only sink

The streaming decoder regenerates every block into its own `History` and
only copies finished bytes out (`History::deliver`). It never reads the
caller's slice. Thus an uninitialized slice serves as well as an initialized
one and needs no zeroing.

```mermaid
classDiagram
    class Sink {
        <<private trait, core::history>>
        +capacity() usize
        +put(at, bytes)
    }
    class InitSlice["[u8]"]
    class UninitSlice["[MaybeUninit u8]"]
    Sink <|.. InitSlice : copy_from_slice
    Sink <|.. UninitSlice : zip + MaybeUninit::write
    class History {
        +deliver~O: Sink~(output, at) usize
    }
    History ..> Sink
```

`Stream::process` and `Stream::process_uninit` are thin non-generic entry
points over `process_into::<O: Sink>`, which runs the state machine
(`run::<O>`). Each destination type gets its own instantiation, chosen at
compile time. No call matches on a destination at run time, so the
initialized loop compiles to the slice copy it had before.

The `[MaybeUninit<u8>]` `put` is a `zip` + `write` loop, because
`write_copy_of_slice` needs Rust 1.93 and the MSRV is 1.89. The loop compiles
to a `memcpy`. It writes exactly the bytes that `deliver` counts into
`produced`. This keeps the "nothing past `produced`" rule, on success and on
failure alike.

```mermaid
sequenceDiagram
    participant API as DecoderSession{,Owned}::process_uninit
    participant P as session::process_on
    participant S as Stream::process_uninit
    participant R as Stream::run::<[MaybeUninit u8]>
    participant H as History
    API->>P: closure calling the stream with the session's dictionary
    P->>S: input, output, operation, dictionary
    S->>R: process_into: Finish contract, input budget
    loop until NeedsInput, NeedsOutput or Finished
        R->>H: deliver(output, produced)
        H->>H: Sink::put(produced, pending bytes)
        R->>H: prepare / decode_block / commit (unchanged)
    end
    R-->>S: status, produced
    S-->>P: DecodeProgress or DecodeFailure
    P->>P: retention once finished or failed
    P-->>API: result
```

## One-shot: the zeroed-ahead prefix

`decompress_to_slice` decodes straight into `dst` when every frame declares
a content size that fits (`Stream::decode_to_slice` over `SliceOutput`). The
decoder then reads earlier output as history. Its 16- and 32-byte copies may
read bytes ahead of what they have written.

`decompress_to_uninit` keeps that direct path with `UninitOutput`, which
wraps `dst` in a `BorrowedBuf`. The decoder may see only the buffer's filled
prefix. `UninitOutput` grows this prefix with zeros
(`BorrowedCursor::append_fill`), one compressed block's room at a time. It
does so just before that block, and never past the current frame's declared
end.

```mermaid
flowchart TD
    Call[decompress_to_uninit] --> Reset[stream.reset]
    Reset --> Direct{decode_to_uninit: every frame declares a size that fits, no error?}
    Direct -->|yes| Done[Ok written: dst..written decoded, nothing after it touched]
    Direct -->|no| Session[DecoderSession::process_uninit with Finish]
    Session --> Outcome[one_shot_outcome: OutputTooSmall / UnexpectedEndOfInput / TrailingData / written]
```

```mermaid
stateDiagram-v2
    [*] --> Frame: begin_frame(content size)
    Frame --> TooSmall: no size, or size above capacity - filled
    Frame --> Block
    Block --> Placed: raw / RLE block, place()
    Block --> Reserved: compressed block, reserve(block_max)
    Placed --> Block: commit(end)
    Reserved --> Block: decode_block, commit(end)
    Block --> Frame: last block, next frame
    Block --> [*]: input ends
    TooSmall --> [*]: None, incremental path
```

- `begin_frame` accepts a frame only with a declared size that fits in the
  rest of `dst`, as `SliceOutput` does. It also records `frame_end`.
- `reserve(block_max)` extends the zeroed prefix to the block's room,
  `min(filled + block_max + WILDCOPY_OVERLENGTH, frame_end)`. It hands the
  output over as the block's `BlockOutput`.
  - The `grows()` of this `BlockOutput` is `false`, and `grow` never extends
    it. Thus the sequence loop runs the fixed `Executor::<false>` over the
    room, as for `decompress_to_slice`, with no stops for more room. The
    block's trailing literals are written through `put`.
  - Bytes zeroed for an earlier block's room are not zeroed again. Thus each
    byte is zeroed at most once, and only inside a frame whose size is
    declared. On success, nothing past `written` has been written.
  - The cut is at most a block plus the copies' overlength, where
    `SliceOutput` hands over the whole frame. The decoded bytes are the same,
    and a block that would pass `frame_end` fails with `OutputFull` either
    way.
  - Unlike `VecOutput`, `UninitOutput` cannot append long sequences without
    zeroing them first. The reason is that `BorrowedBuf` cannot read its
    filled part while appending to it.
- v0.2.7 to v0.2.9 zeroed the room 4 KiB at a time as the growing sequence
  loop reached it. A whole block's room fits in the second-level cache, and
  the fixed loop needs no room tests. With the room zeroed at once,
  `mzstd_decompress` over silesia.tar decodes 5-9% faster (see Measurements).
- `place` writes raw and RLE blocks in one pass. Through `filled_mut`, it
  overwrites bytes that an earlier `reserve` already zeroed. It appends the
  rest (`BorrowedCursor::append`, or `append_fill` with the run byte). Thus
  a stored or RLE block's output is never zeroed first.
- Any failure returns `None`. The incremental `process_uninit` then decodes
  the whole input again and defines the result. Whenever it succeeds, it
  rewrites at least every frame that the direct attempt reached, because the
  direct path only touches frames whose declared size fits.

`one_shot_outcome` maps the progress of the single `Finish` call to the
one-shot result. `decompress_to_slice` and `decompress_to_uninit` share it, so
both report `OutputTooSmall`, `UnexpectedEndOfInput` and `TrailingData`
identically.

## C ABI

`mzstd_decompress` views the caller's output as `&mut [MaybeUninit<u8>]` and
calls `decompress_to_uninit`. It no longer zeroes the whole destination
first. See [C ABI](c-abi.md).

## Invariants

- No uninitialized byte is ever read. Streaming delivery only writes to the
  caller's slice. The one-shot direct path reads only the filled prefix of
  `BorrowedBuf`, which holds decoded bytes or zeros that the path wrote
  itself.
- The uninitialized and initialized methods produce identical bytes,
  counts, statuses and errors. They share `run`, `walk`, `decode_block` and
  `one_shot_outcome`, and differ only in how bytes reach the destination.
- Destination selection is static: `Sink` and `Output` are monomorphized,
  never matched inside the decode loops.

## Measurements

The first measurements use Criterion and `benches/decompress.rs` on an Apple
M5 Pro, one core, 10 samples (2026-10-16). They compare
`decompress_to_uninit` against `decompress_to_slice` into the same exact-size
buffer:

- `decompress_to_uninit` took 0.97-1.05 times as long on 4 MiB text and
  binary at levels 1, 3 and 19 and on the 12 MiB LDM frame.
- It took the same on 1 MiB of random data (raw blocks, never zeroed).

Streaming `process_uninit` over 4 MiB of mixed data took 2.83 ms, against
2.81 ms for `process`. `process` itself was unchanged from before this path
existed (2.84 ms → 2.81 ms).

The second measurements go through `mzstd_decompress` (2026-11-03):

- Input: silesia.tar (211,957,760 bytes), with streams from the zstd 1.5.7
  CLI with `-T1`.
- Method: best of six one-shot calls into a reused, already-touched
  destination.
- Host: one pinned core of a Ryzen 9 7950X.
- Build: cdylib built with `-C target-cpu=native`, fat LTO and one codegen
  unit.

These are the speeds with each block's room zeroed at once, instead of 4 KiB
at a time. The Huffman change in
[decoder performance](decoder-performance.md) was held fixed.

- `--fast=5`: 2,326 MB/s instead of 2,131 (+9.1%).
- `--fast=1`: 2,058 MB/s instead of 1,915.
- `-1`: 1,372 MB/s instead of 1,307.
- `-3`: 1,421 MB/s instead of 1,340.
- `-9`: 1,600 MB/s instead of 1,495.
- `-19`: 1,475 MB/s instead of 1,391.

## Verification

- `tests/decoder_uninit.rs` compares `process_uninit`, alone and alternating
  with `process`, against `process`. It covers:
  - Five corpora, three levels, with and without a content size.
  - Input chunks of 1 byte to 1 MiB and output windows of 1 byte to 1 MiB.
    The test checks sentinels past every `produced`.
  - Failure progress on corrupt data and a bad checksum.
  - Failed and finished sessions.
  - Owned and dictionary sessions.
- The same file compares `decompress_to_uninit` against
  `decompress_to_slice`. It covers:
  - Exact, larger, smaller, tiny and empty destinations.
  - Frame sequences: skippable, declared and undeclared frames, where the
    direct path gives up midway.
  - Truncated, empty and trailing input.
  - An output limit.
- The same file also covers the dictionary one-shot.
- The unit tests in `history` cover `Sink` delivery into an offset of an
  uninitialized slice.
- The unit tests in `stream` cover:
  - `UninitOutput`, which zeroes each block's room up to the frame's end
    without growing.
  - `place` across and past the zeroed prefix.
  - `decode_to_uninit` sentinels.
  - `process_uninit` delivery.
- The AFL targets `decode_streaming`, `decode_roundtrip` and
  `decode_dictionary` drive sessions that alternate `process` and
  `process_uninit`. They check that nothing is written past `produced`.
- The AFL target `decompress` compares `decompress_to_uninit` with
  `decompress_to_slice`, including sentinels past the result.

## Known gaps

- `decompress_to_uninit` zeroes compressed blocks' output, a block's room
  at a time, before decoding into it. Thus those bytes are written twice.
  Safe code cannot hand the decoder memory it has not initialized, and
  `BorrowedBuf` cannot read its filled part while appending. For this reason,
  the appends that `decompress` uses for long sequences are not available
  here. Raw and RLE blocks are written once.
- Through the C ABI (`mzstd-ffi/benches/one_shot.rs`, same host), a 64-byte
  frame at level -5 decodes in 30 ns instead of 25 ns. The cause is the
  `BorrowedBuf` bookkeeping. mbrotli instead zeroes destinations of at most
  1 KiB. mzstd does not do this, to keep the rule that "nothing past the
  result is written".
- `decompress_into` has no uninitialized variant. It already writes into the
  vector's spare capacity, in one pass for raw and RLE blocks.
