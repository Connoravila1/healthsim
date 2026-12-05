//! Year-end measures the calibration targets need that are not part of the per-episode metrics:
//! coverage by source, uninsured rates by age and income, spending by public program and its
//! concentration, employer-plan and marketplace detail, deaths by age and hospital counts.
//!
//! They are stored in `YearMetrics::extras` under the keys listed in [`KEYS`].
//!
//! **Counting coverage by source.** A person counts once in every source they hold at year end
//! (any holding that covers the month), the way the Census tables count "coverage type at interview":
//! the shares overlap and sum to more than the insured share. `cov.multi` is the share with two or more.
//! Employer = a group product; direct purchase = an individual-segment product (marketplace or not);
//! `cov.marketplace` is the on-exchange subset; Medicare, Medicaid/CHIP and other public programs are
//! the public products by owner.

use crate::Market;
use hs_core::care::{CareResult, ForgoneReason, ServiceLine};
use hs_core::ids::PersonId;
use hs_core::people::{EsiStatus, People};
use hs_core::units::Month;
use hs_coverage::product::{Owner, ProductKind, Segment};
use hs_market_api::PublicProgram;
use std::collections::BTreeMap;

/// Lower edges of the death-rate age bands (under 1, 1-4, 5-14, ..., 85 and over).
pub const DEATH_AGE_EDGES: [u32; 11] = [0, 1, 5, 15, 25, 35, 45, 55, 65, 75, 85];
/// Keys of the death-rate bands in `extras` (`deaths.rate_<name>`).
pub const DEATH_AGE_NAMES: [&str; 11] = ["under1", "1_4", "5_14", "15_24", "25_34", "35_44", "45_54", "55_64", "65_74", "75_84", "85plus"];
/// The year-2000 US standard population (per 1,000) for direct age standardisation, by band.
const STD_POP_2000: [f64; 11] = [13.818, 55.317, 145.565, 138.646, 135.573, 162.613, 134.834, 87.247, 66.037, 44.842, 15.508];

/// Age bands of the spending decomposition (`dec.*` extras): 0-18, 19-44, 45-64, 65-74, 75-84, 85 and over.
pub const DEC_AGE_NAMES: [&str; 6] = ["0_18", "19_44", "45_64", "65_74", "75_84", "85plus"];
/// Payer components of the spending decomposition, in array order: out of pocket, private insurance, Medicare
/// (including Advantage), Medicaid/CHIP, other public programs, charity, uncompensated.
pub const DEC_COMPS: [&str; 7] = ["oop", "private", "medicare", "medicaid", "other_public", "charity", "uncompensated"];

/// Index of the decomposition age band of an age in years.
pub fn dec_band(age: u32) -> usize {
    match age {
        0..=18 => 0,
        19..=44 => 1,
        45..=64 => 2,
        65..=74 => 3,
        75..=84 => 4,
        _ => 5,
    }
}

/// Index of the death-rate age band of an age in years.
pub fn death_band(age: u32) -> usize {
    DEATH_AGE_EDGES.iter().rposition(|e| age >= *e).unwrap_or(0)
}

/// Sources held by one living respondent in the interview month. Multiple sources can coexist.
#[derive(Default)]
pub struct Covers {
    /// Employer or group plan.
    pub employer: bool,
    /// Individually purchased private plan.
    pub direct: bool,
    /// Medicare enrollment.
    pub medicare: bool,
    /// Medicaid or CHIP enrollment.
    pub medicaid: bool,
    other: bool,
    exchange: bool,
}

/// Survey indicators for any insurance, direct purchase, and Medicaid, with overlapping sources.
pub fn survey_coverage(market: &Market, people: &People, person: PersonId, now: Month) -> (bool, bool, bool) {
    let c = survey_sources(market, people, person, now);
    (c.insured(), c.direct, c.medicaid)
}

/// All coverage sources at the survey interview date.
pub fn survey_sources(market: &Market, people: &People, person: PersonId, now: Month) -> Covers {
    let cov = &market.coverage;
    Covers::at(cov.products(), people, person, now, cov.exchange_open())
}

impl Covers {
    /// Any qualifying public or private coverage.
    pub fn insured(&self) -> bool {
        self.employer || self.direct || self.medicare || self.medicaid || self.other
    }

    fn at(products: &[hs_coverage::product::Product], people: &People, person: PersonId, now: Month, exchange_open: bool) -> Self {
        let mut sources = Self::default();
        for holding in people.active_holdings(person, now) {
            let Some(product) = products.get(holding.product.idx()) else { continue };
            if product.segment != Segment::Public
                && (product.kind == ProductKind::Sharing || !hs_coverage::product::pays_bills(product.kind)) { continue; }
            match product.segment {
                Segment::Group => sources.employer = true,
                Segment::Individual => {
                    sources.direct = true;
                    sources.exchange |= exchange_open && product.on_exchange;
                }
                Segment::Public => match product.owner {
                    Owner::Program(PublicProgram::Medicare) => sources.medicare = true,
                    Owner::Program(PublicProgram::Medicaid) => sources.medicaid = true,
                    _ => sources.other = true,
                }
            }
        }
        sources
    }
}

#[derive(Clone, Debug, Default)]
struct CoverageMonths {
    people: u64,
    uninsured: u64,
    employer: u64,
    direct: u64,
    medicare: u64,
    medicaid: u64,
}

impl CoverageMonths {
    fn observe(&mut self, c: Covers) {
        self.people += 1;
        self.uninsured += u64::from(!(c.employer || c.direct || c.medicare || c.medicaid || c.other));
        self.employer += u64::from(c.employer);
        self.direct += u64::from(c.direct);
        self.medicare += u64::from(c.medicare);
        self.medicaid += u64::from(c.medicaid);
    }
}

/// Accumulates across the months of a year; [`YearAcc::finish`] emits the extras and resets.
#[derive(Clone, Debug, Default)]
pub struct YearAcc {
    spend: Vec<i64>,
    coverage_months: CoverageMonths,
    hospital_operating_loss_share: Option<f64>,
    january_net_marketplace_premium: Option<f64>,
    february_marketplace_credit_share: Option<f64>,
    /// Public payments in cents: Medicare, Medicaid/CHIP, other public programs.
    pay_public: [i64; 3],
    deaths: [u64; 11],
    /// Expected deaths attributable to care failure, by death-rate age band.
    attrib: [f64; 11],
    /// Spending decomposition in cents: by age band, service line and payer component.
    dec: Vec<[[i64; 7]; 6]>,
    /// Needs and delivered episodes by service line and age band.
    dec_n: Vec<[[u32; 2]; 6]>,
    /// Each person's year of delivered care in cents, by payer component (the order of [`DEC_COMPS`]).
    spend_by_person: Vec<[i64; 7]>,
    /// Each person's year of needs: needs, delivered, not sought, unaffordable, refused, no capacity.
    needs_by_person: Vec<[u16; 6]>,
}

// Rank each person once, including people with zero spending.
fn concentration(mut amounts: Vec<i64>) -> [f64; 4] {
    let total: i64 = amounts.iter().sum();
    if total == 0 {
        return [0.0; 4];
    }
    amounts.sort_unstable_by(|a, b| b.cmp(a));
    let top = |frac: f64| {
        let count = (amounts.len() as f64 * frac).ceil() as usize;
        amounts[..count].iter().sum::<i64>() as f64 / total as f64
    };
    [top(0.01), top(0.05), top(0.10), 1.0 - top(0.50)]
}

impl YearAcc {
    // Rank the settled payer components in DEC_COMPS other than uncompensated charges.
    // Financing includes proceeds on sold debt and expected recoveries on provider-carried balances.
    fn paid_concentration(&self, people: &People, now: Month) -> [f64; 4] {
        let amounts = (0..people.len())
            .filter(|&i| people.alive[i] || people.death_month[i].is_some_and(|month| month.year() == now.year()))
            .map(|i| self.spend_by_person.get(i).map_or(0, |parts| parts[..6].iter().sum()))
            .collect();
        concentration(amounts)
    }

    /// The ACS samples coverage at interview throughout the year. Each live person contributes
    /// one observation per month here, regardless of year-end residence or enrollment.
    pub fn observe_survey_coverage(&mut self, market: &Market, people: &People, now: Month) {
        let cov = &market.coverage;
        let products = cov.products();
        let exchange_open = cov.exchange_open();
        for person in people.alive_ids() {
            self.coverage_months.observe(Covers::at(products, people, person, now, exchange_open));
        }
    }

    /// Measure a complete year of provider accounts before the annual round resets them.
    pub fn observe_hospital_close(&mut self, market: &Market, now: Month, annual_month: u32) {
        if now.0 >= 11 && (now.month_of_year() + 1) % 12 == annual_month {
            self.hospital_operating_loss_share = market.delivery.hospital_operating_loss_share();
        }
    }

    /// Record one month's results.
    pub fn observe_care(&mut self, market: &Market, people: &People, now: Month, results: &[CareResult]) {
        let prods = market.coverage.products();
        if self.dec.is_empty() {
            self.dec = vec![[[0; 7]; 6]; ServiceLine::COUNT];
            self.dec_n = vec![[[0; 2]; 6]; ServiceLine::COUNT];
        }
        for r in results {
            let i = r.person.idx();
            if self.needs_by_person.len() <= i {
                self.needs_by_person.resize(i + 1, [0; 6]);
            }
            let np = &mut self.needs_by_person[i];
            np[0] = np[0].saturating_add(1);
            let slot = if r.received {
                1
            } else {
                match r.forgone_reason {
                    Some(ForgoneReason::NotSought) => 2,
                    Some(ForgoneReason::Unaffordable) => 3,
                    Some(ForgoneReason::Refused) => 4,
                    Some(ForgoneReason::NoCapacity) => 5,
                    _ => 0,
                }
            };
            if slot > 0 {
                np[slot] = np[slot].saturating_add(1);
            }
            let n = &mut self.dec_n[r.service as usize][dec_band(people.age_years(r.person, now))];
            n[0] += 1;
            n[1] += r.received as u32;
            if r.price_paid_total.cents() <= 0 {
                continue;
            }
            let i = r.person.idx();
            if self.spend.len() <= i {
                self.spend.resize(i + 1, 0);
                self.spend_by_person.resize(i + 1, [0; 7]);
            }
            self.spend[i] += r.price_paid_total.cents();
            // Each program is credited with what it paid: Medicaid's share comes from the claim (primary or secondary,
            // e.g. Medicare cost sharing of a dual or a wraparound behind a private plan); the rest of the public
            // payment goes to Medicare when it is the claim's product and to other public programs otherwise.
            let public = r.payer_split.public.cents();
            let medicaid = r.medicaid_paid.cents().clamp(0, public.max(0));
            let rest = public - medicaid;
            let rest_class = r.product.and_then(|p| prods.get(p.idx())).map_or(2, |p| match p.owner {
                Owner::Program(PublicProgram::Medicare) => 0,
                _ => 2,
            });
            self.pay_public[1] += medicaid;
            self.pay_public[rest_class] += rest;
            let s = &r.payer_split;
            let mut comps = [s.out_of_pocket.cents(), s.private_insurance.cents(), 0, 0, 0, s.charity.cents(), s.uncompensated.cents()];
            comps[3] = medicaid;
            comps[2 + rest_class] += rest;
            let cell = &mut self.dec[r.service as usize][dec_band(people.age_years(r.person, now))];
            for (c, v) in cell.iter_mut().zip(comps) {
                *c += v;
            }
            let pc = &mut self.spend_by_person[i];
            for (c, v) in pc.iter_mut().zip(comps) {
                *c += v;
            }
        }
    }

    /// The CMS credit targets use February effectuated enrollment. For open-enrollment
    /// premium comparisons January insured lives approximate people selecting a plan.
    pub fn observe_marketplace(&mut self, market: &Market, people: &People, now: Month) {
        if now.month_of_year() > 1 || !market.coverage.exchange_open() { return; }
        let cov = &market.coverage;
        let mut lives = 0;
        let mut with_credit = 0;
        let mut net = 0.0;
        for p in people.alive_ids() {
            let holder = match cov.source_of(p) {
                hs_coverage::state::Source::Dependent(head) => head,
                _ => p,
            };
            if !people.is_alive(holder) { continue; }
            let flow = cov.premium_flow(holder);
            let Some(pid) = flow.product else { continue };
            let prod = &cov.products()[pid.idx()];
            if !prod.on_exchange || prod.segment != Segment::Individual
                || !people.active_holdings(p, now).any(|h| h.product == pid) { continue; }
            lives += 1;
            if p == holder { net += flow.person.dollars(); }
            if flow.subsidy.cents() > 0 && !cov.medicaid_eligibility(people, p, now).0
                && !people.active_holdings(p, now).any(|h| matches!(cov.products()[h.product.idx()].kind,
                    ProductKind::Public(PublicProgram::Medicare | PublicProgram::Medicaid))) {
                with_credit += 1;
            }
        }
        if lives == 0 { return; }
        if now.month_of_year() == 0 {
            self.january_net_marketplace_premium = Some(net / f64::from(lives));
        } else {
            self.february_marketplace_credit_share = Some(f64::from(with_credit) / f64::from(lives));
        }
    }

    /// Record the month's deaths (age at death).
    pub fn observe_deaths(&mut self, people: &People, now: Month, deaths: &[(PersonId, f32, f32)]) {
        for (p, attrib, _) in deaths {
            let b = death_band(people.age_years(*p, now));
            self.deaths[b] += 1;
            self.attrib[b] += *attrib as f64;
        }
    }

    /// The extras of the year ending at `now`; resets the accumulators.
    pub fn finish(&mut self, market: &Market, people: &People, now: Month) -> BTreeMap<String, f64> {
        let mut x: BTreeMap<String, f64> = BTreeMap::new();
        let mut put = |k: &str, v: f64| {
            x.insert(k.to_string(), v);
        };
        let cov = &market.coverage;
        let prods = cov.products();
        let exchange_open = cov.exchange_open();
        let n = people.alive_ids().count().max(1) as f64;

        // Coverage by source, uninsured by age and poverty band.
        let (mut emp, mut mcd, mut mcr, mut dir, mut mkt, mut oth, mut multi, mut ins, mut sub) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
        let mut un_age = [(0u64, 0u64); 3];
        let mut state_groups = [[(0u64, 0u64); 2]; 2]; // all/under-65 x comparison/early
        let mut un_fpl = [(0u64, 0u64); 6];
        for p in people.alive_ids() {
            let Covers { employer: e, direct: d, medicare: m, medicaid: a, other: o, exchange: x_ } =
                Covers::at(prods, people, p, now, exchange_open);
            let insured = e || d || m || a || o;
            emp += e as u64;
            dir += d as u64;
            mcr += m as u64;
            mcd += a as u64;
            oth += o as u64;
            mkt += x_ as u64;
            sub += (x_ && cov.premium_flow(p).subsidy.cents() > 0) as u64;
            ins += insured as u64;
            multi += ([e, d, m, a, o].iter().filter(|b| **b).count() >= 2) as u64;
            let age = people.age_years(p, now);
            let ab = if age <= 18 { 0 } else if age <= 64 { 1 } else { 2 };
            un_age[ab].0 += 1;
            un_age[ab].1 += !insured as u64;
            let h = people.household[p.idx()];
            if let Some(early) = cov.aca_expansion_cohort(people.households.residence(h)) {
                for group in state_groups.iter_mut().take(if age < 65 { 2 } else { 1 }) {
                    let cell = &mut group[early as usize];
                    cell.0 += 1;
                    cell.1 += u64::from(!insured);
                }
            }
            let size = people.living_members(h).count().max(1);
            let ratio = people.household_income(h).dollars().max(0.0) / cov.fpl(size);
            let mut bands = vec![];
            if ratio < 1.0 {
                bands.push(0);
            }
            if ratio < 1.38 {
                bands.push(1);
            }
            bands.push(match ratio {
                r if r < 2.0 => 2,
                r if r < 3.0 => 3,
                r if r < 4.0 => 4,
                _ => 5,
            });
            for b in bands {
                // Band 2 is 100-199 only: skip it for people below 100%.
                if b == 2 && ratio < 1.0 {
                    continue;
                }
                un_fpl[b].0 += 1;
                un_fpl[b].1 += !insured as u64;
            }
        }
        let months = &self.coverage_months;
        if months.people > 0 {
            for (source, count) in [("uninsured", months.uninsured), ("employer", months.employer),
                ("direct_purchase", months.direct), ("medicare", months.medicare), ("medicaid", months.medicaid)] {
                put(&format!("survey.{source}"), count as f64 / months.people as f64);
            }
        }
        put("cov.employer", emp as f64 / n);
        put("cov.medicaid", mcd as f64 / n);
        put("cov.medicare", mcr as f64 / n);
        put("cov.direct", dir as f64 / n);
        if let Some(v) = self.february_marketplace_credit_share { put("mkt.february_credit_share", v); }
        if let Some(v) = self.january_net_marketplace_premium { put("mkt.january_net_premium", v); }
        put("cov.marketplace", mkt as f64 / n);
        put("cov.other_public", oth as f64 / n);
        put("cov.marketplace_subsidised", sub as f64 / n);
        put("cov.multi", multi as f64 / n);
        put("cov.insured", ins as f64 / n);
        let rate = |c: (u64, u64)| if c.0 > 0 { c.1 as f64 / c.0 as f64 } else { 0.0 };
        for (k, c) in ["age_0_18", "age_19_64", "age_65_plus"].iter().zip(un_age) {
            put(&format!("unins.{k}"), rate(c));
        }
        for (k, c) in ["fpl_lt100", "fpl_lt138", "fpl_100_199", "fpl_200_299", "fpl_300_399", "fpl_ge400"].iter().zip(un_fpl) {
            put(&format!("unins.{k}"), rate(c));
        }
        if let Some(count) = cov.expansion_jurisdictions(now) {
            put("medicaid_expansion_jurisdictions", count as f64);
        }
        for (name, [non, early]) in ["all", "under65"].into_iter().zip(state_groups) {
            if non.0 > 0 && early.0 > 0 {
                put(&format!("unins.non_minus_early.{name}"), rate(non) - rate(early));
            }
        }
        // The work-limiting disability state and what it brings: SSI, Medicare before 65, Medicaid.
        {
            let (mut kids, mut kids_lim, mut ad, mut ad_lim, mut ssi, mut u65_mcr) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
            for p in people.alive_ids() {
                let age = people.age_years(p, now);
                let lim = people.flags[p.idx()].contains(hs_core::people::PersonFlags::WORK_LIMITED);
                if age < 18 {
                    kids += 1;
                    kids_lim += lim as u64;
                } else if age < 65 {
                    ad += 1;
                    ad_lim += lim as u64;
                }
                ssi += cov.receives_ssi(p) as u64;
                let medicare = people.coverage[p.idx()].iter().filter(|h| h.covers(now)).any(|h| prods.get(h.product.idx()).is_some_and(|pr| matches!(pr.owner, Owner::Program(PublicProgram::Medicare))));
                u65_mcr += (medicare && age < 65) as u64;
            }
            put("dis.prevalence_0_17", kids_lim as f64 / kids.max(1) as f64);
            put("dis.prevalence_18_64", ad_lim as f64 / ad.max(1) as f64);
            put("dis.share_all", (kids_lim + ad_lim) as f64 / n);
            put("ssi.recipients_share", ssi as f64 / n);
            put("cov.medicare_under65", u65_mcr as f64 / n);
        }
        // Employment-population ratios (all employment, as the CPS counts it).
        {
            let mut c = [[0u64; 2]; 2];
            for p in people.alive_ids() {
                let age = people.age_years(p, now);
                let emp = matches!(people.employment[p.idx()], hs_core::people::EmploymentStatus::Employed { .. }) as u64;
                if age >= 16 {
                    c[0][0] += 1;
                    c[0][1] += emp;
                }
                if (25..55).contains(&age) {
                    c[1][0] += 1;
                    c[1][1] += emp;
                }
            }
            put("emp.epop_16plus", c[0][1] as f64 / c[0][0].max(1) as f64);
            put("emp.epop_25_54", c[1][1] as f64 / c[1][0].max(1) as f64);
        }

        // Spending by public program and concentration of person-level spending (dollars).
        for (k, c) in ["medicare", "medicaid", "other_public"].iter().zip(self.pay_public) {
            put(&format!("pay.{k}"), c as f64 / 100.0);
        }
        let mut spend: Vec<i64> = people.alive_ids().map(|p| self.spend.get(p.idx()).copied().unwrap_or(0)).collect();
        // People who died in the year spent too: they stay in the ranking.
        let mut decedents = 0i64;
        for (i, s) in self.spend.iter().enumerate() {
            if *s > 0 && !people.alive.get(i).copied().unwrap_or(false) {
                spend.push(*s);
                decedents += *s;
            }
        }
        put("spend.decedent_share", decedents as f64 / spend.iter().sum::<i64>().max(1) as f64);
        let billed = concentration(spend);
        let paid = self.paid_concentration(people, now);
        for ((name, billed), paid) in ["top1", "top5", "top10", "bottom50"].into_iter().zip(billed).zip(paid) {
            put(&format!("spend.{name}"), billed);
            put(&format!("spend.paid_{name}"), paid);
        }

        // Spending decomposition: by age band and payer, by service line and payer, and per enrollee of each program.
        if !self.dec.is_empty() {
            let mut by_age = [[0i64; 7]; 6];
            for (si, row) in self.dec.iter().enumerate() {
                let slug = ServiceLine::ALL[si].slug();
                let mut svc = [0i64; 7];
                for (ab, cell) in row.iter().enumerate() {
                    let t: i64 = cell.iter().sum();
                    put(&format!("dec.agesvc.{}.{slug}", DEC_AGE_NAMES[ab]), t as f64 / 100.0);
                    put(&format!("dec.agemcd.{}.{slug}", DEC_AGE_NAMES[ab]), cell[3] as f64 / 100.0);
                    put(&format!("dec.needs.{}.{slug}", DEC_AGE_NAMES[ab]), self.dec_n[si][ab][0] as f64);
                    put(&format!("dec.delivered.{}.{slug}", DEC_AGE_NAMES[ab]), self.dec_n[si][ab][1] as f64);
                    for c in 0..7 {
                        by_age[ab][c] += cell[c];
                        svc[c] += cell[c];
                    }
                }
                for (c, v) in svc.iter().enumerate() {
                    put(&format!("dec.svc.{slug}.{}", DEC_COMPS[c]), *v as f64 / 100.0);
                }
            }
            for (ab, row) in by_age.iter().enumerate() {
                for (c, v) in row.iter().enumerate() {
                    put(&format!("dec.age.{}.{}", DEC_AGE_NAMES[ab], DEC_COMPS[c]), *v as f64 / 100.0);
                }
            }
        }
        {
            // Groups by year-end holding: n, and the year's care by payer component of the people in it.
            const GROUPS: [&str; 16] = ["all", "medicare", "medicare_dual", "medicaid", "medicaid_dual", "medicaid_0_18", "medicaid_19_64", "medicaid_65plus", "uninsured", "ma", "medicare_u65", "medicaid_disabled", "disabled", "esi_19_64", "indiv_19_64", "esi_0_18"];
            let mut g = [(0u64, [0i64; 7]); 16];
            let mut gn = [[0u64; 6]; 16];
            let mut pop_age = [0u64; 6];
            for p in people.alive_ids() {
                let (mut m, mut a, mut ma) = (false, false, false);
                let mut ins = false;
                let (mut esi, mut indiv) = (false, false);
                for h in people.coverage[p.idx()].iter().filter(|h| h.covers(now)) {
                    let Some(pr) = prods.get(h.product.idx()) else { continue };
                    ins = true;
                    esi |= pr.segment == Segment::Group;
                    indiv |= pr.segment == Segment::Individual;
                    match pr.owner {
                        Owner::Program(PublicProgram::Medicare) => m = true,
                        Owner::Program(PublicProgram::Medicaid) => a = true,
                        _ => {}
                    }
                    ma |= pr.kind == ProductKind::MedicareAdvantage;
                }
                let age = people.age_years(p, now);
                pop_age[dec_band(age)] += 1;
                let comps = self.spend_by_person.get(p.idx()).copied().unwrap_or([0; 7]);
                let np = self.needs_by_person.get(p.idx()).copied().unwrap_or([0; 6]);
                let mut add = |i: usize| {
                    g[i].0 += 1;
                    for (t, v) in gn[i].iter_mut().zip(np) {
                        *t += v as u64;
                    }
                    for (t, v) in g[i].1.iter_mut().zip(comps) {
                        *t += v;
                    }
                };
                add(0);
                if m {
                    add(1);
                }
                if m && a {
                    add(2);
                }
                if a {
                    add(3);
                    add(if age <= 18 { 5 } else if age <= 64 { 6 } else { 7 });
                    if m {
                        add(4);
                    }
                }
                if !ins {
                    add(8);
                }
                if ma {
                    add(9);
                }
                let limited = people.flags[p.idx()].contains(hs_core::people::PersonFlags::WORK_LIMITED);
                if m && age < 65 {
                    add(10);
                }
                if a && limited {
                    add(11);
                }
                if limited {
                    add(12);
                }
                if esi && !m && !a && (19..65).contains(&age) {
                    add(13);
                }
                if indiv && !esi && !m && !a && (19..65).contains(&age) {
                    add(14);
                }
                if esi && !m && !a && age < 19 {
                    add(15);
                }
            }
            for (ab, v) in pop_age.iter().enumerate() {
                put(&format!("dec.pop.{}", DEC_AGE_NAMES[ab]), *v as f64);
            }
            for (name, (cnt, comps)) in GROUPS.iter().zip(g) {
                put(&format!("enr.{name}.n"), cnt as f64);
                for (c, k) in ["needs", "delivered", "not_sought", "unaffordable", "refused", "no_capacity"].iter().enumerate() {
                    put(&format!("enr.{name}.{k}"), gn[GROUPS.iter().position(|x| x == name).unwrap_or(0)][c] as f64);
                }
                for (c, v) in comps.iter().enumerate() {
                    put(&format!("enr.{name}.{}", DEC_COMPS[c]), *v as f64 / 100.0);
                }
            }
        }

        // Employer-sponsored coverage: offer rates by firm size. Each agent stands for the real firm(s) of its sampled
        // workers (one agent per sampled worker below 200 workers), so a firm-weighted rate weights an agent by
        // its sampled workers over its true size.
        let mut sampled = vec![0u32; market.employers.len()];
        for p in people.alive_ids() {
            if let Some(e) = people.employment[p.idx()].employer().filter(|e| e.idx() < sampled.len()) {
                sampled[e.idx()] += 1;
            }
        }
        let (mut f_all, mut o_all) = (0.0, 0.0);
        let mut bins = [(0.0, 0.0); 4]; // 3-9, 3-49, 50-199, 200+
        for e in market.employers.iter().filter(|e| e.workforce.headcount >= 3) {
            let h = e.workforce.headcount;
            let wt = sampled[e.id.idx()] as f64 / h as f64;
            let off = e.offers_coverage() as u8 as f64 * wt;
            f_all += wt;
            o_all += off;
            for (i, inb) in [(3..=9).contains(&h), (3..=49).contains(&h), (50..=199).contains(&h), h >= 200].into_iter().enumerate() {
                if inb {
                    bins[i].0 += wt;
                    bins[i].1 += off;
                }
            }
        }
        let r = |c: (f64, f64)| if c.0 > 0.0 { c.1 / c.0 } else { 0.0 };
        put("esi.offer_overall", if f_all > 0.0 { o_all / f_all } else { 0.0 });
        for (k, b) in ["offer_3_9", "offer_3_49", "offer_50_199", "offer_200_plus"].iter().zip(bins) {
            put(&format!("esi.{k}"), r(b));
        }
        // Premiums and contributions of enrolled workers (annual dollars), averaged over covered workers.
        let mut s = [0.0f64; 2]; // single, family: count
        let (mut gross, mut worker, mut ded, mut with_ded) = ([0.0f64; 2], [0.0f64; 2], 0.0, 0.0);
        let mut hdhp = 0.0;
        for p in people.alive_ids() {
            let fam = match people.esi_takeup[p.idx()] {
                EsiStatus::EnrolledSelf => 0,
                EsiStatus::EnrolledFamily => 1,
                _ => continue,
            };
            let f = cov.premium_flow(p);
            let Some(pid) = f.product else { continue };
            s[fam] += 1.0;
            gross[fam] += f.gross.dollars() * 12.0;
            worker[fam] += f.person.dollars() * 12.0;
            if let Some(pr) = prods.get(pid.idx()) {
                hdhp += (pr.kind == ProductKind::Hdhp) as u8 as f64;
                if fam == 0 && pr.terms.ded > 0.0 {
                    ded += pr.terms.ded;
                    with_ded += 1.0;
                }
            }
        }
        let avg = |t: f64, c: f64| if c > 0.0 { t / c } else { 0.0 };
        put("esi.prem_single", avg(gross[0], s[0]));
        put("esi.prem_family", avg(gross[1], s[1]));
        put("esi.contrib_single", avg(worker[0], s[0]));
        put("esi.contrib_family", avg(worker[1], s[1]));
        put("esi.worker_share_single", avg(worker[0], gross[0]));
        put("esi.worker_share_family", avg(worker[1], gross[1]));
        put("esi.worker_share_all", avg(worker[0] + worker[1], gross[0] + gross[1]));
        // KFF reports the average among covered workers who have a general deductible (82% of them in 2019).
        put("esi.deductible_single", avg(ded, with_ded));
        put("esi.hdhp_share", avg(hdhp, s[0] + s[1]));

        // Marketplace and prices.
        put("mkt.benchmark_monthly", if exchange_open { cov.benchmark_premium_monthly(40) } else { 0.0 });
        {
            // Individual-market supply: active products on and off the exchange, and distinct sellers.
            let ind: Vec<_> = cov.products().iter().filter(|p| p.active && p.segment == Segment::Individual).collect();
            let mut owners: Vec<String> = ind.iter().filter(|p| exchange_open && p.on_exchange).map(|p| format!("{:?}", p.owner)).collect();
            owners.sort();
            owners.dedup();
            put("mkt.indiv_products", ind.len() as f64);
            put("mkt.exchange_products", ind.iter().filter(|p| exchange_open && p.on_exchange).count() as f64);
            put("mkt.exchange_sellers", owners.len() as f64);
        }
        put("price.private_to_medicare_hospital", hs_delivery::pricing::private_to_medicare(&market.delivery));

        // Deaths by age (per 100,000 person-years of the band), standardised and infant. The person-years are the
        // year-end population plus half the year's deaths of the band (the people who died did not reach the year end),
        // which is the mid-year population that the vital statistics use.
        let mut pop_by = [0.0f64; 11];
        let mut births = 0.0;
        for p in people.alive_ids() {
            pop_by[death_band(people.age_years(p, now))] += 1.0;
        }
        for i in 0..people.len() {
            let b = people.birth_month[i];
            births += (b > now.0 as i32 - 12 && b <= now.0 as i32) as u8 as f64;
        }
        let mut adj = 0.0;
        for i in 0..11 {
            let py = pop_by[i] + 0.5 * self.deaths[i] as f64;
            let rate = if py > 0.0 { self.deaths[i] as f64 / py * 1e5 } else { 0.0 };
            put(&format!("deaths.rate_{}", DEATH_AGE_NAMES[i]), rate);
            put(&format!("deaths.count_{}", DEATH_AGE_NAMES[i]), self.deaths[i] as f64);
            put(&format!("deaths.attrib_{}", DEATH_AGE_NAMES[i]), self.attrib[i]);
            put(&format!("deaths.pop_{}", DEATH_AGE_NAMES[i]), pop_by[i]);
            adj += rate * STD_POP_2000[i] / 1000.0;
        }
        put("deaths.age_adjusted", adj);
        put("deaths.births_window", births);
        put("deaths.infant_per_1000_births", if births > 0.0 { self.deaths[0] as f64 / births * 1000.0 } else { 0.0 });

        // Medical debt in collections (share of adults), and hospitals scaled to the nation.
        let adults: Vec<PersonId> = people.alive_ids().filter(|p| people.age_years(*p, now) >= 18).collect();
        let indebted = adults.iter().filter(|p| people.debt_medical[p.idx()].cents() > 0).count();
        put("debt.medical_prevalence", indebted as f64 / adults.len().max(1) as f64);
        // Real facilities the simulated hospitals stand for (each provider carries how many it represents).
        use hs_delivery::types::ProviderType::{AcademicHospital, CommunityHospital, CriticalAccessHospital};
        let hosp: f64 = [CommunityHospital, AcademicHospital, CriticalAccessHospital].iter().map(|t| market.delivery.represented(*t)).sum();
        put("hospitals.community_scaled", hosp);
        if let Some(share) = self.hospital_operating_loss_share {
            put("hospitals.operating_loss_share", share);
        }
        if hosp > 0.0 {
            let members: f64 = market.delivery.providers_iter()
                .filter(|p| p.ptype.is_hospital() && p.system.is_some())
                .map(|p| p.represents as f64).sum();
            put("hospitals.system_share", members * market.delivery.national_scale() / hosp);
        }

        *self = YearAcc::default();
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survey_coverage_keeps_uninsured_months_and_overlapping_sources() {
        let mut counts = CoverageMonths::default();
        counts.observe(Covers::default());
        counts.observe(Covers { medicaid: true, employer: true, ..Default::default() });
        counts.observe(Covers { direct: true, ..Default::default() });
        assert_eq!((counts.people, counts.uninsured, counts.employer, counts.medicaid, counts.direct), (3, 1, 1, 1, 1));
    }

    #[test]
    fn expenditure_ranks_use_payments_and_include_zero_spenders_who_died_during_the_year() {
        use hs_core::ids::RegionId;
        use hs_core::people::{NewPerson, Sex};
        let mut people = People::new();
        for _ in 0..102 {
            people.add_person(NewPerson::new(-240, Sex::Female, RegionId(0)));
        }
        people.mark_dead(PersonId(100), Month(20));
        people.mark_dead(PersonId(101), Month(11));
        let mut year = YearAcc::default();
        assert_eq!(year.paid_concentration(&people, Month(23)), [0.0; 4]);
        year.spend_by_person.resize(102, [0; 7]);
        // The first patient incurred the most charges. Their plan and charity settled only 80.
        year.spend_by_person[0] = [0, 60, 0, 0, 0, 20, 1000];
        year.spend_by_person[1][0] = 100;
        year.spend_by_person[2][3] = 70;
        year.spend_by_person[101][0] = 5000;
        // 101 people were alive during this year. The highest 1% rounds up to two people.
        assert_eq!(year.paid_concentration(&people, Month(23)), [180.0 / 250.0, 1.0, 1.0, 0.0]);
    }

    #[test]
    fn death_bands_follow_the_edges() {
        assert_eq!(death_band(0), 0);
        assert_eq!(death_band(1), 1);
        assert_eq!(death_band(4), 1);
        assert_eq!(death_band(5), 2);
        assert_eq!(death_band(84), 9);
        assert_eq!(death_band(85), 10);
        assert_eq!(death_band(110), 10);
        assert!((STD_POP_2000.iter().sum::<f64>() - 1000.0).abs() < 1e-6);
    }
}
