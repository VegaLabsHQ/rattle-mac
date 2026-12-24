//! Operations that move lanes, as in `denotation/src/Vectors.antt`. A lane is its bits here.

/// `shuffled`: the lanes with these numbers of one vector and then another.
pub fn shuffled(a: &[u128], b: &[u128], indices: &[u128]) -> Vec<u128> {
    let both: Vec<u128> = a.iter().chain(b).copied().collect();
    indices.iter().map(|index| both[*index as usize]).collect()
}

/// `swizzle`: what each index picks from the table, or from the block of it that the index's own lane is in. Past
/// the end it is 0.
pub fn swizzled(block: Option<usize>, table: &[u128], indices: &[u128]) -> Vec<u128> {
    let pick = |(lane, index): (usize, &u128)| {
        let entries = match block {
            Some(size) => &table[lane / size * size..][..size],
            None => table,
        };
        let index = usize::try_from(*index).unwrap_or(usize::MAX);
        entries.get(index).copied().unwrap_or(0)
    };
    indices.iter().enumerate().map(pick).collect()
}

/// `loads`, of lanes that have this many bytes: each active lane from its place in memory, and the others from the
/// fallback.
pub fn loaded(
    memory: &[u8],
    size: usize,
    is_active: &[bool],
    places: &[i64],
    fallback: &[u8],
) -> Vec<u8> {
    let mut all = fallback.to_vec();
    for (lane, own) in all.chunks_mut(size).enumerate() {
        if is_active[lane] {
            let at = usize::try_from(places[lane]).unwrap();
            own.copy_from_slice(&memory[at..][..size]);
        }
    }
    all
}

/// `stores`: what is in memory once the active lanes are written, from the first up.
pub fn stored(
    memory: &[u8],
    size: usize,
    is_active: &[bool],
    places: &[i64],
    source: &[u8],
) -> Vec<u8> {
    let mut all = memory.to_vec();
    for (lane, own) in source.chunks(size).enumerate() {
        if is_active[lane] {
            let at = usize::try_from(places[lane]).unwrap();
            all[at..][..size].copy_from_slice(own);
        }
    }
    all
}

#[test]
fn known_lanes() {
    // These are from `compiler/interpreter/tests/src/vectors.rt`.
    let (a, b, indices) = ([1, 200, 3, 7], [6, 100, 5, 8], [0, 4, 1, 7]);
    assert_eq!(shuffled(&a, &b, &indices), [1, 6, 200, 8]);
    assert_eq!(shuffled(&a, &b, &[7, 0, 0, 5]), [8, 1, 1, 100]);
    assert_eq!(swizzled(None, &a, &indices), [1, 0, 200, 0]);
    assert_eq!(swizzled(Some(2), &a, &indices), [1, 0, 7, 0]);
    let (is_active, places) = ([true, true, true, false], [5, 0, 5, 100]);
    let memory = stored(&[0; 8], 1, &is_active, &places, &[1, 200, 3, 7]);
    assert_eq!(memory, [200, 0, 0, 0, 0, 3, 0, 0]);
    let back = loaded(&memory, 1, &is_active, &places, &[9; 4]);
    assert_eq!(back, [3, 200, 3, 9]);
}
