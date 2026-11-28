//! The annual step: indices, repricing, employer decisions, product search, donations and open enrollment.
//!
//! Order within the annual month (delivery has already run its own annual step): refresh the delivery snapshot and
//! price indices; close the year's books; reprice products from experience; equalize risk; compute the
//! premium benchmark; employer decisions; product search; donations to charity pools; public program
//! re-determination and open enrollment for everyone.

use crate::Coverage;
use crate::choice::Occasion;
use crate::product::{Segment, pays_bills};
use crate::state::Source;
use hs_core::care::ServiceLine;
use hs_core::ctx::Ctx;
use hs_core::ids::{PersonId, RegionId};
use hs_core::people::People;
use hs_core::units::Money;
use hs_market_api::{DeliveryView, Enterprises, PayerKey};

impl Coverage {
    pub(crate) fn annual_impl(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises, delivery: &dyn DeliveryView) {
        self.sync_policy(ctx);
        self.grow_tables(people);
        let m = *ctx.macro_state();
        // Indices: market prices follow the medical price inflation of the year just ended; schedules lag.
        self.price_level *= 1.0 + m.medical_price_inflation;
        self.cpi_level *= 1.0 + m.cpi_inflation;
        self.drag_level *= 1.0 - self.p.sched_update_drag;
        self.trend = 1.0 + m.medical_price_inflation + self.p.cost_age_growth * 0.0;
        self.update_squeeze(ctx);
        self.register_enterprises(ents, ctx.month);
        self.update_snapshot(delivery);
        self.close_books(ctx, ents);
        self.reprice_all(ctx, ents);
        self.risk_equalize(ctx);
        self.compute_benchmark();
        let first = !self.started_employers;
        self.started_employers = true;
        self.employers_annual(ctx, people, ents, first && false);
        self.search_all(ctx, people, ents);
        self.donations(ctx, people, ents);
        self.open_enrollment(ctx, people, ents);
        self.stat_year = crate::Stats::default();
    }

    /// Read what delivery charges, by region and service (private market), for price indices and surprise-billing benchmarks.
    pub(crate) fn update_snapshot(&mut self, delivery: &dyn DeliveryView) {
        let s = ServiceLine::COUNT;
        let n = self.n_regions;
        self.snap.private_unit.resize(n * s, Money::ZERO);
        self.snap.util.resize(n * s, 0.0);
        let mut rel = vec![0.0f64; n];
        let mut counted = vec![0u32; n];
        for r in 0..n {
            for (k, svc) in ServiceLine::ALL.iter().enumerate() {
                let price = delivery.regional_unit_price(RegionId(r as u8), *svc, PayerKey::Cash);
                self.snap.private_unit[r * s + k] = price;
                self.snap.util[r * s + k] = delivery.utilization(RegionId(r as u8), *svc);
                if price > Money::ZERO {
                    rel[r] += price.dollars() / self.p.sched_medicare[k].max(1.0);
                    counted[r] += 1;
                }
            }
        }
        // Premium index by region: the delivery price level relative to the average region, blended with the structural draw.
        let means: Vec<f64> = (0..n).map(|r| if counted[r] > 0 { rel[r] / counted[r] as f64 } else { 0.0 }).collect();
        let avg = means.iter().filter(|v| **v > 0.0).sum::<f64>() / means.iter().filter(|v| **v > 0.0).count().max(1) as f64;
        if avg > 0.0 {
            for r in 0..n {
                if means[r] > 0.0 {
                    let observed = means[r] / avg;
                    self.snap.price_rel[r] = 0.5 * self.structural_price[r] + 0.5 * observed * self.structural_price[r];
                }
            }
        }
    }

    /// Close the year: bearer profit and premium, reset year-to-date accumulators.
    fn close_books(&mut self, ctx: &mut Ctx, ents: &Enterprises) {
        let _ = (ctx, ents);
        for b in self.bearers.values_mut() {
            b.last_premium = b.premium_ytd;
            b.last_profit = b.premium_ytd + b.invest_ytd + b.reins_recovered_ytd - b.claims_ytd - b.admin_ytd - b.reins_paid_ytd;
            b.premium_ytd = Money::ZERO;
            b.claims_ytd = Money::ZERO;
            b.caught = 0;
            b.claims_n = 0;
            b.admin_ytd = Money::ZERO;
            b.invest_ytd = Money::ZERO;
            b.reins_paid_ytd = Money::ZERO;
            b.reins_recovered_ytd = Money::ZERO;
        }
        for p in self.pools.values_mut() {
            p.paid_ytd = Money::ZERO;
            p.requests_ytd = 0;
            p.denied_ytd = 0;
            p.inflow_ytd = Money::ZERO;
        }
        for a in self.advisors.values_mut() {
            a.clients_ytd = 0;
            a.revenue_ytd = Money::ZERO;
        }
        for l in self.lenders.values_mut() {
            l.lent_ytd = Money::ZERO;
            l.losses_ytd = Money::ZERO;
        }
        for r in self.employers.iter_mut() {
            r.claims_last = r.claims_ytd;
            r.claims_ytd = Money::ZERO;
            r.e.finances.health_cost_ytd = Money::ZERO;
        }
    }

    /// Second-lowest-cost silver premium by region (the benchmark for tax credits), at the average age relativity.
    pub(crate) fn compute_benchmark(&mut self) {
        let n = self.n_regions;
        self.benchmark = (0..n)
            .map(|r| {
                let mut v: Vec<f64> = self
                    .products
                    .iter()
                    .filter(|p| p.active && p.segment == Segment::Individual && p.on_exchange && pays_bills(p.kind) && (p.av - self.p.aca_silver_av).abs() <= 0.06 && p.sold_in_region(r) && p.kind != crate::product::ProductKind::Sharing)
                    .map(|p| p.manual * self.region_factor(r))
                    .collect();
                v.sort_by(|a, b| a.total_cmp(b));
                v.get(1).or(v.first()).copied().unwrap_or(0.0)
            })
            .collect();
    }

    /// Donors give a share of income to charity pools; gifts fall in recessions (outside inflow).
    fn donations(&mut self, ctx: &mut Ctx, people: &People, ents: &Enterprises) {
        let pools: Vec<_> = self.pools.iter().filter(|(id, p)| matches!(p.kind, hs_core::enterprise::PoolKind::Charity | hs_core::enterprise::PoolKind::MutualAid) && ents.get(**id).is_active()).map(|(id, _)| *id).collect();
        if pools.is_empty() {
            return;
        }
        let u = ctx.macro_state().unemployment_rate;
        let slump = (1.0 - self.p.charity_recession_sensitivity * (u - self.p.charity_normal_unemployment)).clamp(0.3, 1.2);
        let income: f64 = people.alive_ids().map(|i| people.income[i.idx()].dollars().max(0.0)).sum();
        let total = Money::from_dollars(income * self.p.charity_donation_share_income * slump);
        let each = total.mul_f64(1.0 / pools.len() as f64);
        for p in pools {
            self.credit_ent(p, each);
            self.ledger.external_in += each;
            if let Some(pool) = self.pools.get_mut(&p) {
                pool.inflow_ytd += each;
            }
        }
    }

    /// Re-determine public coverage and let everyone choose (heads of household first).
    pub(crate) fn open_enrollment(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises) {
        let now = ctx.month;
        self.last_open = Some(now);
        let ids = people.alive_id_vec();
        for id in ids.iter().copied() {
            self.program_step(ctx, people, id, true);
        }
        // Heads first (they decide for dependents), then everyone left without a plan of their own.
        let mut heads: Vec<PersonId> = Vec::new();
        let mut others: Vec<PersonId> = Vec::new();
        for id in ids.iter().copied() {
            if people.age_years(id, now) < 18 {
                continue;
            }
            if people.household_head(people.household[id.idx()]) == id { heads.push(id) } else { others.push(id) }
        }
        for id in heads.into_iter().chain(others) {
            let i = id.idx();
            if matches!(self.pc.source[i], Source::Dependent(h) if people.is_alive(h) && self.pc.prem[h.idx()].product.is_some()) {
                continue;
            }
            // Public enrollees (Medicaid, universal programs) are not shopping; Medicare holders buy supplements.
            if self.holds_public_primary(people, id, now) && self.primary_program(people, id, now).is_none() {
                continue;
            }
            self.choose_for(ctx, people, ents, id, Occasion::Open);
        }
    }

    /// Does the person hold Medicaid, the single payer or a backstop (coverage they do not shop around)?
    fn holds_public_primary(&self, people: &People, id: PersonId, now: hs_core::units::Month) -> bool {
        people.active_holdings(id, now).any(|h| {
            matches!(
                self.products[h.product.idx()].program(),
                Some(hs_market_api::PublicProgram::Medicaid | hs_market_api::PublicProgram::SinglePayer | hs_market_api::PublicProgram::Backstop | hs_market_api::PublicProgram::OtherDirect)
            )
        })
    }
}
