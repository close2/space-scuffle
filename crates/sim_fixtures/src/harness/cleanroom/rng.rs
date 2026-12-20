//! The prototype's seeded generator, `mulberry32`, ported bit for bit.
//!
//! # Responsibility
//! [`Mulberry32`] reproduces `rng(seed)` of `tools/prototypes/movement/scenarios.js`: the same
//! 32-bit state, the same integer mixing and the same output `u32 / 2^32` as an `f64`, so a scene
//! drawn from a seed in Rust has exactly the parameters the prototype draws (plan
//! `2026-12-20-cleanroom-movement` §9.3: the validation draws are ported bit-exactly). The
//! drawing helpers [`Mulberry32::uniform`], [`Mulberry32::int`] and [`Mulberry32::pick`] are
//! `run.js`'s `U`, `I` and `pick` inside `held(seed, k)`.
//!
//! # How it fits
//! The scene builders ([`super::scenes`]) jitter spawn positions with it and the development and
//! validation sets ([`super::sets`]) draw their parameters with it. It is test support only; the
//! simulation's randomness is the world's own `ChaCha8Rng`.
//!
//! # Invariants
//! - The state arithmetic is wrapping `u32`/`i32` arithmetic exactly as JavaScript's `| 0`,
//!   `>>> 0` and `Math.imul` compute it.
//! - The `f64` helpers use only operations IEEE 754 rounds identically everywhere (`+`, `-`, `*`,
//!   `/` and `floor`), so their values equal the prototype's to the bit.

/// The prototype's `rng(seed)`: a `mulberry32` generator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mulberry32 {
    /// The 32-bit state (`a` in the prototype).
    state: u32,
}

impl Mulberry32 {
    /// The generator of `seed`; the prototype reads the seed as `seed >>> 0`, so a seed is taken
    /// modulo 2^32.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        // The prototype's `seed >>> 0` keeps the low 32 bits.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the prototype's `seed >>> 0` keeps exactly the low 32 bits"
        )]
        let state = seed as u32;
        Self { state }
    }

    /// The next raw output, `0 ..= u32::MAX` (the prototype's value times 2^32).
    pub fn next_u32(&mut self) -> u32 {
        self.state = self.state.wrapping_add(0x6D2B_79F5);
        let a = self.state;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(0x3D | t)) ^ t;
        t ^ (t >> 14)
    }

    /// The next value in `[0, 1)`: the prototype's `R()`.
    pub fn next_f64(&mut self) -> f64 {
        f64::from(self.next_u32()) / 4_294_967_296.0
    }

    /// `run.js`'s `U(a, b)`: `a + (b - a) * R()`.
    pub fn uniform(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next_f64()
    }

    /// `run.js`'s `I(a, b)`: `floor(U(a, b + 1))`, an integer in `a ..= b`.
    pub fn int(&mut self, a: i64, b: i64) -> i64 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "the prototype's bounds are below 2^53, exact in f64"
        )]
        let (low, high) = (a as f64, (b + 1) as f64);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "floor of a value in [a, b + 1), which is an integer in a ..= b"
        )]
        let value = self.uniform(low, high).floor() as i64;
        value
    }

    /// `run.js`'s `pick(list)`: `list[I(0, list.length - 1)]`; `None` for an empty list.
    pub fn pick<'a, T>(&mut self, list: &'a [T]) -> Option<&'a T> {
        let last = i64::try_from(list.len()).ok()?.checked_sub(1)?;
        let index = usize::try_from(self.int(0, last)).ok()?;
        list.get(index)
    }

    /// The prototype's spawn jitter `(R() - .5) * 0.1`, world units.
    pub fn jitter(&mut self) -> f64 {
        (self.next_f64() - 0.5) * 0.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values printed on Node.js v20.19.2 by
    /// `node -e "const {rng}=require('./scenarios.js'); const R=rng(s); R()*4294967296 ..."`
    /// in `tools/prototypes/movement/` (2026-12-20); committed, never recomputed by a node call.
    const EXPECTED: [(u64, [u32; 5]); 5] = [
        (
            1,
            [
                2_693_262_067,
                11_749_833,
                2_265_367_787,
                4_213_581_821,
                4_159_151_403,
            ],
        ),
        (
            5,
            [
                2_962_560_684,
                3_318_907_087,
                943_874_942,
                2_676_532_661,
                365_661_495,
            ],
        ),
        (
            20_261_219,
            [
                3_076_533_518,
                672_413_146,
                1_780_312_709,
                3_539_513_757,
                4_168_125_697,
            ],
        ),
        (
            0,
            [
                1_144_304_738,
                1_416_247,
                958_946_056,
                627_933_444,
                2_007_157_716,
            ],
        ),
        (
            4_294_967_295,
            [
                3_850_105_811,
                813_802_916,
                3_073_704_848,
                4_054_706_436,
                3_630_262_831,
            ],
        ),
    ];

    #[test]
    fn matches_the_prototype_bit_for_bit() {
        for (seed, values) in EXPECTED {
            let mut rng = Mulberry32::new(seed);
            for value in values {
                assert_eq!(rng.next_u32(), value, "seed {seed}");
            }
        }
    }

    #[test]
    fn a_seed_is_taken_modulo_two_to_the_thirty_two() {
        let mut wide = Mulberry32::new((1 << 32) + 5);
        let mut narrow = Mulberry32::new(5);
        for _ in 0..8 {
            assert_eq!(wide.next_u32(), narrow.next_u32());
        }
    }

    #[test]
    fn unit_interval_and_integer_draws_stay_in_bounds() {
        let mut rng = Mulberry32::new(77);
        for _ in 0..10_000 {
            let r = rng.next_f64();
            assert!((0.0..1.0).contains(&r));
            let i = rng.int(2, 7);
            assert!((2..=7).contains(&i));
        }
    }

    #[test]
    fn pick_of_an_empty_list_is_none() {
        let mut rng = Mulberry32::new(1);
        let empty: [u8; 0] = [];
        assert_eq!(rng.pick(&empty), None);
        assert_eq!(rng.pick(&[9]), Some(&9));
    }
}
