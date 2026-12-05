//! Individual and family coverage choice.
//!
//! A decision unit is an adult plus the dependents the adult can put on a policy. Every available option
//! (no coverage, the employer's menu, an ICHRA used on the individual market, COBRA, marketplace and direct
//! products, sharing ministries) is priced for the unit and scored by its certainty-equivalent cost: the net
//! premium weighted by its salience, plus expected out-of-pocket cost (capped by what bankruptcy lets a
//! household lose, Mahoney 2015), plus a risk-aversion penalty on its variance, less the value of care the
//! plan makes affordable, with present bias discounting benefits relative to premiums paid now. Frictions
//! sit on top: limited attention, inertia and switching costs, noise that falls with literacy, and advisors
//! (fee-only advisors improve choices; commission advisors steer toward high commissions). Add-on products
//! (Medigap-style wraparound, cash indemnity, health-status insurance, life-maintenance bundles) are
//! evaluated one by one against their expected payout.

use crate::Coverage;
use crate::actuarial::Terms;
use crate::pricing::Rating;
use crate::product::{Owner, Product, ProductKind, Segment, pays_bills};
use crate::state::{EmployerRec, PremFlow, Source};
use crate::util::{money, salt, u01};
use hs_core::contract::Pricing;
use hs_core::ctx::Ctx;
use hs_core::decide::{
    Action, ActorRef, CoverageOption, DecisionPoint, DecisionRequest, HealthView, OptionSource, PersonView,
};
use hs_core::employer::EmployerPlan;
use hs_core::ids::{EmployerId, EnterpriseId, PersonId, ProductId};
use hs_core::metrics::LifeEventKind;
use hs_core::people::{DeclineReason, EsiStatus, HolderRole, People, Sex};
use hs_core::policy::{AdvisorFeeRules, PublicCoverage};
use hs_core::rng::StreamKind;
use hs_core::scenario::ActorKind;
use hs_core::units::{Money, Month};
use smallvec::SmallVec;

/// When a choice is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Occasion {
    /// The annual open enrollment (and the initial state).
    Open,
    /// A special enrollment period after a qualifying event.
    Special,
    /// Temporary marketplace-wide opportunity with no employer enrollment event.
    Marketplace,
    /// Just lost a job with employer coverage.
    JobLoss,
    /// A worker's employer offer just began (new hire past the waiting period, or newly eligible hours): the
    /// plan's enrollment window, in which the employer menu and the individual market are both open.
    Eligible,
}

/// One option for a decision unit.
#[derive(Clone, Debug)]
#[allow(missing_docs)]
pub struct Opt {
    pub product: Option<ProductId>,
    pub source: Source,
    /// Additional children outside the primary filing family included in this group quote.
    pub nonresident: SmallVec<[PersonId; 2]>,
    /// Gross annual premium of all covered lives (dollars).
    pub gross: f64,
    /// Paid by the household (dollars per year).
    pub person: f64,
    /// Paid by an employer (dollars per year).
    pub employer: f64,
    /// Paid by the government (dollars per year).
    pub subsidy: f64,
    /// Certainty-equivalent cost to the household (dollars; lower is better).
    pub cost: f64,
    /// Commission fraction (for advisor steering).
    pub commission: f64,
    /// Employer HSA contribution included in the cost (dollars).
    pub hsa_employer: f64,
    pub name: String,
    pub option_source: OptionSource,
}

/// Facts about a decision unit.
#[derive(Clone)]
#[allow(missing_docs)]
pub struct Unit {
    pub head: PersonId,
    pub lives: SmallVec<[PersonId; 6]>,
    pub ratings: SmallVec<[Rating; 6]>,
    /// Members excluded from ACA assistance by full Medicaid/CHIP eligibility or existing Medicare coverage.
    pub public_mec: SmallVec<[bool; 6]>,
    pub income: f64,
    pub assets: f64,
    pub ratio: f64,
    /// Poverty ratio for marketplace tax credits and cost-sharing reductions.
    pub exchange_ratio: f64,
    pub lambda: f64,
    pub cap_per_life: f64,
    pub mtr: f64,
    pub region: usize,
    pub employer: Option<EmployerId>,
    /// Tenure at the employer being evaluated (for a prospective job).
    pub tenure: Option<u32>,
    /// Weekly hours at the employer being evaluated (for a prospective job).
    pub hours: Option<u8>,
}

impl Coverage {
    // ------------------------------------------------------------------ units

    /// The adult who holds the family's policy: the household's best-paid adult with an employer offer (family
    /// coverage through work is the main route for children), otherwise the household head.
    pub(crate) fn family_head(&self, people: &People, h: hs_core::ids::HouseholdId) -> PersonId {
        let head = people.household_head(h);
        let mut best: Option<(PersonId, i64)> = None;
        for m in people.living_members(h) {
            if people.employment[m.idx()].is_employed() && people.offered_esi[m.idx()] && !matches!(people.employment[m.idx()], hs_core::people::EmploymentStatus::Retired) {
                let w = people.wage_annual[m.idx()].0;
                if best.is_none_or(|(_, bw)| w > bw) {
                    best = Some((m, w));
                }
            }
        }
        best.map_or(head, |(m, _)| m)
    }

    /// Preferred policyholder within this person's filing family. Sharing an address
    /// alone cannot make an unrelated earner responsible for a spouse or child.
    pub(crate) fn policyholder(&self, people: &People, person: PersonId, now: Month) -> PersonId {
        if !people.has_family_roster() { return self.family_head(people, people.household[person.idx()]); }
        let first = crate::family::filer(people, person, now);
        let Some(second) = people.resident_spouse(first) else { return first };
        let rank = |p: PersonId| {
            let offer = people.offered_esi[p.idx()] && people.employment[p.idx()].is_employed();
            (offer, if offer { people.wage_annual[p.idx()].0 } else { 0 },
             p == people.household_head(people.household[p.idx()]), std::cmp::Reverse(p))
        };
        if rank(second) > rank(first) { second } else { first }
    }

    /// Dependents a household head can put on a policy (see [`Coverage::can_be_dependent`]).
    pub(crate) fn dependents_of(&self, people: &People, head: PersonId, now: Month) -> SmallVec<[PersonId; 5]> {
        let h = people.household[head.idx()];
        let mut v = SmallVec::new();
        if self.policyholder(people, head, now) != head {
            return v;
        }
        for m in people.living_members(h).filter(|m| *m != head) {
            if (!people.has_family_roster() || self.policyholder(people, m, now) == head)
                && self.can_be_dependent(people, head, m, now) {
                v.push(m);
            }
        }
        v
    }

    /// May `m` be covered on the household head's policy? Children under 19; people under 26 without an offer of
    /// their own; a spouse-like adult (within 15 years of the head's age) who is under 65 and has no job offer of their
    /// own, or whose own offer they leave for the head's plan (a stable household draw against
    /// `coverage.esi.spouse_on_partner_plan`, lower earners only); other non-working adults under 65.
    pub(crate) fn can_be_dependent(&self, people: &People, head: PersonId, m: PersonId, now: Month) -> bool {
        use hs_core::people::EmploymentStatus::Retired;
        let age = people.age_years(m, now);
        if people.household[head.idx()] != people.household[m.idx()] {
            return age < u32::from(self.pol.insurance.nonresident_child_age_limit) && people.children_of(head).contains(&m);
        }
        let spouse = people.resident_spouse(head) == Some(m);
        if people.has_family_roster() && !spouse {
            if !crate::family::parent_of(people, head, m) { return false; }
            if age >= 19 {
                return age < u32::from(self.pol.insurance.nonresident_child_age_limit)
                    || age < 24 && people.employment[m.idx()] == hs_core::people::EmploymentStatus::Student;
            }
        }
        if age < 19 {
            return !self.medicaid_only_child(people, m, now);
        }
        let employed = people.employment[m.idx()].is_employed();
        let own_offer = employed && people.offered_esi[m.idx()];
        if age < 26 && !own_offer {
            return true;
        }
        if people.employment[m.idx()] == Retired || age >= 65 {
            return false;
        }
        let spouse_like = spouse || (age as i64 - people.age_years(head, now) as i64).abs() <= 15;
        if !spouse_like {
            return !employed;
        }
        if !own_offer {
            return true;
        }
        let hh = people.household[head.idx()];
        let draw = match self.seeds {
            Some(s) => u01(&s, StreamKind::Decision, hh.raw(), 0, salt::SPOUSE_PLAN),
            None => 1.0,
        };
        draw < self.p.esi_spouse_on_partner_plan && people.wage_annual[m.idx()] <= people.wage_annual[head.idx()]
    }

    /// A child who holds Medicaid or CHIP and is not one of the few (`coverage.medicaid.dual_child_share`) carried on a
    /// private policy as well: parents do not put such a child on the family plan.
    fn medicaid_only_child(&self, people: &People, m: PersonId, now: Month) -> bool {
        let mdp = self.program_product(hs_market_api::PublicProgram::Medicaid);
        if !people.active_holdings(m, now).any(|h| h.product == mdp) {
            return false;
        }
        match self.seeds {
            Some(s) => u01(&s, StreamKind::Decision, m.raw(), 0, salt::MEDICAID_DUAL) >= self.p.medicaid_dual_child_share,
            None => false,
        }
    }

    /// Whose traits (risk aversion, literacy, present bias, inertia) drive a decision for this person: a parent (the
    /// family head) for a child, the person otherwise.
    pub(crate) fn decider(&self, people: &People, person: PersonId, now: Month) -> PersonId {
        if people.age_years(person, now) < 18 { self.policyholder(people, person, now) } else { person }
    }

    /// Build the decision unit of an adult (or of the household head with the dependents).
    pub(crate) fn unit_of(&self, people: &People, adult: PersonId, now: Month) -> Unit {
        let i = adult.idx();
        let mut lives: SmallVec<[PersonId; 6]> = SmallVec::new();
        lives.push(adult);
        lives.extend(self.dependents_of(people, adult, now));
        let ratings: SmallVec<[Rating; 6]> = lives.iter().map(|l| self.rating_of(people, *l, now)).collect();
        let public_mec: SmallVec<[bool; 6]> = lives.iter().map(|l| {
            self.medicaid_eligible(people, *l, now) || people.active_holdings(*l, now)
                .any(|h| matches!(self.products[h.product.idx()].program(),
                    Some(hs_market_api::PublicProgram::Medicaid | hs_market_api::PublicProgram::Medicare)))
        }).collect();
        let family = crate::family::resources(people, adult, now, false);
        let income = family.income.dollars().max(0.0);
        let assets = family.assets.dollars().max(0.0);
        let wealth = (income + 0.25 * assets).clamp(self.p.choice_risk_scale_wealth * 0.25, self.p.choice_risk_scale_wealth * 6.0).max(1000.0);
        let ti = self.decider(people, adult, now).idx();
        let lambda = (people.risk_aversion[ti] as f64).max(0.0) / wealth;
        let cap_total = self.p.choice_bankruptcy_income_share * income + (assets - self.p.bk_asset_exemption).max(0.0);
        let ratio = income / self.fpl(family.size);
        let exchange_ratio = if self.aca_on() { income / self.exchange_cutoff(people, adult, now, family.size) } else { ratio };
        Unit {
            head: adult,
            public_mec,
            ratio,
            exchange_ratio,
            cap_per_life: (cap_total / lives.len() as f64).max(500.0),
            lives,
            ratings,
            income,
            assets,
            lambda,
            mtr: people.marginal_tax_rate[i] as f64,
            region: self.region_of(people, adult),
            employer: people.employer(adult),
            tenure: None,
            hours: None,
        }
    }

    // ------------------------------------------------------------------ pricing a unit

    /// Annual premium components, either one employer tier or separately rated lives.
    /// Returns `None` if a member is declined.
    pub(crate) fn unit_premiums(&self, prod: &Product, rec: Option<&EmployerRec>, unit: &Unit, people: &People, now: Month) -> Option<SmallVec<[f64; 6]>> {
        if let Some(price) = rec.and_then(|r| self.pooled_tier(prod, r, unit.lives.len())) {
            return Some(smallvec::smallvec![price]);
        }
        let mut v: SmallVec<[f64; 6]> = SmallVec::new();
        for (k, life) in unit.lives.iter().enumerate() {
            let r = &unit.ratings[k];
            let p = match (prod.segment, rec) {
                (Segment::Group, Some(rec)) => self.group_premium(prod, rec, r),
                (Segment::Group, None) => return None,
                _ => self.premium_for(prod, r, people, *life, now)?,
            };
            v.push(p);
        }
        // Family pricing: at most `family_cap` lives are charged, the most expensive first.
        let cap = self.p.esi_family_cap.max(1.0) as usize;
        if v.len() > cap {
            v.sort_by(|a, b| b.total_cmp(a));
            v.truncate(cap);
        }
        Some(v)
    }

    /// Does public coverage exclude the head from ACA financial assistance?
    fn head_has_public_mec(&self, unit: &Unit) -> bool {
        matches!(self.pol.coverage, PublicCoverage::CurrentUs { .. }) && unit.public_mec.first().copied().unwrap_or(false)
    }

    /// Premium tax credit for the unit's exchange premiums (dollars per year); zero if not eligible.
    fn unit_ptc(&self, unit: &Unit, offer_affordable: bool) -> f64 {
        if offer_affordable {
            return 0.0;
        }
        match self.pol.coverage {
            PublicCoverage::MandateSubsidy => {
                let cap = self.p.public_mandate_premium_cap_share * unit.income;
                let bench = self.unit_benchmark(unit);
                (bench - cap).max(0.0)
            }
            _ => match self.ptc_contribution(unit.exchange_ratio) {
                Some(frac) => (self.unit_benchmark(unit) - frac * unit.income).max(0.0),
                None => 0.0,
            },
        }
    }

    pub(crate) fn unit_benchmark(&self, unit: &Unit) -> f64 {
        let b = self.benchmark.get(unit.region).copied().unwrap_or(0.0);
        // Lives with qualifying public coverage are not part of the credit (ACA, 26 U.S.C. 36B(c)(2)(B)).
        let aca = matches!(self.pol.coverage, PublicCoverage::CurrentUs { .. });
        let mut v: SmallVec<[f64; 6]> = unit
            .ratings
            .iter()
            .zip(unit.public_mec.iter())
            .filter(|(_, e)| !(aca && **e))
            .map(|(r, _)| b * self.individual_age_factor(r.age, f64::INFINITY, r.market) / self.age_norm)
            .collect();
        let cap = self.p.esi_family_cap.max(1.0) as usize;
        if v.len() > cap {
            v.sort_by(|a, b| b.total_cmp(a));
            v.truncate(cap);
        }
        v.iter().sum()
    }

    /// Nested cost sharing of a primary program (if any) and a plan: what the member pays on `spends`.
    fn oop_stats(&self, spends: &[f64], base: &Terms, sup: Option<&Terms>, cap: f64, copay: f64, pay_share: f64) -> (f64, f64) {
        let n = spends.len() as f64;
        let (mut m1, mut m2) = (0.0, 0.0);
        for &s in spends {
            let after_base = base.member_pays(s);
            let mut m = match sup {
                Some(t) => t.member_pays(after_base).min(after_base),
                None => after_base,
            };
            m = (m - copay).max(0.0) * pay_share;
            // Beyond what the household can pay it files for bankruptcy: filing cost, stigma and worse credit.
            let c = m.min(cap) + if m > cap { self.p.bk_filing_cost + self.p.bk_stigma + self.p.bk_credit_penalty_share * (m - cap) } else { 0.0 };
            m1 += c;
            m2 += c * c;
        }
        let mean = m1 / n;
        (mean, (m2 / n - mean * mean).max(0.0))
    }

    /// Share of a patient bill an uninsured household in this FPL band expects to pay itself: learned from the
    /// simulation's own collections (charity, bad debt and bankruptcy take the rest); the prior before the first year.
    pub(crate) fn pay_share(&self, ratio: f64, uninsured: bool) -> f64 {
        // Insured households are taken to pay their cost sharing in full (it is what plan generosity is compared by);
        // the learned share applies to going without.
        if !uninsured {
            return 1.0;
        }
        let v = self.paid_share[1][crate::fpl_band6(ratio)];
        let v = if v >= 0.0 { v } else { self.p.choice_uninsured_paid_share_prior };
        // People count on only part of the non-payment that uninsured patients like them end up with.
        1.0 - self.p.choice_nonpayment_anticipation.clamp(0.0, 1.0) * (1.0 - v)
    }

    /// Certainty-equivalent annual cost of holding terms `t` (None means no plan at all) for the unit, as
    /// out-of-pocket risk only; premiums are added by the caller. `base` is a program already held.
    pub(crate) fn risk_cost(&self, unit: &Unit, t: Option<(&Product, Terms, f64)>, base: Option<(&Terms, f64)>, scratch: &mut Vec<f64>) -> f64 {
        let nobase = Terms { ded: f64::INFINITY, coins: 1.0, oop_max: f64::INFINITY };
        let mut total = 0.0;
        let mut benefit = 0.0;
        let ref_mult = crate::actuarial::utilization_multiplier(self.p.cost_moral_hazard_slope, 0.0, self.p.cost_reference_av);
        let unins_mult = ref_mult;
        for r in unit.ratings.iter() {
            let rf = self.region_factor(r.region);
            let (mult, price) = match (&t, base) {
                (Some((p, _, _)), _) => (p.util_mult, p.price_mult),
                (None, Some((_, m))) => (m, 1.0),
                (None, None) => (ref_mult, self.p.choice_cash_price_multiple),
            };
            let mean = r.perceived * mult * price * self.price_level * rf;
            self.grid.spends(mean, r.sigma, scratch);
            let (btm, copay) = match (&t, base) {
                (Some((_, tt, c)), None) => (*tt, *c),
                (_, Some((bt, _))) => (*bt, 0.0),
                _ => (nobase, 0.0),
            };
            let sup = if base.is_some() { t.as_ref().map(|(_, tt, _)| tt) } else { None };
            let (mean_oop, var) = self.oop_stats(scratch, &btm, sup, unit.cap_per_life, copay, self.pay_share(unit.ratio, t.is_none() && base.is_none()));
            total += mean_oop + 0.5 * unit.lambda * var;
            // Care that coverage makes affordable has value: the extra spending over what an uninsured person would use
            // (the uninsured forgo or defer care, which costs health), valued at `choice_care_value_share` per dollar.
            let unins_mean = r.perceived * unins_mult * self.price_level * rf * self.p.choice_cash_price_multiple;
            benefit += self.p.choice_care_value_share * (mean - unins_mean).max(0.0);
        }
        total - benefit
    }

    /// Diagnostics: the options of an adult's decision unit at open enrollment, as (name, cost in the choice, premium
    /// the household pays, subsidy), and the uninsured option's parts (expected out-of-pocket, risk premium, value of
    /// the care coverage would add) next to the same parts under the cheapest plan.
    pub fn trace_options(&self, ctx: &Ctx, people: &People, adult: PersonId) -> (Vec<(String, f64, f64, f64)>, [f64; 3], [f64; 3], f64, f64) {
        let unit = self.unit_of(people, adult, ctx.month);
        let opts = self.options_for(ctx, people, &unit, Occasion::Open);
        let rows = opts.iter().map(|o| (o.name.clone(), o.cost, o.person, o.subsidy)).collect();
        let mut scratch = Vec::new();
        let parts = |t: Option<(&Product, Terms, f64)>, scratch: &mut Vec<f64>| {
            let nobase = Terms { ded: f64::INFINITY, coins: 1.0, oop_max: f64::INFINITY };
            let ref_mult = crate::actuarial::utilization_multiplier(self.p.cost_moral_hazard_slope, 0.0, self.p.cost_reference_av);
            let mut out = [0.0; 3];
            for r in unit.ratings.iter() {
                let rf = self.region_factor(r.region);
                let (mult, price) = match &t { Some((p, _, _)) => (p.util_mult, p.price_mult), None => (ref_mult, self.p.choice_cash_price_multiple) };
                let mean = r.perceived * mult * price * self.price_level * rf;
                self.grid.spends(mean, r.sigma, scratch);
                let (btm, copay) = match &t { Some((_, tt, c)) => (*tt, *c), None => (nobase, 0.0) };
                let (m, var) = self.oop_stats(scratch, &btm, None, unit.cap_per_life, copay, self.pay_share(unit.ratio, t.is_none()));
                out[0] += m;
                out[1] += 0.5 * unit.lambda * var;
                let unins_mean = r.perceived * ref_mult * self.price_level * rf * self.p.choice_cash_price_multiple;
                out[2] += self.p.choice_care_value_share * (mean - unins_mean).max(0.0);
            }
            out
        };
        let none = parts(None, &mut scratch);
        let cheapest = opts.iter().filter(|o| o.product.is_some()).min_by(|a, b| a.person.total_cmp(&b.person)).and_then(|o| o.product);
        let plan = cheapest.map_or([0.0; 3], |pid| {
            let prod = &self.products[pid.idx()];
            let terms = self.unit_terms(prod, &unit);
            parts(Some((prod, terms, prod.spec.cost_sharing.copay_primary.dollars())), &mut scratch)
        });

        (rows, none, plan, unit.income, unit.cap_per_life)
    }

    // ------------------------------------------------------------------ option set

    /// Terms of a product for a unit, with cost-sharing reductions for eligible silver plans.
    pub(crate) fn unit_terms(&self, prod: &Product, unit: &Unit) -> Terms {
        let scale = unit.income / self.p.fin_median_income;
        let mut t = Terms::from_spec(&prod.spec.cost_sharing, scale);
        let csr = if self.is_exchange_silver(prod) && !self.head_has_public_mec(unit) { self.csr_target(unit.exchange_ratio) } else { 0 };
        if csr > 0 {
            t = t.scaled(((1.0 - csr as f64 / 100.0) / (1.0 - prod.av).max(0.01)).clamp(0.0, 1.0));
        }
        t
    }

    /// A parent may purchase employer coverage for known children who live elsewhere.
    /// Compare the incremental family premium and each child's avoided uninsured risk.
    /// Separate households keep their own resources and marketplace tax units.
    #[allow(clippy::too_many_arguments)]
    fn nonresident_group_offer(&self, people: &People, unit: &Unit, prod: &Product, rec: &EmployerRec, now: Month,
                               resident: &Opt, beta: f64, scratch: &mut Vec<f64>) -> Option<Opt> {
        let extra: SmallVec<[PersonId; 2]> = people.children_of(unit.head).iter().copied().filter(|&child| {
            people.is_alive(child) && !unit.lives.contains(&child)
                && self.can_be_dependent(people, unit.head, child, now)
                && (self.pc.source[child.idx()] == Source::Dependent(unit.head)
                    || self.pc.source[child.idx()] == Source::None && !people.is_insured(child, now))
        }).collect();
        if extra.is_empty() { return None; }
        let mut extended = unit.clone();
        let mut risk_delta = 0.0;
        for &child in &extra {
            let individual = self.single(&self.unit_of(people, child, now));
            extended.lives.push(child);
            extended.ratings.push(individual.ratings[0]);
            extended.public_mec.push(individual.public_mec[0]);
            risk_delta += self.dependent_risk_delta(people, child, now, prod, &individual, scratch);
        }
        let gross = self.unit_premiums(prod, Some(rec), &extended, people, now)?.iter().sum::<f64>();
        let employer = rec.e.contribution.employer_pays(money(gross), true).dollars().clamp(0.0, gross);
        let person = gross - employer;
        let after_tax = if self.pol.tax.employer_exclusion { 1.0 - unit.mtr } else { 1.0 };
        let extra_hsa = if prod.kind == ProductKind::Hdhp && unit.lives.len() == 1 {
            self.p.choice_hsa_use * (self.hsa_limit(true) - self.hsa_limit(false)) * unit.mtr
        } else { 0.0 };
        Some(Opt { gross, person, employer, nonresident: extra,
            cost: resident.cost + after_tax * (person - resident.person) + beta * risk_delta - extra_hsa,
            name: format!("{} including additional dependent children", resident.name), ..resident.clone() })
    }

    fn dependent_risk_delta(&self, people: &People, child: PersonId, now: Month, prod: &Product, individual: &Unit, scratch: &mut Vec<f64>) -> f64 {
        let terms = self.unit_terms(prod, individual);
        let insured = (prod, terms, prod.spec.cost_sharing.copay_primary.dollars());
        let public = self.primary_program(people, child, now);
        let base = public.as_ref().map(|(_, terms, mult)| (terms, *mult));
        self.risk_cost(individual, Some(insured), base, scratch) - self.risk_cost(individual, None, base, scratch)
    }

    fn current_nonresident(&self, people: &People, unit: &Unit, product: ProductId, now: Month) -> SmallVec<[PersonId; 2]> {
        let head = unit.head;
        people.children_of(head).iter().copied().filter(|&child|
            people.is_alive(child) && !unit.lives.contains(&child)
                && self.pc.source[child.idx()] == Source::Dependent(head)
                && self.can_be_dependent(people, head, child, now) && self.renewable(people, child, product, now)).collect()
    }

    /// The employer's offer to this unit's head, if any: record and eligibility.
    fn employer_offer<'a>(&'a self, people: &People, unit: &Unit) -> Option<&'a EmployerRec> {
        let e = unit.employer?;
        let rec = self.employers.get(e.idx())?;
        if !rec.e.offers_coverage() {
            return None;
        }
        let i = unit.head.idx();
        let tenure = unit.tenure.unwrap_or(people.job_tenure_months[i]);
        let hours = unit.hours.unwrap_or(people.hours_per_week[i]);
        let tenure_ok = tenure as f64 * 30.4 >= rec.e.waiting_period_days as f64;
        (rec.e.is_eligible(hours, false) && tenure_ok && (hours as f64) >= self.p.esi_min_offer_hours).then_some(rec)
    }

    /// Does the worker's employer offer coverage to a worker of this class (hours), ignoring any waiting period?
    pub(crate) fn has_current_offer(&self, people: &People, person: PersonId) -> bool {
        let Some(e) = people.employer(person) else { return false };
        let Some(rec) = self.employers.get(e.idx()) else { return false };
        let hours = people.hours_per_week[person.idx()];
        rec.e.offers_coverage() && rec.e.is_eligible(hours, false) && hours as f64 >= self.p.esi_min_offer_hours
    }

    /// Is the worker waiting out the employer's waiting period?
    pub(crate) fn in_waiting_period(&self, people: &People, person: PersonId) -> bool {
        let Some(e) = people.employer(person) else { return false };
        let Some(rec) = self.employers.get(e.idx()) else { return false };
        rec.e.offers_coverage() && (people.job_tenure_months[person.idx()] as f64 * 30.4) < rec.e.waiting_period_days as f64
    }

    /// All options for the unit.
    pub(crate) fn options_for(&self, ctx: &Ctx, people: &People, unit: &Unit, occasion: Occasion) -> Vec<Opt> {
        self.options_and_credit(ctx, people, unit, occasion).0
    }

    /// The available individual-market credit before it is capped by any one
    /// plan's price. An insurer can use the same amount when quoting a new design.
    pub(super) fn options_and_credit(&self, ctx: &Ctx, people: &People, unit: &Unit, occasion: Occasion) -> (Vec<Opt>, f64) {
        let now = ctx.month;
        let i = unit.head.idx();
        let affinity_draw = u01(&ctx.seeds, StreamKind::Social, unit.head.raw(), now.year().0, salt::AFFINITY);
        let mut out: Vec<Opt> = Vec::with_capacity(16);
        let mut scratch = Vec::with_capacity(32);
        let ti = self.decider(people, unit.head, now).idx();
        let lit = people.health_literacy[ti] as f64;
        let beta = 1.0 - self.p.choice_present_bias_weight * (1.0 - people.present_bias[ti] as f64).clamp(0.0, 1.0) * 0.5;
        let w = 1.0;
        let primary_prog = self.primary_program(people, unit.head, now);
        let base_terms = primary_prog.map(|(_, t, _)| t);
        let universal_blocks = matches!(self.pol.coverage, PublicCoverage::SinglePayer);
        let pen = self.mandate_penalty(unit) * self.p.choice_mandate_response;
        // Uninsured (or only a public primary).
        {
            let rc = self.risk_cost(unit, None, base_terms.as_ref().map(|t| (t, primary_prog.map_or(1.0, |p| p.2))), &mut scratch);
            out.push(Opt {
                product: None,
                source: Source::None,
                nonresident: SmallVec::new(),
                gross: 0.0,
                person: 0.0,
                employer: 0.0,
                subsidy: 0.0,
                cost: beta * rc + if primary_prog.is_none() { pen + self.p.choice_uninsured_stigma } else { 0.0 },
                commission: 0.0,
                hsa_employer: 0.0,
                name: "no private coverage".into(),
                option_source: OptionSource::None,
            });
        }
        if universal_blocks {
            return (out, 0.0);
        }
        let mut offer_affordable = false;
        let mut cheapest_single = f64::INFINITY;
        // Employer menu.
        if occasion != Occasion::Special || self.pc.source[i] == Source::None || matches!(self.pc.source[i], Source::Employer(_)) {
            if let Some(rec) = self.employer_offer(people, unit) {
                let menu: SmallVec<[EmployerPlan; 4]> = rec.e.plan_menu.clone();
                let family = unit.lives.len() > 1;
                for plan in menu.iter() {
                    let prod = &self.products[plan.product.idx()];
                    if !prod.active {
                        continue;
                    }
                    let Some(prem) = self.unit_premiums(prod, Some(rec), unit, people, now) else { continue };
                    let gross: f64 = prem.iter().sum();
                    let employer = rec.e.contribution.employer_pays(money(gross), family).dollars().clamp(0.0, gross);
                    let person = gross - employer;
                    if !family {
                        cheapest_single = cheapest_single.min(person);
                    } else if let Some(sp) = self.unit_premiums(prod, Some(rec), &self.single(unit), people, now) {
                        let s: f64 = sp.iter().sum();
                        let e1 = rec.e.contribution.employer_pays(money(s), false).dollars().clamp(0.0, s);
                        cheapest_single = cheapest_single.min(s - e1);
                    }
                    let terms = self.unit_terms(prod, unit);
                    let copay = prod.spec.cost_sharing.copay_primary.dollars();
                    let rc = self.risk_cost(unit, Some((prod, terms, copay)), base_terms.as_ref().map(|t| (t, 1.0)), &mut scratch);
                    let hsa = if prod.kind == ProductKind::Hdhp { plan.hsa_contribution.dollars() + self.p.choice_hsa_use * self.hsa_limit(family) * unit.mtr } else { 0.0 };
                    let tax = if self.pol.tax.employer_exclusion { 1.0 - unit.mtr } else { 1.0 };
                    let resident_offer = Opt {
                        product: Some(plan.product),
                        source: Source::Employer(rec.e.id),
                        nonresident: SmallVec::new(),
                        gross,
                        person,
                        employer,
                        subsidy: 0.0,
                        cost: w * person * tax + beta * rc - hsa,
                        commission: 0.0,
                        hsa_employer: plan.hsa_contribution.dollars(),
                        name: prod.spec.name.clone(),
                        option_source: OptionSource::Employer,
                    };
                    let extended = self.nonresident_group_offer(people, unit, prod, rec, now, &resident_offer, beta, &mut scratch);
                    out.push(resident_offer);
                    out.extend(extended);
                }
                if unit.income > 0.0 && cheapest_single.is_finite() {
                    offer_affordable = self.pol.employer.mandate.as_ref().is_some_and(|m| cheapest_single <= m.affordability_pct as f64 * unit.income) || self.pol.employer.mandate.is_none() && cheapest_single <= 0.0996 * unit.income;
                }
                // ICHRA: the employer gives a tax-free allowance to spend on individual coverage.
                if let hs_core::employer::Funding::Ichra { allowance } = rec.e.funding {
                    self.individual_options(affinity_draw, people, unit, now, &mut out, &mut scratch, beta, w, base_terms.as_ref(), allowance.dollars(), false, Some(rec.e.id));
                }
            }
        }
        // COBRA continuation.
        if let Source::Employer(e) = self.pc.source[i]
            && occasion == Occasion::JobLoss
            && let Some(opt) = self.cobra_option(people, unit, e, now, &mut scratch, beta, w, base_terms.as_ref())
        {
            out.push(opt);
        }
        // Individual market (marketplace and direct).
        let available_credit = if people.age_years(unit.head, now) < 65 || primary_prog.is_none() {
            self.individual_options(affinity_draw, people, unit, now, &mut out, &mut scratch, beta, w, base_terms.as_ref(), 0.0, offer_affordable, None)
        } else {
            0.0
        };
        let rule = self.pol.tax.shared_responsibility;
        if rule.income_rate > 0.0 && matches!(self.pol.coverage, PublicCoverage::CurrentUs { .. }) {
            let penalty = self.income_based_mandate(people, unit, now, &out, cheapest_single) * self.p.choice_mandate_response;
            for option in &mut out {
                // A short-term medical plan does not satisfy the mandate. Members of qualifying
                // health care sharing ministries are exempt. Employer plans supply qualifying coverage.
                if option.product.is_none() || option.product.is_some_and(|pid| self.products[pid.idx()].kind == ProductKind::ShortTerm) {
                    option.cost += penalty;
                }
            }
        }
        let _ = lit;
        // Under an individual mandate everyone is enrolled in a plan (automatic enrollment is the enforcement): the
        // basic plans that carry the premium subsidy, of which a household takes one it can pay. A household whose
        // chosen plan would cost more than its premium budget (income share) is placed in the cheapest plan instead;
        // the subsidy brings that to at most the income-share cap.
        if matches!(self.pol.coverage, PublicCoverage::MandateSubsidy) && out.len() > 1 && primary_prog.is_none() && self.p.public_mandate_auto_enroll >= 0.5 {
            let basic = |o: &Opt| o.product.is_some_and(|p| self.products[p.idx()].on_exchange || o.source.employer_id().is_some());
            if out.iter().any(&basic) {
                out.retain(&basic);
            } else {
                out.retain(|o| o.product.is_some());
            }
            let budget = unit.income * self.p.fin_premium_income_share;
            let payable: Vec<bool> = out.iter().map(|o| o.person <= budget).collect();
            if payable.iter().any(|p| *p) {
                let mut k = 0;
                out.retain(|_| {
                    k += 1;
                    payable[k - 1]
                });
            } else if let Some(cheapest) = out.iter().map(|o| o.person).min_by(f64::total_cmp) {
                out.retain(|o| o.person <= cheapest);
            }
        }
        // Premium differences between plans are more salient than their value (Abaluck and Gruber 2011);
        // the margin between being covered and not uses weight one.
        let tax_adj = |o: &Opt| self.after_tax_premium(o, unit);
        let min_prem = out.iter().filter(|o| o.product.is_some()).map(&tax_adj).fold(f64::INFINITY, f64::min);
        if min_prem.is_finite() {
            let extra = self.p.choice_premium_weight - 1.0;
            let adj: Vec<f64> = out.iter().map(|o| if o.product.is_some() { extra * (tax_adj(o) - min_prem) } else { 0.0 }).collect();
            for (o, a) in out.iter_mut().zip(adj) {
                o.cost += a;
            }
        }
        if occasion == Occasion::Marketplace {
            // Employer affordability still sets eligibility for the marketplace credit.
            let held = self.pc.prem[i].product;
            out.retain(|o| o.product.is_none() || o.option_source == OptionSource::Marketplace
                || (o.source == Source::Individual && o.product == held));
        }
        (out, available_credit)
    }

    pub(super) fn after_tax_premium(&self, o: &Opt, unit: &Unit) -> f64 {
        if o.source.employer_id().is_some() && self.pol.tax.employer_exclusion {
            o.person * (1.0 - unit.mtr)
        } else {
            o.person
        }
    }

    fn single(&self, unit: &Unit) -> Unit {
        Unit {
            head: unit.head,
            lives: SmallVec::from_slice(&unit.lives[..1]),
            ratings: SmallVec::from_slice(&unit.ratings[..1]),
            public_mec: SmallVec::from_slice(&unit.public_mec[..1]),
            income: unit.income,
            assets: unit.assets,
            ratio: unit.ratio,
            exchange_ratio: unit.exchange_ratio,
            lambda: unit.lambda,
            cap_per_life: unit.cap_per_life,
            mtr: unit.mtr,
            region: unit.region,
            employer: unit.employer,
            tenure: unit.tenure,
            hours: unit.hours,
        }
    }

    pub(crate) fn hsa_limit(&self, family: bool) -> f64 {
        let lim = if family { self.hsa_family_limit } else { self.hsa_self_limit };
        lim * self.pol.tax.hsa.limit_multiplier as f64 * if self.pol.tax.hsa.enabled { 1.0 } else { 0.0 }
    }

    /// Mandate penalty the unit would pay for being uninsured (dollars per year).
    pub(crate) fn mandate_penalty(&self, unit: &Unit) -> f64 {
        match self.pol.coverage {
            PublicCoverage::MandateSubsidy => {
                let bench = self.unit_benchmark(unit);
                self.p.public_mandate_penalty_share_premium * bench
            }
            PublicCoverage::CurrentUs { .. } if self.pol.tax.shared_responsibility.income_rate == 0.0 => self.p.aca_mandate_penalty * unit.lives.len().min(2) as f64,
            _ => 0.0,
        }
    }

    /// Liability if this insurance unit declines qualifying private coverage for a full year.
    /// The simulation infers filing status from the household and uses its simulated premium offers.
    fn income_based_mandate(&self, people: &People, unit: &Unit, now: Month, menu: &[Opt], single: f64) -> f64 {
        let rule = self.pol.tax.shared_responsibility;
        let mut family = f64::INFINITY;
        let mut bronze = f64::INFINITY;
        let mut other_metal = f64::INFINITY;
        for o in menu {
            let Some(pid) = o.product else { continue };
            let p = &self.products[pid.idx()];
            if matches!(o.source, Source::Employer(_)) {
                family = family.min(o.person);
            } else if p.on_exchange && crate::product::exchange_medical(p.kind) {
                other_metal = other_metal.min(o.person);
                if p.av < 0.65 { bronze = bronze.min(o.person); }
            }
        }
        if !family.is_finite() {
            family = if bronze.is_finite() { bronze } else { other_metal };
        }
        let head_age = people.age_years(unit.head, now);
        let mut joint = false;
        let mut dependent = false;
        for m in people.living_members(people.household[unit.head.idx()]).filter(|m| *m != unit.head) {
            let age = people.age_years(m, now);
            if people.has_family_roster() {
                joint |= people.resident_spouse(unit.head) == Some(m);
                dependent |= age < 18 && crate::family::filer(people, m, now) == crate::family::filer(people, unit.head, now);
            } else {
                joint |= head_age >= 18 && age >= 18 && head_age.abs_diff(age) <= 15;
                dependent |= age < 18;
            }
        }
        let threshold = if joint { 2.0 * f64::from(rule.single_filing_threshold) }
            else if dependent { f64::from(rule.head_filing_threshold) } else { f64::from(rule.single_filing_threshold) };
        let mut adults = 0;
        let mut children = 0;
        for (&id, rating) in unit.lives.iter().zip(&unit.ratings) {
            let required = if id == unit.head && single.is_finite() { single } else { family };
            if required > rule.affordability_share * unit.income { continue; }
            if people.active_holdings(id, now).any(|h| self.products[h.product.idx()].segment == Segment::Public) { continue; }
            if rating.age < 18 { children += 1; } else { adults += 1; }
        }
        rule.annual_amount(unit.income, threshold, self.p.aca_mandate_penalty, adults, children)
    }

    /// A program the person holds as primary coverage (Medicare or a universal tier), with its terms and spending multiplier.
    pub(crate) fn primary_program(&self, people: &People, person: PersonId, now: Month) -> Option<(ProductId, Terms, f64)> {
        for h in people.active_holdings(person, now) {
            let p = &self.products[h.product.idx()];
            if let Some(prog) = p.program()
                && matches!(prog, hs_market_api::PublicProgram::Medicare | hs_market_api::PublicProgram::UniversalBasic | hs_market_api::PublicProgram::UniversalCatastrophic)
            {
                let (t, _) = self.program_terms(prog, self.fpl_ratio(people, person), people.household_income(people.household[person.idx()]));
                let mult = if prog == hs_market_api::PublicProgram::Medicare { self.medicare_allowed_ratio() } else { 1.0 };
                return Some((h.product, t, mult));
            }
        }
        None
    }

    /// Access to primary coverage without the person's own job, used by the pre-65 retirement decision.
    /// A private offer uses the person's rating, their family's current income and the available tax credit.
    pub fn pre65_access(&self, people: &People, person: PersonId, now: Month, unaffordable_share: f64) -> f32 {
        match self.pol.coverage {
            PublicCoverage::SinglePayer | PublicCoverage::UniversalBasic | PublicCoverage::MandateSubsidy => return 1.0,
            PublicCoverage::UniversalCatastrophic { .. } => return 0.9,
            _ => {}
        }
        if self.medicare_eligible(people, person, now) || self.medicaid_eligible(people, person, now)
            || people.active_holdings(person, now).any(|h| matches!(self.products[h.product.idx()].program(),
                Some(hs_market_api::PublicProgram::Medicare | hs_market_api::PublicProgram::Medicaid))) {
            return 1.0;
        }
        // This worker is considering leaving their job. Rate one life and use family resources for the credit.
        let unit = self.single(&self.unit_of(people, person, now));
        let rating = &unit.ratings[0];
        let credit = self.unit_ptc(&unit, false);
        let cheapest = self.products.iter()
            .filter(|p| p.active && (crate::product::exchange_medical(p.kind) || p.kind == ProductKind::Catastrophic))
            .filter(|p| self.individual_sellable(p, &unit, None, f64::from(rating.class), false))
            .filter_map(|p| {
                let premium = self.premium_for(p, rating, people, person, now)? * (1.0 - p.rebate_rate);
                Some(premium - self.exchange_credit(p, premium, credit))
            })
            .min_by(f64::total_cmp);
        let Some(premium) = cheapest else { return 0.0 };
        if premium <= 0.0 { return 1.0; }
        if unit.income <= 0.0 { return 0.0; }
        (1.0 - premium / (unaffordable_share.max(0.01) * unit.income)).clamp(0.0, 1.0) as f32
    }

    /// May the product be offered to the unit in the individual market (kind, plan-design and age restrictions)?
    fn individual_sellable(&self, prod: &Product, unit: &Unit, base: Option<&Terms>, class: f64, affinity: bool) -> bool {
        if prod.segment != Segment::Individual || !prod.sold_in_region(unit.region) {
            return false;
        }
        if !(pays_bills(prod.kind)) || prod.kind == ProductKind::Wraparound || prod.kind == ProductKind::Lmo || prod.kind == ProductKind::Public(hs_market_api::PublicProgram::OtherDirect) {
            return false;
        }
        if base.is_some() && !matches!(prod.kind, ProductKind::MajorMedical | ProductKind::Hdhp | ProductKind::Catastrophic) {
            return false;
        }
        if prod.kind == ProductKind::Sharing && (!affinity || class >= self.p.choice_high_cost_class || !matches!(self.pol.coverage, PublicCoverage::CurrentUs { .. } | PublicCoverage::MandateSubsidy | PublicCoverage::None)) {
            return false;
        }
        if prod.kind == ProductKind::Catastrophic && prod.spec.cost_sharing.deductible.dollars() > 0.0 && self.pol.insurance.catastrophic_plan_restricted {
            let young = unit.ratings.iter().all(|r| (r.age as f64) < self.p.aca_catastrophic_max_age);
            if !young && unit.ratio > 1.0 {
                return false;
            }
        }
        !(prod.kind == ProductKind::ShortTerm && self.pol.insurance.short_term_restricted)
    }

    #[allow(clippy::too_many_arguments)]
    fn individual_options(&self, affinity_draw: f64, people: &People, unit: &Unit, now: Month, out: &mut Vec<Opt>, scratch: &mut Vec<f64>, beta: f64, w: f64, base: Option<&Terms>, allowance: f64, offer_affordable: bool, via_ichra: Option<EmployerId>) -> f64 {
        let mut ptc_total = if via_ichra.is_some() { 0.0 } else { self.unit_ptc(unit, offer_affordable) };
        let i = unit.head.idx();
        let class = people.risk_class[i] as f64;
        let affinity = affinity_draw < self.p.choice_sharing_affinity;
        // Under the mandate the subsidy brings the household's cost of the cheapest basic plan down to the income-share
        // cap: the benchmark is the second-cheapest silver plan, which can lie below plans an insurer prices at the
        // household's rating, and a household must always have a plan it can pay.
        if matches!(self.pol.coverage, PublicCoverage::MandateSubsidy) && via_ichra.is_none() && !offer_affordable {
            let floor = self
                .products
                .iter()
                .filter(|p| p.active && p.on_exchange && self.individual_sellable(p, unit, base, class, affinity))
                .filter_map(|p| self.unit_premiums(p, None, unit, people, now).map(|v| v.iter().sum::<f64>() * (1.0 - p.rebate_rate)))
                .fold(f64::INFINITY, f64::min);
            if floor.is_finite() {
                ptc_total = ptc_total.max(floor - self.p.public_mandate_premium_cap_share * unit.income);
            }
        }
        // These are mutually exclusive offers. Each gets the same available credit.
        for prod in self.products.iter().filter(|p| p.active && p.segment == Segment::Individual && p.sold_in_region(unit.region)) {
            if !self.individual_sellable(prod, unit, base, class, affinity) {
                continue;
            }
            let Some(prem) = self.unit_premiums(prod, None, unit, people, now) else { continue };
            let gross: f64 = prem.iter().sum();
            let gross_net_rebate = gross * (1.0 - prod.rebate_rate);
            let subsidy = self.exchange_credit(prod, gross_net_rebate, ptc_total);
            let allow = allowance.min((gross_net_rebate - subsidy).max(0.0));
            let person = (gross_net_rebate - subsidy - allow).max(0.0);
            let terms = self.unit_terms(prod, unit);
            let copay = prod.spec.cost_sharing.copay_primary.dollars();
            let rc = if prod.kind == ProductKind::Sharing {
                // A ministry pays a promised share of what is left, discounted by fear of denial.
                let promised = self.pools.get(&prod_owner(prod)).map_or(0.8, |p| p.rules.promised_share_paid as f64);
                let honor = promised * (1.0 - self.p.choice_sharing_denial_fear);
                let ins = self.risk_cost(unit, Some((prod, terms, copay)), None, scratch);
                let none = self.risk_cost(unit, None, None, scratch);
                none - honor * (none - ins)
            } else {
                self.risk_cost(unit, Some((prod, terms, copay)), base.map(|t| (t, 1.0)), scratch)
            };
            let hsa = if prod.kind == ProductKind::Hdhp { self.p.choice_hsa_use * self.hsa_limit(unit.lives.len() > 1) * unit.mtr } else { 0.0 };
            let tax = if via_ichra.is_some() { 1.0 - unit.mtr } else { 1.0 };
            out.push(Opt {
                product: Some(prod.id),
                source: if let Some(e) = via_ichra { Source::Employer(e) } else { Source::Individual },
                nonresident: SmallVec::new(),
                gross: gross_net_rebate,
                person,
                employer: allow,
                subsidy,
                cost: w * person * tax + beta * rc - hsa,
                commission: prod.commission,
                hsa_employer: 0.0,
                name: prod.spec.name.clone(),
                option_source: if via_ichra.is_some() { OptionSource::Employer } else if prod.on_exchange { OptionSource::Marketplace } else { OptionSource::Direct },
            });
        }
        ptc_total
    }

    pub(super) fn exchange_credit(&self, prod: &Product, premium: f64, available: f64) -> f64 {
        if prod.on_exchange && (!self.aca_on() || crate::product::exchange_medical(prod.kind)) {
            available.min(premium)
        } else {
            0.0
        }
    }

    fn cobra_option(&self, people: &People, unit: &Unit, e: EmployerId, now: Month, scratch: &mut Vec<f64>, beta: f64, w: f64, base: Option<&Terms>) -> Option<Opt> {
        let rules = self.pol.employer.cobra?;
        let rec = self.employers.get(e.idx())?;
        if (rec.e.workforce.headcount as f64) < self.p.esi_cobra_min_headcount || !rec.e.offers_coverage() {
            return None;
        }
        let held = self.pc.prem[unit.head.idx()].product?;
        let prod = &self.products[held.idx()];
        if !prod.active {
            return None;
        }
        let gross = self.pc.prem[unit.head.idx()].gross.dollars() * 12.0 * (1.0 + rules.admin_fee_pct as f64);
        let terms = self.unit_terms(prod, unit);
        let rc = self.risk_cost(unit, Some((prod, terms, prod.spec.cost_sharing.copay_primary.dollars())), base.map(|t| (t, 1.0)), scratch);
        let nonresident = self.current_nonresident(people, unit, held, now);
        let mut risk = rc;
        for &child in &nonresident {
            let individual = self.single(&self.unit_of(people, child, now));
            risk += self.dependent_risk_delta(people, child, now, prod, &individual, scratch);
        }
        Some(Opt {
            product: Some(held),
            source: Source::Cobra(e),
            nonresident,
            gross,
            person: gross,
            employer: 0.0,
            subsidy: 0.0,
            cost: w * gross + beta * risk,
            commission: 0.0,
            hsa_employer: 0.0,
            name: format!("COBRA {}", prod.spec.name),
            option_source: OptionSource::Cobra,
        })
    }

    // ------------------------------------------------------------------ choosing

    /// Choose among options with frictions, advisors and an optional external decider. Returns the index.
    pub(crate) fn pick(&self, ctx: &Ctx, people: &People, unit: &Unit, opts: &[Opt], occasion: Occasion, advisor: Option<EnterpriseId>) -> usize {
        let now = ctx.month;
        let i = unit.head.idx();
        let key = unit.head.raw();
        let period = now.0;
        let current = self.current_index(people, unit, opts, now);
        // Outside deciders for sampled consumers.
        if ctx.deciders.consumer_uses_external(ctx.seeds.world, key, people.len() as u64)
            && let Some(d) = ctx.deciders.external(ActorKind::Consumer)
        {
            let req = DecisionRequest::ChooseCoverage { person: self.person_view_for(people, unit, now), options: self.option_views(opts, current) };
            let at = DecisionPoint { run_id: ctx.run_id, actor: ActorRef { kind: ActorKind::Consumer, id: key }, period: now };
            let mut rng = ctx.rng(StreamKind::Decision, key, salt::DECIDE_CONSUMER);
            if let Action::Coverage { option } = d.decide(&at, &req, &mut rng).action {
                let k = option as usize;
                if k < opts.len() {
                    return k;
                }
            }
        }
        let ti = self.decider(people, PersonId(i as u32), ctx.month).idx();
        let lit = people.health_literacy[ti] as f64;
        let voluntary_review = matches!(occasion, Occasion::Open | Occasion::Marketplace);
        let attend = !voluntary_review || self.initial_pass || u01(&ctx.seeds, StreamKind::Decision, key, period, salt::CHOICE_ATTEND) < self.p.choice_attention_base + self.p.choice_attention_literacy * lit;
        if !attend && let Some(c) = current {
            return c;
        }
        let mut noise_scale = self.p.choice_logit_scale * (1.2 - lit).max(0.2);
        let mut steer = 0.0;
        if let Some(a) = advisor
            && let Some(adv) = self.advisors.get(&a)
        {
            match adv.fee_basis {
                hs_core::enterprise::FeeBasis::FeeOnly | hs_core::enterprise::FeeBasis::Subscription => noise_scale *= self.p.advisor_fee_only_noise,
                hs_core::enterprise::FeeBasis::Commission => {
                    steer = self.p.advisor_commission_steer
                        * match self.pol.consumer.advisor_fees {
                            AdvisorFeeRules::Unregulated => 1.0,
                            AdvisorFeeRules::Disclosed => self.p.advisor_disclosed_steer,
                            AdvisorFeeRules::FiduciaryFeeOnly => 0.0,
                        };
                }
            }
        }
        let max_comm = opts.iter().map(|o| o.commission).fold(0.0, f64::max).max(1e-9);
        let switch = self.p.choice_switch_cost * (0.5 + people.inertia[ti] as f64);
        // Tastes are traits of the person, drawn once and kept: a fresh draw every year made people at the margin
        // flip in and out of coverage at random (one in eight employer-covered people uninsured a year later), so
        // churn, not prices and rules, set the uninsured rate. A taste for a plan is keyed by the product.
        let gumbel = |salt_k: u32, item: u64| {
            let u = u01(&ctx.seeds, StreamKind::Decision, key ^ (item << 32), 0, salt_k).clamp(1e-9, 1.0 - 1e-9);
            -(-u.ln()).ln()
        };
        let value = |k: usize, o: &Opt| {
            let mut v = -o.cost + steer * o.commission / max_comm;
            if Some(k) != current && current.is_some() && voluntary_review {
                v -= switch;
            }
            v
        };
        // Nested logit: whether to hold a plan at all, then which plan. Plans are close substitutes, so their tastes
        // are correlated (within-nest scale `choice_nest_scale` of the noise); the margin of being covered compares
        // the plans' inclusive value with going without. With independent tastes for every plan, the best of N draws
        // alone gave being insured a bonus of about noise x ln(N), so markets with more plans looked better covered.
        let lam = self.p.choice_nest_scale.clamp(0.05, 1.0);
        let inner = noise_scale * lam;
        let (mut best, mut best_u) = (None, f64::NEG_INFINITY);
        let mut log_sum = f64::NEG_INFINITY;
        let mut plans = opts.iter().enumerate().filter(|(_, o)| o.product.is_some()).peekable();
        while let Some((mut k, mut o)) = plans.next() {
            // The two dependent rosters are quotes for the same employer product.
            // A subscriber can choose the better quote, with a single plan taste.
            if let Some(&(j, extension)) = plans.peek()
                && !extension.nonresident.is_empty() && extension.product == o.product && extension.source == o.source
            {
                plans.next();
                if value(j, extension) > value(k, o) {
                    k = j;
                    o = extension;
                }
            }
            let v = value(k, o);
            let u = v + inner * gumbel(salt::CHOICE_TASTE_PLAN, o.product.map_or(0, |p| p.0 as u64 + 1));
            if u > best_u {
                best_u = u;
                best = Some(k);
            }
            let x = v / inner;
            log_sum = if log_sum == f64::NEG_INFINITY { x } else { log_sum.max(x) + (-(log_sum - x).abs()).exp().ln_1p() };
        }
        let none = opts.iter().position(|o| o.product.is_none());
        match (best, none) {
            (Some(b), Some(n)) => {
                let iv = inner * log_sum;
                let covered = iv + noise_scale * gumbel(salt::CHOICE_TASTE_COVERED, 0);
                let without = value(n, &opts[n]) + noise_scale * gumbel(salt::CHOICE_TASTE_WITHOUT, 0);
                if covered >= without { b } else { n }
            }
            (Some(b), None) => b,
            (None, Some(n)) => n,
            (None, None) => 0,
        }
    }

    /// Index of the option equal to the unit's current coverage (renewal).
    pub(crate) fn current_index(&self, people: &People, unit: &Unit, opts: &[Opt], now: Month) -> Option<usize> {
        // Enrollment runs before monthly billing. A policy paid to the start of
        // this month can renew. Add-ons and supplements have separate billing.
        let held = self.pc.prem[unit.head.idx()].product.filter(|p| {
            self.products[p.idx()].active && self.renewable(people, unit.head, *p, now)
        });
        let src = self.pc.source[unit.head.idx()];
        match held {
            Some(h) => {
                let in_force = |o: &Opt| o.product == Some(h) && o.source == src;
                let previous = self.current_nonresident(people, unit, h, now);
                opts.iter().position(|o| in_force(o) && o.nonresident == previous).or_else(|| opts.iter().position(in_force))
            }
            None => opts.iter().position(|o| o.product.is_none()).filter(|_| matches!(src, Source::None)),
        }
    }

    pub(crate) fn person_view_for(&self, people: &People, unit: &Unit, now: Month) -> PersonView {
        let id = unit.head;
        let i = id.idx();
        PersonView {
            age_years: people.age_years(id, now),
            sex: people.sex[i],
            region: people.region[i],
            household_size: people.living_members(people.household[i]).count() as u8,
            dependents: (unit.lives.len() - 1) as u8,
            household_income: money(unit.income),
            assets: money(unit.assets),
            medical_debt: people.debt_medical[i],
            other_debt: people.debt_unsecured[i],
            employment: format!("{:?}", people.employment[i]),
            health: HealthView { risk_class: people.risk_class[i], disability: people.disability[i], conditions: Vec::new(), expected_annual_spend: money(unit.ratings[0].cost) },
            traits: hs_core::people::Traits {
                risk_aversion: people.risk_aversion[i],
                present_bias: people.present_bias[i],
                health_literacy: people.health_literacy[i],
                inertia: people.inertia[i],
                network_size: people.network_size[i],
                care_seeking: people.care_seeking[i],
            },
        }
    }

    fn option_views(&self, opts: &[Opt], current: Option<usize>) -> Vec<CoverageOption> {
        opts.iter()
            .enumerate()
            .map(|(k, o)| {
                let (ded, coins, oop, breadth, terms) = match o.product {
                    Some(p) => {
                        let s = &self.products[p.idx()].spec;
                        let b = match s.scope.network {
                            hs_core::contract::Network::Open => 1.0,
                            hs_core::contract::Network::Broad => 0.8,
                            hs_core::contract::Network::Narrow => 0.4,
                            hs_core::contract::Network::Only { .. } => 0.2,
                        };
                        (s.cost_sharing.deductible, s.cost_sharing.coinsurance, s.cost_sharing.oop_max, b, s.describe())
                    }
                    None => (Money::ZERO, 1.0, Money::ZERO, 0.0, "no coverage".to_string()),
                };
                CoverageOption {
                    id: k as u32,
                    product: o.product,
                    source: o.option_source,
                    name: o.name.clone(),
                    terms,
                    annual_premium_net: money(o.person),
                    deductible: ded,
                    coinsurance: coins,
                    oop_max: oop,
                    network_breadth: breadth,
                    is_current: Some(k) == current,
                }
            })
            .collect()
    }

    // ------------------------------------------------------------------ applying a choice

    /// Make a person's choice for their unit and apply it. Returns `true` if the unit's coverage changed.
    pub(crate) fn choose_for(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut hs_market_api::Enterprises, adult: PersonId, occasion: Occasion) -> bool {
        let now = ctx.month;
        let unit = self.unit_of(people, adult, now);
        let opts = self.options_for(ctx, people, &unit, occasion);
        if occasion == Occasion::Marketplace && self.pc.prem[adult.idx()].product.is_some()
            && self.current_index(people, &unit, &opts, now).is_none() { return false; }
        // An advisor, sometimes.
        let i = self.decider(people, adult, now).idx();
        let lit = people.health_literacy[i] as f64;
        let advisor = if !self.advisors.is_empty() && u01(&ctx.seeds, StreamKind::Decision, adult.raw(), now.0, salt::ADVISOR_USE) < self.p.advisor_use_base + self.p.advisor_use_low_literacy * (1.0 - lit) {
            let ids: Vec<EnterpriseId> = self.advisors.keys().copied().filter(|a| ents.get(*a).is_active()).collect();
            (!ids.is_empty()).then(|| ids[(u01(&ctx.seeds, StreamKind::Decision, adult.raw(), now.0, salt::ADVISOR_PICK) * ids.len() as f64) as usize % ids.len()])
        } else {
            None
        };
        // Dishonest advisors steer even when disclosure is required; model by treating them as unregulated commission advisors.
        let k = self.pick(ctx, people, &unit, &opts, occasion, advisor);
        let chosen = opts[k].clone();
        let changed = self.apply_choice(ctx, people, ents, &unit, chosen, advisor, occasion);
        // Add-ons.
        self.choose_addons(ctx, people, ents, &unit);
        changed
    }

    /// Apply an option: swap holdings, set premium flows, pay advisors, record the event.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_choice(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut hs_market_api::Enterprises, unit: &Unit, opt: Opt, advisor: Option<EnterpriseId>, occasion: Occasion) -> bool {
        let now = ctx.month;
        let head = unit.head;
        let old_product = self.pc.prem[head.idx()].product;
        let old_source = self.pc.source[head.idx()];
        let outside: SmallVec<[PersonId; 2]> = people.children_of(head).iter().copied().filter(|&child|
            people.is_alive(child) && !unit.lives.contains(&child)
                && self.pc.source[child.idx()] == Source::Dependent(head)).collect();
        for child in outside {
            if let Some(old) = old_product && (opt.product != Some(old) || !opt.nonresident.contains(&child)) {
                self.revoke(people, child, old, now);
                self.pc.source[child.idx()] = Source::None;
                self.pc.sep_until[child.idx()] = now + 2;
            }
        }
        // End the unit's current non-public coverage (add-ons and public holdings stay).
        for &l in unit.lives.iter() {
            if l != head {
                if opt.product.is_none() && self.pc.source[l.idx()] != Source::Dependent(head) {
                    continue;
                }
                // A new dependent stops paying for their former primary policy, even
                // when both employers use the same product. Otherwise monthly billing
                // silently renews both policies after the family made its choice.
                if let Some(prior) = self.pc.prem[l.idx()].product {
                    self.drop_unit(people, l, prior, now);
                }
            }
            let held: SmallVec<[ProductId; 3]> = people.active_holdings(l, now).map(|h| h.product).filter(|p| {
                let pr = &self.products[p.idx()];
                pr.segment != Segment::Public && pays_bills(pr.kind) && !matches!(pr.kind, ProductKind::Wraparound | ProductKind::RetireeSupplement)
            }).collect();
            for p in held {
                if Some(p) != opt.product {
                    self.revoke(people, l, p, now);
                }
            }
            if l != head {
                self.pc.source[l.idx()] = Source::None;
            }
        }
        let same = opt.product == old_product && std::mem::discriminant(&opt.source) == std::mem::discriminant(&old_source);
        let next = now + 1;
        match opt.product {
            Some(pid) => {
                for (k, &l) in unit.lives.iter().enumerate() {
                    let role = if k == 0 { HolderRole::Primary } else { HolderRole::Dependent };
                    self.grant(people, l, pid, role, now, next);
                    if k > 0 {
                        self.pc.source[l.idx()] = Source::Dependent(head);
                    }
                    self.pc.csr[l.idx()] = if self.is_exchange_silver(&self.products[pid.idx()]) && !unit.public_mec[k] { self.csr_target(unit.exchange_ratio) } else { 0 };
                    self.pc.uninsured_months[l.idx()] = 0;
                }
                for &child in &opt.nonresident {
                    self.grant(people, child, pid, HolderRole::Dependent, now, next);
                    self.pc.source[child.idx()] = Source::Dependent(head);
                    self.pc.csr[child.idx()] = 0;
                    self.pc.uninsured_months[child.idx()] = 0;
                }
                self.pc.source[head.idx()] = opt.source;
                self.pc.prem[head.idx()] = PremFlow {
                    product: Some(pid),
                    gross: money(opt.gross / 12.0),
                    person: money(opt.person / 12.0),
                    employer: money(opt.employer / 12.0),
                    subsidy: money(opt.subsidy / 12.0),
                    lives: (unit.lives.len() + opt.nonresident.len()).min(usize::from(u8::MAX)) as u8,
                };
                // Commission and fee to the advisor.
                if !same {
                    self.pay_advisor(ctx, people, ents, advisor, &opt, pid, head);
                }
                if let Source::Cobra(e) = opt.source {
                    let months = self.pol.employer.cobra.map_or(0, |c| c.months as u32);
                    people.cobra_until[head.idx()] = Some(now + months);
                    let _ = e;
                }
            }
            None => {
                self.pc.source[head.idx()] = Source::None;
                self.pc.prem[head.idx()] = PremFlow::default();
            }
        }
        // ESI bookkeeping.
        self.set_esi_status(people, unit, &opt);
        if !same {
            ctx.sink.life_event_with(head, now, LifeEventKind::CoverageChange, Some(money(opt.person)), || match opt.product {
                Some(_) => format!("chose {} ({:?})", opt.name, occasion),
                None => format!("no coverage ({occasion:?})"),
            });
        }
        !same
    }

    fn set_esi_status(&self, people: &mut People, unit: &Unit, opt: &Opt) {
        let i = unit.head.idx();
        let offered = self.has_current_offer(people, unit.head);
        people.offered_esi[i] = offered && !self.in_waiting_period(people, unit.head);
        let status = match opt.source {
            Source::Employer(_) if opt.option_source == OptionSource::Employer && opt.product.is_some_and(|p| self.products[p.idx()].segment == Segment::Group) => {
                if unit.lives.len() + opt.nonresident.len() > 1 { EsiStatus::EnrolledFamily } else { EsiStatus::EnrolledSelf }
            }
            _ if !offered => EsiStatus::NotOffered,
            _ if self.in_waiting_period(people, unit.head) => EsiStatus::Declined { reason: DeclineReason::WaitingPeriod },
            Source::None => EsiStatus::Declined { reason: DeclineReason::TooExpensive },
            _ => EsiStatus::Declined { reason: DeclineReason::OtherCoverage },
        };
        people.esi_takeup[i] = status;
        for &l in unit.lives.iter().skip(1) {
            people.esi_takeup[l.idx()] = if matches!(status, EsiStatus::EnrolledFamily) { EsiStatus::CoveredAsDependent { via: unit.head } } else { people.esi_takeup[l.idx()] };
        }
    }

    fn pay_advisor(&mut self, ctx: &Ctx, people: &mut People, ents: &mut hs_market_api::Enterprises, advisor: Option<EnterpriseId>, opt: &Opt, pid: ProductId, head: PersonId) {
        let _ = ctx;
        let prod_commission = self.products[pid.idx()].commission;
        // A broker's commission on a sale outside the employer's own menu is paid by the carrier.
        if opt.source == Source::Individual || matches!(opt.option_source, OptionSource::Marketplace | OptionSource::Direct) {
            let Some(a) = advisor else { return };
            let Some(basis) = self.advisors.get(&a).map(|x| x.fee_basis) else { return };
            if basis == hs_core::enterprise::FeeBasis::Commission {
                if let Owner::Bearer(b) = self.products[pid.idx()].owner {
                    let comm = money(opt.gross * prod_commission);
                    let keep = comm.mul_f64(self.p.advisor_upfront_commission_pool);
                    self.credit_ent(b, -comm);
                    self.credit_ent(a, keep);
                    self.ledger.external_out += comm - keep;
                    let adv = self.advisors.get_mut(&a).expect("advisor");
                    adv.clients_ytd += 1;
                    adv.revenue_ytd += keep;
                }
            } else {
                let fee = money(self.p.advisor_fee_only_fee * self.cpi_level);
                let taken = people.assets[head.idx()].non_negative().min(fee);
                people.assets[head.idx()] -= taken;
                self.credit_ent(a, taken);
                let adv = self.advisors.get_mut(&a).expect("advisor");
                adv.clients_ytd += 1;
                adv.revenue_ytd += taken;
                self.ledger.fees_to_advisors += taken;
            }
        }
        let _ = ents;
    }

    // ------------------------------------------------------------------ add-ons

    /// Willingness to pay for an add-on product relative to its premium, one product at a time.
    fn choose_addons(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut hs_market_api::Enterprises, unit: &Unit) {
        let now = ctx.month;
        let head = unit.head;
        let i = head.idx();
        let k_lit = people.health_literacy[i] as f64;
        let mut has_wrap = people.active_holdings(head, now).any(|h| self.products[h.product.idx()].kind == ProductKind::Wraparound);
        let mut buy: SmallVec<[(ProductId, f64); 3]> = SmallVec::new();
        let mut drop: SmallVec<[ProductId; 3]> = SmallVec::new();
        for prod in self.products.iter().filter(|p| p.segment == Segment::Individual && p.sold_in_region(unit.region) && matches!(p.owner, Owner::Bearer(_))) {
            let addon = matches!(prod.kind, ProductKind::CashIndemnity | ProductKind::HealthStatus | ProductKind::Lmo | ProductKind::DeathBenefit | ProductKind::Disability);
            if !addon || !prod.active {
                continue;
            }
            if prod.kind == ProductKind::HealthStatus && !self.pol.insurance.health_status_insurance_legal {
                continue;
            }
            let r = &unit.ratings[0];
            let Some(prem) = self.premium_for(prod, r, people, head, now) else { continue };
            let held = people.active_holdings(head, now).any(|h| h.product == prod.id);
            let (value, premium_total) = match prod.kind {
                ProductKind::Wraparound => {
                    let t = &prod.terms;
                    let _ = t;
                    // Value of filling the Medicare gaps: the expected payments of the wraparound plus risk reduction.
                    let exp = self.expected_claims(prod, r, people, head, now);
                    (exp * (1.0 + (0.5 * unit.lambda * exp * 4.0).min(0.4)), prem)
                }
                _ => {
                    let exp = self.expected_claims(prod, r, people, head, now) / (1.0 + if prod.kind == ProductKind::HealthStatus { self.p.status_load } else { 0.0 });
                    let amount = self.payout_amount(prod).max(1.0);
                    let k = (0.5 * unit.lambda * amount).clamp(0.0, 0.5);
                    let bequest = if matches!(prod.kind, ProductKind::DeathBenefit | ProductKind::Lmo) { 0.6 } else { 1.0 };
                    (exp * (1.0 + k) * bequest, prem)
                }
            };
            let noise = (u01(&ctx.seeds, StreamKind::Decision, head.raw() ^ ((prod.id.0 as u64) << 32), now.0, salt::CHOICE_NOISE + 7) - 0.5) * self.p.choice_logit_scale * (1.2 - k_lit);
            let want = value - self.p.choice_premium_weight * 0.5 * premium_total + noise > 0.0;
            if want && !held && !(prod.kind == ProductKind::Wraparound && has_wrap) {
                has_wrap |= prod.kind == ProductKind::Wraparound;
                buy.push((prod.id, premium_total));
            } else if !want && held && u01(&ctx.seeds, StreamKind::Decision, head.raw(), now.0, salt::CHOICE_ATTEND) < self.p.choice_attention_base + self.p.choice_attention_literacy * k_lit {
                drop.push(prod.id);
            }
        }
        for (pid, prem) in buy {
            let through = now + 1;
            self.grant(people, head, pid, HolderRole::Primary, now, through);
            self.pc.addons[i].push((pid, money(prem)));
            self.pc.class_seen[i] = people.risk_class[i];
            if self.products[pid.idx()].kind == ProductKind::HealthStatus {
                self.pc.trigger_paid[i] = false;
            }
        }
        for pid in drop {
            self.revoke(people, head, pid, now);
            self.pc.addons[i].retain(|(p, _)| *p != pid);
        }
        let _ = ents;
    }
}

fn prod_owner(p: &Product) -> EnterpriseId {
    match p.owner {
        Owner::Pool(e) | Owner::Bearer(e) => e,
        _ => EnterpriseId(0),
    }
}

#[allow(dead_code)]
fn _unused(_: Sex, _: Pricing) {}
