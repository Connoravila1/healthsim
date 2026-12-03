//! Entrepreneurship: each annual round, scan market signals and found enterprises.
//!
//! Signals (all computed from the world, none from the scenario): unmet demand by region and service
//! line (needs forgone as unaffordable, refused or without capacity), utilisation and incumbent
//! margins, uninsured pools, price dispersion, plan-choice complexity and medical debt. Each idea is
//! gated by the policy ([`hs_core::policy::capability_legal`] and [`hs_delivery::Delivery::can_enter`]),
//! founded with probability `1 - exp(-rate x signal / (1 + incumbents))`, and recorded in the
//! market history (with capability first appearances). Care delivery is added through
//! [`hs_delivery::Delivery::add_provider`]; every other business model is pushed into the shared
//! registry, where coverage registers it (insurers, pools, advisers, lenders) at its next step.
//!
//! The ideas themselves are a fixed menu of capability combinations the rules can express today
//! (see `IDEAS`); an LLM or optimiser founder can propose others through `DecisionRequest::FoundEnterprise`
//! when a firm decider is assigned (see [`Market::llm_founders`]).
//!
//! # Simplifications
//! * Founding capital is an outside inflow.
//! * Ideas are per region and year; there is no learning from earlier failures other than incumbents.

use crate::Market;
use hs_core::care::ServiceLine;
use hs_core::ctx::Ctx;
use hs_core::enterprise::{
    Capability, Conduct, EntryOpportunity, FeeBasis, FinanceKind, InformKind, LegalForm, NewEnterprise, PoolKind, PoolRules, RevenueBasis,
    SegmentSpec, Legality,
};
use hs_core::ids::RegionId;
use hs_core::metrics::{MarketEvent, MarketEventKind};
use hs_core::people::People;
use hs_core::rng::{StreamKind, sample};
use hs_core::units::Money;
use hs_delivery::{Ownership, ProviderSpec, ProviderType};
use smallvec::SmallVec;

/// Sink counters written here.
pub mod keys {
    /// Counter: enterprises founded by the entrepreneurship round (all kinds).
    pub const FOUNDED: &str = "market.entrepreneurs.founded";
    /// Counter: ideas that the rules made illegal.
    pub const BLOCKED: &str = "market.entrepreneurs.blocked_by_policy";
    /// Counter: provider entries denied by licensing or certificate of need.
    pub const DENIED: &str = "market.entrepreneurs.denied_entry";
}

fn candidate_types(s: ServiceLine) -> &'static [ProviderType] {
    use ProviderType as T;
    use ServiceLine as S;
    match s {
        S::PrimaryCare => &[T::IndependentPractice, T::GroupPractice, T::RetailClinic, T::Telehealth],
        S::UrgentCare | S::Emergency => &[T::UrgentCare, T::RetailClinic],
        S::SpecialistVisit | S::OncologyChemo | S::OncologyRadiation | S::Rehab => &[T::GroupPractice, T::IndependentPractice],
        S::Imaging | S::Lab => &[T::ImagingLabCenter],
        S::OutpatientSurgery => &[T::AmbulatorySurgeryCenter, T::CashSurgicalCenter],
        S::InpatientMedical | S::InpatientSurgical | S::Maternity | S::Neonatal => &[T::CommunityHospital, T::CashSurgicalCenter],
        S::Dialysis => &[T::DialysisCenter],
        S::LongTermCare | S::SkilledNursing | S::HomeHealth | S::Hospice => &[T::LongTermCareFacility],
        S::Dental => &[T::IndependentPractice, T::GroupPractice],
        S::MentalHealth | S::SubstanceUse => &[T::Telehealth, T::IndependentPractice],
        S::PharmacyGeneric | S::PharmacyBrand | S::PharmacySpecialty => &[T::RetailClinic],
        S::Telehealth => &[T::Telehealth, T::AiClinic],
    }
}

fn count_capability(ents: &hs_market_api::Enterprises, region: RegionId, f: impl Fn(&Capability) -> bool) -> u32 {
    ents.active().filter(|e| e.regions.is_empty() || e.regions.contains(&region)).filter(|e| e.model.capabilities.iter().any(&f)).count() as u32
}

impl Market {
    /// One annual round of entrepreneurship. Called by `annual` after delivery and coverage.
    pub(crate) fn entrepreneurs(&mut self, ctx: &mut Ctx, people: &People) {
        let year = ctx.year().0;
        let now = ctx.month;
        let n_reg = self.regions();
        let mut pop = vec![0u32; n_reg];
        let mut unins = vec![0u32; n_reg];
        let mut debt = vec![0f64; n_reg];
        let mut income = vec![0f64; n_reg];
        for p in people.alive_ids() {
            let i = p.idx();
            let r = people.region[i].idx().min(n_reg - 1);
            pop[r] += 1;
            if !people.is_insured(p, now) {
                unins[r] += 1;
            }
            debt[r] += people.debt_medical[i].dollars();
            income[r] += people.income[i].dollars().max(0.0);
        }
        let prm = self.prm.clone();
        let policy = ctx.policy().clone();
        let cost_mean = self.coverage.params().cost_mean_annual_dollars;
        let scale = people.alive_count() as f64 / 100_000.0;
        let mut founded = 0u32;
        let mut blocked = 0u32;
        let mut denied = 0u32;
        let (needs, unmet) = (self.needs_cells().0.to_vec(), self.needs_cells().1.to_vec());
        for r in 0..n_reg {
            if pop[r] == 0 {
                continue;
            }
            let region = RegionId::from_idx(r);
            let mut g = ctx.rng_at(StreamKind::Market, 0x656e_7472 + r as u64, year, 1);
            // ---- care delivery
            let mut entries = 0u32;
            for &s in ServiceLine::ALL {
                if entries >= prm.provider_max_per_region_year {
                    break;
                }
                let cell = r * ServiceLine::COUNT + s.index();
                let n = needs[cell].max(1) as f64;
                let unmet_share = unmet[cell] as f64 / n;
                let util = hs_market_api::DeliveryView::utilization(&self.delivery, region, s) as f64;
                let margin = self.region_margin(region);
                let sig = ((unmet_share - prm.unmet_threshold).max(0.0) / prm.unmet_threshold.max(1e-6)).min(3.0)
                    + (util - prm.utilization_threshold).max(0.0) * 3.0;
                if sig <= 0.0 || (needs[cell] < 5 && util < prm.utilization_threshold) {
                    continue;
                }
                // Entry needs either profit signals or clear unmet demand.
                if margin < prm.margin_threshold && unmet_share < 2.0 * prm.unmet_threshold {
                    continue;
                }
                let incumbents = hs_market_api::DeliveryView::providers(&self.delivery, region, s).len() as f64;
                let p = 1.0 - (-prm.provider_rate * sig / (1.0 + 0.1 * incumbents)).exp();
                if sample::uniform(&mut g) >= p {
                    continue;
                }
                let types = candidate_types(s);
                let pick = types[(sample::uniform(&mut g) * types.len() as f64) as usize % types.len()];
                if let Legality::Illegal { .. } = self.delivery.can_enter(ctx, region, pick) {
                    blocked += 1;
                    continue;
                }
                let own = if unmet_share > 0.3 && sample::uniform(&mut g) < 0.3 { Ownership::Nonprofit } else { Ownership::ForProfit };
                match self.delivery.add_provider(ctx, &mut self.ents, ProviderSpec::new(pick, own, region)) {
                    Ok(_) => {
                        entries += 1;
                        founded += 1;
                    }
                    Err(_) => denied += 1,
                }
            }
            // ---- coverage side
            let unins_share = unins[r] as f64 / pop[r] as f64;
            let all_regions = vec![region];
            let try_found = |this: &mut Market, ctx: &mut Ctx, g: &mut hs_core::rng::StreamRng, cap: Capability, name: &str, basis: RevenueBasis, form: LegalForm, capital: f64, rate: f64, sig: f64, incumbents: u32, honesty: f32, founded: &mut u32, blocked: &mut u32| {
                if sig <= 0.0 {
                    return;
                }
                let p = 1.0 - (-rate * sig / (1.0 + incumbents as f64)).exp();
                if sample::uniform(g) >= p {
                    return;
                }
                if !policy.capability_legal(&cap).is_allowed() {
                    *blocked += 1;
                    return;
                }
                let id = this.ents.next_id();
                let e = NewEnterprise {
                    model: hs_core::enterprise::BusinessModel {
                        name: format!("{name} {id}"),
                        capabilities: SmallVec::from_vec(vec![cap]),
                        target_segment: SegmentSpec { regions: all_regions.clone(), ..Default::default() },
                        revenue_basis: basis,
                        legal_form: form,
                    },
                    capital: Money::from_dollars(capital),
                    regions: all_regions.clone(),
                    conduct: Conduct { honesty, margin_aggressiveness: 0.3 },
                    latent_quality: (0.35 + 0.4 * sample::uniform(g)) as f32,
                }
                .found(id, now);
                ctx.sink.enterprise_founded(now, &e);
                this.ents.push(e);
                *founded += 1;
            };
            // Low-premium insurer for an uninsured pool.
            let sig_unins = ((unins_share - prm.uninsured_threshold).max(0.0) / prm.uninsured_threshold.max(1e-6)).min(3.0);
            let members = prm.target_members_per_insurer * pop[r] as f64;
            let capital_claims = members * cost_mean * prm.capital_months_of_claims / 12.0;
            if sig_unins > 0.0 {
                let templates = hs_coverage::product::standard_templates("Start-up");
                let k = [4usize, 5, 6][(sample::uniform(&mut g) * 3.0) as usize % 3];
                let contract = templates[k].clone();
                let inc = count_capability(&self.ents, region, |c| matches!(c, Capability::BearRisk { .. }));
                let cp = self.coverage.params().clone();
                try_found(self, ctx, &mut g, Capability::BearRisk { contract }, "Start-up insurer", RevenueBasis::Premiums, LegalForm::ForProfit, capital_claims, prm.insurer_rate, sig_unins, inc, cp.seed_honesty_carrier as f32, &mut founded, &mut blocked);
                let rules = PoolRules {
                    promised_share_paid: cp.seed_ministry_promised_share as f32,
                    max_grant: Some(Money::from_dollars(cp.seed_ministry_max_grant)),
                    excludes_preexisting: true,
                    monthly_contribution: Money::from_dollars(cp.seed_ministry_contribution),
                };
                let inc = count_capability(&self.ents, region, |c| matches!(c, Capability::Pool { kind: PoolKind::SharingMinistry, .. }));
                try_found(self, ctx, &mut g, Capability::Pool { kind: PoolKind::SharingMinistry, rules }, "Start-up sharing ministry", RevenueBasis::Donations, LegalForm::Nonprofit, capital_claims * 0.3, prm.ministry_rate, sig_unins, inc, 0.9, &mut founded, &mut blocked);
            }
            // Fee-only adviser where plan choice is complex.
            let n_products = hs_market_api::CoverageView::payers_in(&self.coverage, region).len() as f64;
            let sig_adv = ((n_products - 12.0) / 12.0).clamp(0.0, 2.0);
            let inc = count_capability(&self.ents, region, |c| matches!(c, Capability::Advise { fee_basis: FeeBasis::FeeOnly }));
            let adv_cap = prm.advisor_capital * scale.max(0.05);
            try_found(self, ctx, &mut g, Capability::Advise { fee_basis: FeeBasis::FeeOnly }, "Start-up adviser", RevenueBasis::FeesForService, LegalForm::ForProfit, adv_cap, prm.advisor_rate, sig_adv, inc, 1.0, &mut founded, &mut blocked);
            // Price comparison where cash prices of a shoppable service differ widely.
            let sig_inf = {
                let mut prices: Vec<f64> = hs_market_api::DeliveryView::providers(&self.delivery, region, ServiceLine::Imaging)
                    .iter()
                    .filter_map(|id| hs_market_api::DeliveryView::unit_price(&self.delivery, *id, hs_market_api::PayerKey::Cash, ServiceLine::Imaging))
                    .map(|m| m.dollars())
                    .filter(|x| *x > 0.0)
                    .collect();
                prices.sort_by(f64::total_cmp);
                if prices.len() >= 3 { ((prices[prices.len() - 1] / prices[0] - 1.5) / 1.5).clamp(0.0, 2.0) } else { 0.0 }
            };
            let inc = count_capability(&self.ents, region, |c| matches!(c, Capability::Inform { .. }));
            let kind = if sample::uniform(&mut g) < 0.5 { InformKind::PriceComparison } else { InformKind::QualityRatings };
            try_found(self, ctx, &mut g, Capability::Inform { kind }, "Start-up information service", RevenueBasis::Subscription, LegalForm::ForProfit, adv_cap * 0.5, prm.inform_rate, sig_inf, inc, 1.0, &mut founded, &mut blocked);
            // Medical credit where medical debt is high.
            let debt_ratio = debt[r] / income[r].max(1.0);
            let sig_debt = ((debt_ratio - prm.debt_threshold).max(0.0) / prm.debt_threshold.max(1e-6)).min(3.0);
            let inc = count_capability(&self.ents, region, |c| matches!(c, Capability::Finance { .. }));
            try_found(self, ctx, &mut g, Capability::Finance { kind: FinanceKind::MedicalCredit }, "Start-up medical lender", RevenueBasis::InterestOrIncomeShare, LegalForm::ForProfit, adv_cap * 2.0, prm.lender_rate, sig_debt, inc, 0.95, &mut founded, &mut blocked);
        }
        ctx.sink.add(keys::FOUNDED, founded as f64);
        ctx.sink.add(keys::BLOCKED, blocked as f64);
        ctx.sink.add(keys::DENIED, denied as f64);
        if founded + blocked + denied > 0 {
            ctx.sink.market_event(MarketEvent {
                month: now,
                kind: MarketEventKind::Other,
                firm: None,
                product: None,
                provider: None,
                enterprise: None,
                model: None,
                capability: None,
                description: format!("annual entrepreneurship round: {founded} founded, {blocked} ideas illegal under current rules, {denied} entries denied"),
                spec: None,
            });
        }
        self.reset_cells();
    }

    /// Average operating margin of active providers based in a region (last year's books).
    fn region_margin(&self, region: RegionId) -> f64 {
        let (mut profit, mut rev) = (0.0, 0.0);
        for p in self.delivery.providers_iter().filter(|p| p.home == region) {
            profit += p.last_books.profit().dollars();
            rev += p.last_books.revenue.dollars();
        }
        if rev > 0.0 { profit / rev } else { 0.0 }
    }

    /// The signals an LLM or optimiser founder is shown (`FoundEnterprise` requests), by region.
    pub fn llm_founders(&self, people: &People, now: hs_core::units::Month) -> Vec<EntryOpportunity> {
        let n_reg = self.regions();
        let mut pop = vec![0u64; n_reg];
        let mut unins = vec![0u64; n_reg];
        for p in people.alive_ids() {
            let r = people.region[p.idx()].idx().min(n_reg - 1);
            pop[r] += 1;
            unins[r] += !people.is_insured(p, now) as u64;
        }
        (0..n_reg)
            .map(|r| EntryOpportunity {
                segment: SegmentSpec { regions: vec![RegionId::from_idx(r)], ..Default::default() },
                segment_size: pop[r],
                unmet_demand: if pop[r] > 0 { unins[r] as f32 / pop[r] as f32 } else { 0.0 },
                observed_margin: Some(self.region_margin(RegionId::from_idx(r)) as f32),
                incumbents: self.ents.active().filter(|e| e.regions.is_empty() || e.regions.contains(&RegionId::from_idx(r))).count() as u32,
                note: format!("{} of {} people uninsured", unins[r], pop[r]),
            })
            .collect()
    }
}
