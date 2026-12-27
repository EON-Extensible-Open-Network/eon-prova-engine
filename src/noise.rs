// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Noise that is the same in every run of a seed (docs/architecture.md, section 6): xoshiro256++, seeded by
//! `SplitMix64`, both by David Blackman and Sebastiano Vigna, in the public domain; written here from the
//! description. Each stream has a name, so another part in the circuit does not disturb it.

#[derive(Clone, Debug)]
pub(crate) struct Noise([u64; 4]);

fn split_mix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ z >> 31
}

fn fnv1a(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

impl Noise {
    /// `name` is the id of the part, `/`, and what the noise is for.
    pub fn new(mut seed: u64, name: &str) -> Noise {
        let mut state = split_mix(&mut seed) ^ fnv1a(name);
        Noise([(); 4].map(|()| split_mix(&mut state)))
    }

    fn next(&mut self) -> u64 {
        let s = &mut self.0;
        let result = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        result
    }

    /// At least 0 and less than 1, all equally likely.
    pub fn fraction(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The published first values, for the seed 1234567 and for the state 1, 2, 3, 4.
    #[test]
    fn the_generators_give_the_published_values() {
        let mut state = 1_234_567;
        let split = [(); 3].map(|()| split_mix(&mut state));
        let expected = [
            6_457_827_717_110_365_317,
            3_203_168_211_198_807_973,
            9_817_491_932_198_370_423,
        ];
        assert_eq!(split, expected);
        let mut noise = Noise([1, 2, 3, 4]);
        let first = [(); 4].map(|()| noise.next());
        let expected = [
            41_943_041,
            58_720_359,
            3_588_806_011_781_223,
            3_591_011_842_654_386,
        ];
        assert_eq!(first, expected);
        assert_eq!(fnv1a("a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn a_stream_depends_on_the_seed_and_on_its_name_only() {
        let first = |seed, name| Noise::new(seed, name).next();
        assert_eq!(first(1, "uno/mcu/adc"), first(1, "uno/mcu/adc"));
        assert_ne!(first(1, "uno/mcu/adc"), first(2, "uno/mcu/adc"));
        assert_ne!(first(1, "uno/mcu/adc"), first(1, "two/mcu/adc"));
    }
}
