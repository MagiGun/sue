//! In-memory, lossless strips. A strip is independent of the previous
//! frame so that seeking, looping and playing backwards take the same work.

use super::STRIP;

// Eight pixels at a time. Blocks that cross a line or texture are kept
// verbatim. A maximal run of solid blocks needs just its endpoints and
// one RGBA value, even when the same color fills an entire strip.
const BLOCK: usize = 8 * 4;
const _: () = assert!(STRIP / BLOCK <= u8::MAX as usize);

/// Run count, then for each run its header and the literal gap *before*
/// it, followed by any remaining bytes. Every run replaces at least 32
/// bytes with six, so the encoded form is always shorter. No runs means
/// the original bytes and no scratch copy.
pub(super) fn pack<'a>(raw: &'a [u8], scratch: &'a mut [u8; STRIP]) -> &'a [u8] {
    let mut blocks = [0; STRIP];
    let runs = pack_runs(raw, &mut blocks);
    if runs.len() > raw.len() / 6
        && let Some(n) = super::rgb::encode(raw, scratch)
        && n < runs.len()
    {
        return &scratch[..n];
    }
    if runs.len() == raw.len() {
        return raw;
    }
    scratch[..runs.len()].copy_from_slice(runs);
    &scratch[..runs.len()]
}

fn pack_runs<'a>(raw: &'a [u8], scratch: &'a mut [u8; STRIP]) -> &'a [u8] {
    let blocks = raw.as_chunks::<BLOCK>().0;
    let mut i = 0;
    let mut copied = 0;
    let mut written = 1;
    let mut runs = 0;
    while i < blocks.len() {
        let block = &blocks[i];
        let first = i;
        i += 1;
        if block[4..] != block[..BLOCK - 4] {
            continue;
        }
        while i < blocks.len() && blocks[i] == *block {
            i += 1;
        }
        scratch[written] = first as u8;
        scratch[written + 1] = i as u8;
        scratch[written + 2..written + 6].copy_from_slice(&block[..4]);
        written += 6;
        let gap = &raw[copied..first * BLOCK];
        scratch[written..written + gap.len()].copy_from_slice(gap);
        written += gap.len();
        copied = i * BLOCK;
        runs += 1;
    }
    if runs == 0 {
        return raw;
    }
    scratch[0] = runs;
    let tail = &raw[copied..];
    scratch[written..written + tail.len()].copy_from_slice(tail);
    &scratch[..written + tail.len()]
}

/// The width of this part of the display supplies the exact byte count,
/// including the short strip at the right edge. Only reads our own pack.
pub(super) fn unpack<'a>(data: &'a [u8], len: usize, scratch: &'a mut [u8; STRIP]) -> &'a [u8] {
    if data.len() == len {
        return data;
    }
    if data[0] == 0 {
        super::rgb::decode(data, &mut scratch[..len]);
        return &scratch[..len];
    }
    let mut input = &data[1..];
    let mut written = 0;
    for _ in 0..data[0] {
        let (&[first, end, r, g, b, a], rest) = input.split_first_chunk::<6>().unwrap();
        let first = usize::from(first) * BLOCK;
        let end = usize::from(end) * BLOCK;
        let (gap, rest) = rest.split_at(first - written);
        scratch[written..first].copy_from_slice(gap);
        scratch[first..end]
            .as_chunks_mut::<4>()
            .0
            .fill([r, g, b, a]);
        written = end;
        input = rest;
    }
    scratch[written..len].copy_from_slice(input);
    &scratch[..len]
}
