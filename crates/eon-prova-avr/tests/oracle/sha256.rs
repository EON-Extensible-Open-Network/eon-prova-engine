// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! SHA-256 (FIPS 180-4), to tell whether a program is the one that was recorded.

/// The first 32 bits behind the point of the square root (`power` 2) or cube root (3) of `n`.
fn root(n: u32, power: u32) -> u32 {
    // The largest r with r^power <= n * 2^(32 * power).
    let target = u128::from(n) << (32 * power);
    let mut root = 0_u128;
    for bit in (0..37).rev() {
        let larger = root | 1 << bit;
        if larger.pow(power) <= target {
            root = larger;
        }
    }
    root as u32
}

pub fn sha256(message: &[u8]) -> String {
    let is_prime = |n: &u32| (2..*n).all(|d| !n.is_multiple_of(d));
    let primes: Vec<u32> = (2..).filter(is_prime).take(64).collect();
    let constants: Vec<u32> = primes.iter().map(|&p| root(p, 3)).collect();
    let mut state: Vec<u32> = primes[..8].iter().map(|&p| root(p, 2)).collect();
    let mut padded = message.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend((message.len() as u64 * 8).to_be_bytes());

    for block in padded.as_chunks::<64>().0 {
        let words = block.as_chunks().0.iter();
        let mut w: Vec<u32> = words.map(|&bytes| u32::from_be_bytes(bytes)).collect();
        for i in 16..64 {
            let (a, b) = (w[i - 15], w[i - 2]);
            let a = a.rotate_right(7) ^ a.rotate_right(18) ^ a >> 3;
            let b = b.rotate_right(17) ^ b.rotate_right(19) ^ b >> 10;
            let sum = w[i - 16].wrapping_add(a).wrapping_add(w[i - 7]);
            w.push(sum.wrapping_add(b));
        }
        let mut s = state.clone();
        for (word, constant) in w.iter().zip(&constants) {
            let (a, e) = (s[0], s[4]);
            let first = (e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
                .wrapping_add(e & s[5] ^ !e & s[6])
                .wrapping_add(s[7])
                .wrapping_add(*constant)
                .wrapping_add(*word);
            let second = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
                .wrapping_add(a & s[1] ^ a & s[2] ^ s[1] & s[2]);
            s.rotate_right(1);
            s[0] = first.wrapping_add(second);
            s[4] = s[4].wrapping_add(first);
        }
        for (old, new) in state.iter_mut().zip(s) {
            *old = old.wrapping_add(new);
        }
    }
    let words: Vec<String> = state.iter().map(|word| format!("{word:08x}")).collect();
    words.concat()
}

#[test]
fn hashes_the_examples_of_the_standard() {
    let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let two_blocks = "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1";
    assert_eq!(sha256(b""), empty);
    assert_eq!(sha256(b"abc"), abc);
    let message = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    assert_eq!(sha256(message), two_blocks);
}
