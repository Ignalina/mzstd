#![cfg(feature = "decompression")]
//! Malformed input: truncated and corrupted frames must be rejected without
//! panicking, and wherever the reference decoder accepts corrupted input,
//! this decoder must produce the same bytes.

mod decoder_support;

use decoder_support::{
    Rng, compress, decode_fixed, mixed, params, records, reference_decompress, text,
};
use mzstd::{DecodeError, Decompressor};

/// A few frames that between them use every block and table mode.
fn sample_frames() -> Vec<(String, Vec<u8>)> {
    let mut frames = Vec::new();
    for (name, input) in [
        ("text", text(3_000, 1)),
        ("records", records(2_000, 2)),
        ("mixed", mixed(5_000, 3)),
        ("tiny", b"abcabcabcabc".to_vec()),
    ] {
        for (level, checksum) in [(1, true), (3, false), (19, true), (-3, true)] {
            frames.push((
                format!("{name} level {level}"),
                compress(&input, &params(level, checksum, true)),
            ));
        }
    }
    frames
}

#[test]
fn every_truncation_is_rejected() {
    let mut decoder = Decompressor::default();
    for (name, frame) in sample_frames() {
        for cut in 0..frame.len() {
            let truncated = &frame[..cut];
            let error = decoder
                .decompress(truncated)
                .expect_err(&format!("{name} cut at {cut}"));
            assert!(
                matches!(error, DecodeError::UnexpectedEndOfInput),
                "{name} cut at {cut}: {error:?}"
            );
            let streamed = decode_fixed(&mut decoder, truncated, 3, 64);
            assert!(
                matches!(streamed, Err(DecodeError::UnexpectedEndOfInput)),
                "{name} cut at {cut} streaming: {streamed:?}"
            );
        }
    }
}

/// Decodes `input` with both decoders and checks they agree wherever both
/// can: identical output when both succeed. Returns whether each succeeded.
fn compare(decoder: &mut Decompressor, input: &[u8], label: &str) -> (bool, bool) {
    let ours = decoder.decompress(input);
    let streamed = decode_fixed(decoder, input, 7, 33);
    match (&ours, &streamed) {
        (Ok(one_shot), Ok(streaming)) => assert_eq!(one_shot, streaming, "{label}: modes agree"),
        (Err(_), Err(_)) => {}
        _ => panic!("{label}: one-shot {ours:?} vs streaming {streamed:?}"),
    }
    let reference = reference_decompress(input, 1 << 20);
    if let (Ok(ours), Ok(reference)) = (&ours, &reference) {
        assert_eq!(ours, reference, "{label}: outputs agree");
    }
    (ours.is_ok(), reference.is_ok())
}

#[test]
fn corrupted_frames_never_panic_and_agree_with_the_reference() {
    let mut decoder = Decompressor::default();
    let mut rng = Rng::new(0xc0ffee);
    for (name, frame) in sample_frames() {
        // Every single-bit flip of the first 64 bytes, then random damage.
        let header_bits = frame.len().min(64) * 8;
        let mut cases: Vec<Vec<u8>> = (0..header_bits)
            .map(|bit| {
                let mut damaged = frame.clone();
                damaged[bit / 8] ^= 1 << (bit % 8);
                damaged
            })
            .collect();
        for _ in 0..300 {
            let mut damaged = frame.clone();
            for _ in 0..1 + rng.below(3) {
                let at = rng.below(damaged.len());
                damaged[at] = rng.next_u64() as u8;
            }
            cases.push(damaged);
        }
        for (index, damaged) in cases.iter().enumerate() {
            let label = format!("{name} case {index}");
            // Including Huffman streams that are not consumed exactly,
            // which the reference's fast four-stream decoder accepts.
            let (ours, reference) = compare(&mut decoder, damaged, &label);
            assert_eq!(ours, reference, "{label}: verdicts agree");
        }
    }
}

/// A ClusterFuzzLite find: a literals-only block whose FSE-compressed
/// Huffman weights use a 6-bit table that describes symbols up to 12. The
/// reference's `HUF_readStats` workspace only fits a 6-bit table over
/// symbols `0..=11`, so it reports corruption; this decoder must too.
#[test]
fn weight_tables_wider_than_the_reference_workspace_are_rejected() {
    const FRAME: [u8; 142] = [
        0x28, 0xb5, 0x2f, 0xfd, 0x00, 0x0a, 0x2d, 0x04, 0x00, 0x06, 0x70, 0x20, 0x08, 0x21, 0x03,
        0x25, 0x19, 0x10, 0xfa, 0x8e, 0xff, 0x09, 0x00, 0x12, 0x00, 0x25, 0x00, 0x25, 0xff, 0xa2,
        0xa2, 0xa2, 0xa2, 0xa2, 0xa2, 0xa2, 0xa2, 0xa2, 0xa2, 0xff, 0x05, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x2f, 0x00, 0xff, 0x00, 0x00, 0x72, 0x80, 0x01, 0x24, 0x7e, 0x1e, 0xfc, 0xfd,
        0x10, 0xe5, 0x02, 0x00, 0x00, 0x28, 0xb5, 0x2f, 0xfd, 0x00, 0x46, 0x04, 0x78, 0x06, 0x2d,
        0x00, 0x20, 0x08, 0x00, 0xf7, 0xff, 0xff, 0x00, 0xb5, 0x2f, 0xfd, 0x30, 0x05, 0x29, 0xff,
        0xff, 0xff, 0xff, 0x29, 0x07, 0x08, 0x12, 0x00, 0x25, 0x00, 0xff, 0xff, 0xff, 0x2f, 0xfd,
        0x32, 0x05, 0x29, 0xff, 0x2f, 0xfd, 0x00, 0x00, 0x25, 0x00, 0x00, 0x25, 0x00, 0x00, 0x00,
        0xe5, 0x02, 0xff, 0x28, 0xb5, 0x2f, 0xfd, 0x20, 0x05, 0x29, 0x6f, 0x00, 0x10, 0x00, 0x05,
        0x29, 0x6f, 0x00, 0x00, 0x20, 0x20, 0x00,
    ];
    let mut decoder = Decompressor::default();
    assert_eq!(
        compare(&mut decoder, &FRAME[..], "wide weight table"),
        (false, false)
    );
}
