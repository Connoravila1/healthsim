//! `hs-delivery`: the supply side of health care.
//!
//! [`Delivery`] implements [`hs_market_api::DeliveryMarket`]. Providers are
//! enterprises with the `DeliverCare` capability; this crate keeps their *role
//! state* ([`Provider`]) keyed by [`EnterpriseId`] and ignores every other
//! capability. Prices, waits, entry and exit, consolidation and quality are
//! outcomes of the mechanisms below, each parameterised in
//! `params/delivery/*.toml` with a source and an evidence grade.
//!
//! # Mechanisms
//! 1. **Seeding** ([`seed`]): providers per region scaled to the region's
//!    represented population, urbanicity and hospital-system dominance; ownership,
//!    quality, size and system membership are drawn from the initial-world
//!    (`Population`) streams so every scenario starts from the same market.
//! 2. **Clinician supply** ([`workforce`]): five clinician pools per region with
//!    training pipelines, residency caps, immigration, scope of practice, AI
//!    substitution and wages that respond to scarcity. Fill rates limit capacity.
//! 3. **Capacity and queues** ([`care`]): effective capacity per service line;
//!    load above capacity builds a backlog, long waits, `NoCapacity` refusals beyond a
//!    need's deferrable window, quality loss when overloaded; pandemic shocks
//!    suspend elective care and surge acute capacity.
//! 4. **Pricing** ([`pricing`]): cost-plus list prices (chargemaster, cash,
//!    posted-price competition), annual Nash bargaining with private payers (see
//!    [`bargain`]), administered public prices, cost shifting, and policy rules (single
//!    price, all-payer rates, site-neutral payment, reference pricing, surprise-billing protection).
//! 5. **Offers and booking** ([`care`]): availability, substitution, travel,
//!    quoted prices per payer, in-network status, EMTALA and charity treatment,
//!    surprise billing, provider administrative cost that grows with payer fragmentation.
//! 6. **Settlement and finance** ([`finance`]): revenue, bad debt, charity,
//!    interest from the macro rates, insolvency and exit, payouts, system bail-outs.
//! 7. **Structure** ([`structure`]): entry (policy gated: certificate of need,
//!    physician-owned hospital ban, AI licensing), expansion and contraction,
//!    system acquisitions and mergers, private-equity roll-ups.
//! 8. **Reputation and quality**: Bayesian rating updates (faster with quality-rating
//!    services), quality investment rewarded by reputation, warranties and risk-bearing.
//! 9. **Metrics**: see [`metrics`] for the sink keys.
//!
//! # Public surface for the composer
//! [`Delivery::new`], [`Delivery::with_region_supply`], [`Delivery::can_enter`],
//! [`Delivery::add_provider`], [`Delivery::set_rating_boost`], and read access through
//! [`Delivery::provider`], [`Delivery::providers_iter`], [`Delivery::hhi`].
//!
//! # Simplifications
//! * A **health system** is an owner ([`SystemId`]) with a cash reserve, not an
//!   enterprise; it bargains for all its members in a region together.
//! * **Regions are markets** of `scale.market_population` represented people; the simulated
//!   people are a sample. Real counts are thinned to the sample (`min_people_per_agent`),
//!   and absolute per-facility amounts (contract overhead, minimum staffing) are
//!   scaled by `abs_scale`.
//! * Revenue is recognised at booking and cash arrives at settlement; the care
//!   itself is treated as delivered at booking even when the wait is long (the
//!   queue is a backlog of capacity, not of individual patients).
//! * `Booking.wait_days` + 30 x `delay_months` is the total wait; the wait is split so the two never overlap.
//! * Clinicians are four coarse categories plus nurses; residency slots are allocated
//!   to regions pro rata; clinician mobility between regions is a single wage-gap flow.
//! * Pharmacy lines are delivered by retail clinics (and hospitals) at a dispensing
//!   margin over acquisition cost; drug manufacturer pricing is outside this crate.
//! * Reference prices are taken per unit (an episode of one unit); denials are folded
//!   into the base billing cost rather than modelled claim by claim.
//! * Medical tourism is limited to out-of-region posted-price providers; no foreign care.

#![allow(clippy::needless_range_loop)]
#![warn(missing_docs)]

pub mod bargain;
pub mod care;
pub mod finance;
pub mod metrics;
pub mod params;
pub mod pricing;
pub mod provider;
pub mod seed;
pub mod structure;
pub mod types;
pub mod workforce;

#[cfg(test)]
mod tests;

use hs_core::care::{CareNeed, ServiceLine};
use hs_core::ctx::Ctx;
use hs_core::enterprise::{Legality, ExitReason};
use hs_core::ids::{EnterpriseId, RegionId};
use hs_core::params::ParamSet;
use hs_core::people::People;
use hs_core::units::Money;
use hs_market_api::{
    Booking, CareOffer, CoverageView, DeliveryMarket, DeliveryView, Enterprises, PayerContext, PayerKey, Settlement,
};
use smallvec::SmallVec;
use std::collections::BTreeMap;

pub use params::DeliveryParams;
pub use provider::{Books, Contract, Provider, ServiceState};
pub use types::{
    Clinician, EntryError, Ownership, ProviderSpec, ProviderType, RegionSupply, SystemId,
};
pub use workforce::Workforce;

pub(crate) const N: usize = ServiceLine::COUNT;

/// State of one region (a local market).
#[derive(Clone, Debug)]
pub struct RegionState {
    /// Region id.
    pub id: RegionId,
    /// Living simulated people.
    pub sim_pop: u32,
    /// People the region represents.
    pub market_pop: f64,
    /// Simulated over represented population.
    pub ratio: f64,
    /// Share of real facilities modelled as agents (thinning).
    pub thin: f64,
    /// Scale for absolute real-world amounts per agent (`ratio / thin`).
    pub abs_scale: f64,
    /// `0` rural, `1` urban.
    pub urbanicity: f32,
    /// Hospital-system dominance, `0..=1`.
    pub dominance: f32,
    /// Fixed draw: the region requires certificate of need when `con_u < policy share`.
    pub con_u: f64,
    /// Fixed draw for mixed NP scope.
    pub np_u: f64,
    /// Share of the NP-substitutable physician FTE NPs actually provide under the current scope rules.
    pub np_factor: f64,
    /// Share of primary-care physician work done by AI.
    pub ai_share: f64,
    /// Clinician pool.
    pub work: Workforce,
    /// Capacity-weighted average cost per unit by service (USD).
    pub avg_ac: [f64; N],
    /// Medicare-type benchmark price per unit by service (USD): the administered Medicare (or single-payer) price when coverage supplies one, else a fallback from cost.
    pub bench: [f64; N],
    /// Estimated demand, units per month (sim scale).
    pub demand: [f64; N],
    /// Capacity density of the region's supply, units per month (sim scale), before provider-level sizing.
    pub supply: [f64; N],
    /// Last year's regional mean unit price by payer (USD), the substitutes' price in bargaining.
    pub payer_price: BTreeMap<PayerKey, [f64; N]>,
    /// Public share of enrollment.
    pub public_share: f64,
}

/// A group of providers under common ownership that bargains together.
#[derive(Clone, Debug)]
pub struct System {
    /// Id.
    pub id: SystemId,
    /// Home region.
    pub region: RegionId,
    /// Members (active providers).
    pub members: Vec<EnterpriseId>,
    /// Pooled reserve used to buy providers and rescue members.
    pub reserve: Money,
    /// A private-equity platform.
    pub private_equity: bool,
}

/// The delivery market. See the crate docs.
#[derive(Clone, Debug)]
pub struct Delivery {
    pub(crate) p: DeliveryParams,
    pub(crate) supplies: Vec<RegionSupply>,
    pub(crate) regions: Vec<RegionState>,
    pub(crate) providers: Vec<Option<Provider>>,
    pub(crate) active: Vec<EnterpriseId>,
    pub(crate) systems: Vec<System>,
    pub(crate) index: Vec<Vec<SmallVec<[EnterpriseId; 16]>>>,
    pub(crate) virtual_index: Vec<SmallVec<[EnterpriseId; 16]>>,
    /// Where a person holds a standing slot, by (person, service line).
    pub(crate) standing_home: BTreeMap<(u32, u8), EnterpriseId>,
    pub(crate) cost_index: f64,
    pub(crate) wage_index: f64,
    pub(crate) surge: f64,
    pub(crate) surge_until: u32,
    pub(crate) suspend_until: u32,
    pub(crate) rating_boost: Vec<f32>,
    pub(crate) rating_manual: Vec<f32>,
    pub(crate) attempt: u32,
    pub(crate) price_base: Option<[f64; N]>,
    pub(crate) started: bool,
    pub(crate) admin_sum: f64,
    pub(crate) admin_episodes: f64,
    pub(crate) price_levels: [f64; N],
    /// Per provider slot, the private rate by service line at the previous refresh (0 = none), for the chained price index.
    pub(crate) price_prev: Vec<[f64; N]>,
}

impl Delivery {
    /// Build from the parameter registry (reads every `delivery.*` key).
    ///
    /// # Panics
    /// If a `delivery.*` parameter is missing.
    pub fn new(params: &ParamSet) -> Delivery {
        let p = DeliveryParams::from_params(params);
        Delivery {
            p,
            supplies: vec![],
            regions: vec![],
            providers: vec![],
            active: vec![],
            systems: vec![],
            index: vec![],
            virtual_index: vec![SmallVec::new(); N],
            standing_home: BTreeMap::new(),
            cost_index: 1.0,
            wage_index: params.get("delivery.workforce.support_wage_index"),
            surge: 0.0,
            surge_until: 0,
            suspend_until: 0,
            rating_boost: vec![],
            rating_manual: vec![],
            attempt: 0,
            price_base: None,
            started: false,
            admin_sum: 0.0,
            admin_episodes: 0.0,
            price_levels: [0.0; N],
            price_prev: Vec::new(),
        }
    }

    /// Supply region profiles from the population crate (urbanicity, hospital dominance). Regions
    /// without an entry get a profile drawn from the parameters.
    pub fn with_region_supply(mut self, supply: Vec<RegionSupply>) -> Delivery {
        self.supplies = supply;
        self
    }

    /// The resolved parameters.
    pub fn params(&self) -> &DeliveryParams {
        &self.p
    }

    /// Role state of a provider (active or exited), if the id is a delivering enterprise.
    pub fn provider(&self, id: EnterpriseId) -> Option<&Provider> {
        self.providers.get(id.idx()).and_then(|p| p.as_ref())
    }

    pub(crate) fn provider_mut(&mut self, id: EnterpriseId) -> Option<&mut Provider> {
        self.providers.get_mut(id.idx()).and_then(|p| p.as_mut())
    }

    /// Active providers, in id order.
    pub fn providers_iter(&self) -> impl Iterator<Item = &Provider> + '_ {
        self.active.iter().filter_map(|id| self.provider(*id))
    }

    /// Operating support accrued on the current books, paid at the annual close.
    pub(crate) fn accrued_subsidy(&self, p: &Provider) -> Money {
        if p.ownership == types::Ownership::Public {
            Money::from_dollars(self.p.finance.public_subsidy_share * (p.labor_month + p.capital_month) * 12.0)
        } else {
            Money::ZERO
        }
    }

    /// Facility-weighted share of operating community hospitals with negative annual operating income.
    /// The books at the end of the fiscal year include expenses and earned support for the year about to close.
    pub fn hospital_operating_loss_share(&self) -> Option<f64> {
        let mut reporting = 0.0;
        let mut losing = 0.0;
        for p in self.providers_iter().filter(|p| p.ptype.is_hospital()) {
            let support = self.accrued_subsidy(p);
            if p.books.revenue + p.books.subsidy + support > Money::ZERO {
                reporting += f64::from(p.represents);
                if p.books.profit() + support < Money::ZERO {
                    losing += f64::from(p.represents);
                }
            }
        }
        (reporting > 0.0).then(|| losing / reporting)
    }

    /// National facilities per facility in the modelled market: the national population over the population the regions stand for.
    pub fn national_scale(&self) -> f64 {
        self.p.scale.national_population / self.market_population().max(1.0)
    }

    /// Real facilities the active agents of a type stand for, scaled to the whole country
    /// (agents carry facilities of the modelled market; the market is scaled up to the national population).
    pub fn represented(&self, t: ProviderType) -> f64 {
        self.national_scale() * self.providers_iter().filter(|p| p.ptype == t).map(|p| p.represents as f64).sum::<f64>()
    }

    /// Real population the modelled regions stand for (the denominator of [`Delivery::represented`] densities).
    pub fn market_population(&self) -> f64 {
        self.regions.iter().map(|r| r.market_pop).sum()
    }

    /// Number of active providers.
    pub fn provider_count(&self) -> usize {
        self.active.len()
    }

    /// State of a region.
    pub fn region(&self, r: RegionId) -> Option<&RegionState> {
        self.regions.get(r.idx())
    }

    /// Number of regions.
    pub fn region_count(&self) -> usize {
        self.regions.len()
    }

    /// The systems (including emptied ones).
    pub fn systems(&self) -> &[System] {
        &self.systems
    }

    /// Does `region` require a certificate of need for facility types under the policy in force?
    pub fn region_requires_con(&self, ctx: &Ctx, region: RegionId) -> bool {
        self.regions.get(region.idx()).is_some_and(|r| r.con_u < ctx.policy().supply.certificate_of_need as f64)
    }

    /// Legality of founding a provider of this type in this region under the current policy.
    ///
    /// * AI clinics: `Illegal` if AI is prohibited, `Licensed` under supervision-only, `Legal` if autonomous.
    /// * Facility types that need a certificate of need are `Licensed` in regions that require one.
    /// * Everything else needs clinician and facility licensing (`Licensed`), except telehealth and retail
    ///   clinics, which are `Legal`.
    pub fn can_enter(&self, ctx: &Ctx, region: RegionId, ptype: ProviderType) -> Legality {
        use hs_core::policy::AiLicensing;
        if self.regions.get(region.idx()).is_none() {
            return Legality::Illegal { reason: format!("unknown region {region}") };
        }
        let policy = ctx.policy();
        if ptype == ProviderType::AiClinic {
            return match policy.supply.ai_clinician_licensing {
                AiLicensing::Prohibited => Legality::Illegal { reason: "AI clinicians may not deliver care".into() },
                AiLicensing::SupervisedOnly => {
                    Legality::Licensed { requirement: "AI care under the supervision of a licensed clinician".into() }
                }
                AiLicensing::Autonomous => Legality::Legal,
            };
        }
        if ptype.needs_con() && self.region_requires_con(ctx, region) {
            return Legality::Licensed { requirement: "certificate of need (may be denied)".into() };
        }
        match ptype {
            ProviderType::Telehealth | ProviderType::RetailClinic => Legality::Legal,
            _ => Legality::Licensed { requirement: "clinician and facility licensing".into() },
        }
    }

    /// Set the extra rating intensity from quality-rating services in a region (`None` = all regions).
    /// Applied in addition to the quality-rating enterprises found among the active enterprises
    /// each year. `boost` is the added multiple of the base rating probability.
    pub fn set_rating_boost(&mut self, region: Option<RegionId>, boost: f32) {
        let n = self.regions.len().max(self.rating_manual.len());
        self.rating_manual.resize(n, 0.0);
        match region {
            Some(r) => {
                if let Some(b) = self.rating_manual.get_mut(r.idx()) {
                    *b = boost;
                }
            }
            None => self.rating_manual.iter_mut().for_each(|b| *b = boost),
        }
        self.rating_boost.resize(n, 0.0);
        for (b, m) in self.rating_boost.iter_mut().zip(&self.rating_manual) {
            *b = *m;
        }
    }

    /// Herfindahl-Hirschman index (0..10000) of a service line in a region, with shares by owner
    /// (system or stand-alone provider), over physical capacity.
    pub fn hhi(&self, region: RegionId, service: ServiceLine) -> f64 {
        let Some(list) = self.index.get(region.idx()).map(|v| &v[service.index()]) else { return 0.0 };
        let mut by_owner: BTreeMap<(u8, u32), f64> = BTreeMap::new();
        let mut total = 0.0;
        for id in list {
            if let Some(pv) = self.provider(*id) {
                let c = pv.services[service.index()].phys_cap as f64;
                total += c;
                let key = match pv.system {
                    Some(s) => (0, s.0),
                    None => (1, id.0),
                };
                *by_owner.entry(key).or_insert(0.0) += c;
            }
        }
        if total <= 0.0 {
            return 0.0;
        }
        by_owner.values().map(|c| (c / total * 100.0).powi(2)).sum()
    }

    /// Capacity share (physical) of a provider in the region's market for a service, counting
    /// virtual providers at `1 / region_count` of their capacity.
    pub(crate) fn cap_share(&self, region: RegionId, service: ServiceLine, id: EnterpriseId) -> f64 {
        let s = service.index();
        let nreg = self.regions.len().max(1) as f64;
        let weight = |pv: &Provider| -> f64 {
            let c = pv.services[s].phys_cap as f64;
            if pv.ptype.is_virtual() { c / nreg } else { c }
        };
        let mut total = 0.0;
        let mut mine = 0.0;
        let lists = [self.index.get(region.idx()).map(|v| &v[s]), Some(&self.virtual_index[s])];
        for list in lists.into_iter().flatten() {
            for pid in list {
                if let Some(pv) = self.provider(*pid) {
                    let w = weight(pv);
                    total += w;
                    if *pid == id {
                        mine = w;
                    }
                }
            }
        }
        if total <= 0.0 { 0.0 } else { mine / total }
    }

    /// Share of a bargaining unit (system or single provider) in a region's market for a service.
    pub(crate) fn unit_share(&self, region: RegionId, service: ServiceLine, id: EnterpriseId) -> f64 {
        let Some(pv) = self.provider(id) else { return 0.0 };
        match pv.system {
            None => self.cap_share(region, service, id),
            Some(sid) => self.systems[sid.0 as usize]
                .members
                .iter()
                .filter(|m| self.provider(**m).is_some_and(|q| q.home == region || q.ptype.is_virtual()))
                .map(|m| self.cap_share(region, service, *m))
                .sum(),
        }
    }

    pub(crate) fn rebuild_index(&mut self) {
        let nreg = self.regions.len();
        self.index = vec![vec![SmallVec::new(); N]; nreg];
        self.virtual_index = vec![SmallVec::new(); N];
        self.active.retain(|id| self.providers[id.idx()].as_ref().is_some_and(|p| p.active));
        self.active.sort();
        for id in &self.active {
            let pv = self.providers[id.idx()].as_ref().expect("active provider");
            for s in 0..N {
                if pv.services[s].offered {
                    if pv.ptype.is_virtual() {
                        self.virtual_index[s].push(*id);
                    } else {
                        self.index[pv.home.idx()][s].push(*id);
                    }
                }
            }
        }
    }

    /// Mark a provider as exited, in the enterprise table, systems and index. Does not rebuild the index.
    pub(crate) fn close_provider(&mut self, ctx: &mut Ctx, ents: &mut Enterprises, id: EnterpriseId, reason: ExitReason) {
        let month = ctx.month;
        let Some(pv) = self.provider_mut(id) else { return };
        if !pv.active {
            return;
        }
        pv.active = false;
        let (ptype, sys, represents) = (pv.ptype, pv.system, pv.represents);
        pv.pending = Money::ZERO;
        let e = ents.get_mut(id);
        e.status = hs_core::enterprise::EnterpriseStatus::Exited { month, reason };
        let desc = e.model.describe();
        ctx.sink.enterprise_exited(month, id, reason, &desc);
        if let Some(s) = sys {
            self.systems[s.0 as usize].members.retain(|m| *m != id);
        }
        if matches!(reason, ExitReason::Insolvent | ExitReason::Voluntary | ExitReason::Shuttered) {
            ctx.sink.incr(metrics::CLOSURES);
            ctx.sink.add(metrics::CLOSURES_REPRESENTED, represents as f64 * self.national_scale());
            if ptype == ProviderType::CriticalAccessHospital {
                ctx.sink.incr(metrics::RURAL_HOSPITAL_CLOSURES);
            }
        }
    }
}

impl DeliveryView for Delivery {
    fn providers(&self, region: RegionId, service: ServiceLine) -> SmallVec<[EnterpriseId; 16]> {
        let mut v: SmallVec<[EnterpriseId; 16]> = SmallVec::new();
        if let Some(l) = self.index.get(region.idx()) {
            v.extend(l[service.index()].iter().copied());
        }
        v.extend(self.virtual_index[service.index()].iter().copied());
        v
    }

    fn unit_price(&self, provider: EnterpriseId, payer: PayerKey, service: ServiceLine) -> Option<Money> {
        let pv = self.provider(provider).filter(|p| p.active)?;
        if !pv.offers(service) {
            return None;
        }
        self.quote_unit(pv, payer, service).filter(|q| q.in_network).map(|q| q.price)
    }

    fn market_share(&self, provider: EnterpriseId, region: RegionId, service: ServiceLine) -> f32 {
        self.cap_share(region, service, provider) as f32
    }

    fn regional_unit_price(&self, region: RegionId, service: ServiceLine, payer: PayerKey) -> Money {
        let mut num = 0.0;
        let mut den = 0.0;
        for id in DeliveryView::providers(self, region, service) {
            let Some(pv) = self.provider(id) else { continue };
            let w = pv.services[service.index()].phys_cap as f64;
            if let Some(q) = self.quote_unit(pv, payer, service).filter(|q| q.in_network) {
                num += w * q.price.cents() as f64;
                den += w;
            }
        }
        if den <= 0.0 { Money::ZERO } else { Money::from_cents((num / den).round() as i64) }
    }

    fn utilization(&self, region: RegionId, service: ServiceLine) -> f32 {
        let mut load = 0.0;
        let mut cap = 0.0;
        for id in DeliveryView::providers(self, region, service) {
            if let Some(pv) = self.provider(id) {
                let st = &pv.services[service.index()];
                load += st.util as f64 * st.cap as f64;
                cap += st.cap as f64;
            }
        }
        if cap <= 0.0 { 0.0 } else { (load / cap) as f32 }
    }
}

impl DeliveryMarket for Delivery {
    fn on_start(&mut self, ctx: &mut Ctx, people: &People, ents: &mut Enterprises) {
        seed::on_start(self, ctx, people, ents);
    }

    fn on_params_changed(&mut self, ctx: &mut Ctx, _people: &People) {
        self.p = DeliveryParams::from_params(&ctx.params);
    }

    fn annual(&mut self, ctx: &mut Ctx, people: &People, ents: &mut Enterprises, coverage: &dyn CoverageView) {
        structure::annual(self, ctx, people, ents, coverage);
    }

    fn begin_month(&mut self, ctx: &mut Ctx, ents: &mut Enterprises) {
        finance::begin_month(self, ctx, ents);
    }

    fn offers(&self, ctx: &Ctx, need: &CareNeed, payer: &PayerContext) -> SmallVec<[CareOffer; 8]> {
        care::offers(self, ctx, need, payer)
    }

    fn book(&mut self, ctx: &mut Ctx, need: &CareNeed, offer: &CareOffer, payer: &PayerContext) -> Booking {
        care::book(self, ctx, need, offer, payer)
    }

    fn settle(&mut self, ctx: &mut Ctx, ents: &mut Enterprises, settlement: &Settlement) {
        finance::settle(self, ctx, ents, settlement);
    }

    fn end_month(&mut self, ctx: &mut Ctx, ents: &mut Enterprises) {
        finance::end_month(self, ctx, ents);
    }
}
