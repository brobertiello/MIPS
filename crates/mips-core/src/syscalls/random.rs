//! Random-number services 40–44.
//!
//! MARS keeps one `java.util.Random` per generator id. We implement the same
//! 48-bit linear congruential generator bit for bit, so a program that seeds
//! a generator with syscall 40 prints exactly the numbers it prints in MARS.
//! A generator used without being seeded is seeded from
//! `config.random_seed` (mixed with the id) when set — reproducible runs — or
//! else from clock entropy captured when the syscall state was created.
//! Generators live in [`SysState`](super::SysState), so step-back restores them.

use super::{A0, A1, SysResult, SyscallOutcome};
use crate::exceptions::{Exception, ExceptionCause};
use crate::history::StepRecord;
use crate::machine::Machine;

/// Bit-exact implementation of `java.util.Random`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaRandom {
    seed: u64,
}

impl JavaRandom {
    const MULTIPLIER: u64 = 0x5_DEEC_E66D;
    const ADDEND: u64 = 0xB;
    const MASK: u64 = (1 << 48) - 1;

    /// Equivalent to `new java.util.Random(seed)`.
    pub fn new(seed: i64) -> Self {
        Self { seed: (seed as u64 ^ Self::MULTIPLIER) & Self::MASK }
    }

    /// `Random.next(bits)`: the top `bits` bits of the next 48-bit state.
    fn next(&mut self, bits: u32) -> i32 {
        self.seed = self.seed.wrapping_mul(Self::MULTIPLIER).wrapping_add(Self::ADDEND) & Self::MASK;
        (self.seed >> (48 - bits)) as u32 as i32
    }

    /// `Random.nextInt()`: any 32-bit value.
    pub fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    /// `Random.nextInt(bound)`: uniform in `[0, bound)`. `bound` must be positive.
    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        debug_assert!(bound > 0);
        let mut r = self.next(31);
        let m = bound - 1;
        if bound & m == 0 {
            // Power of two: take the high bits.
            return ((bound as i64 * r as i64) >> 31) as i32;
        }
        let mut u = r;
        loop {
            r = u % bound;
            // Reject values from the final, incomplete block (int overflow is intended).
            if u.wrapping_sub(r).wrapping_add(m) >= 0 {
                return r;
            }
            u = self.next(31);
        }
    }

    /// `Random.nextFloat()`: uniform in `[0, 1)` with 24 random bits.
    pub fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1u32 << 24) as f32
    }

    /// `Random.nextDouble()`: uniform in `[0, 1)` with 53 random bits.
    pub fn next_double(&mut self) -> f64 {
        let hi = (self.next(26) as i64) << 27;
        let lo = self.next(27) as i64;
        (hi + lo) as f64 * (1.0 / (1u64 << 53) as f64)
    }
}

/// SplitMix64 finaliser: a good 64-bit mixing function.
pub fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Seed for an unseeded generator `id`, derived from a base seed.
pub fn derive_seed(base: u64, id: u32) -> i64 {
    mix64(base ^ mix64(id as u64 ^ 0xA076_1D64_78BD_642F)) as i64
}

/// Entropy for clock-seeded generators: the time, plus a counter so that two
/// states created in the same instant still differ.
pub fn clock_entropy() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    mix64(nanos ^ mix64(COUNTER.fetch_add(1, Ordering::Relaxed)))
}

/// The generator selected by `$a0`, created on first use. Records the syscall
/// state for undo first.
fn generator<'m>(m: &'m mut Machine, rec: &mut StepRecord) -> &'m mut JavaRandom {
    rec.note_sys(&m.sys);
    let id = m.cpu.reg(A0);
    let seed = m.config.random_seed;
    m.sys.generator(id, seed)
}

/// Syscall 40: seed generator `$a0` with `$a1` (like `new Random($a1)` in MARS).
pub fn set_seed(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    rec.note_sys(&m.sys);
    let id = m.cpu.reg(A0);
    let seed = m.cpu.reg(A1) as i32 as i64;
    m.sys.set_generator(id, JavaRandom::new(seed));
    Ok(SyscallOutcome::Continue)
}

/// Syscall 41: `$a0` = next random 32-bit integer from generator `$a0`.
pub fn random_int(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let v = generator(m, rec).next_int();
    m.cpu.set_reg(A0, v as u32);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 42: `$a0` = random integer in `[0, $a1)` from generator `$a0`.
pub fn random_int_range(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let bound = m.cpu.reg(A1) as i32;
    if bound <= 0 {
        return Err(Exception::new(
            ExceptionCause::Syscall,
            format!(
                "random_int_range: the upper bound in $a1 must be positive (got {bound}); \
                 the result is a number from 0 to $a1 - 1"
            ),
        ));
    }
    let v = generator(m, rec).next_int_bounded(bound);
    m.cpu.set_reg(A0, v as u32);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 43: `$f0` = random float in `[0, 1)` from generator `$a0`.
pub fn random_float(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let v = generator(m, rec).next_float();
    m.cpu.set_f32(0, v);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 44: `$f0/$f1` = random double in `[0, 1)` from generator `$a0`.
pub fn random_double(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let v = generator(m, rec).next_double();
    m.cpu.set_f64(0, v);
    Ok(SyscallOutcome::Continue)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_java_util_random() {
        // Reference values from the JDK.
        assert_eq!(JavaRandom::new(42).next_int(), -1170105035);
        assert_eq!(JavaRandom::new(0).next_int(), -1155484576);
        assert_eq!(JavaRandom::new(42).next_double(), 0.7275636800328681);
        assert_eq!(JavaRandom::new(42).next_float(), 0.7275637);
        let mut r = JavaRandom::new(42);
        assert_eq!([r.next_int(), r.next_int()], [-1170105035, 234785527]);
    }

    #[test]
    fn bounded_values_stay_in_range() {
        let mut r = JavaRandom::new(7);
        for bound in [1, 2, 3, 6, 10, 16, 100, 1 << 20, 1_000_000_007, i32::MAX] {
            for _ in 0..500 {
                let v = r.next_int_bounded(bound);
                assert!((0..bound).contains(&v), "{v} not in [0, {bound})");
            }
        }
        // A bound of 1 always yields 0.
        assert_eq!(r.next_int_bounded(1), 0);
    }

    #[test]
    fn bounded_values_cover_the_range() {
        let mut r = JavaRandom::new(123);
        let mut seen = [false; 6];
        for _ in 0..200 {
            seen[r.next_int_bounded(6) as usize] = true;
        }
        assert!(seen.iter().all(|&s| s), "every die face appears");
    }

    #[test]
    fn unit_interval() {
        let mut r = JavaRandom::new(-5);
        for _ in 0..1000 {
            let f = r.next_float();
            assert!((0.0..1.0).contains(&f));
            let d = r.next_double();
            assert!((0.0..1.0).contains(&d));
        }
    }

    #[test]
    fn seeds_differ_by_id() {
        assert_ne!(derive_seed(1, 0), derive_seed(1, 1));
        assert_ne!(derive_seed(1, 0), derive_seed(2, 0));
        assert_eq!(derive_seed(99, 3), derive_seed(99, 3));
        assert_ne!(clock_entropy(), clock_entropy());
    }
}
