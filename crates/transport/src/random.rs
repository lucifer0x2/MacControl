//! Randomness: secrets from the system, and a small generator for choices
//! that only need to be unpredictable to a NAT.

use ring::rand::{SecureRandom, SystemRandom};

/// Fills `out` from the system's secure generator.
pub fn fill(out: &mut [u8]) {
    SystemRandom::new().fill(out).expect("the system random generator works");
}

pub fn bytes<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    fill(&mut out);
    out
}

/// SplitMix64, seeded from the system.
pub struct Quick(u64);

impl Quick {
    pub fn new() -> Quick {
        Quick(u64::from_le_bytes(bytes()))
    }

    #[cfg(test)]
    pub fn seeded(seed: u64) -> Quick {
        Quick(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// `count` distinct values from `low..=high`, in random order (all of them
    /// if the range holds fewer).
    pub fn sample(&mut self, low: u16, high: u16, count: usize) -> Vec<u16> {
        let mut all: Vec<u16> = (low..=high).collect();
        let count = count.min(all.len());
        for i in 0..count {
            let j = i + (self.next() % (all.len() - i) as u64) as usize;
            all.swap(i, j);
        }
        all.truncate(count);
        all
    }
}

impl Default for Quick {
    fn default() -> Self {
        Quick::new()
    }
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_is_distinct_and_inside_the_range() {
        let ports = Quick::seeded(1).sample(1024, 65535, 2048);
        assert_eq!(ports.len(), 2048);
        assert!(ports.iter().all(|p| *p >= 1024));
        let mut sorted = ports.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 2048);
        assert_ne!(ports, sorted, "the order is shuffled");
    }

    #[test]
    fn a_small_range_is_returned_whole() {
        let mut ports = Quick::seeded(2).sample(10, 13, 100);
        ports.sort_unstable();
        assert_eq!(ports, vec![10, 11, 12, 13]);
    }

    #[test]
    fn hex_round_trips_and_rejects_bad_input() {
        let value: [u8; 4] = [0, 1, 0xab, 0xff];
        assert_eq!(to_hex(&value), "0001abff");
        assert_eq!(from_hex::<4>("0001abff"), Some(value));
        assert_eq!(from_hex::<4>("0001abf"), None);
        assert_eq!(from_hex::<4>("0001abzz"), None);
    }
}
