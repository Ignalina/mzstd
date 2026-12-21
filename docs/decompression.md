# Decompression and limits

`Decompressor` owns reusable state. `decompress` returns a Vec,
`decompress_into` appends a result, and `decompress_to_slice` writes into caller
storage. Sessions report consumed/produced counts. `reader` and `writer` adapt
synchronous I/O. The constructor, `Decompressor::new(config)`, cannot fail.

## Set limits for untrusted input

By default, the decoder accepts concatenated Zstandard frames and skips skippable
frames. It always verifies content checksums. The default window limit is 128 MiB,
and the input and output byte budgets are unlimited. Set limits for your
application:

```rust
use mzstd::{DecodeLimits, DecoderConfig, Decompressor};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let limits = DecodeLimits::default()
        .with_max_window_log(23)?
        .with_max_input_bytes(Some(1 << 20))
        .with_max_output_bytes(Some(8 << 20));
    let mut decoder = Decompressor::new(DecoderConfig::default().with_limits(limits));
    let frame = mzstd::Compressor::default().compress(b"bounded payload")?;
    assert_eq!(decoder.decompress(&frame)?, b"bounded payload");
    Ok(())
}
```

The window log accepts 10–31, as the reference's streaming
`ZSTD_d_windowLogMax` does. `DecodeLimits::with_unbounded_window()` accepts
every window that a frame can declare (up to 3.75 GiB), as the reference's
one-shot `ZSTD_decompress` does. Use it only where the output buffer, not
the frame, bounds memory.

Input/output budgets count the whole operation, including concatenated frames.
They are not process-memory ceilings.

`FrameMode::Single` stops a session after one Zstandard or skippable frame.
One-shot decoding rejects trailing bytes in that mode. `FrameHeaderInfo` inspects
headers and does not decode the payload. See
[decoder mechanics](../architecture/decompressor.md).

## Where to go next

| Task | Read |
| --- | --- |
| Decode chunks as they arrive | [Sans I/O decompression](sans-io-decompression.md) |
| Decode from a `Read` source or into a `Write` sink | [Read / Write I/O](io.md) |
| Decode a framing container | [Framing containers](frames.md) |
| Attach a dictionary | [Dictionaries and extended formats](dictionaries.md#decoder-dictionaries) |
