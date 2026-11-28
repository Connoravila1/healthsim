//! Keyed uniform draws.
//!
//! A [`Draws`] is a lazily built `Health` stream for one `(person, month,
//! salt)`. `u(k)` returns the `k`-th uniform of that stream **by position**,
//! not by order of calls, so a decision's uniform is a pure function of
//! `(seed, person, month, salt, k)`: whatever happens elsewhere (a different
//! care outcome, a different set of conditions to evaluate) cannot move it.
//! That is the common-random-numbers guarantee the model relies on.

use crate::common::Clock;
use hs_core::ids::PersonId;
use hs_core::rng::{RunSeeds, StreamKind, StreamRng, sample};

/// Lazily generated positional uniforms of one `(person, month, salt)` stream.
pub struct Draws {
    seeds: RunSeeds,
    id: PersonId,
    period: u32,
    salt: u32,
    kind: StreamKind,
    rng: Option<StreamRng>,
    block: u32,
    buf: [f64; 8],
}

impl Draws {
    /// Draws for `(person, clk.month, salt)`. Nothing is computed until `u` is called.
    #[inline]
    pub fn new(clk: &Clock, id: PersonId, salt: u32) -> Draws {
        Draws::at(clk, id, clk.month.0, salt)
    }

    /// Draws for an explicit period.
    #[inline]
    pub fn at(clk: &Clock, id: PersonId, period: u32, salt: u32) -> Draws {
        Draws { seeds: clk.seeds, id, period, salt, kind: StreamKind::Health, rng: None, block: u32::MAX, buf: [0.0; 8] }
    }

    /// Draws from the `Population` stream (initial synthesis), period 0.
    #[inline]
    pub fn population(clk: &Clock, id: PersonId, salt: u32) -> Draws {
        let mut d = Draws::at(clk, id, 0, salt);
        d.kind = StreamKind::Population;
        d
    }

    /// The `k`-th uniform in `[0, 1)` of the stream.
    #[inline]
    pub fn u(&mut self, k: u32) -> f64 {
        let b = k / 8;
        if self.block != b {
            if self.rng.is_none() {
                self.rng = Some(self.seeds.stream(self.kind, self.id.raw(), self.period, self.salt));
            }
            let r = self.rng.as_mut().expect("just set");
            r.set_word_pos(b as u128 * 16);
            for x in self.buf.iter_mut() {
                *x = sample::uniform(r);
            }
            self.block = b;
        }
        self.buf[(k % 8) as usize]
    }

    /// `true` with probability `p` using the `k`-th uniform.
    #[inline]
    pub fn hit(&mut self, k: u32, p: f32) -> bool {
        p > 0.0 && (self.u(k) as f32) < p
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs_core::rng::RunSeeds;
    use hs_core::units::Month;

    #[test]
    fn positional_and_order_independent() {
        let clk = Clock { seeds: RunSeeds::new(5, "a"), month: Month(7) };
        let mut a = Draws::new(&clk, PersonId(3), 4);
        let forward: Vec<f64> = (0..20).map(|k| a.u(k)).collect();
        let mut b = Draws::new(&clk, PersonId(3), 4);
        let mut backward = vec![0.0; 20];
        for k in (0..20).rev() {
            backward[k as usize] = b.u(k);
        }
        assert_eq!(forward, backward);
        assert!(forward.iter().all(|x| (0.0..1.0).contains(x)));
        // Same across scenarios (CRN), different across salts and persons.
        let other = Clock { seeds: RunSeeds::new(5, "b"), month: Month(7) };
        assert_eq!(Draws::new(&other, PersonId(3), 4).u(11), forward[11]);
        assert_ne!(Draws::new(&clk, PersonId(3), 5).u(11), forward[11]);
        assert_ne!(Draws::new(&clk, PersonId(4), 4).u(11), forward[11]);
        // Distinct positions give distinct values.
        assert_ne!(forward[0], forward[1]);
    }
}
