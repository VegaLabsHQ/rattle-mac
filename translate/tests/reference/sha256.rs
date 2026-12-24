//! Four rounds of SHA-256 and four words of its schedule, as in `denotation/src/Sha256.antt`.

fn big_sigma0(x: u32) -> u32 {
    x.rotate_right(2) ^ x.rotate_right(13) ^ x.rotate_right(22)
}

fn big_sigma1(x: u32) -> u32 {
    x.rotate_right(6) ^ x.rotate_right(11) ^ x.rotate_right(25)
}

fn small_sigma0(x: u32) -> u32 {
    x.rotate_right(7) ^ x.rotate_right(18) ^ x >> 3
}

fn small_sigma1(x: u32) -> u32 {
    x.rotate_right(17) ^ x.rotate_right(19) ^ x >> 10
}

fn sum(all: &[u32]) -> u32 {
    all.iter().fold(0, |sum, next| sum.wrapping_add(*next))
}

/// `rounds`, on the variables from a to h. Each word has its round's constant added.
pub fn rounds(mut v: [u32; 8], words: [u32; 4]) -> [u32; 8] {
    for word in words {
        let [a, b, c, d, e, f, g, h] = v;
        let (ch, maj) = (e & f ^ !e & g, a & b ^ a & c ^ b & c);
        let temp1 = sum(&[h, big_sigma1(e), ch, word]);
        let temp2 = sum(&[big_sigma0(a), maj]);
        v = [sum(&[temp1, temp2]), a, b, c, sum(&[d, temp1]), e, f, g];
    }
    v
}

/// `schedule`: the four words that follow sixteen.
pub fn schedule(w: [u32; 16]) -> [u32; 4] {
    let next = |w2, w7, w15, w16| sum(&[small_sigma1(w2), w7, small_sigma0(w15), w16]);
    let first = next(w[14], w[9], w[1], w[0]);
    let second = next(w[15], w[10], w[2], w[1]);
    [
        first,
        second,
        next(first, w[11], w[3], w[2]),
        next(second, w[12], w[4], w[3]),
    ]
}

/// The first example of FIPS 180-4, whose digest is known, by these steps alone.
#[test]
fn a_known_digest() {
    // The first bits of the square and the cube roots of the first primes.
    let primes: Vec<u64> = (2..)
        .filter(|n| (2..*n).all(|d| n % d != 0))
        .take(64)
        .collect();
    let root = |prime: u64, power: u32| {
        // The largest number whose power is at most the prime, with 32 bits after the point.
        let (mut low, mut high) = (0u128, 1 << 37);
        while high - low > 1 {
            let middle = (low + high) / 2;
            let wanted = u128::from(prime) << (32 * power);
            if middle.pow(power) <= wanted {
                low = middle;
            } else {
                high = middle;
            }
        }
        low as u32
    };
    let start: Vec<u32> = primes[..8].iter().map(|prime| root(*prime, 2)).collect();
    let start: [u32; 8] = start.try_into().unwrap();
    let mut words = vec![0x6162_6380];
    words.resize(15, 0);
    words.push(24);
    while words.len() < 64 {
        let last: [u32; 16] = words[words.len() - 16..].try_into().unwrap();
        words.extend(schedule(last));
    }
    let mut state = start;
    for (words, primes) in words.chunks(4).zip(primes.chunks(4)) {
        let with_constant = |lane: usize| words[lane].wrapping_add(root(primes[lane], 3));
        state = rounds(state, [0, 1, 2, 3].map(with_constant));
    }
    let digest: Vec<String> = start
        .iter()
        .zip(state)
        .map(|(a, b)| format!("{:08x}", a.wrapping_add(b)))
        .collect();
    assert_eq!(
        digest.concat(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
