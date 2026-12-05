//! Consumer care-seeking: whether to seek care for a need, and where.
//!
//! # Seeking
//! A logit on the need: `z = logit(base_p[urgency]) + trust + severity - cost - wait (+ literacy for
//! preventive and maintenance care)`. The cost term is the expected out-of-pocket cost at the best
//! offer over monthly income (raised to `cost_exponent`, below one), scaled up by present bias (`1 + k (1 - beta)`) and down for
//! emergencies. A non-emergent need whose expected out-of-pocket cost exceeds the household's
//! liquidity (and for which no charity route exists) is forgone as `Unaffordable` before the draw;
//! otherwise a uniform draw above the probability gives `NotSought`. `Refused` and `NoCapacity`
//! are not decided here: they are what the delivery side answers when the booking fails.
//!
//! # Choosing
//! A random-utility choice among the offers: `- price_weight ln(1 + cost/floor)` (weight lower when
//! the price is not posted or the need is not shoppable), `- wait`, `- distance`, `+ reputation`,
//! `+ network bonus`, plus extreme-value noise whose scale falls with health literacy and with an
//! advisor. The same function scores for the LLM option list.
//!
//! # Simplifications
//! * One decision per need; a need that is not sought is not re-presented later.
//! * The patient knows the offer's price for his own payers (as if the insurer's price tool existed).

use crate::params::MarketParams;
use hs_core::care::{CareNeed, Urgency};
use hs_core::decide::{
    Action, ActiveCoverage, CareChoice, CareDescription, CareOption, Decider, DecisionPoint, DecisionRequest, DecisionResponse, HealthView,
    PersonView,
};
use hs_core::people::People;
use hs_core::rng::{StreamRng, sample};
use hs_core::units::Money;
use hs_market_api::{CareOffer, PayerContext, PayerKey};

/// What the consumer decided to do about a need.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seek {
    /// Go to this offer (index into the offers list).
    Go(usize),
    /// Do without: no offer was taken.
    Skip(hs_core::care::ForgoneReason),
}

/// Expected out-of-pocket cost (dollars) of taking an offer, given the person's coverage.
pub fn patient_cost(prm: &MarketParams, offer: &CareOffer, payer: &PayerContext, need: &CareNeed) -> f64 {
    for c in &payer.coverage {
        if !c.covers.contains(&offer.service) {
            continue;
        }
        let Some(price) = offer.price_for(c.payer) else { continue };
        let in_net = !c.has_network || offer.in_network_for.contains(&c.payer);
        let allowed = price.dollars();
        if let Some(max) = c.oop_remaining
            && max <= Money::ZERO
        {
            return 0.0;
        }
        let ded = c.deductible_remaining.dollars().min(allowed);
        let mut cost = ded + (allowed - ded) * prm.coinsurance_guess;
        if !in_net {
            cost = cost.max(allowed * prm.oon_share);
        }
        if let Some(max) = c.oop_remaining {
            cost = cost.min(max.dollars());
        }
        return cost;
    }
    let _ = need;
    offer.price_for(PayerKey::Cash).map_or(0.0, |m| m.dollars())
}

/// Utility of an offer (before noise).
pub fn offer_utility(prm: &MarketParams, offer: &CareOffer, payer: &PayerContext, need: &CareNeed) -> f64 {
    let cost = patient_cost(prm, offer, payer, need);
    let mut pw = prm.price_weight;
    if !need.shoppable {
        pw *= prm.unshoppable_price_mult;
    } else if !offer.price_posted {
        pw *= prm.unposted_price_mult;
    }
    let primary = payer.coverage.first().map(|c| c.payer);
    let network = primary.is_some_and(|k| offer.in_network_for.contains(&k));
    -pw * (1.0 + cost / prm.price_floor).ln()
        - prm.wait_weight * offer.expected_wait_days as f64 / 30.0
        - prm.distance_weight * offer.distance_km as f64 / 50.0
        + prm.reputation_weight * (offer.reputation as f64 - 0.5)
        + if network { prm.network_bonus } else { 0.0 }
}

/// Choose among offers by random utility. `rng` supplies the extreme-value noise (one draw per offer).
pub fn choose_offer(
    prm: &MarketParams,
    offers: &[CareOffer],
    payer: &PayerContext,
    need: &CareNeed,
    literacy: f32,
    rng: &mut StreamRng,
) -> Option<usize> {
    let mut scale = prm.noise_scale * (1.0 - literacy as f64).clamp(0.05, 1.0);
    if payer.advisor.is_some() {
        scale *= 1.0 - prm.advisor_noise_cut;
    }
    let mut best: Option<(f64, usize)> = None;
    for (i, o) in offers.iter().enumerate() {
        let u = sample::uniform(rng).clamp(1e-12, 1.0 - 1e-12);
        let gumbel = -(-u.ln()).ln();
        let v = offer_utility(prm, o, payer, need) + scale * gumbel;
        if best.is_none_or(|(b, _)| v > b) {
            best = Some((v, i));
        }
    }
    best.map(|(_, i)| i)
}

/// Probability of seeking care at an offer costing `oop` dollars (see the module docs).
#[allow(clippy::too_many_arguments)]
pub fn seek_probability(
    prm: &MarketParams,
    need: &CareNeed,
    oop: f64,
    wait_days: f64,
    monthly_income: f64,
    care_seeking: f32,
    literacy: f32,
    present_bias: f32,
) -> f64 {
    // A newborn in need of emergent neonatal care is always brought in: the parents do not decide to forgo it.
    if need.urgency == Urgency::Emergent && need.service == hs_core::care::ServiceLine::Neonatal {
        return 1.0;
    }
    let base = prm.base_p[need.urgency.index()].clamp(1e-4, 1.0 - 1e-4);
    let mut z = (base / (1.0 - base)).ln();
    z += prm.trust_weight * 2.0 * (care_seeking as f64 - 0.5);
    let c = &need.consequence_if_forgone;
    let severity = (10.0 * c.added_mortality_hazard as f64 + c.added_disability as f64 + 0.5 * c.progression_acceleration as f64).min(1.0);
    z += prm.severity_weight * severity;
    let mut cw = prm.cost_weight * (1.0 + prm.present_bias_cost_mult * (1.0 - present_bias as f64));
    if need.urgency == Urgency::Emergent {
        cw *= prm.emergent_cost_discount;
    }
    // Concave in the burden: small copays already bite, large bills do not push the chance below the
    // affordability check (`Unaffordable`), which handles them.
    z -= cw * (oop.max(0.0) / (monthly_income + prm.income_floor)).powf(prm.cost_exponent);
    z -= prm.seek_wait_weight * wait_days / 30.0;
    if matches!(need.urgency, Urgency::Preventive | Urgency::Maintenance) {
        z += prm.literacy_preventive_weight * 2.0 * (literacy as f64 - 0.5);
    }
    1.0 / (1.0 + (-z).exp())
}

/// Build the person's view for a decider.
pub fn person_view(people: &People, i: usize, now: hs_core::units::Month) -> PersonView {
    let pid = hs_core::ids::PersonId(i as u32);
    let h = people.household[i];
    PersonView {
        age_years: people.age_years(pid, now),
        sex: people.sex[i],
        region: people.region[i],
        household_size: people.living_members(h).count().min(255) as u8,
        dependents: 0,
        household_income: people.household_income(h),
        assets: people.assets[i],
        medical_debt: people.debt_medical[i],
        other_debt: people.debt_unsecured[i],
        employment: format!("{:?}", people.employment[i]).split_whitespace().next().unwrap_or("").to_lowercase(),
        health: HealthView {
            risk_class: people.risk_class[i],
            disability: people.disability[i],
            conditions: Vec::new(),
            expected_annual_spend: Money::from_dollars(people.risk_score[i] as f64 * 6_000.0),
        },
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

/// The `SeekCare` request for an external decider, with options in offer order (`id` = index).
pub fn seek_request(
    prm: &MarketParams,
    people: &People,
    payer: &PayerContext,
    need: &CareNeed,
    offers: &[CareOffer],
    condition: &str,
    now: hs_core::units::Month,
) -> DecisionRequest {
    let c = &need.consequence_if_forgone;
    let risk = format!(
        "risk of death about {:.1}%, added disability {:.0}%",
        100.0 * c.added_mortality_hazard,
        100.0 * c.added_disability
    );
    DecisionRequest::SeekCare {
        person: person_view(people, need.person.idx(), now),
        need: CareDescription {
            service: need.service,
            urgency: need.urgency,
            condition: condition.to_string(),
            shoppable: need.shoppable,
            deferrable_months: need.deferrable_months,
            risk_if_forgone: risk,
        },
        coverage: payer
            .coverage
            .iter()
            .map(|c| ActiveCoverage {
                name: format!("{:?}", c.payer),
                deductible_remaining: c.deductible_remaining,
                coinsurance: prm.coinsurance_guess as f32,
                oop_remaining: c.oop_remaining.unwrap_or(Money::ZERO),
            })
            .collect(),
        options: offers
            .iter()
            .enumerate()
            .map(|(i, o)| CareOption {
                id: i as u32,
                provider: Some(hs_core::ids::ProviderId(o.provider.0)),
                name: format!("{} in region {}", o.service, o.region),
                price: payer.coverage.first().and_then(|c| o.price_for(c.payer)).or_else(|| o.price_for(PayerKey::Cash)),
                patient_cost_estimate: Some(Money::from_dollars(patient_cost(prm, o, payer, need))),
                in_network: payer.coverage.first().is_some_and(|c| o.in_network_for.contains(&c.payer)),
                wait_months: o.expected_wait_days as f32 / 30.0,
                quality: o.reputation,
            })
            .collect(),
    }
}

/// Turn an external answer into a [`Seek`]. `Defer` is treated as not sought (the need is not
/// re-presented); an unknown option id is treated as `Forgo`.
pub fn seek_from_choice(choice: CareChoice, n_offers: usize) -> Seek {
    match choice {
        CareChoice::Go { option } if (option as usize) < n_offers => Seek::Go(option as usize),
        _ => Seek::Skip(hs_core::care::ForgoneReason::NotSought),
    }
}

/// The native rule-based answer to a `SeekCare` request, for use as the fallback of an LLM decider
/// and for twin comparisons. It sees only what the request shows: it goes to the offer with the best
/// reputation-for-price among the options, unless the cheapest option costs more than a quarter of
/// the household's liquid assets (non-emergent only), in which case it forgoes.
#[derive(Clone, Copy, Debug, Default)]
pub struct RuleSeeker;

impl Decider for RuleSeeker {
    fn decide(&self, _at: &DecisionPoint, req: &DecisionRequest, _rng: &mut StreamRng) -> DecisionResponse {
        let DecisionRequest::SeekCare { person, need, options, .. } = req else {
            return hs_llm::default_response(req);
        };
        let score = |o: &CareOption| -> f64 {
            let cost = o.patient_cost_estimate.map_or(0.0, |m| m.dollars());
            -(1.0 + cost / 100.0).ln() - o.wait_months as f64 + 2.5 * (o.quality as f64 - 0.5) + if o.in_network { 1.5 } else { 0.0 }
        };
        let best = options.iter().max_by(|a, b| score(a).total_cmp(&score(b)));
        let action = match best {
            None => Action::Care(CareChoice::Forgo),
            Some(o) => {
                let cost = o.patient_cost_estimate.map_or(0.0, |m| m.dollars());
                if need.urgency != Urgency::Emergent && cost > 0.25 * person.assets.dollars().max(0.0) + 200.0 {
                    Action::Care(CareChoice::Forgo)
                } else {
                    Action::Care(CareChoice::Go { option: o.id })
                }
            }
        };
        DecisionResponse::new(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs_core::care::{ConditionCode, Consequence, EpisodeId, ServiceLine};
    use hs_core::ids::{EnterpriseId, PersonId, RegionId};
    use hs_core::params::ParamSet;
    use hs_core::units::Month;
    use hs_market_api::CoverageRef;

    fn prm() -> MarketParams {
        let ps = ParamSet::load_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params")).expect("params load");
        MarketParams::from_params(&ps)
    }

    fn need(urgency: Urgency) -> CareNeed {
        CareNeed {
            person: PersonId(0),
            month: Month(0),
            condition: ConditionCode::NONE,
            episode_id: EpisodeId::from_parts(PersonId(0), 0),
            service: ServiceLine::PrimaryCare,
            urgency,
            base_units: 1.0,
            shoppable: true,
            deferrable_months: 2,
            consequence_if_forgone: Consequence::NONE,
        }
    }

    fn offer(price: i64, wait: u16) -> CareOffer {
        CareOffer {
            provider: EnterpriseId(1),
            service: ServiceLine::PrimaryCare,
            region: RegionId(0),
            prices: smallvec::smallvec![(PayerKey::Cash, Money::from_whole_dollars(price))],
            medicare_cost_based: false,
            price_posted: true,
            in_network_for: smallvec::SmallVec::new(),
            expected_wait_days: wait,
            distance_km: 5.0,
            reputation: 0.6,
            ratings_count: 20,
            warranty_days: 0,
            treats_without_payment: false,
        }
    }

    fn uninsured(liquidity: i64) -> PayerContext {
        PayerContext { person: PersonId(0), region: RegionId(0), coverage: smallvec::SmallVec::new(), liquidity: Money::from_whole_dollars(liquidity), charity_eligible: false, advisor: None }
    }

    #[test]
    fn a_higher_bill_lowers_the_chance_of_seeking_care() {
        let p = prm();
        let n = need(Urgency::Scheduled);
        let cheap = seek_probability(&p, &n, 20.0, 3.0, 4000.0, 0.5, 0.5, 0.8);
        let dear = seek_probability(&p, &n, 2000.0, 3.0, 4000.0, 0.5, 0.5, 0.8);
        assert!(cheap > dear, "{cheap} vs {dear}");
        assert!((0.0..=1.0).contains(&cheap) && (0.0..=1.0).contains(&dear));
    }

    #[test]
    fn emergencies_are_sought_more_and_cost_matters_less() {
        let p = prm();
        let (e, m) = (need(Urgency::Emergent), need(Urgency::Maintenance));
        let pe = seek_probability(&p, &e, 1500.0, 0.0, 4000.0, 0.5, 0.5, 0.8);
        let pm = seek_probability(&p, &m, 1500.0, 0.0, 4000.0, 0.5, 0.5, 0.8);
        assert!(pe > pm, "{pe} vs {pm}");
    }

    #[test]
    fn present_bias_and_low_income_cut_seeking() {
        let p = prm();
        let n = need(Urgency::Scheduled);
        let patient = seek_probability(&p, &n, 300.0, 0.0, 4000.0, 0.5, 0.5, 1.0);
        let biased = seek_probability(&p, &n, 300.0, 0.0, 4000.0, 0.5, 0.5, 0.3);
        let poor = seek_probability(&p, &n, 300.0, 0.0, 800.0, 0.5, 0.5, 1.0);
        assert!(patient > biased && patient > poor);
    }

    #[test]
    fn a_fully_covered_visit_costs_the_patient_nothing_once_the_out_of_pocket_maximum_is_met() {
        let p = prm();
        let mut payer = uninsured(1000);
        let key = PayerKey::Product(hs_core::ids::ProductId(3));
        payer.coverage.push(CoverageRef {
            payer: key,
            risk_bearer: None,
            order: 0,
            deductible_remaining: Money::ZERO,
            oop_remaining: Some(Money::ZERO),
            covers: smallvec::smallvec![ServiceLine::PrimaryCare],
            has_network: false,
        });
        let mut o = offer(150, 2);
        o.prices.push((key, Money::from_whole_dollars(110)));
        assert_eq!(patient_cost(&p, &o, &payer, &need(Urgency::Scheduled)), 0.0);
        // Without that coverage the patient pays the cash price.
        assert_eq!(patient_cost(&p, &o, &uninsured(1000), &need(Urgency::Scheduled)), 150.0);
    }

    #[test]
    fn the_cheaper_offer_wins_when_noise_is_small() {
        let p = prm();
        let offers = [offer(400, 5), offer(90, 5)];
        let ctx_seeds = hs_core::rng::RunSeeds::new(7, "t");
        let mut wins = 0;
        for k in 0..200u64 {
            let mut rng = ctx_seeds.stream(hs_core::rng::StreamKind::Decision, k, 0, 1);
            if choose_offer(&p, &offers, &uninsured(1000), &need(Urgency::Scheduled), 0.95, &mut rng) == Some(1) {
                wins += 1;
            }
        }
        assert!(wins > 150, "the $90 offer won {wins} of 200");
    }

    #[test]
    fn outside_answers_map_to_seek() {
        assert_eq!(seek_from_choice(CareChoice::Go { option: 1 }, 3), Seek::Go(1));
        assert_eq!(seek_from_choice(CareChoice::Go { option: 5 }, 3), Seek::Skip(hs_core::care::ForgoneReason::NotSought));
        assert_eq!(seek_from_choice(CareChoice::Forgo, 3), Seek::Skip(hs_core::care::ForgoneReason::NotSought));
    }

    #[test]
    fn cost_lowers_seeking_with_diminishing_force() {
        let (p, n) = (prm(), need(Urgency::Scheduled));
        let at = |oop: f64| seek_probability(&p, &n, oop, 0.0, 4000.0, 0.5, 0.5, 0.5);
        assert!(at(0.0) > 0.9, "free care is almost always sought: {}", at(0.0));
        assert!(at(30.0) < at(0.0) && at(150.0) < at(30.0) && at(3000.0) < at(150.0));
        let logit = |x: f64| (x / (1.0 - x)).ln();
        // Concave in logit space: the first $30 costs more than a twentieth of what $3,000 costs.
        assert!((logit(at(0.0)) - logit(at(30.0))) > 0.05 * (logit(at(0.0)) - logit(at(3000.0))));
        assert!(at(0.0) - at(150.0) < 0.3, "a full-price visit is not prohibitive");
    }
}
