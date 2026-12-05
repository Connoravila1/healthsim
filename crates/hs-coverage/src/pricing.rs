//! Premium setting: rating factors, expected claims, indicated rates, underwriting.
//!
//! A product's annual premium for a person is `manual x factor x regional index` for medical-bill products, where
//! `manual` is the premium at factor 1.0 and the factor comes from the effective rating rule (risk-rated: the
//! person's expected cost relative to the mean; age-banded: the age curve capped at the maximum ratio; community:
//! 1). For cash, status and death products the premium is the expected payout loaded, times a calibration
//! multiplier kept in `manual`.

use crate::Coverage;
use crate::actuarial::Terms;
use crate::product::{Product, ProductKind, Segment, effective_pricing, pays_bills};
use hs_core::contract::{PaymentMode, Pricing, Trigger};
use hs_core::ids::PersonId;
use hs_core::people::People;
use hs_core::units::{Month};
use crate::util::{interp};

/// What an underwriter looks at.
#[derive(Clone, Copy, Debug)]
pub struct Rating {
    /// Age in years.
    pub age: u32,
    /// Region index.
    pub region: usize,
    /// Filed individual-market rating schedule for this household, when supplied.
    pub market: Option<(&'static str, i32)>,
    /// Expected annual cost (dollars, reference price level).
    pub cost: f64,
    /// Expected cost as the person perceives it (people cannot predict their own spending perfectly).
    pub perceived: f64,
    /// Spending dispersion.
    pub sigma: f64,
    /// Risk decile.
    pub class: u8,
}

const AGE_ANCHORS: [f64; 8] = [0.0, 14.0, 21.0, 30.0, 40.0, 50.0, 60.0, 64.0];

impl Coverage {
    /// The expected-cost model (the default if none was supplied).
    pub(crate) fn model(&self) -> &dyn crate::expected::ExpectedCostModel {
        self.expected.as_deref().expect("coverage started")
    }

    /// Underwriting view of a person.
    pub(crate) fn rating_of(&self, people: &People, person: PersonId, now: Month) -> Rating {
        let i = person.idx();
        let cost = self.model().annual_cost(people, person, now);
        // People misjudge how far their own cost lies from that of people like them (their age and sex), not from the
        // national average: shrinking toward the all-ages mean made a healthy 27-year-old expect over $4,000 a year
        // uninsured against about $1,500, which made individual insurance look a bargain to the young and healthy.
        let mean = self.age_mean_cost(people, person, now);
        Rating {
            age: people.age_years(person, now),
            market: self.history.map(|h| h.resident_market(people.households.residence(people.household[i]))),
            region: (people.region[i].idx()).min(self.n_regions - 1),
            cost,
            perceived: mean + self.p.choice_risk_perception * (cost - mean),
            sigma: self.model().sigma(people, person).unwrap_or(self.p.cost_sigma_lognormal),
            class: people.risk_class[i],
        }
    }

    /// Mean expected cost of people of this person's five-year age band and sex (the all-ages default before the
    /// first open enrollment, or for a cell nobody is in).
    pub(crate) fn age_mean_cost(&self, people: &People, person: PersonId, now: Month) -> f64 {
        let k = 2 * (people.age_years(person, now).min(100) as usize / 5) + (people.sex[person.idx()] == hs_core::people::Sex::Female) as usize;
        self.age_mean_cost.get(k).copied().filter(|v| *v > 0.0).unwrap_or(self.p.cost_mean_annual_dollars)
    }

    /// Recompute the age-sex means of expected cost over the living population.
    pub(crate) fn refresh_age_mean_cost(&mut self, people: &People, ids: &[PersonId], now: Month) {
        let mut sum = vec![(0.0f64, 0u32); 42];
        for &p in ids {
            let k = 2 * (people.age_years(p, now).min(100) as usize / 5) + (people.sex[p.idx()] == hs_core::people::Sex::Female) as usize;
            sum[k].0 += self.model().annual_cost(people, p, now);
            sum[k].1 += 1;
        }
        self.age_mean_cost = sum.iter().map(|(s, n)| if *n >= 5 { s / *n as f64 } else { 0.0 }).collect();
    }

    /// ACA-style age curve (ratio to age 21).
    pub fn age_factor(&self, age: u32) -> f64 {
        interp(&AGE_ANCHORS, &self.p.rating_age_curve, age as f64)
    }

    /// Filed individual-market age factors in a historical state. Anchor at age 40
    /// so changing the permitted age distribution does not itself reset the price level.
    pub(crate) fn individual_age_factor(&self, age: u32, max_ratio: f64, market: Option<(&str, i32)>) -> f64 {
        let fallback = self.age_factor(age).min(max_ratio);
        if !matches!(self.pol.insurance.community_rating, hs_core::policy::RatingRule::ModifiedCommunity) {
            return fallback;
        }
        let Some((state, year)) = market else { return fallback; };
        if year < 2014 { return fallback; }
        if matches!(state, "NY" | "VT") { return self.age_factor(40); }
        static CURVES: std::sync::OnceLock<[[f64; 9]; 51]> = std::sync::OnceLock::new();
        let curves = CURVES.get_or_init(|| {
            let mut lines = include_str!("../../../data/states/market_rating_curves_2018.csv").lines().skip(1);
            std::array::from_fn(|_| {
                let mut row = lines.next().expect("CMS age band").split(',').skip(1);
                std::array::from_fn(|_| row.next().unwrap().parse().unwrap())
            })
        });
        // New Jersey's non-default curve is for small groups only.
        let column = match state { "AL" => 1, "DC" => 2, "MA" => 3, "MN" => 4,
                                   "MS" => 5, "OR" => 7, "UT" => 8, _ => 0 };
        let rate = if year < 2018 && age < 21 {
            match state { "DC" | "MA" | "MN" | "UT" => curves[0][column], _ => 0.635 }
        } else {
            curves[age.clamp(14, 64) as usize - 14][column]
        };
        rate.min(curves[21-14][column] * max_ratio) * self.age_factor(40) / curves[40-14][column]
    }

    /// Average filed age factor in the represented market, for a quote without a named household.
    pub(crate) fn reference_age_factor(&self, age: u32) -> f64 {
        if let Some(history) = self.history {
            let mut sum = 0.0;
            let mut population = 0u64;
            for (market, people) in history.rating_markets() {
                sum += f64::from(people) * self.individual_age_factor(age, f64::INFINITY, Some(market));
                population += u64::from(people);
            }
            sum / population as f64
        } else {
            self.individual_age_factor(age, f64::INFINITY, None)
        }
    }

    /// Regional premium index (1.0 = reference).
    #[inline]
    pub(crate) fn region_factor(&self, region: usize) -> f64 {
        self.snap.price_rel.get(region).copied().unwrap_or(1.0)
    }

    /// Risk adjustment of a capitation payment (HCC-like): payment relative to the base rate for a member whose
    /// true expected cost is `cost`. The adjuster predicts a share `cap_adjust_r2` of the variation, so the
    /// payment moves that share of the way from the average to the member's expected cost; the rest is left as
    /// a margin or loss on healthy and sick members (room for favorable selection).
    pub(crate) fn capitation_adjustment(&self, cost: f64) -> f64 {
        let rel = cost / self.p.cost_mean_annual_dollars.max(1.0);
        (1.0 + self.p.cap_adjust_r2 * (rel - 1.0)).clamp(0.2, 6.0)
    }

    /// Effective pricing rule of a product under the current policy.
    pub(crate) fn pricing_of(&self, prod: &Product) -> Pricing {
        effective_pricing(&self.pol, &prod.spec, prod.kind, &self.p)
    }

    /// The share of premium that is not claims: administration, commission and margin.
    pub(crate) fn loads(&self, prod: &Product) -> f64 {
        let admin = match prod.segment {
            Segment::Group => self.p.rating_admin_ratio_large_group,
            _ => self.p.rating_admin_ratio_individual,
        };
        admin + prod.commission + self.p.rating_target_margin
    }

    /// The share of premium spent on administration and commission (the loads without the margin).
    pub(crate) fn overhead_load(&self, prod: &Product) -> f64 {
        self.loads(prod) - self.p.rating_target_margin
    }

    /// Target loss ratio of a product: from the loads, but never below the policy's MLR floor plus a buffer.
    pub(crate) fn target_loss_ratio(&self, prod: &Product, large_group: bool) -> f64 {
        let floor = self.mlr_floor(prod.segment, large_group) as f64 + 0.01;
        (1.0 - self.loads(prod)).max(floor).min(0.99)
    }

    /// The minimum medical loss ratio the policy requires for a market segment.
    pub(crate) fn mlr_floor(&self, segment: Segment, large_group: bool) -> f32 {
        if self.pol.insurance.mlr_min <= 0.0 {
            return 0.0;
        }
        let add = if segment == Segment::Group && large_group { self.p.rating_large_group_mlr_add as f32 } else { 0.0 };
        (self.pol.insurance.mlr_min + add).min(0.99)
    }

    /// Rating factor of a person for a product under the effective rating rule.
    pub(crate) fn rate_factor(&self, prod: &Product, r: &Rating) -> f64 {
        match self.pricing_of(prod) {
            Pricing::CommunityRated => 1.0,
            // The manual rate is at the average working-age relativity (as in group pricing and the tax-credit
            // benchmark), so the age factor is taken relative to that average.
            Pricing::AgeBanded { max_ratio } if prod.segment == Segment::Individual
                && (crate::product::exchange_medical(prod.kind) || prod.kind == ProductKind::Catastrophic) =>
                self.individual_age_factor(r.age, f64::from(max_ratio), r.market) / self.age_norm,
            Pricing::AgeBanded { max_ratio } => self.age_factor(r.age).min(max_ratio as f64) / self.age_norm,
            Pricing::RiskRated => (r.cost / self.p.cost_mean_annual_dollars).clamp(0.05, 25.0),
            Pricing::FrontLoaded { years } => {
                let g = self.front_load_growth(years);
                (r.cost / self.p.cost_mean_annual_dollars).clamp(0.05, 25.0) * g
            }
        }
    }

    /// Average growth of cost over `years` of level pricing: the over-charge of a level premium relative to the first year.
    pub(crate) fn front_load_growth(&self, years: u8) -> f64 {
        let n = years.max(1) as f64;
        (0..years.max(1)).map(|t| (1.0 + self.p.cost_age_growth).powf(t as f64)).sum::<f64>() / n
    }

    /// Expected annual payment (dollars) of the risk bearer for this person under the product, excluding the regional index.
    pub(crate) fn expected_claims(&self, prod: &Product, r: &Rating, people: &People, person: PersonId, now: Month) -> f64 {
        let mut scratch = Vec::with_capacity(32);
        self.expected_claims_with(prod, r, people, person, now, &mut scratch)
    }

    /// As [`Coverage::expected_claims`] with a reusable scratch buffer.
    pub(crate) fn expected_claims_with(&self, prod: &Product, r: &Rating, people: &People, person: PersonId, now: Month, scratch: &mut Vec<f64>) -> f64 {
        let score_rel = (r.cost / self.p.cost_mean_annual_dollars).max(0.01);
        match prod.kind {
            ProductKind::HealthStatus => {
                let (min_class, amount) = match (&prod.spec.trigger, &prod.spec.payment) {
                    (Trigger::RiskReclassification { min_class }, PaymentMode::CashIndemnity { amount }) => (*min_class, amount.dollars()),
                    (Trigger::RiskReclassification { min_class }, _) => (*min_class, self.p.status_default_lump),
                    _ => (10, self.p.status_default_lump),
                };
                self.model().reclassification_hazard(people, person, min_class, now) * amount * (1.0 + self.p.status_load)
            }
            ProductKind::DeathBenefit => self.death_hazard(r) * self.cash_amount(prod),
            ProductKind::Disability => self.p.cost_disability_rate * score_rel * self.cash_amount(prod),
            ProductKind::CashIndemnity => {
                let rate = match prod.spec.trigger {
                    Trigger::Diagnosis { .. } => self.p.cost_diagnosis_rate,
                    _ => self.p.cost_episode_rate,
                };
                rate * score_rel * self.cash_amount(prod)
            }
            ProductKind::Lmo => {
                let death = prod.spec.bundled.iter().find(|b| matches!(b.trigger, Trigger::Death)).map_or(self.p.lmo_death_benefit, |b| match b.payment {
                    PaymentMode::CashIndemnity { amount } => amount.dollars(),
                    _ => self.p.lmo_death_benefit,
                });
                let care = r.cost * self.p.lmo_function_spend_share * self.p.lmo_function_share * self.price_level * prod.price_mult;
                care + self.death_hazard(r) * death
            }
            ProductKind::Capitated => match prod.spec.payment {
                PaymentMode::Capitation { per_member_month } => per_member_month.dollars() * 12.0 * self.price_level * self.capitation_adjustment(r.cost),
                _ => 0.0,
            },
            ProductKind::Wraparound | ProductKind::RetireeSupplement => {
                let base = Terms { ded: self.p.medicare_deductible, coins: self.p.medicare_coinsurance, oop_max: f64::INFINITY };
                let mean = r.cost * self.medicare_allowed_ratio() * self.price_level * prod.util_mult;
                self.grid.exposure(mean, r.sigma, &base, f64::INFINITY, scratch).oop_mean
            }
            ProductKind::Sharing | ProductKind::Public(_) | ProductKind::MedicareAdvantage => 0.0,
            _ => {
                let mean = r.cost * prod.util_mult * prod.price_mult * self.price_level;
                self.grid.exposure(mean, r.sigma, &prod.terms, f64::INFINITY, scratch).plan_paid
            }
        }
    }

    /// Medicare allowed amounts relative to commercial (reference) allowed amounts.
    pub(crate) fn medicare_allowed_ratio(&self) -> f64 {
        1.0 / self.p.cost_commercial_to_medicare
    }

    fn cash_amount(&self, prod: &Product) -> f64 {
        match prod.spec.payment {
            PaymentMode::CashIndemnity { amount } => amount.dollars(),
            _ => self.p.status_default_lump,
        }
    }

    /// Annual death probability from age and risk class (Gompertz around the age-40 level).
    pub(crate) fn death_hazard(&self, r: &Rating) -> f64 {
        (self.p.lmo_mortality_per_class * r.class as f64 * (self.p.lmo_age_growth * (r.age as f64 - 40.0)).exp()).clamp(0.0, 0.9)
    }

    /// Annual premium (dollars) charged to a person for a product before subsidies; `None` if the bearer declines the applicant.
    pub(crate) fn premium_for(&self, prod: &Product, r: &Rating, people: &People, person: PersonId, now: Month) -> Option<f64> {
        if self.declines(prod, r) {
            return None;
        }
        Some(self.premium_unchecked(prod, r, people, person, now))
    }

    pub(crate) fn premium_unchecked(&self, prod: &Product, r: &Rating, people: &People, person: PersonId, now: Month) -> f64 {
        if prod.segment == Segment::Public {
            return self.public_premium(prod);
        }
        if prod.kind == ProductKind::Capitated {
            // The insurer pays the provider a risk-adjusted capitation. Under community
            // rating the member's premium can vary only by the permitted rating factors.
            let factor = match self.pricing_of(prod) {
                Pricing::RiskRated => self.capitation_adjustment(r.cost),
                Pricing::FrontLoaded { years } => self.capitation_adjustment(r.cost) * self.front_load_growth(years),
                _ => self.rate_factor(prod, r),
            };
            return prod.manual * factor * self.region_factor(r.region);
        }
        if pays_bills(prod.kind) && !matches!(prod.kind, ProductKind::Lmo | ProductKind::Capitated | ProductKind::Sharing | ProductKind::Wraparound | ProductKind::RetireeSupplement | ProductKind::MedicareAdvantage) {
            return prod.manual * self.rate_factor(prod, r) * self.region_factor(r.region);
        }
        if let ProductKind::Sharing = prod.kind {
            return prod.manual;
        }
        // Expected-payout products and those whose cost is not bill-driven.
        let exp = self.expected_claims(prod, r, people, person, now);
        let lr = self.target_loss_ratio(prod, false).max(0.5);
        let level = match self.pricing_of(prod) {
            Pricing::FrontLoaded { years } => self.front_load_growth(years),
            _ => 1.0,
        };
        prod.manual.max(0.01) * exp * level / lr * if prod.kind == ProductKind::Lmo { self.region_factor(r.region) } else { 1.0 }
    }

    /// Monthly premium of a public program per enrollee (Medicare Part B), dollars per year.
    pub(crate) fn public_premium(&self, prod: &Product) -> f64 {
        match prod.program() {
            Some(hs_market_api::PublicProgram::Medicare) => self.p.medicare_partb_premium_monthly * 12.0 * self.cpi_level,
            _ => 0.0,
        }
    }

    /// Does the underwriter decline the applicant (no guaranteed issue and a risk-rated product)?
    pub(crate) fn declines(&self, prod: &Product, r: &Rating) -> bool {
        if self.pol.insurance.guaranteed_issue || prod.segment != Segment::Individual {
            return false;
        }
        if !matches!(prod.kind, ProductKind::MajorMedical | ProductKind::Hdhp | ProductKind::Catastrophic | ProductKind::Capitated | ProductKind::ReferencePriced) {
            return false;
        }
        r.class as f64 >= self.p.rating_decline_class
    }

}
