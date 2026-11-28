//! Job-change decisions: the population crate produces outside offers, the coverage crate decides
//! (wage gain against the value of the coverage at stake: job lock), the population crate applies.

use crate::Market;
use hs_core::ctx::Ctx;
use hs_core::people::People;
use hs_core::rng::{StreamKind, sample};

impl Market {
    /// Evaluate and apply this month's outside job offers.
    pub(crate) fn process_job_offers(&mut self, ctx: &mut Ctx, people: &mut People) {
        let offers = self.life.take_offers();
        if offers.is_empty() {
            return;
        }
        let mut accepted = 0u32;
        for o in offers {
            if self.prm.evaluate_share < 1.0 {
                let mut g = ctx.rng(StreamKind::Decision, o.person.raw(), 0x006a_6f62);
                if sample::uniform(&mut g) >= self.prm.evaluate_share {
                    continue;
                }
            }
            if !people.alive[o.person.idx()] {
                continue;
            }
            let offer = hs_coverage::JobOffer { wage: o.wage_annual, hours: o.hours_per_week, employer: Some(o.employer) };
            let d = self.coverage.evaluate_job_offer(ctx, people, o.person, &offer);
            if d.accept && self.life.apply_job_change(people, &mut self.employers, &o, ctx.month) {
                accepted += 1;
            }
        }
        ctx.sink.add("market.job_offers_accepted", accepted as f64);
    }
}
