//! Seeding at the start of a run: parameters, region attributes, public program products, the baseline
//! market (carriers, advisors, ministries, charity pools, lenders, reinsurers, a death-benefit counterparty),
//! employers, and the initial coverage everyone starts with (produced by the same choice machinery).

use crate::Coverage;
use crate::actuarial::SpendGrid;
use crate::expected::RiskScoreCost;
use crate::params_gen::CovParams;
use crate::product::{Owner, Segment, group_templates, standard_templates};
use crate::util::{money, salt, u01, z01};
use hs_core::contract::ProductSpec;
use hs_core::ctx::Ctx;
use hs_core::enterprise::{
    Capability, CapabilityKind, Conduct, FeeBasis, FinanceKind, HoldKind, LegalForm, NewEnterprise, PoolKind, PoolRules, RevenueBasis, SegmentSpec,
};
use hs_core::enterprise::BusinessModel;
use hs_core::ids::RegionId;
use hs_core::people::People;
use hs_core::rng::StreamKind;
use hs_core::units::Money;
use hs_market_api::{Enterprises, PublicProgram};
use smallvec::SmallVec;
use std::sync::Arc;

impl Coverage {
    /// Set the run up (see the module docs).
    pub(crate) fn start_impl(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises) {
        let now = ctx.month;
        self.p = CovParams::from_params(&ctx.params);
        self.grid = SpendGrid::new(self.p.choice_spend_grid.max(8.0) as usize);
        if self.expected.is_none() {
            self.expected = Some(Arc::new(RiskScoreCost::from_params(&self.p)));
        }
        self.hsa_self_limit = ctx.params.get("us_policy.hsa_contribution_limit_self_only_2025");
        self.hsa_family_limit = ctx.params.get("us_policy.hsa_contribution_limit_family_2025");
        self.medicare_age = ctx.params.get("us_policy.medicare_eligibility_age_years");
        self.pol = ctx.policy().clone();
        let max_person_region = people.region.iter().map(|r| r.idx()).max().unwrap_or(0);
        let max_ent_region = ents.items.iter().flat_map(|e| e.regions.iter().map(|r| r.idx())).max().unwrap_or(0);
        self.n_regions = max_person_region.max(max_ent_region) + 1;
        let n = self.n_regions;
        self.apply_sample_scale(ctx, people.alive_count() as f64);
        self.drag_level = 1.0;
        // Region attributes drawn once per run (Market streams): Medicaid expansion, price level, geographic factor.
        self.seeds = Some(ctx.seeds);
        self.history = ctx.state_medicaid_years.map(|(first, last)| crate::medicaid_history::History::new(first, last, ctx.seeds)
            .with_market(ctx.historical_state.as_deref(), ctx.without_medicaid_expansion)
            .with_county(ctx.historical_county.as_deref()));
        self.expansion = (0..n).map(|r| u01(&ctx.seeds, StreamKind::Market, r as u64, 0, salt::EXPANSION) < self.p.medicaid_expansion_share).collect();
        self.geo = (0..n).map(|r| (self.p.sched_geo_adjustment_sd * z01(&ctx.seeds, StreamKind::Market, r as u64, 0, salt::GEO)).exp()).collect();
        let raw: Vec<f64> = (0..n).map(|r| (self.p.seed_region_price_sd * z01(&ctx.seeds, StreamKind::Market, r as u64, 1, salt::GEO)).exp()).collect();
        let mean = raw.iter().sum::<f64>() / n as f64;
        self.structural_price = raw.iter().map(|v| v / mean).collect();
        self.snap.price_rel = self.structural_price.clone();
        self.snap.private_unit = vec![Money::ZERO; n * hs_core::care::ServiceLine::COUNT];
        self.snap.util = vec![0.0; n * hs_core::care::ServiceLine::COUNT];
        self.grow_tables(people);
        // Average age relativity of working-age people (for group pricing).
        let ages: Vec<u32> = people.alive_ids().map(|i| people.age_years(i, now)).filter(|a| (18..65).contains(a)).collect();
        if !ages.is_empty() {
            self.age_norm = ages.iter().map(|a| self.age_factor(*a)).sum::<f64>() / ages.len() as f64;
        }
        // Public programs.
        self.products.clear();
        for prog in crate::PROGRAMS {
            let spec = ProductSpec::standard_major_medical(&format!("{prog:?}"));
            let pid = self.add_product(spec, Owner::Program(prog), Segment::Public, now);
            self.prog_product[crate::program_index(prog)] = pid;
        }
        self.seed_senior_products(now);
        // Shared self-funded plan designs.
        for spec in group_templates("Self-funded", &self.p) {
            self.add_product(spec, Owner::SelfFunded, Segment::Group, now);
        }
        self.seed_enterprises(ctx, people, ents);
        self.register_enterprises(ents, now);
        self.ensure_ma_plans(ents, now);
        self.grow_tables(people);
        // People who start in the disability state have served the SSDI and Medicare waiting periods.
        for id in people.alive_ids() {
            if people.flags[id.idx()].contains(hs_core::people::PersonFlags::WORK_LIMITED) && people.age_years(id, now) >= 18 {
                self.pc.disability_long[id.idx()] = true;
                self.pc.disability_since[id.idx()] = Some(now);
            }
        }
        self.checked_births = people.len();
        for id in people.alive_ids() {
            self.pc.prev_employer[id.idx()] = people.employer(id);
        }
        self.file_exchange_tiers(ctx, ents);
        self.update_filed_benchmark(ctx, people);
        // Employers.
        if !self.seed_employers.is_empty() {
            let seeds = std::mem::take(&mut self.seed_employers);
            for e in seeds {
                self.ensure_employer(e.id, e.regions.first().map_or(0, |r| r.idx()));
                let idx = e.id.idx();
                self.employers[idx].e = e;
            }
        }
        self.refresh_workforces(people, now);
        let ids = people.alive_id_vec();
        self.refresh_age_mean_cost(people, &ids, now);
        self.price_menus(people, now);
        self.employers_annual(ctx, people, ents, true);
        self.started_employers = true;
        self.refresh_counts(people, now);
        // The initial coverage state.
        self.ma_annual(people, ents, now);
        self.initial_pass = true;
        self.open_enrollment(ctx, people, ents);
        self.initial_pass = false;
        self.refresh_counts(people, now);
        self.started = true;
    }

    /// Re-read every parameter after a dated parameter change (see `PolicyChange::param_overrides`).
    /// Decisions already taken stay; the next pricing, eligibility and choice use the new values. The caller specifies whether enrollment reopens.
    pub fn reload_params(&mut self, ctx: &Ctx, alive: f64, reopen: bool) {
        self.p = CovParams::from_params(&ctx.params);
        self.apply_sample_scale(ctx, alive);
        self.hsa_self_limit = ctx.params.get("us_policy.hsa_contribution_limit_self_only_2025");
        self.hsa_family_limit = ctx.params.get("us_policy.hsa_contribution_limit_family_2025");
        self.medicare_age = ctx.params.get("us_policy.medicare_eligibility_age_years");
        self.params_reloaded |= reopen;
    }

    /// A named county represents its opening population across all its planning areas. Generic markets
    /// use the per-region population. Absolute per-enterprise dollar amounts (a
    /// carrier's fixed overhead, capital floor, launch and licence costs, an adviser's start-up capital) are
    /// real-world figures for the whole population, so they are multiplied by `sample / represented`;
    /// without this a 3,000-person world carries the fixed costs of a 30-million-person insurer.
    fn apply_sample_scale(&mut self, ctx: &Ctx, sample: f64) {
        let represented = ctx.opening_county_population.map_or_else(
            || ctx.params.try_get("delivery.scale.market_population").unwrap_or(0.0) * self.n_regions as f64,
            f64::from,
        );
        if represented <= 0.0 {
            return;
        }
        let k = (sample / represented).clamp(1e-9, 1.0);
        self.p.rating_fixed_cost_per_bearer *= k;
        self.p.seed_carrier_capital_floor *= k;
        self.p.search_launch_cost *= k;
        self.p.search_licence_cost *= k;
        self.p.seed_advisor_capital *= k;
    }

    /// Create the baseline enterprises that the registry lacks, so a bare population still has a market.
    fn seed_enterprises(&mut self, ctx: &mut Ctx, people: &People, ents: &mut Enterprises) {
        let now = ctx.month;
        let has = |ents: &Enterprises, k: CapabilityKind| ents.active().any(|e| e.model.has(k));
        let any_kind = |ents: &Enterprises, f: fn(&Capability) -> bool| ents.active().any(|e| e.model.capabilities.iter().any(f));
        let alive = people.alive_count() as f64;
        let n = self.n_regions;
        let found = |ctx: &mut Ctx, ents: &mut Enterprises, model: BusinessModel, capital: f64, regions: Vec<RegionId>, honesty: f32| {
            let id = ents.next_id();
            let ne = NewEnterprise { model, capital: money(capital), regions, conduct: Conduct { honesty, margin_aggressiveness: 0.3 }, latent_quality: 0.6 };
            let e = ne.found(id, now);
            ctx.sink.enterprise_founded(now, &e);
            ents.push(e);
        };
        let model = |name: &str, cap: Capability, basis: RevenueBasis, form: LegalForm| BusinessModel {
            name: name.to_string(),
            capabilities: SmallVec::from_vec(vec![cap]),
            target_segment: SegmentSpec::default(),
            revenue_basis: basis,
            legal_form: form,
        };
        if !has(ents, CapabilityKind::BearRisk) {
            let carriers = self.p.seed_n_carriers.max(1.0) as usize;
            let premium_total = alive * self.p.cost_mean_annual_dollars * 1.2 * 0.6;
            let capital = (self.p.rating_capital_ratio * premium_total / carriers as f64).max(self.p.seed_carrier_capital_floor);
            for k in 0..carriers {
                let name = format!("Carrier {}", k + 1);
                let regions: Vec<RegionId> = (0..n).filter(|r| (k + r) % carriers < self.p.seed_carriers_per_region.max(1.0) as usize).map(|r| RegionId(r as u8)).collect();
                let regions = if regions.is_empty() { vec![RegionId(0)] } else { regions };
                let contract = standard_templates(&name).swap_remove(1);
                let m = BusinessModel::insurer(&name, contract);
                found(ctx, ents, m, capital, regions, self.p.seed_honesty_carrier as f32);
            }
        }
        let all: Vec<RegionId> = (0..n).map(|r| RegionId(r as u8)).collect();
        let advise = |ents: &Enterprises, basis: FeeBasis| ents.active().any(|e| e.model.capabilities.iter().any(|c| matches!(c, Capability::Advise { fee_basis } if *fee_basis == basis)));
        if !advise(ents, FeeBasis::Commission) {
            for k in 0..self.p.seed_n_commission_brokers as usize {
                found(ctx, ents, model(&format!("Broker {}", k + 1), Capability::Advise { fee_basis: FeeBasis::Commission }, RevenueBasis::Commission, LegalForm::ForProfit), self.p.seed_advisor_capital, all.clone(), 0.95);
            }
        }
        if !advise(ents, FeeBasis::FeeOnly) {
            for k in 0..self.p.seed_n_fee_only_advisors as usize {
                found(ctx, ents, model(&format!("Navigator {}", k + 1), Capability::Advise { fee_basis: FeeBasis::FeeOnly }, RevenueBasis::FeesForService, LegalForm::ForProfit), self.p.seed_advisor_capital, all.clone(), 1.0);
            }
        }
        let pool_kind = |ents: &Enterprises, k: PoolKind| ents.active().any(|e| e.model.capabilities.iter().any(|c| matches!(c, Capability::Pool { kind, .. } if *kind == k)));
        if !pool_kind(ents, PoolKind::SharingMinistry) {
            for k in 0..self.p.seed_n_sharing_ministries as usize {
                let rules = PoolRules {
                    promised_share_paid: self.p.seed_ministry_promised_share as f32,
                    max_grant: Some(money(self.p.seed_ministry_max_grant)),
                    excludes_preexisting: true,
                    monthly_contribution: money(self.p.seed_ministry_contribution),
                };
                found(ctx, ents, model(&format!("Ministry {}", k + 1), Capability::Pool { kind: PoolKind::SharingMinistry, rules }, RevenueBasis::Donations, LegalForm::Nonprofit), self.p.seed_pool_capital, all.clone(), self.p.seed_honesty_ministry as f32);
            }
        }
        if !pool_kind(ents, PoolKind::Charity) {
            for k in 0..self.p.seed_n_charity_pools as usize {
                let rules = PoolRules { promised_share_paid: 1.0, max_grant: Some(money(self.p.charity_pool_max_grant)), excludes_preexisting: false, monthly_contribution: Money::ZERO };
                found(ctx, ents, model(&format!("Charity Fund {}", k + 1), Capability::Pool { kind: PoolKind::Charity, rules }, RevenueBasis::Donations, LegalForm::Nonprofit), self.p.seed_pool_capital * alive / 100_000.0, all.clone(), 1.0);
            }
        }
        if !any_kind(ents, |c| matches!(c, Capability::Finance { .. })) {
            for k in 0..self.p.seed_n_lenders as usize {
                found(ctx, ents, model(&format!("Medical Lender {}", k + 1), Capability::Finance { kind: FinanceKind::MedicalCredit }, RevenueBasis::InterestOrIncomeShare, LegalForm::ForProfit), self.p.seed_lender_capital * alive.max(1.0) / 100_000.0, all.clone(), 0.98);
            }
        }
        if !has(ents, CapabilityKind::Reinsure) {
            for k in 0..self.p.seed_n_reinsurers as usize {
                found(ctx, ents, model(&format!("Reinsurer {}", k + 1), Capability::Reinsure, RevenueBasis::Premiums, LegalForm::ForProfit), self.p.seed_reinsurer_capital * alive.max(1.0) / 100_000.0, all.clone(), 0.999);
            }
        }
        if !any_kind(ents, |c| matches!(c, Capability::Hold { .. })) {
            found(ctx, ents, model("Mortality Counterparty", Capability::Hold { kind: HoldKind::DeathBenefitCounterparty }, RevenueBasis::Premiums, LegalForm::ForProfit), self.p.seed_reinsurer_capital * alive.max(1.0) / 100_000.0, all.clone(), 0.999);
        }
    }
}

#[allow(dead_code)]
fn _p(_: PublicProgram) {}
