# Framed decoder and seek reader

`framed` with `decompression` exposes `FramedDecompressor`, which offers:

- one-shot decoding into owned, appended or caller-sliced storage
- incremental sessions (borrowed and owned) that report one semantic event
  per call
- a std `FramedReader` over `BufRead`
- a std `FramedSeekReader` that reads individual resources of a container
  through `Read + Seek`

The wire format is specified in [framed containers](framing.md). This page
covers how it is validated and decoded.

## Ownership and modules

```mermaid
graph TD
    Owner[FramedDecompressor] --> Engine["core::Engine: phases, records, budgets"]
    Engine --> Wire["core::wire: chunk header and metadata parsers"]
    Engine --> Codec["decompressor::core::Stream (single-frame mode per chunk)"]
    Engine --> Dict["owned dictionary bytes + DecodeParts"]
    Owner --> Session["FramedDecoderSession / FramedDecoderSessionOwned"]
    Session --> Reader["FramedReader (std): BufRead events"]
    Owner --> Seek["FramedSeekReader (std)"]
    Seek --> Index["core::seek::Index: seek table, footer, directory"]
    Seek --> Operation["core::seek::Operation: dependency plan, positional reads"]
    Operation --> Engine
    Resolver[DictionaryResolver] -. borrowed per call .-> Engine
```

The engine stores no caller borrows: input, output and the resolver are
passed to every call. External dictionaries are copied into owned storage
when a chunk that references them begins, within `max_dictionary_bytes`.
The copies are reused while consecutive chunks name the same references.

The codec is the decoder's own streaming `Stream`. The framed decoder
therefore shares that stream's block decoding, SIMD dispatch (backend chosen
once per owner, dispatched once per block) and checksum verification.

## Sequential decoding

```mermaid
stateDiagram-v2
    [*] --> Detect
    Detect --> Header: 13-byte container header matched
    Detect --> RawContent: Auto mode, other magic (bytes replayed into the codec)
    Detect --> Failed: dictionary magic, FramedOnly mismatch, version bits
    Header --> ChunkHeader: chunk magic
    Header --> SeekTable: seek table magic, after footer or the single resource
    ChunkHeader --> Begin: header parsed, order checked (ChunkHeader event)
    Begin --> Content: dictionary attached, codec reset (ResourceStart event)
    Begin --> Directory: type 9
    Content --> Content: inline or detached body bytes (ResourceData events)
    Content --> Semantic: content complete and validated
    Directory --> Directory: entries (DirectoryStart, DirectoryEntry events)
    Directory --> ChunkEnd: DirectoryEnd event
    Semantic --> ChunkEnd: Padding, Metadata or Footer event
    ChunkEnd --> ResourceEnd: types 2 and 5
    ChunkEnd --> Header
    ResourceEnd --> Header: ResourceDataEnd event
    RawContent --> Finish: codec finished (raw input)
    SeekTable --> Finish: every entry matches its frame (SeekTable event)
    Finish --> [*]: Finished, with zero progress
```

- **Detection.** The first four bytes decide:
  - The Zstandard dictionary magic is
    `UnexpectedInputKind::SerializedDictionary`.
  - The chunk magic starts a container, whose size field and `MZFR` signature
    must follow.
  - Any other input is `InvalidSignature`, or raw Zstandard frames in
    `InputMode::Auto`.

  Raw input is one resource decoded in concatenated-frame mode. The bytes read
  while detecting are replayed into the codec first.
- **Chunk headers** are accumulated byte by byte and parsed by
  `wire::header`. This parser never reads past the skippable frame's size and
  reports `None` until the header is complete.
- **Order.** The rules are as in RFC 9841:
  - Partial resources are contiguous.
  - Resource metadata precedes its resource, and footer metadata follows one.
  - Repeats follow everything but precede the directory.
  - Only the footer follows the directory.

  After the footer only the seek table may follow. A data chunk is detached
  exactly when its resource is visible.
- **Content.** Stored inline content is copied. Compressed content (inline
  or detached) goes through the codec in single-frame mode with an output
  ceiling fixed when the chunk begins. The ceiling is the tightest of:
  - the declared size
  - `max_decoded_bytes`
  - `max_output_bytes` or `max_metadata_bytes`
  - `max_resource_bytes`
  - the stream's exact output size

  An output that exceeds the ceiling maps back to `LimitExceeded` or
  `DeclaredSizeMismatch`. The frame must end exactly at the content's end, be a
  Zstandard (not skippable) frame, and decode to exactly its declared size.
- **Seek table.** The decoder requires all of these:
  - The table's size must list exactly one entry per frame read.
  - Each entry must equal the frame's compressed size and decompressed size.
  - The frame count and magic must match.
  - The descriptor must be zero (checksums are not part of this format).
  - A nonzero footer file size must equal the container's length.

  The call that reads the table's last byte reports `FramedEvent::SeekTable`
  (also recorded in `FramedLayout::seek_table`). The next call reports
  `Finished` without consuming or producing anything. A container therefore
  ends itself without a caller `Finish`.
- **Internal dictionary cache.** With `InternalDictionaryPolicy::Retain`,
  decoded resource payload is kept so later chunks can reference it. The
  cache grows within `max_dictionary_bytes` (and the workspace budget). Once a
  growth would exceed them, the cache stops for the rest of the object. After
  that, only a later reference to content the cache did not keep fails, with
  `LimitExceeded { kind: DictionaryBytes }`. Containers larger than the
  budget therefore decode with default limits.

Metadata, repeated metadata, the central directory and resource accounting
follow mbrotli's engine:

- Repeated copies must match their originals on the selected codes.
- The directory must list every content chunk's exact header bytes in order.
- The footer must name the directory.

Errors are terminal (`InvalidState` afterwards) and carry exact per-call
accepted and produced counts and the last written fragment.

Budgets cover:

- input, output, decoded, resource and metadata bytes
- field, chunk and resource counts
- owned framing, dictionary and workspace bytes

The codec's retained history is checked against the workspace ceiling after
each call.

## Seek reader

```mermaid
sequenceDiagram
    participant Caller
    participant Seek as FramedSeekReader
    participant Index as core::seek::Index
    participant Source as Read + Seek
    Caller->>Seek: framed_seek_reader(source)
    Seek->>Source: container header (13 bytes)
    Seek->>Source: seek table footer (last 9 bytes), table frame, entries
    Seek->>Source: footer frame (the last listed frame)
    Seek->>Source: central directory records
    Index->>Index: match every frame: record, body, directory, footer or padding
    Index->>Source: read each padding header (9 bytes)
    Caller->>Seek: resource(index)
    Seek->>Index: plan target chunks and dictionary dependencies
    loop each planned chunk
        Seek->>Source: re-read header bytes, compare with the directory copy
        Seek->>Source: read content (inline or detached body)
        Seek-->>Caller: payload of target chunks only
    end
```

Opening requires the container profile and a directory
(`CentralDirectoryRequired` otherwise). The seek table locates every frame:

- The sum of its compressed sizes must equal the table's offset.
- Its first entry is the container header, and its last entry is the 25-byte
  footer.

Each directory record must start at a listed frame and have that frame's size.
A detached record's next entry must be its body, with the declared size as its
decompressed size. Every other frame must be the directory or padding. Padding
is recognized from its 9-byte header without reading its content.

Reading a resource plans its chunks plus the closure of dictionary
dependencies (earlier resources or chunks) in one backward pass. Only
dependencies enter the retained cache. Each planned chunk's header is
re-read and compared with its directory copy (`DirectoryMismatch`) before
its content reaches the codec. Metadata is decoded lazily and cached.

## Verification

`tests/framed_decoder.rs` does three checks:

- It hand-assembles containers to reach every validation error.
- It decodes every input split and output size identically.
- It compares random containers with `ZSTD_decompress` on every backend.

`tests/framed_decoder_owned_session.rs` covers owned sessions and resolvers.
`tests/framed_seek.rs` covers indexing, dependency plans, header mismatches and
failing sources against the contrib seekable decoder.
`benches/framed_decompress.rs` measures one-shot and seek reads against
`ZSTD_decompressDCtx` and the contrib seekable decoder.

## Known gaps

- Speed: measured on 1 MiB inputs at level 3 (Apple M5 Pro, loaded host,
  `cargo bench --features framed --bench framed_decompress`). On compressible
  data, one-shot framed decoding runs at 0.65-0.75x of `ZSTD_decompressDCtx`
  and of the contrib seekable decoder. The engine decodes through the
  streaming codec into 8 KiB staging and resets the codec per chunk. The engine
  has not been profiled yet.
- Caller-supplied whole-resource checksums are recorded, not verified.
- Seek tables with checksums (descriptor bit 7) are rejected rather than
  verified.
- The seek reader decodes a resource from its first chunk. It does not seek
  to a decompressed offset inside a resource (the contrib seekable decoder
  can, through the seek table).
- Raw `InputMode::Auto` input is decoded as concatenated frames until the
  end of input. A protocol suffix after raw frames is an error.
