//! SHA-256, as FIPS 180-4 defines it.

use std::fmt::Write;
use std::io::{self, Read};

const BLOCK_BYTES: usize = 64;

/// How much is read at once, which is a number of whole blocks.
const PART_BYTES: usize = 1 << 20;

/// The first 32 bits of the fractional parts of the cube roots of the first 64 primes (section 4.2.2).
const ROUND_CONSTANTS: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// The first 32 bits of the fractional parts of the square roots of the first 8 primes (section 5.3.3).
const START: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// The SHA-256 of some bytes.
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    finish(START, bytes, bytes.len() as u64)
}

/// The SHA-256 of all that can be read, as text. Only a small part of it is in memory at once.
pub fn hex_of(mut reader: impl Read) -> io::Result<String> {
    let (mut state, mut length, mut part) = (START, 0, Vec::new());
    loop {
        part.clear();
        let whole = reader
            .by_ref()
            .take(PART_BYTES as u64)
            .read_to_end(&mut part)?;
        length += whole as u64;
        if whole < PART_BYTES {
            return Ok(text_of(finish(state, &part, length)));
        }
        add_blocks(&mut state, part.as_chunks().0);
    }
}

/// The hash of something of this length that ends with these bytes, given the state after all before them.
fn finish(mut state: [u32; 8], bytes: &[u8], whole: u64) -> [u8; 32] {
    let (blocks, rest) = bytes.as_chunks::<BLOCK_BYTES>();
    add_blocks(&mut state, blocks);
    // The rest, a bit that is set, zeros, and the number of bits. That takes one block or two.
    let mut last = [0; 2 * BLOCK_BYTES];
    last[..rest.len()].copy_from_slice(rest);
    last[rest.len()] = 0x80;
    let length = (rest.len() + 1 + size_of::<u64>()).next_multiple_of(BLOCK_BYTES);
    let bits = whole.wrapping_mul(8);
    last[length - size_of::<u64>()..length].copy_from_slice(&bits.to_be_bytes());
    add_blocks(&mut state, last[..length].as_chunks().0);
    let mut out = [0; 32];
    for (word, own) in out.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        *word = own.to_be_bytes();
    }
    out
}

/// The SHA-256 of some bytes, as text.
pub fn hex(bytes: &[u8]) -> String {
    text_of(sha256(bytes))
}

fn text_of(hash: [u8; 32]) -> String {
    let mut out = String::new();
    for byte in hash {
        write!(out, "{byte:02x}").expect("a string takes any text");
    }
    out
}

/// Section 6.2.2, for each block in turn.
fn add_blocks(state: &mut [u32; 8], blocks: &[[u8; BLOCK_BYTES]]) {
    #[cfg(all(target_arch = "aarch64", target_feature = "sha2"))]
    // SAFETY: this is only compiled for processors that have these instructions.
    unsafe {
        processor::add_blocks(state, blocks);
    }
    #[cfg(not(all(target_arch = "aarch64", target_feature = "sha2")))]
    blocks.iter().for_each(|block| add_block(state, block));
}

/// The same with the instructions that a processor has for it. They take a tenth of the time, and `vrc` hashes
/// 80 MB of compiler whenever it starts.
#[cfg(all(target_arch = "aarch64", target_feature = "sha2"))]
mod processor {
    use super::{BLOCK_BYTES, ROUND_CONSTANTS};
    use std::arch::aarch64::{
        uint32x4_t, vaddq_u32, vcombine_u64, vcreate_u64, vgetq_lane_u64, vreinterpretq_u8_u64,
        vreinterpretq_u32_u8, vreinterpretq_u32_u64, vreinterpretq_u64_u32, vrev32q_u8,
        vsha256h2q_u32, vsha256hq_u32, vsha256su0q_u32, vsha256su1q_u32,
    };

    /// Four words, of which each half holds two. The first is in its low bits.
    #[target_feature(enable = "neon")]
    fn words([low, high]: [u64; 2]) -> uint32x4_t {
        vreinterpretq_u32_u64(vcombine_u64(vcreate_u64(low), vcreate_u64(high)))
    }

    #[target_feature(enable = "neon")]
    fn of_state(state: &[u32]) -> uint32x4_t {
        let pair = |at: usize| u64::from(state[at]) | u64::from(state[at + 1]) << 32;
        words([pair(0), pair(2)])
    }

    #[target_feature(enable = "neon,sha2")]
    pub(super) fn add_blocks(state: &mut [u32; 8], blocks: &[[u8; BLOCK_BYTES]]) {
        let (mut first, mut second) = (of_state(&state[..4]), of_state(&state[4..]));
        for block in blocks {
            let (first_before, second_before) = (first, second);
            let mut schedule = [first; 4];
            for (own, bytes) in schedule.iter_mut().zip(block.as_chunks::<16>().0) {
                let halves = bytes.as_chunks::<8>().0;
                let own_words = words([0, 1].map(|half| u64::from_le_bytes(halves[half])));
                let bytes = vreinterpretq_u8_u64(vreinterpretq_u64_u32(own_words));
                *own = vreinterpretq_u32_u8(vrev32q_u8(bytes));
            }
            for (step, constants) in ROUND_CONSTANTS.as_chunks::<4>().0.iter().enumerate() {
                let sums = vaddq_u32(schedule[step % 4], of_state(constants));
                let before = first;
                first = vsha256hq_u32(first, second, sums);
                second = vsha256h2q_u32(second, before, sums);
                // The four words that come 16 after those that were just used. The last ones aren't used.
                let [a, b, c, d] = [0, 1, 2, 3].map(|more| schedule[(step + more) % 4]);
                schedule[step % 4] = vsha256su1q_u32(vsha256su0q_u32(a, b), c, d);
            }
            first = vaddq_u32(first, first_before);
            second = vaddq_u32(second, second_before);
        }
        for (own, four) in state.as_chunks_mut::<4>().0.iter_mut().zip([first, second]) {
            let halves = vreinterpretq_u64_u32(four);
            let halves = [vgetq_lane_u64::<0>(halves), vgetq_lane_u64::<1>(halves)];
            *own = [0, 1, 2, 3].map(|at: usize| (halves[at / 2] >> (32 * (at % 2))) as u32);
        }
    }
}

/// The same for one block, on any processor.
#[cfg(any(test, not(all(target_arch = "aarch64", target_feature = "sha2"))))]
fn add_block(state: &mut [u32; 8], block: &[u8; BLOCK_BYTES]) {
    let mut schedule = [0; 64];
    for (word, bytes) in schedule.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_be_bytes(*bytes);
    }
    for t in 16..64 {
        let (early, late) = (schedule[t - 15], schedule[t - 2]);
        let early = early.rotate_right(7) ^ early.rotate_right(18) ^ early >> 3;
        let late = late.rotate_right(17) ^ late.rotate_right(19) ^ late >> 10;
        schedule[t] = schedule[t - 16]
            .wrapping_add(early)
            .wrapping_add(schedule[t - 7])
            .wrapping_add(late);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (constant, word) in ROUND_CONSTANTS.iter().zip(schedule) {
        let of_e = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choice = e & f ^ !e & g;
        let first = h
            .wrapping_add(of_e)
            .wrapping_add(choice)
            .wrapping_add(*constant)
            .wrapping_add(word);
        let of_a = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = a & b ^ a & c ^ b & c;
        let second = of_a.wrapping_add(majority);
        (h, g, f, e) = (g, f, e, d.wrapping_add(first));
        (d, c, b, a) = (c, b, a, first.wrapping_add(second));
    }
    for (own, add) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *own = own.wrapping_add(add);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A build for this computer uses only one of the two, and a build for another one may use the other.
    #[test]
    fn both_ways_to_add_blocks_give_the_same() {
        let bytes: Vec<u8> = (0..100 * BLOCK_BYTES as u64)
            .map(|at| (at.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40) as u8)
            .collect();
        let blocks = bytes.as_chunks::<BLOCK_BYTES>().0;
        for count in [0, 1, 2, 3, blocks.len()] {
            let (mut fast, mut plain) = (START, START);
            add_blocks(&mut fast, &blocks[..count]);
            blocks[..count]
                .iter()
                .for_each(|block| add_block(&mut plain, block));
            assert_eq!(fast, plain, "{count} blocks");
        }
    }
}
