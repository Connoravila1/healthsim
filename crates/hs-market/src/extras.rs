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
use hs_core::care::CareResult;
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

/// Index of the death-rate age band of an age in years.
pub fn death_band(age: u32) -> usize {
    DEATH_AGE_EDGES.iter().rposition(|e| age >= *e).unwrap_or(0)
}

/// Accumulates across the months of a year; [`YearAcc::finish`] emits the extras and resets.
#[derive(Clone, Debug, Default)]
pub struct YearAcc {
    spend: Vec<i64>,
    /// Public payments in cents: Medicare, Medicaid/CHIP, other public programs.
    pay_public: [i64; 3],
    deaths: [u64; 11],
    /// Expected deaths attributable to care failure, by death-rate age band.
    attrib: [f64; 11],
}

impl YearAcc {
    /// Record one month's results.
    pub fn observe_care(&mut self, market: &Market, results: &[CareResult]) {
        let prods = market.coverage.products();
        for r in results {
            if r.price_paid_total.cents() <= 0 {
                continue;
            }
            let i = r.person.idx();
            if self.spend.len() <= i {
                self.spend.resize(i + 1, 0);
            }
            self.spend[i] += r.price_paid_total.cents();
            let public = r.payer_split.public.cents();
            if public > 0 {
                let class = r.product.and_then(|p| prods.get(p.idx())).map_or(2, |p| match p.owner {
                    Owner::Program(PublicProgram::Medicare) => 0,
                    Owner::Program(PublicProgram::Medicaid) => 1,
                    _ => 2,
                });
                self.pay_public[class] += public;
            }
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
        let n = people.alive_ids().count().max(1) as f64;

        // Coverage by source, uninsured by age and poverty band.
        let (mut emp, mut mcd, mut mcr, mut dir, mut mkt, mut oth, mut multi, mut ins, mut sub) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
        let mut un_age = [(0u64, 0u64); 3];
        let mut un_fpl = [(0u64, 0u64); 6];
        for p in people.alive_ids() {
            let (mut e, mut d, mut m, mut a, mut o, mut x_) = (false, false, false, false, false, false);
            for h in people.coverage[p.idx()].iter().filter(|h| h.covers(now)) {
                let Some(pr) = prods.get(h.product.idx()) else { continue };
                match pr.segment {
                    Segment::Group => e = true,
                    Segment::Individual => {
                        d = true;
                        x_ |= pr.on_exchange;
                    }
                    Segment::Public => match pr.owner {
                        Owner::Program(PublicProgram::Medicare) => m = true,
                        Owner::Program(PublicProgram::Medicaid) => a = true,
                        _ => o = true,
                    },
                }
            }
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
        put("cov.employer", emp as f64 / n);
        put("cov.medicaid", mcd as f64 / n);
        put("cov.medicare", mcr as f64 / n);
        put("cov.direct", dir as f64 / n);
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
        put("medicaid_expansion_jurisdictions", cov.medicaid_expansion_population_share(people) * 51.0);

        // Spending by public program and concentration of person-level spending (dollars).
        for (k, c) in ["medicare", "medicaid", "other_public"].iter().zip(self.pay_public) {
            put(&format!("pay.{k}"), c as f64 / 100.0);
        }
        let mut spend: Vec<i64> = people.alive_ids().map(|p| self.spend.get(p.idx()).copied().unwrap_or(0)).collect();
        // People who died in the year spent too: they stay in the ranking.
        for (i, s) in self.spend.iter().enumerate() {
            if *s > 0 && !people.alive.get(i).copied().unwrap_or(false) {
                spend.push(*s);
            }
        }
        spend.sort_unstable_by(|a, b| b.cmp(a));
        let total: i64 = spend.iter().sum();
        let top = |frac: f64| -> f64 {
            let k = ((spend.len() as f64 * frac).ceil() as usize).min(spend.len());
            spend[..k].iter().sum::<i64>() as f64 / total.max(1) as f64
        };
        put("spend.top1", top(0.01));
        put("spend.top5", top(0.05));
        put("spend.top10", top(0.10));
        put("spend.bottom50", 1.0 - top(0.50));

        // Employer-sponsored coverage: offer rates by firm size (firm-weighted, true headcount).
        let (mut f_all, mut o_all) = (0.0, 0.0);
        let mut bins = [(0.0, 0.0); 4]; // 3-9, 3-49, 50-199, 200+
        for e in market.employers.iter().filter(|e| e.workforce.headcount >= 3) {
            let h = e.workforce.headcount;
            let off = e.offers_coverage() as u8 as f64;
            f_all += 1.0;
            o_all += off;
            for (i, inb) in [(3..=9).contains(&h), (3..=49).contains(&h), (50..=199).contains(&h), h >= 200].into_iter().enumerate() {
                if inb {
                    bins[i].0 += 1.0;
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
        let (mut gross, mut worker, mut ded) = ([0.0f64; 2], [0.0f64; 2], 0.0);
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
                if fam == 0 {
                    ded += pr.terms.ded;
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
        put("esi.deductible_single", avg(ded, s[0]));
        put("esi.hdhp_share", avg(hdhp, s[0] + s[1]));

        // Marketplace and prices.
        put("mkt.benchmark_monthly", cov.benchmark_premium_monthly(40));
        put("price.private_to_medicare_hospital", hs_delivery::pricing::private_to_medicare(&market.delivery));

        // Deaths by age (per 100,000 of the band's year-end population), standardised and infant.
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
            let rate = if pop_by[i] > 0.0 { self.deaths[i] as f64 / pop_by[i] * 1e5 } else { 0.0 };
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

        *self = YearAcc::default();
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
