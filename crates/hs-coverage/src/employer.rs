//! Employers and employer-sponsored insurance.
//!
//! Each year an employer decides whether to offer coverage, how to fund it (fully insured, self-funded with a
//! third-party administrator, pharmacy benefit manager and stop-loss, an ICHRA allowance, or a direct
//! contract), which plans to put on the menu, how much of the premium to pay, who is eligible and after what
//! waiting period, and how much of the change in benefit cost to pass through to wages. The rule-based
//! decision compares the value of coverage to workers (tax-advantaged, retention, productivity, mandate
//! penalty avoided) with its cost (premium share, fixed administration, wages that do not adjust) and adds
//! idiosyncratic taste and status-quo bias; an external employer decider can replace it. Because fixed
//! administration and the risk-pooling cost fall with size, offer rates rise with size without being imposed.
//!
//! ERISA: self-funded plans are exempt from state insurance rules (community rating, benefit mandates,
//! premium taxes). When the policy turns preemption off, self-funding loses part of its saving.
//!
//! Workers: [`Coverage::evaluate_job_offer`] decides whether to take another job, valuing the coverage of the
//! current and prospective employers (job lock when leaving would cost the person their coverage).

use crate::Coverage;
use crate::choice::Occasion;
use crate::pricing::Rating;
use crate::product::{Owner, Product, ProductKind, Segment};
use crate::state::{EmployerRec, PlanRate, Source};
use crate::util::{logistic, money, salt, u01};
use hs_core::contract::Pricing;
use hs_core::ctx::Ctx;
use hs_core::decide::{
    Action, ActorRef, BenefitQuote, CoverageOption, CurrentBenefits, DecisionPoint, DecisionRequest, EmployerView, JobOfferView, JobView,
    OptionSource, PassThroughState,
};
use hs_core::employer::{Contribution, Employer, EmployerPlan, Funding, Industry, PlanTier, Sector, SizeBand, WorkforceStats};
use hs_core::ids::{EmployerId, EnterpriseId, PersonId, ProductId, RegionId};
use hs_core::metrics::AgeBand;
use hs_core::people::{EmploymentStatus, People};
use hs_core::rng::StreamKind;
use hs_core::scenario::ActorKind;
use hs_core::sink::keys;
use hs_core::units::{Money, Month};
use hs_market_api::Enterprises;
use smallvec::SmallVec;

/// An offer of another job.
#[derive(Clone, Debug, PartialEq)]
pub struct JobOffer {
    /// Annual wage offered.
    pub wage: Money,
    /// Weekly hours.
    pub hours: u8,
    /// The prospective employer (`None` for self-employment or an employer without a record here).
    pub employer: Option<EmployerId>,
}

/// The answer to a job offer.
#[derive(Clone, Debug, PartialEq)]
pub struct JobDecision {
    /// The person takes the job.
    pub accept: bool,
    /// The wage gain alone (after tax and the discount for risk) would have made the person move, and
    /// coverage at the current job is what kept them.
    pub job_locked: bool,
    /// Annual value of the current employer's coverage relative to the person's best alternative (dollars).
    pub lock_value: f64,
    /// Annual wage gain after tax (dollars).
    pub wage_gain: f64,
}

impl Coverage {
    // ------------------------------------------------------------------ records

    /// Employer records are indexed by `EmployerId`; grow to include `id`.
    pub(crate) fn ensure_employer(&mut self, id: EmployerId, region: usize) {
        while self.employers.len() <= id.idx() {
            let n = self.employers.len();
            let mut e = Employer::new(EmployerId::from_idx(n), Industry(0), Sector::Private, RegionId(region.min(255) as u8), WorkforceStats::default());
            e.eligibility.min_hours = self.p.esi_min_hours_initial as u8;
            self.employers.push(EmployerRec {
                e,
                region,
                rates: SmallVec::new(),
                claims_ytd: Money::ZERO,
                claims_last: Money::ZERO,
                retained_budget_ytd: Money::ZERO,
                funded_member_months: 0,
                retained_cost_factor: 1.0,
                enrolled: 0,
                cost_per_enrollee_last: 0.0,
                wage_adj_last: 0.0,
                pass_estimate: self.p.esi_pass_through_share as f32,
                risk_factor: 1.0,
                workforce_age_factor: 1.0,
                attachment: money(self.p.esi_stop_loss_attachment),
                plan_age_months: 0,
                offered_last: false,
            });
            self.workers.push(Vec::new());
        }
    }

    /// Copy the fields the population crate owns (size, industry, workforce counts, labour-market position,
    /// finances other than the health cost) from the caller's employer table into this crate's records.
    /// A firm that has died and been replaced in the same slot (headcount went to zero and a different
    /// industry or region appears) keeps no benefits: the plan fields are cleared.
    pub fn sync_employers_in(&mut self, list: &[Employer]) {
        for e in list {
            let k = e.id.idx();
            let is_new = k >= self.employers.len();
            if is_new {
                self.ensure_employer(e.id, e.regions.first().map_or(0, |r| r.idx()));
            }
            let r = &mut self.employers[k].e;
            // A slot that had no workers and now has some is a firm starting up (a birth, or a dead firm's slot
            // reused, in any industry): it sets up its benefits now rather than waiting for the next January.
            let reborn = r.workforce.headcount == 0 && e.workforce.headcount > 0;
            if reborn || is_new {
                self.new_firms.push(k);
            }
            r.size_band = e.size_band;
            r.industry = e.industry;
            if r.regions != e.regions {
                r.regions = e.regions.clone();
            }
            let risk = r.workforce.mean_risk_score;
            r.workforce = e.workforce.clone();
            r.workforce.mean_risk_score = risk;
            r.sector = e.sector;
            r.unionized_share = e.unionized_share;
            r.labor_market = e.labor_market;
            r.objectives = e.objectives;
            let health = r.finances.health_cost_ytd;
            r.finances = e.finances;
            r.finances.health_cost_ytd = health;
            if reborn {
                r.funding = hs_core::employer::Funding::None;
                r.plan_menu.clear();
                let rec = &mut self.employers[k];
                rec.claims_ytd = Money::ZERO;
                rec.claims_last = Money::ZERO;
                rec.retained_budget_ytd = Money::ZERO;
                rec.funded_member_months = 0;
                rec.retained_cost_factor = 1.0;
            }
        }
    }

    /// Copy the fields this crate owns (funding, plans, contribution, eligibility, waiting period, broker,
    /// on-site clinic, wellness, health cost to date, workforce risk score) into the caller's employer table.
    pub fn sync_employers_out(&self, list: &mut [Employer]) {
        for e in list.iter_mut() {
            let Some(rec) = self.employers.get(e.id.idx()) else { continue };
            let r = &rec.e;
            if e.funding != r.funding {
                e.funding = r.funding.clone();
            }
            if e.plan_menu != r.plan_menu {
                e.plan_menu = r.plan_menu.clone();
            }
            e.contribution = r.contribution;
            e.waiting_period_days = r.waiting_period_days;
            e.eligibility = r.eligibility;
            e.broker = r.broker;
            e.onsite_clinic = r.onsite_clinic;
            e.wellness_program = r.wellness_program;
            e.finances.health_cost_ytd = r.finances.health_cost_ytd;
            e.workforce.mean_risk_score = r.workforce.mean_risk_score;
        }
    }

    /// Rebuild the worker lists and the workforce statistics of every employer.
    pub(crate) fn refresh_workforces(&mut self, people: &People, now: Month) {
        for w in self.workers.iter_mut() {
            w.clear();
        }
        for id in people.alive_ids() {
            if let Some(e) = people.employer(id) {
                let region = people.region[id.idx()].idx().min(self.n_regions - 1);
                // With a caller-owned employer list every id is already in the table (no inference).
                debug_assert!(!self.employers_supplied || e.idx() < self.employers.len(), "worker at an employer outside the supplied list");
                if !self.employers_supplied || e.idx() >= self.employers.len() {
                    self.ensure_employer(e, region);
                }
                self.workers[e.idx()].push(id);
            }
        }
        let mean_cost = self.p.cost_mean_annual_dollars;
        // A supplied employer list holds each firm's true size, but the simulated workers are a sample: a mid-sized
        // firm often has none or a few of them. Its wage level and full-time share are then taken from the sampled
        // workers of firms of its size band, weighted toward the firm's own workers as they accumulate.
        let mut pool_wages: [Vec<i64>; SizeBand::COUNT] = Default::default();
        let mut pool_ft = [(0u64, 0u64); SizeBand::COUNT];
        if self.employers_supplied {
            for (k, rec) in self.employers.iter().enumerate() {
                let b = rec.e.size_band.index();
                for w in &self.workers[k] {
                    pool_wages[b].push(people.wage_annual[w.idx()].0);
                    pool_ft[b].0 += (people.hours_per_week[w.idx()] >= 30) as u64;
                    pool_ft[b].1 += 1;
                }
            }
            for v in pool_wages.iter_mut() {
                v.sort_unstable();
            }
        }
        let cred = self.p.esi_workforce_credibility.max(0.0);
        for k in 0..self.employers.len() {
            let ws = &self.workers[k];
            let n = ws.len() as u32;
            let age_factor = if n == 0 { 1.0 } else {
                ws.iter().map(|&w| self.age_factor(people.age_years(w, now))).sum::<f64>() / (f64::from(n) * self.age_norm)
            };
            let rec = &mut self.employers[k];
            rec.workforce_age_factor = age_factor;
            let mut wages: Vec<i64> = ws.iter().map(|w| people.wage_annual[w.idx()].0).collect();
            wages.sort_unstable();
            let ft = ws.iter().filter(|w| people.hours_per_week[w.idx()] >= 30).count() as u32;
            let mut mix = [0.0f32; 6];
            for w in ws {
                mix[AgeBand::of(people.age_years(*w, now)) as usize] += 1.0;
            }
            if n > 0 {
                for m in mix.iter_mut() {
                    *m /= n as f32;
                }
            }
            let model = self.expected.as_deref().expect("started");
            let risk = if n > 0 { ws.iter().map(|w| model.annual_cost(people, *w, now)).sum::<f64>() / (n as f64 * mean_cost) } else { 1.0 };
            // A supplied employer list carries each firm's true size; the simulated workers are only a sample of it, so the
            // size, and the full-time count scaled to it, stay as the caller set them.
            let true_hc = if self.employers_supplied { rec.e.workforce.headcount.max(n) } else { n };
            let band = rec.e.size_band.index();
            let (ft_share, wage_med) = if self.employers_supplied {
                let z = n as f64 / (n as f64 + cred);
                let pool_share = if pool_ft[band].1 > 0 { pool_ft[band].0 as f64 / pool_ft[band].1 as f64 } else { 0.8 };
                let pool_wage = pool_wages[band].get(pool_wages[band].len() / 2).copied().unwrap_or(0) as f64;
                let own_share = if n > 0 { ft as f64 / n as f64 } else { 0.0 };
                let own_wage = wages.get(wages.len() / 2).copied().unwrap_or(0) as f64;
                (z * own_share + (1.0 - z) * pool_share, z * own_wage + (1.0 - z) * pool_wage)
            } else {
                (if n > 0 { ft as f64 / n as f64 } else { 0.0 }, wages.get(wages.len() / 2).copied().unwrap_or(0) as f64)
            };
            let ft_true = (ft_share * true_hc as f64).round() as u32;
            rec.e.workforce = WorkforceStats {
                headcount: true_hc,
                full_time: ft_true,
                part_time: true_hc - ft_true,
                median_wage: Money(wage_med as i64),
                wage_dispersion: rec.e.workforce.wage_dispersion,
                age_mix: mix,
                mean_risk_score: risk as f32,
            };
            if !self.employers_supplied {
                rec.e.refresh_size_band();
                rec.e.finances.payroll = Money(wages.iter().sum());
            }
        }
    }

    // ------------------------------------------------------------------ group pricing

    /// Group premium (dollars per year) for one life: manual rate times the employer's risk factor, the region
    /// and the age relativity (age-banded unless the pricing is community rated); self-funded plans use the
    /// expected cost of the life plus administration and stop-loss.
    pub(crate) fn group_premium(&self, prod: &Product, rec: &EmployerRec, r: &Rating) -> f64 {
        let agerel = match self.pricing_of(prod) {
            Pricing::CommunityRated => 1.0,
            Pricing::AgeBanded { max_ratio } => self.age_factor(r.age).min(max_ratio as f64) / self.age_norm,
            _ => self.age_factor(r.age) / self.age_norm,
        };
        let rf = self.region_factor(rec.region);
        if matches!(prod.owner, Owner::SelfFunded) {
            return self.funded_quote(prod, rec, &rec.e.funding, r.cost, r.sigma).per_life;
        }
        prod.manual * rec.risk_factor * rf * agerel * self.size_load(rec.e.size_band)
    }

    fn funded_quote(&self, prod: &Product, rec: &EmployerRec, funding: &Funding, cost: f64, sigma: f64) -> PlanRate {
        let mean = cost * prod.util_mult * prod.price_mult * self.price_level * self.region_factor(rec.region);
        let claims = prod.terms.excess_plan_paid(mean, sigma, 0.0);
        let recovered = match funding {
            Funding::SelfFunded { stop_loss: Some(_), attachment_point, .. } =>
                prod.terms.excess_plan_paid(mean, sigma, attachment_point.dollars()),
            _ => 0.0,
        };
        let own = (claims - recovered).max(0.0) * rec.retained_cost_factor;
        let tpa = self.p.esi_tpa_fee_pmpm * 12.0 * self.cpi_level;
        let pbm = 1.0 - self.p.esi_pbm_saving * matches!(funding, Funding::SelfFunded { pbm: Some(_), .. }) as u8 as f64;
        let direct = if matches!(funding, Funding::DirectContract { providers } if !providers.is_empty()) { 1.0 - self.p.esi_direct_contract_discount } else { 1.0 };
        let stop_loss = self.p.esi_stop_loss_load * recovered;
        PlanRate { product: prod.id, per_life: own * pbm * direct + stop_loss + tpa, stop_loss }
    }

    /// Annual single-life quote for this workforce and the proposed funding arrangement.
    pub(crate) fn workforce_quote(&self, prod: &Product, rec: &EmployerRec, funding: &Funding) -> PlanRate {
        if matches!(prod.owner, Owner::SelfFunded) {
            // mean_risk_score is based on workers' expected costs, which already include age.
            let cost = self.p.cost_mean_annual_dollars * f64::from(rec.e.workforce.mean_risk_score).max(0.1);
            return self.funded_quote(prod, rec, funding, cost, self.p.cost_sigma_lognormal);
        }
        let per_life = prod.manual * rec.risk_factor * self.region_factor(rec.region) * rec.workforce_age_factor * self.size_load(rec.e.size_band);
        PlanRate { product: prod.id, per_life, stop_loss: 0.0 }
    }

    /// Annual quote for a worker's tier on a pooled employer plan. Its risk and unit cost
    /// come from the employer's whole workforce. A worker's diagnoses never enter the quote.
    pub(crate) fn pooled_tier(&self, prod: &Product, rec: &EmployerRec, lives: usize) -> Option<f64> {
        if !self.pol.employer.pool_large_group_premiums || prod.segment != Segment::Group
            || (rec.e.size_band < SizeBand::Mid && !matches!(prod.owner, Owner::SelfFunded)) {
            return None;
        }
        let single = rec.rates.iter().find(|r| r.product == prod.id).map_or_else(
            || self.workforce_quote(prod, rec, &rec.e.funding).per_life, |r| r.per_life);
        // MEPS-IC 2006 premiums for single, employee-plus-one, and family coverage.
        // Only the relative tier weights are carried forward from the historical survey.
        let factor = match lives { 0 => 0.0, 1 => 1.0, 2 => 7988.0 / 4118.0, _ => 11381.0 / 4118.0 };
        Some(single * factor)
    }

    /// Bill the employer and employee at the same pooled tier that was quoted at selection.
    pub(crate) fn refresh_group_tier(&mut self, head: PersonId, pid: ProductId, lives: usize) {
        let Source::Employer(e) = self.pc.source[head.idx()] else { return; };
        let Some(rec) = self.employers.get(e.idx()) else { return; };
        let Some(annual) = self.pooled_tier(&self.products[pid.idx()], rec, lives) else { return; };
        let employer = rec.e.contribution.employer_pays(money(annual), lives > 1).non_negative().min(money(annual));
        let flow = &mut self.pc.prem[head.idx()];
        flow.gross = money(annual / 12.0);
        flow.employer = employer.mul_f64(1.0 / 12.0);
        flow.person = flow.gross - flow.employer;
        flow.lives = lives.min(usize::from(u8::MAX)) as u8;
    }

    /// Premium load of small groups relative to large ones (higher administration and selling cost per member).
    pub(crate) fn size_load(&self, band: SizeBand) -> f64 {
        let ratio = match band {
            SizeBand::Micro | SizeBand::Small => self.p.rating_admin_ratio_small_group,
            SizeBand::Mid => 0.5 * (self.p.rating_admin_ratio_small_group + self.p.rating_admin_ratio_large_group),
            SizeBand::Large | SizeBand::Jumbo => self.p.rating_admin_ratio_large_group,
        };
        (1.0 - self.p.rating_admin_ratio_large_group) / (1.0 - ratio).max(0.3)
    }

    /// Workforce risk and age adjustment for insured groups. Small groups use community or age rating
    /// when the policy requires it.
    pub(crate) fn employer_risk_factor(&self, rec: &EmployerRec, raw_risk: f64, age_rel_mean: f64) -> f64 {
        let n = rec.e.workforce.headcount as f64;
        let large = n >= self.p.rating_large_group_headcount;
        let community = !matches!(self.pol.insurance.community_rating, hs_core::policy::RatingRule::RiskRated);
        let z = if community && !large { 0.0 } else { (n / self.p.rating_large_group_headcount).sqrt().clamp(0.0, 1.0) };
        let rel = raw_risk / age_rel_mean.max(0.2);
        (1.0 + z * (rel - 1.0)).clamp(0.5, 2.5)
    }

    // ------------------------------------------------------------------ the annual decision

    /// Recompute rates for every employer's menu (before decisions and enrollment).
    pub(crate) fn price_menus(&mut self, people: &People, now: Month) {
        let _ = people;
        for k in 0..self.employers.len() {
            let risk = f64::from(self.employers[k].e.workforce.mean_risk_score);
            let age_rel = self.employers[k].workforce_age_factor;
            let rf = self.employer_risk_factor(&self.employers[k], risk.max(0.1), age_rel);
            self.employers[k].risk_factor = rf;
            let mut rates: SmallVec<[PlanRate; 4]> = SmallVec::new();
            for plan in self.employers[k].e.plan_menu.iter() {
                let prod = &self.products[plan.product.idx()];
                let rec = &self.employers[k];
                rates.push(self.workforce_quote(prod, rec, &rec.e.funding));
            }
            self.employers[k].rates = rates;
        }
        let _ = now;
    }

    /// Group products of a carrier that are on sale (PPO, HDHP, HMO designs).
    pub(crate) fn carrier_menu(&self, carrier: EnterpriseId, region: usize) -> SmallVec<[ProductId; 4]> {
        self.live_products(carrier).filter(|p| p.segment == Segment::Group && p.sold_in_region(region) && !matches!(p.kind, ProductKind::Capitated | ProductKind::RetireeSupplement)).map(|p| p.id).take(4).collect()
    }

    /// The carrier an employer buys from. Carriers are ranked by the price of their first group product per unit of
    /// actuarial value (a bronze-level plan is not "cheaper" than a gold one), and the employer draws among them with
    /// weights `exp(-gap / scale)` where `gap` is the relative distance from the cheapest, so that one underpriced
    /// carrier does not take every employer in a single January (brokers, networks and relationships spread groups
    /// across carriers). Sticky to the current carrier. Returns the carrier and its quoted product.
    fn pick_carrier(&self, ctx: &Ctx, ents: &Enterprises, rec: &EmployerRec) -> Option<(EnterpriseId, ProductId)> {
        let current = match rec.e.funding {
            Funding::FullyInsured { carrier } if ents.get(carrier).is_active() => Some(carrier),
            _ => None,
        };
        let mut cands: Vec<(EnterpriseId, ProductId, f64)> = Vec::new();
        for b in self.bearers.keys() {
            if !ents.get(*b).is_active() {
                continue;
            }
            let menu = self.carrier_menu(*b, rec.region);
            let Some(first) = menu.first() else { continue };
            let prod = &self.products[first.idx()];
            // Brokers and relationships add noise to which carrier an employer ends up with.
            let tweak = 1.0 + 0.04 * (u01(&ctx.seeds, StreamKind::Decision, rec.e.id.raw() ^ b.raw() << 20, ctx.month.year().0, salt::DECIDE_EMPLOYER + 1) - 0.5);
            cands.push((*b, prod.id, prod.manual * tweak / prod.av.max(0.3)));
        }
        let cheapest = cands.iter().map(|c| c.2).fold(f64::INFINITY, f64::min);
        if !cheapest.is_finite() {
            return None;
        }
        let scale = self.p.esi_carrier_price_scale.max(1e-3);
        let weight = |c: &(EnterpriseId, ProductId, f64)| (-(c.2 / cheapest - 1.0) / scale).exp();
        let mut pick = u01(&ctx.seeds, StreamKind::Decision, rec.e.id.raw(), ctx.month.year().0, salt::DECIDE_EMPLOYER + 7) * cands.iter().map(weight).sum::<f64>();
        let mut chosen = cands[0];
        for c in &cands {
            chosen = *c;
            pick -= weight(c);
            if pick <= 0.0 {
                break;
            }
        }
        // Switching carriers has a friction: stay unless the gap to the draw is worth the move.
        if let Some(cur) = current.and_then(|cur| cands.iter().find(|c| c.0 == cur)) {
            let sw = 0.05 + self.p.esi_status_quo_bias / 3000.0;
            if chosen.0 != cur.0 && chosen.2 >= cur.2 * (1.0 - sw) {
                chosen = *cur;
            }
        }
        Some((chosen.0, chosen.1))
    }

    fn self_funded_products(&self) -> SmallVec<[ProductId; 4]> {
        self.products.iter().filter(|p| matches!(p.owner, Owner::SelfFunded) && p.active).map(|p| p.id).take(4).collect()
    }

    /// Compare the cost of buying group coverage with retaining the claims on a
    /// comparable benefit. Returns the actual menu and its quoted annual cost per life.
    pub(crate) fn preferred_group(&self, ctx: &Ctx, ents: &Enterprises, rec: &EmployerRec, take: f64)
        -> Option<(Funding, SmallVec<[ProductId; 4]>, f64)> {
        let insured = self.pick_carrier(ctx, ents, rec);
        let insured_offer = insured.map(|(carrier, pid)| {
            let funding = Funding::FullyInsured { carrier };
            let price = self.workforce_quote(&self.products[pid.idx()], rec, &funding).per_life;
            (funding, self.carrier_menu(carrier, rec.region), price)
        });
        let workers = f64::from(rec.e.workforce.headcount);
        if workers < self.p.esi_selffund_min_headcount {
            return insured_offer;
        }
        let menu = self.self_funded_products();
        let reference = insured.map(|(_, pid)| &self.products[pid.idx()]);
        let funded_plan = menu.iter().map(|id| &self.products[id.idx()]).min_by(|a, b| {
            let gap = |p: &Product| reference.map_or(0.0, |r| (p.av - r.av).abs());
            gap(a).total_cmp(&gap(b))
        });
        let Some(plan) = funded_plan else { return insured_offer };
        let administrator = insured.map(|(id, _)| id);
        let stop_loss = self.reinsurers.iter().copied().find(|id| ents.get(*id).is_active());
        let funded = Funding::SelfFunded { tpa: administrator, pbm: administrator, stop_loss, attachment_point: rec.attachment };
        let price = self.workforce_quote(plan, rec, &funded).per_life;
        // Margin, administration, stop-loss and the chosen PBM already enter the two
        // prices. Leave only the state's nonprice regulatory advantage in the decision.
        let regulatory_share = if self.pol.employer.erisa_preemption {
            (self.p.esi_selffund_saving - self.p.rating_target_margin).max(0.0)
        } else { 0.0 };
        let lives = (workers * take).max(1.0);
        let mean = self.p.cost_mean_annual_dollars * f64::from(rec.e.workforce.mean_risk_score).max(0.1)
            * plan.util_mult * plan.price_mult * self.price_level * self.region_factor(rec.region);
        let attach = stop_loss.map_or(f64::INFINITY, |_| rec.attachment.dollars());
        let sd = self.grid.retained_sd(mean, self.p.cost_sigma_lognormal, &plan.terms, attach) * rec.retained_cost_factor;
        let risk = self.p.esi_selffund_risk_cost * sd / lives.sqrt();
        let bias = if rec.e.funding.is_self_funded() { self.p.esi_status_quo_bias * 0.2 } else { 0.0 };
        let taste = (u01(&ctx.seeds, StreamKind::Decision, rec.e.id.raw(), ctx.year().0, salt::DECIDE_EMPLOYER + 2) - 0.5)
            * self.p.esi_decision_scale * 0.2;
        let mut best_cost = price + risk - (bias + taste) / take;
        let mut best = (funded, menu.clone(), price);
        if let (Some(offer), Some(reference)) = (insured_offer, reference) {
            let comparable = offer.2 * plan.av / reference.av.max(0.01) * (1.0 + regulatory_share);
            if comparable <= best_cost {
                best_cost = comparable;
                best = offer;
            }
        }
        // A broker alone cannot supply discounted care. Renew an existing direct
        // agreement only while it still has contracted providers in business.
        if workers >= self.p.esi_direct_contract_min_headcount && rec.e.broker.is_some()
            && let Funding::DirectContract { providers } = &rec.e.funding {
            let providers: Vec<_> = providers.iter().copied()
                .filter(|id| ents.items.get(id.idx()).is_some_and(|p| p.is_active())).collect();
            if !providers.is_empty() {
                let direct = Funding::DirectContract { providers };
                let direct_rate = self.workforce_quote(plan, rec, &direct).per_life;
                let direct_risk = self.grid.retained_sd(mean, self.p.cost_sigma_lognormal, &plan.terms, f64::INFINITY)
                    * rec.retained_cost_factor * self.p.esi_selffund_risk_cost / lives.sqrt();
                if direct_rate + direct_risk < best_cost {
                    return Some((direct, menu, direct_rate));
                }
            }
        }
        Some(best)
    }

    /// Rule-based annual decision of one employer (offer, funding, menu, contribution, eligibility, waiting period).
    fn decide_employer(&mut self, ctx: &mut Ctx, people: &People, ents: &Enterprises, k: usize) {
        let now = ctx.month;
        let year = now.year().0;
        let n = self.employers[k].e.workforce.headcount;
        if n == 0 {
            self.employers[k].e.funding = Funding::None;
            self.employers[k].e.plan_menu.clear();
            return;
        }
        let rec = self.employers[k].clone();
        let nf = n as f64;
        let wage = (rec.e.workforce.median_wage.dollars()).max(1.0);
        let mtr = 0.25;
        let share = rec.e.contribution.single_share as f64;
        let take = 0.78 * (1.0 - 0.25 * (1.0 - share).max(0.0));
        let Some((mut funding, mut menu, per_life)) = self.preferred_group(ctx, ents, &rec, take) else {
            let r = &mut self.employers[k];
            r.e.funding = Funding::None;
            r.e.plan_menu.clear();
            r.offered_last = false;
            return;
        };
        let excl = if self.pol.tax.employer_exclusion { 1.0 / (1.0 - mtr) } else { 1.0 };
        let worker_value = self.p.esi_insurance_value_multiple * per_life * take * excl;
        let outlay = per_life * take * share;
        // Wages absorb a share of the outlay; workers value coverage, so the offset cannot exceed their valuation.
        let pass = rec.pass_estimate as f64;
        let recruiting = (rec.e.labor_market.benefits_as_recruiting_weight as f64 * (1.0 + 4.0 * rec.e.labor_market.vacancy_rate as f64)).min(1.0);
        let offset = outlay * (pass + (1.0 - pass) * recruiting).min(1.0) * (worker_value / outlay.max(1.0)).min(1.0);
        let payroll_tax = if self.pol.tax.employer_exclusion { 0.0765 * per_life * take } else { 0.0 };
        let turnover = rec.e.labor_market.quit_rate as f64;
        let retention = self.p.esi_replacement_cost_share * wage * self.p.esi_quit_reduction * turnover.max(0.05);
        let productivity = self.p.esi_productivity_gain * wage;
        let objectives = &rec.e.objectives;
        let soft = (objectives.retention_weight as f64) * retention * 2.0 + (objectives.productivity_weight as f64) * productivity * 2.0 + objectives.worker_welfare_weight as f64 * 0.05 * worker_value;
        let mandate = match (&self.pol.employer.mandate, nf >= self.pol.employer.mandate.as_ref().map_or(f64::INFINITY, |m| m.fte_threshold as f64)) {
            (Some(m), true) => m.penalty_per_fte.dollars() * (rec.e.workforce.full_time as f64 / nf) * (0.5 + objectives.compliance_risk_aversion as f64),
            _ => 0.0,
        };
        let cost_emp = outlay + self.p.esi_admin_per_enrollee * take;
        let admin_fixed = self.p.esi_admin_fixed * self.cpi_level / nf;
        let net_cost = (cost_emp - offset + admin_fixed) * (0.5 + objectives.cost_weight as f64);
        let benefit = payroll_tax + soft + mandate;
        let taste = (u01(&ctx.seeds, StreamKind::Decision, rec.e.id.raw(), 0, salt::EMPLOYER_TASTE) - 0.5) * 2.0 * self.p.esi_decision_scale;
        let bias = if rec.offered_last { self.p.esi_status_quo_bias } else { -self.p.esi_status_quo_bias };
        // What the cost-benefit terms leave out (owners' own coverage, brokers, custom), per size band, set so the
        // baseline decision holds the observed offer rates of the starting year.
        let constant = match rec.e.size_band {
            SizeBand::Micro => self.p.esi_offer_constant_micro,
            SizeBand::Small => self.p.esi_offer_constant_small,
            SizeBand::Mid => self.p.esi_offer_constant_mid,
            SizeBand::Large | SizeBand::Jumbo => self.p.esi_offer_constant_large,
        };
        let gain = benefit - net_cost + taste + bias + constant;
        let draw = u01(&ctx.seeds, StreamKind::Decision, rec.e.id.raw(), year, salt::DECIDE_EMPLOYER);
        let offer = draw < logistic(gain / self.p.esi_decision_scale) || (mandate > 0.0 && draw < 0.5);
        // ICHRA for small employers when individual coverage is cheaper than the group price.
        if offer && self.pol.employer.ichra_allowed && nf < self.p.rating_large_group_headcount {
            let bench = self.benchmark.get(rec.region).copied().unwrap_or(0.0);
            let allowance = bench * self.p.esi_ichra_allowance_share;
            let ichra_cost = allowance * (1.0 + self.p.esi_ichra_admin_load);
            if bench > 0.0 && ichra_cost < per_life * share * 0.8 - self.p.esi_status_quo_bias / 10.0 {
                funding = Funding::Ichra { allowance: money(allowance) };
                menu.clear();
            }
        }
        let plans = self.plans_for(&menu, true);
        let r = &mut self.employers[k];
        if !offer {
            if r.offered_last {
                ctx.sink.incr(keys::ESI_EMPLOYERS_DROPPING);
            }
            r.e.funding = Funding::None;
            r.e.plan_menu.clear();
            r.offered_last = false;
            return;
        }
        // Contribution: retention and labor-market tightness raise it, cost pressure lowers it.
        let tight = (rec.e.labor_market.vacancy_rate as f64 * 5.0 + (0.05 - ctx.macro_state().unemployment_rate).max(0.0) * 4.0).clamp(0.0, 1.0);
        let pressure = ((per_life / self.cost_per_life_last.max(1.0)) - 1.0).clamp(-0.3, 0.5);
        let target = (rec.e.contribution.single_share as f64 + 0.10 * tight * rec.e.objectives.retention_weight as f64 - 0.12 * pressure * rec.e.objectives.cost_weight as f64).clamp(0.5, 0.95);
        let target_f = (rec.e.contribution.family_share as f64 + 0.10 * tight * rec.e.objectives.retention_weight as f64 - 0.12 * pressure * rec.e.objectives.cost_weight as f64).clamp(0.3, 0.9);
        r.e.contribution = Contribution {
            single_share: (0.5 * rec.e.contribution.single_share as f64 + 0.5 * target) as f32,
            family_share: (0.5 * rec.e.contribution.family_share as f64 + 0.5 * target_f) as f32,
            flat_amounts: None,
        };
        // Waiting period: short when the labor market is tight, longer when costs bite and turnover is high.
        let waits = [0u16, 30, 60, 90];
        let cur = waits.iter().position(|w| *w >= rec.e.waiting_period_days).unwrap_or(2);
        let want = if tight > 0.5 { cur.saturating_sub(1) } else if pressure > 0.1 && turnover > 0.2 { (cur + 1).min(3) } else { cur };
        r.e.waiting_period_days = waits[want];
        // Eligibility: part-timers are covered when labor is tight (and below the mandate's hours threshold, never).
        r.e.eligibility.min_hours = if tight > 0.6 { 20 } else { self.p.esi_min_hours_initial as u8 };
        r.e.eligibility.covers_part_time = tight > 0.8;
        // Menu.
        r.e.plan_menu = plans;
        r.e.funding = funding;
        r.offered_last = true;
        r.e.finances.cash = Money::ZERO;
        let _ = (people, mtr);
    }

    /// Annual employer step: rebuild workforces, rate groups, decide, wage pass-through, then re-rate.
    pub(crate) fn employers_annual(&mut self, ctx: &mut Ctx, people: &mut People, ents: &Enterprises, first_year: bool) {
        let now = ctx.month;
        self.refresh_workforces(people, now);
        if first_year {
            let mut n = [0u32; SizeBand::COUNT];
            let mut low = [0u32; SizeBand::COUNT];
            for rec in self.employers.iter().filter(|r| r.e.workforce.headcount > 0) {
                n[rec.e.size_band.index()] += 1;
                low[rec.e.size_band.index()] += (rec.e.workforce.median_wage.dollars() < 30_000.0) as u32;
            }
            for b in 0..SizeBand::COUNT {
                self.low_wage_share[b] = if n[b] > 0 { low[b] as f64 / n[b] as f64 } else { 0.0 };
            }
        }
        self.price_menus(people, now);
        for k in 0..self.employers.len() {
            if self.employers[k].e.workforce.headcount == 0 {
                self.employers[k].e.funding = Funding::None;
                self.employers[k].e.plan_menu.clear();
                continue;
            }
            if first_year {
                self.initial_arrangement(ctx, ents, k);
                continue;
            }
            // External employer decider (OfferBenefits) takes precedence for the decision.
            if let Some(d) = ctx.deciders.external(ActorKind::Employer).cloned() {
                if self.decide_external(ctx, ents, k, d.as_ref()) {
                    continue;
                }
            }
            self.decide_employer(ctx, people, ents, k);
        }
        self.price_menus(people, now);
        self.wage_pass_through(ctx, people);
    }

    /// Employers whose insurer has failed move to another carrier at once instead of waiting for the next annual round.
    /// Real group markets do not leave an employer without coverage for the rest of the year: a failed insurer's groups
    /// are placed (state regulators and guaranty associations arrange transfers; carriers must sell to any employer that
    /// applies, PHSA section 2702 guaranteed availability) and workers whose plan ended get a special enrollment period
    /// (set when the products retire). With no carrier selling group coverage in the region the employer self-funds when
    /// it is large enough, and otherwise stays without a plan until one returns.
    pub(crate) fn rehome_employers(&mut self, ctx: &mut Ctx, people: &People, ents: &Enterprises) {
        for k in 0..self.employers.len() {
            let rec = &self.employers[k];
            let Funding::FullyInsured { carrier } = rec.e.funding else { continue };
            if rec.e.workforce.headcount == 0 || ents.get(carrier).is_active() {
                continue;
            }
            let nf = rec.e.workforce.headcount as f64;
            let rec = rec.clone();
            let (funding, menu) = match self.pick_carrier(&*ctx, ents, &rec) {
                Some((c, _)) => (Funding::FullyInsured { carrier: c }, self.carrier_menu(c, rec.region)),
                None if nf >= self.p.esi_selffund_min_headcount && !self.self_funded_products().is_empty() => {
                    let sl = self.reinsurers.first().copied();
                    (Funding::SelfFunded { tpa: None, pbm: None, stop_loss: sl, attachment_point: rec.attachment }, self.self_funded_products())
                }
                None => continue,
            };
            let plans = self.plans_for(&menu, true);
            let r = &mut self.employers[k];
            r.e.funding = funding;
            r.e.plan_menu = plans;
            ctx.sink.incr("coverage.esi.rehomed_employers");
        }
        self.price_menus(people, ctx.month);
    }

    /// The plan menu for a list of products, with the employer's seed contribution to the savings account of a
    /// high-deductible plan (nothing for other plans); `with_hdhp` false leaves high-deductible plans out.
    fn plans_for(&self, menu: &[ProductId], with_hdhp: bool) -> SmallVec<[EmployerPlan; 4]> {
        let seed = money(self.p.esi_hsa_employer_contribution * self.cpi_level);
        menu.iter()
            .filter(|p| with_hdhp || self.products[p.idx()].kind != ProductKind::Hdhp)
            .enumerate()
            .map(|(j, p)| EmployerPlan {
                product: *p,
                tier: [PlanTier::Ppo, PlanTier::Hdhp, PlanTier::Hmo][j.min(2)],
                hsa_contribution: if self.products[p.idx()].kind == ProductKind::Hdhp { seed } else { Money::ZERO },
            })
            .collect()
    }

    /// A firm founded during the year sets up its benefits when it appears (the starting offer, funding and
    /// contribution rates by size band), instead of going without until the next annual decision.
    pub(crate) fn arrange_new_firms(&mut self, ctx: &Ctx, people: &People, ents: &Enterprises) {
        if self.new_firms.is_empty() {
            return;
        }
        let ks = std::mem::take(&mut self.new_firms);
        for k in ks {
            if self.employers[k].e.workforce.headcount > 0 {
                self.initial_arrangement(ctx, ents, k);
            }
            // A slot not staffed yet is arranged when its first workers arrive (see `sync_employers_in`).
        }
        self.price_menus(people, ctx.month);
    }

    /// The initial arrangements follow the KFF offer, self-funding, contribution and waiting-period shares of the
    /// parameter file (starting state only; later years are decisions).
    fn initial_arrangement(&mut self, ctx: &Ctx, ents: &Enterprises, k: usize) {
        let band = self.employers[k].e.size_band;
        let (offer_rate, sf_rate) = match band {
            SizeBand::Micro => (self.p.esi_initial_offer_rate_micro, self.p.esi_initial_self_funded_micro),
            SizeBand::Small => (self.p.esi_initial_offer_rate_small, self.p.esi_initial_self_funded_small),
            SizeBand::Mid => (self.p.esi_initial_offer_rate_mid, self.p.esi_initial_self_funded_mid),
            SizeBand::Large => (self.p.esi_initial_offer_rate_large, self.p.esi_initial_self_funded_large),
            SizeBand::Jumbo => (self.p.esi_initial_offer_rate_jumbo, self.p.esi_initial_self_funded_jumbo),
        };
        let id = self.employers[k].e.id;
        let u = |s: u32| u01(&ctx.seeds, StreamKind::Decision, id.raw(), 0, salt::EMPLOYER_INIT + s * 7);
        {
            // Employers without their own objectives and labor-market position get a spread of them.
            let r = &mut self.employers[k];
            if r.e.objectives == hs_core::employer::EmployerObjectives::default() {
                r.e.objectives = hs_core::employer::EmployerObjectives {
                    cost_weight: (0.2 + 0.6 * u(10)) as f32,
                    retention_weight: (0.1 + 0.6 * u(11)) as f32,
                    productivity_weight: (0.1 + 0.4 * u(12)) as f32,
                    worker_welfare_weight: (0.6 * u(13)) as f32,
                    compliance_risk_aversion: (0.2 + 0.6 * u(14)) as f32,
                };
            }
            if r.e.labor_market == hs_core::employer::LaborMarketPosition::default() {
                r.e.labor_market = hs_core::employer::LaborMarketPosition {
                    vacancy_rate: (0.02 + 0.06 * u(15)) as f32,
                    quit_rate: (0.12 + 0.25 * u(16)) as f32,
                    wage_premium_vs_market: 0.0,
                    benefits_as_recruiting_weight: (0.1 + 0.9 * u(17)) as f32,
                };
            }
        }
        // Low-wage and part-time-heavy employers are less likely to offer.
        let rec = &self.employers[k];
        // The band's offer rate is its mean over all firms, so the low-wage discount is balanced by a premium for the
        // others: the band average stays at the configured rate.
        let low_share = self.low_wage_share[band.index()];
        let discount = 0.85;
        let mean_factor = low_share * discount + (1.0 - low_share);
        let p_offer = (offer_rate * if rec.e.workforce.median_wage.dollars() < 30_000.0 { discount } else { 1.0 } / mean_factor.max(0.5)).min(1.0);
        let rec_region = rec.region;
        let mut carriers: Vec<EnterpriseId> = self.bearers.keys().copied().filter(|b| ents.get(*b).is_active() && !self.carrier_menu(*b, rec_region).is_empty()).collect();
        carriers.sort_unstable();
        let r = &mut self.employers[k];
        r.e.contribution = Contribution { single_share: self.p.esi_initial_single_share as f32, family_share: self.p.esi_initial_family_share as f32, flat_amounts: None };
        let waits = [0u16, 30, 60, 90];
        r.e.waiting_period_days = if u(3) < self.p.esi_initial_waiting_share { waits[1 + (u(4) * 3.0) as usize % 3] } else { 0 };
        r.e.eligibility.min_hours = self.p.esi_min_hours_initial as u8;
        r.e.eligibility.covers_part_time = false;
        if u(1) >= p_offer || carriers.is_empty() {
            r.e.funding = Funding::None;
            r.e.plan_menu.clear();
            r.offered_last = false;
            return;
        }
        r.offered_last = true;
        let carrier = carriers[(u(2) * carriers.len() as f64) as usize % carriers.len()];
        if u(5) < sf_rate {
            let sl = self.reinsurers.first().copied();
            let menu = self.products.iter().filter(|p| matches!(p.owner, Owner::SelfFunded)).map(|p| p.id).take(4).collect::<SmallVec<[ProductId; 4]>>();
            let plans = self.plans_for(&menu, true);
            let r = &mut self.employers[k];
            if !menu.is_empty() {
                r.e.funding = Funding::SelfFunded { tpa: Some(carrier), pbm: Some(carrier), stop_loss: sl, attachment_point: r.attachment };
                r.e.plan_menu = plans;
                return;
            }
        }
        let menu = self.carrier_menu(carrier, self.employers[k].region);
        let hdhp_ok = u(6) < self.p.esi_hdhp_share;
        let plans = self.plans_for(&menu, hdhp_ok);
        let r = &mut self.employers[k];
        r.e.funding = Funding::FullyInsured { carrier };
        r.e.plan_menu = plans;
        if r.e.plan_menu.is_empty() {
            r.e.funding = Funding::None;
            r.offered_last = false;
        }
    }

    /// Ask the external employer decider; returns `true` if it made the decision.
    fn decide_external(&mut self, ctx: &mut Ctx, ents: &Enterprises, k: usize, d: &dyn hs_core::decide::Decider) -> bool {
        let rec = self.employers[k].clone();
        let Some((carrier, _)) = self.pick_carrier(ctx, ents, &rec) else { return false };
        let menu = self.carrier_menu(carrier, rec.region);
        let mut quotes = Vec::new();
        for p in menu.iter() {
            let prod = &self.products[p.idx()];
            let per = self.workforce_quote(prod, &rec, &Funding::FullyInsured { carrier }).per_life;
            quotes.push(BenefitQuote {
                source: carrier,
                funding: Funding::FullyInsured { carrier },
                option: CoverageOption {
                    id: p.0,
                    product: Some(*p),
                    source: OptionSource::Employer,
                    name: prod.spec.name.clone(),
                    terms: prod.spec.describe(),
                    annual_premium_net: money(per),
                    deductible: prod.spec.cost_sharing.deductible,
                    coinsurance: prod.spec.cost_sharing.coinsurance,
                    oop_max: prod.spec.cost_sharing.oop_max,
                    network_breadth: 0.8,
                    is_current: rec.e.plan_menu.iter().any(|m| m.product == *p),
                },
                tier: PlanTier::Ppo,
                annual_cost_single: money(per),
                annual_cost_family: money(per * 2.5),
                admin_fee_per_member_month: Money::ZERO,
                stop_loss_premium: Money::ZERO,
                note: String::new(),
            });
        }
        let req = DecisionRequest::OfferBenefits {
            employer: EmployerView {
                id: rec.e.id,
                size_band: rec.e.size_band,
                industry: rec.e.industry,
                sector: rec.e.sector,
                unionized_share: rec.e.unionized_share,
                workforce: rec.e.workforce.clone(),
                finances: rec.e.finances,
                labor_market: rec.e.labor_market,
                objectives: rec.e.objectives,
                current: rec.e.offers_coverage().then(|| CurrentBenefits {
                    funding: rec.e.funding.clone(),
                    plan_menu: rec.e.plan_menu.to_vec(),
                    contribution: rec.e.contribution,
                    eligibility: rec.e.eligibility,
                    waiting_period_days: rec.e.waiting_period_days,
                    enrolled: rec.enrolled,
                    annual_cost: money(rec.cost_per_enrollee_last * rec.enrolled as f64),
                }),
                pass_through: PassThroughState { last_premium_change: 0.0, last_wage_adjustment: rec.wage_adj_last, pass_through_estimate: rec.pass_estimate },
                mandate_penalty_if_no_offer: self.pol.employer.mandate.as_ref().map(|m| m.penalty_per_fte.mul_f64(rec.e.workforce.full_time as f64)),
            },
            quotes,
            ichra_allowed: self.pol.employer.ichra_allowed,
            erisa_preemption: self.pol.employer.erisa_preemption,
        };
        let at = DecisionPoint { run_id: ctx.run_id, actor: ActorRef { kind: ActorKind::Employer, id: rec.e.id.raw() }, period: ctx.month };
        let mut rng = ctx.rng(StreamKind::Decision, rec.e.id.raw(), salt::DECIDE_EMPLOYER + 3);
        let Action::Benefits(o) = d.decide(&at, &req, &mut rng).action else { return false };
        let r = &mut self.employers[k];
        if !o.offer {
            if r.offered_last {
                ctx.sink.incr(keys::ESI_EMPLOYERS_DROPPING);
            }
            r.e.funding = Funding::None;
            r.e.plan_menu.clear();
            r.offered_last = false;
            return true;
        }
        r.e.funding = o.funding;
        r.e.plan_menu = o.plan_menu.into_iter().collect();
        r.e.contribution = o.contribution;
        r.e.eligibility = o.eligibility;
        r.e.waiting_period_days = o.waiting_period_days;
        r.offered_last = true;
        r.wage_adj_last = o.wage_adjustment;
        true
    }

    /// Pass changes in the cost of benefits through to wages, partly in the year of the change.
    fn wage_pass_through(&mut self, ctx: &mut Ctx, people: &mut People) {
        let mut cost_change = 0.0;
        let mut wage_change = 0.0;
        for k in 0..self.employers.len() {
            let rec = &mut self.employers[k];
            let n = self.workers[k].len();
            if n == 0 {
                continue;
            }
            let enrollees = rec.enrolled.max(1) as f64;
            // Employer cost per enrollee implied by this year's rates and contribution.
            let per_enrollee = if rec.e.offers_coverage() {
                let avg = rec.rates.iter().map(|r| r.per_life).sum::<f64>() / rec.rates.len().max(1) as f64;
                avg * rec.e.contribution.single_share as f64
            } else {
                0.0
            };
            let last = rec.cost_per_enrollee_last;
            rec.cost_per_enrollee_last = per_enrollee;
            if last <= 0.0 {
                continue;
            }
            let delta = per_enrollee - last;
            let payroll = rec.e.finances.payroll.dollars().max(1.0);
            let total_delta = delta * enrollees;
            // Wages absorb a share of the change, adjusting only partly this year.
            let want = -(rec.pass_estimate as f64) * total_delta / payroll;
            let adj = (want * self.p.esi_pass_through_speed).clamp(-self.p.esi_max_wage_adjust, self.p.esi_max_wage_adjust);
            rec.wage_adj_last = adj as f32;
            // The employer learns the long-run pass-through slowly toward the parameter (Gruber 1994; Anand 2016).
            rec.pass_estimate += (self.p.esi_pass_through_share as f32 - rec.pass_estimate) * 0.2;
            cost_change += total_delta;
            for w in &self.workers[k] {
                let i = w.idx();
                let dw = people.wage_annual[i].mul_f64(adj);
                people.wage_annual[i] += dw;
                people.income[i] += dw;
                wage_change += dw.dollars();
            }
        }
        if cost_change.abs() > 1.0 {
            ctx.sink.set_gauge(keys::WAGE_PASS_THROUGH, (-wage_change / cost_change).clamp(-2.0, 2.0));
        }
        self.cost_per_life_last = {
            let (s, c) = self.employers.iter().filter(|r| r.e.offers_coverage()).fold((0.0, 0), |a, r| (a.0 + r.rates.iter().map(|x| x.per_life).sum::<f64>() / r.rates.len().max(1) as f64, a.1 + 1));
            if c > 0 { s / c as f64 } else { self.cost_per_life_last }
        };
    }

    // ------------------------------------------------------------------ job loss, COBRA and job lock

    /// A worker's job ended: continue (COBRA), use a special enrollment period, or fall to Medicaid or uninsurance.
    pub(crate) fn job_loss(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises, person: PersonId, lost: EmployerId) {
        let now = ctx.month;
        let i = person.idx();
        let had_employer_plan = matches!(self.pc.source[i], Source::Employer(e) if e == lost);
        if !had_employer_plan {
            return;
        }
        self.pc.sep_until[i] = now + (self.p.choice_special_enrollment_days / 30.0).ceil() as u32;
        // Coverage through the former employer continues through the month of separation; COBRA or others from next.
        if self.pol.employer.cobra.is_none() {
            self.pc.source[i] = Source::None;
        }
        let was_family = self.pc.prem[i].lives > 1;
        self.choose_for(ctx, people, ents, person, Occasion::JobLoss);
        let _ = was_family;
    }

    /// Decide on another job, valuing the coverage of the current and the prospective employer.
    pub fn evaluate_job_offer(&mut self, ctx: &mut Ctx, people: &mut People, person: PersonId, offer: &JobOffer) -> JobDecision {
        let now = ctx.month;
        let i = person.idx();
        self.pc.ensure(people.len());
        let unit_now = self.unit_of(people, person, now);
        let opts_now = self.options_for(ctx, people, &unit_now, Occasion::Open);
        let src = self.pc.source[i];
        let current_cost = opts_now
            .iter()
            .filter(|o| o.product.is_some() && o.product == self.pc.prem[i].product && std::mem::discriminant(&o.source) == std::mem::discriminant(&src))
            .map(|o| o.cost)
            .fold(f64::INFINITY, f64::min);
        let alt_cost = opts_now.iter().filter(|o| !matches!(o.source, Source::Employer(_)) || o.product.is_none()).map(|o| o.cost).fold(f64::INFINITY, f64::min);
        let unins = opts_now.iter().find(|o| o.product.is_none()).map_or(0.0, |o| o.cost);
        let employer_cov = matches!(src, Source::Employer(_)) && current_cost.is_finite();
        let stay_cost = if employer_cov { current_cost } else { alt_cost.min(unins) };
        let lock_value = if employer_cov { (alt_cost - current_cost).max(0.0) } else { 0.0 };
        // The prospective job.
        let mut unit_new = self.unit_of(people, person, now);
        unit_new.employer = offer.employer;
        unit_new.tenure = Some(0);
        unit_new.hours = Some(offer.hours);
        let opts_new = self.options_for(ctx, people, &unit_new, Occasion::Open);
        let new_best = opts_new.iter().map(|o| o.cost).fold(f64::INFINITY, f64::min);
        let waiting = offer.employer.and_then(|e| self.employers.get(e.idx())).map_or(0.0, |r| if r.e.offers_coverage() { r.e.waiting_period_days as f64 } else { 0.0 });
        let gap_months = if waiting > 0.0 { waiting / 30.4 + self.p.esi_job_lock_gap_months } else { 0.0 };
        let bridge = alt_cost.min(unins);
        let gap_cost = gap_months / 12.0 * bridge;
        let wage_cur = people.wage_annual[i].dollars();
        let wage_gain = (offer.wage.dollars() - wage_cur) * (1.0 - people.marginal_tax_rate[i] as f64) * self.p.esi_job_lock_wage_discount;
        let noise = (u01(&ctx.seeds, StreamKind::Decision, person.raw(), now.0, salt::JOB) - 0.5) * 2.0 * self.p.choice_logit_scale;
        let coverage_delta = stay_cost - (new_best + gap_cost);
        let utility = wage_gain + coverage_delta + noise;
        let without_lock = wage_gain + (alt_cost.min(unins) - (new_best + gap_cost)).min(coverage_delta.max(0.0) + 0.0) + noise;
        let mut accept = utility > 0.0;
        // External consumer decider for sampled people.
        if ctx.deciders.consumer_uses_external(ctx.seeds.world, person.raw(), people.len() as u64)
            && let Some(d) = ctx.deciders.external(ActorKind::Consumer).cloned()
        {
            let cur_job = JobView {
                wage_annual: people.wage_annual[i],
                hours_per_week: people.hours_per_week[i],
                tenure_months: people.job_tenure_months[i],
                occupation_class: people.occupation_class[i],
                union_member: people.union_member[i],
                marginal_tax_rate: people.marginal_tax_rate[i],
                employer_size: people.employer(person).and_then(|e| self.employers.get(e.idx())).map_or(SizeBand::Micro, |r| r.e.size_band),
            };
            let req = DecisionRequest::ConsiderJobChange {
                person: self.person_view_pub(people, &unit_now, now),
                current_job: cur_job,
                current_benefits: None,
                offer: JobOfferView {
                    wage_annual: offer.wage,
                    hours_per_week: offer.hours,
                    benefits: None,
                    waiting_period_days: waiting as u16,
                    employer_size: offer.employer.and_then(|e| self.employers.get(e.idx())).map_or(SizeBand::Micro, |r| r.e.size_band),
                    note: String::new(),
                },
                job_lock_months: people.job_lock_months[i],
            };
            let at = DecisionPoint { run_id: ctx.run_id, actor: ActorRef { kind: ActorKind::Consumer, id: person.raw() }, period: now };
            let mut rng = ctx.rng(StreamKind::Decision, person.raw(), salt::JOB + 1);
            if let Action::Job { accept: a } = d.decide(&at, &req, &mut rng).action {
                accept = a;
            }
        }
        let job_locked = !accept && employer_cov && wage_gain + noise > 0.0 && without_lock > 0.0 && lock_value > 0.0;
        if job_locked {
            people.job_lock_months[i] = people.job_lock_months[i].saturating_add(1);
            ctx.sink.incr(keys::JOB_LOCK_DECLINED_MOVES);
        }
        JobDecision { accept, job_locked, lock_value, wage_gain }
    }

    pub(crate) fn person_view_pub(&self, people: &People, unit: &crate::choice::Unit, now: Month) -> hs_core::decide::PersonView {
        self.person_view_for(people, unit, now)
    }

    /// Is the person's employment now different from last month's? Returns `(lost employer, new employer)`.
    pub(crate) fn employment_change(&mut self, people: &People, person: PersonId) -> (Option<EmployerId>, Option<EmployerId>) {
        let now_e = match people.employment[person.idx()] {
            EmploymentStatus::Employed { employer } => Some(employer),
            _ => None,
        };
        let prev = self.pc.prev_employer[person.idx()];
        self.pc.prev_employer[person.idx()] = now_e;
        if prev != now_e { (prev, now_e) } else { (None, None) }
    }
}
