//! What operations give, by the definitions of the official semantics (`logic/semantics`). Nothing here is taken
//! from the translator or from what it writes.
//!
//! An integer is its bits here, in a `u128`, whether it has a sign or not.

#![allow(dead_code)]

pub mod bits;
pub mod sha256;
pub mod vectors;

/// The integer of this lane, among integers of this width that lie next to each other.
pub fn lane(bytes: &[u8], width: u32, lane: usize) -> u128 {
    let size = width as usize / 8;
    let mut own = [0; 16];
    own[..size].copy_from_slice(&bytes[lane * size..][..size]);
    u128::from_le_bytes(own)
}

/// Puts an integer in this lane.
pub fn set_lane(bytes: &mut [u8], width: u32, lane: usize, value: u128) {
    let size = width as usize / 8;
    bytes[lane * size..][..size].copy_from_slice(&value.to_le_bytes()[..size]);
}

/// All integers of this width among these bytes.
pub fn lanes(bytes: &[u8], width: u32) -> Vec<u128> {
    let count = bytes.len() * 8 / width as usize;
    (0..count).map(|own| lane(bytes, width, own)).collect()
}
