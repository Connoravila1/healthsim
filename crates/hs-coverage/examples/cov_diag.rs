//! Diagnostics of who holds what after a run, for calibration work.
//! `HS_PARAMS=<dir> cargo run --release -p hs-coverage --example cov_diag -- [scenario.toml] [people] [report: esi|senior]`
use hs_core::people::{DeclineReason, EsiStatus};
use hs_core::scenario::Scenario;
use hs_sim::*;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).cloned().unwrap_or_else(|| "scenarios/history/us_2019_2023.toml".into());
    let n: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(20000);
    let what = args.get(3).cloned().unwrap_or_else(|| "esi".into());
    let mut sc = Scenario::load(&path).unwrap();
    sc.population_size = n;
    let dir = std::env::var("HS_PARAMS").map(std::path::PathBuf::from).unwrap_or_else(|_| default_params_dir());
    let params = load_params(dir).unwrap();
    let mut w = World::new(&sc, &params, 0, &SimOptions::default()).unwrap();
    let warm = sc.warmup_years * 12;
    let steps: u32 = std::env::var("STEPS").ok().and_then(|v| v.parse().ok()).unwrap_or(warm + 12);
    for m in 0..steps {
        if m == steps.saturating_sub(12) && what == "needs" {
            w.diag = Some(Default::default());
        }
        w.step_month();
    }
    if what == "needs" {
        use hs_core::care::ServiceLine as S;
        let names = ["not_sought", "unaffordable", "refused", "no_capacity", "not_available", "died"];
        if let Some(d) = &w.diag {
            for svc in [S::LongTermCare, S::PharmacyBrand, S::PharmacySpecialty, S::InpatientMedical, S::PrimaryCare] {
                for ins in [1usize, 0] {
                    let r = &d.rows[svc as usize][ins];
                    let f: Vec<String> = names.iter().zip(r.forgone).map(|(n, c)| format!("{n} {c}")).collect();
                    println!("{:?} insured={ins}: needs {} delivered {} billed ${:.0} | {}", svc, r.needs, r.delivered, r.billed_cents as f64 / 100.0, f.join(", "));
                }
            }
        }
    }
    let now = hs_core::units::Month(w.ctx.month.0.saturating_sub(1));
    let people = &w.people;
    let cov = &w.market.coverage;
    let prods = cov.products();
    let band = |r: f64| match r {
        r if r < 1.38 => 0,
        r if r < 2.0 => 1,
        r if r < 3.0 => 2,
        r if r < 4.0 => 3,
        _ => 4,
    };
    let names = ["<138", "138-199", "200-299", "300-399", "400+"];
    if what == "esi" {
        // [offered, enrolled, decl_other, decl_exp, decl_wait, decl_notneeded, decl_notenrolled, notoffered_state]
        let mut t = [[0u64; 9]; 5];
        let mut unins = [[0u64; 6]; 5]; // adults 19-64: n, uninsured, employed, employed+offered, employed+nooffer, notemployed
        for id in people.alive_ids() {
            let i = id.idx();
            let age = people.age_years(id, now);
            let h = people.household[i];
            let ratio = people.household_income(h).dollars().max(0.0) / cov.fpl(people.living_members(h).count().max(1));
            let b = band(ratio);
            if (19..65).contains(&age) {
                unins[b][0] += 1;
                if !people.is_insured(id, now) {
                    unins[b][1] += 1;
                    if people.employment[i].is_employed() {
                        unins[b][2] += 1;
                        if people.offered_esi[i] { unins[b][3] += 1 } else { unins[b][4] += 1 }
                    } else {
                        unins[b][5] += 1;
                    }
                }
            }
            if people.employment[i].is_employed() && people.offered_esi[i] {
                t[b][0] += 1;
                match people.esi_takeup[i] {
                    EsiStatus::EnrolledSelf | EsiStatus::EnrolledFamily => t[b][1] += 1,
                    EsiStatus::Declined { reason: DeclineReason::OtherCoverage } => t[b][2] += 1,
                    EsiStatus::Declined { reason: DeclineReason::TooExpensive } => t[b][3] += 1,
                    EsiStatus::Declined { reason: DeclineReason::WaitingPeriod } => t[b][4] += 1,
                    EsiStatus::Declined { reason: DeclineReason::NotNeeded } => t[b][5] += 1,
                    EsiStatus::Declined { reason: DeclineReason::NotEnrolled } => t[b][6] += 1,
                    EsiStatus::NotOffered => t[b][7] += 1,
                    EsiStatus::CoveredAsDependent { .. } => t[b][8] += 1,
                }
            }
        }
        println!("offered workers by FPL band: offered | enrolled other-cov too-exp waiting not-needed not-enrolled stale-notoffered as-dependent | takeup");
        let mut tot = [0u64; 9];
        #[allow(clippy::needless_range_loop)]
        for b in 0..5 {
            let r = t[b];
            for k in 0..9 { tot[k] += r[k]; }
            println!("{:>8}: {:>6} | {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} | {:.3}", names[b], r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7], r[8], r[1] as f64 / r[0].max(1) as f64);
        }
        println!("     all: {:>6} | {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} | {:.3}", tot[0], tot[1], tot[2], tot[3], tot[4], tot[5], tot[6], tot[7], tot[8], tot[1] as f64 / tot[0].max(1) as f64);
        println!("adults 19-64 by FPL: n | uninsured (rate) | of which employed-offered, employed-no-offer, not-employed");
        for b in 0..5 {
            let u = unins[b];
            println!("{:>8}: {:>6} | {:>5} ({:.3}) | {:>5} {:>5} {:>5}", names[b], u[0], u[1], u[1] as f64 / u[0].max(1) as f64, u[3], u[4], u[5]);
        }
    }
    if what == "dual" {
        // Medicaid holders under 65 by age group: n | also on an employer plan | also individual market | also other private | child dependents on employer plans (all)
        let mut m = [[0u64; 6]; 3];
        for id in people.alive_ids() {
            let age = people.age_years(id, now);
            if age >= 65 {
                continue;
            }
            let g = if age < 19 { 0 } else if age < 45 { 1 } else { 2 };
            let (mut mc, mut e, mut d, mut o) = (false, false, false, false);
            for hd in people.active_holdings(id, now) {
                let p = &prods[hd.product.idx()];
                match p.segment {
                    hs_coverage::product::Segment::Group => e = true,
                    hs_coverage::product::Segment::Individual => d = true,
                    _ if p.program() == Some(hs_market_api::PublicProgram::Medicaid) => mc = true,
                    _ => o = true,
                }
            }
            if mc {
                m[g][0] += 1;
                m[g][1] += e as u64;
                m[g][2] += d as u64;
                m[g][3] += o as u64;
            }
            m[g][4] += 1;
            m[g][5] += e as u64;
        }
        println!("under 65 (0-18, 19-44, 45-64): Medicaid holders | also employer | also individual | also other | all people | all on employer plans");
        for r in m {
            println!("{:?}", r);
        }
    }
    if what == "ded" {
        // Employer plans of single-coverage workers by product kind and deductible: n, mean oop max
        use std::collections::BTreeMap;
        let mut by: BTreeMap<String, (u64, f64)> = BTreeMap::new();
        for id in people.alive_ids() {
            if !matches!(people.esi_takeup[id.idx()], EsiStatus::EnrolledSelf) {
                continue;
            }
            let Some(pid) = cov.premium_flow(id).product else { continue };
            let p = &prods[pid.idx()];
            let e = by.entry(format!("{:?} ded {:.0}", p.kind, p.terms.ded)).or_default();
            e.0 += 1;
            e.1 += if p.terms.oop_max.is_finite() { p.terms.oop_max } else { 0.0 };
        }
        for (k, v) in by {
            println!("{k:40} {:>6} oop_max {:.0}", v.0, v.1 / v.0 as f64);
        }
    }
    if what == "matrix" {
        // under-65 coverage by FPL band: n, employed share, offered share of employed, ESI, individual, Medicaid, uninsured
        let mut m = [[0u64; 8]; 5];
        for id in people.alive_ids() {
            let i = id.idx();
            if people.age_years(id, now) >= 65 {
                continue;
            }
            let h = people.household[i];
            let ratio = people.household_income(h).dollars().max(0.0) / cov.fpl(people.living_members(h).count().max(1));
            let b = band(ratio);
            m[b][0] += 1;
            let emp = people.employment[i].is_employed();
            m[b][1] += emp as u64;
            m[b][2] += (emp && people.offered_esi[i]) as u64;
            let (mut e, mut d, mut mc) = (false, false, false);
            for hd in people.active_holdings(id, now) {
                let p = &prods[hd.product.idx()];
                match p.segment {
                    hs_coverage::product::Segment::Group => e = true,
                    hs_coverage::product::Segment::Individual => d = true,
                    _ => mc |= p.program() == Some(hs_market_api::PublicProgram::Medicaid),
                }
            }
            m[b][3] += e as u64;
            m[b][4] += (d && !e) as u64;
            m[b][5] += (mc && !e && !d) as u64;
            m[b][6] += !people.is_insured(id, now) as u64;
        }
        println!("under 65 by FPL: n | employed% | offered%of-employed | ESI% | individual% | Medicaid-only% | uninsured%");
        for b in 0..5 {
            let r = m[b];
            let f = |x: u64, d: u64| x as f64 / d.max(1) as f64 * 100.0;
            println!("{:>8}: {:>6} | {:5.1} | {:5.1} | {:5.1} | {:5.1} | {:5.1} | {:5.1}", names[b], r[0], f(r[1], r[0]), f(r[2], r[1]), f(r[3], r[0]), f(r[4], r[0]), f(r[5], r[0]), f(r[6], r[0]));
        }
    }
    if what == "kids" {
        // Children by household income: eligible for Medicaid/CHIP, enrolled, ESI, individual, uninsured.
        let bands = [(0.0, 1.0), (1.0, 1.38), (1.38, 2.0), (2.0, 2.55), (2.55, 4.0), (4.0, f64::INFINITY)];
        let mut t = [[0u64; 8]; 6];
        let prods = cov.products();
        for p in people.alive_ids() {
            if people.age_years(p, now) >= 19 {
                continue;
            }
            let (el, r) = cov.medicaid_eligibility(people, p, now);
            let b = bands.iter().position(|(lo, hi)| r >= *lo && r < *hi).unwrap_or(5);
            let (mut mcd, mut esi, mut ind, mut any) = (false, false, false, false);
            for h in people.coverage[p.idx()].iter().filter(|h| h.covers(now)) {
                let Some(pr) = prods.get(h.product.idx()) else { continue };
                any = true;
                mcd |= matches!(pr.owner, hs_coverage::product::Owner::Program(hs_market_api::PublicProgram::Medicaid));
                esi |= pr.segment == hs_coverage::product::Segment::Group;
                ind |= pr.segment == hs_coverage::product::Segment::Individual;
            }
            let head = people.household_head(people.household[p.idx()]);
            let head_grp = people.coverage[head.idx()].iter().filter(|h| h.covers(now)).any(|h| prods.get(h.product.idx()).is_some_and(|pr| pr.segment == hs_coverage::product::Segment::Group));
            let head_ind = people.coverage[head.idx()].iter().filter(|h| h.covers(now)).any(|h| prods.get(h.product.idx()).is_some_and(|pr| pr.segment == hs_coverage::product::Segment::Individual));
            for (k, v) in [true, el, mcd, esi, ind, !any, !any && head_grp, !any && head_ind].iter().enumerate() {
                t[b][k] += *v as u64;
            }
        }
        println!("children by household FPL: n | eligible | medicaid | esi | individual | uninsured | of which head has group plan | head has individual plan");
        for (b, row) in t.iter().enumerate() {
            println!("{:>10}: {:5} | {:5} | {:5} | {:5} | {:5} | {:5} | {:5} | {:5}", format!("{:?}", bands[b]), row[0], row[1], row[2], row[3], row[4], row[5], row[6], row[7]);
        }
    }
    if what == "exch" {
        println!("benchmark (40) {:.0}/month", cov.benchmark_premium_monthly(40));
        for p in cov.products().iter().filter(|p| p.active && p.segment == hs_coverage::product::Segment::Individual) {
            println!("{:40} {:?} exch={} av {:.2} manual {:.0} members {} owner {:?}", p.spec.name, p.kind, p.on_exchange, p.av, p.manual, p.members, p.owner);
        }
    }
    if what == "trace" {
        // Adults 19-64 without an employer offer or Medicaid: the decision as the model sees it (first 25).
        let prods = cov.products();
        let mut shown = 0;
        for p in people.alive_ids() {
            let age = people.age_years(p, now);
            if !(19..65).contains(&age) || people.offered_esi[p.idx()] || shown >= 25 {
                continue;
            }
            let (el, ratio) = cov.medicaid_eligibility(people, p, now);
            if el || people.household_head(people.household[p.idx()]) != p || !(1.5..4.0).contains(&ratio) {
                continue;
            }
            let held = people.active_holdings(p, now).map(|h| format!("{:?}", prods[h.product.idx()].kind)).collect::<Vec<_>>().join(",");
            let (rows, none, plan, income, cap) = cov.trace_options(&w.ctx, people, p);
            shown += 1;
            println!("age {age} fpl {ratio:.2} income {income:.0} cap {cap:.0} risk class {} holds [{held}]", people.risk_class[p.idx()]);
            println!("   uninsured: oop {:.0} risk premium {:.0} | cheapest plan: oop {:.0} risk premium {:.0} care value {:.0}", none[0], none[1], plan[0], plan[1], plan[2]);
            let mut rows = rows;
            rows.sort_by(|a, b| a.1.total_cmp(&b.1));
            for (name, cost, person, sub) in rows.iter().take(4) {
                println!("   {name:40} cost {cost:8.0} premium {person:7.0} subsidy {sub:6.0}");
            }
        }
    }
    if what == "offers" {
        // employed workers by employer size band: n | firm offers | worker offered | hours below min | in waiting period
        let mut m = [[0u64; 6]; 5];
        let mut hrs = [0u64; 3];
        for id in people.alive_ids() {
            let i = id.idx();
            let Some(e) = people.employer(id) else { continue };
            let Some(rec) = cov.employers().nth(e.idx()) else { continue };
            let b = rec.size_band.index();
            m[b][0] += 1;
            let offers = rec.offers_coverage();
            m[b][1] += offers as u64;
            m[b][2] += people.offered_esi[i] as u64;
            if offers && !people.offered_esi[i] {
                if people.hours_per_week[i] < rec.eligibility.min_hours {
                    m[b][3] += 1;
                } else {
                    m[b][4] += 1;
                }
            }
            hrs[(people.hours_per_week[i] >= 30) as usize + (people.hours_per_week[i] >= 20) as usize] += 1;
        }
        println!("by size band: employed | at offering firm | offered | offering-firm but short hours | offering-firm other (waiting etc.); hours <20/20-29/30+: {hrs:?}");
        for (b, row) in m.iter().enumerate().take(5) {
            println!("{b}: {:?}", &row[..5]);
        }
    }
    if what == "indiv" {
        use std::collections::BTreeMap;
        let mut by: BTreeMap<String, [u64; 6]> = BTreeMap::new();
        let mut n_u65 = 0u64;
        for id in people.alive_ids() {
            let i = id.idx();
            if people.age_years(id, now) >= 65 {
                continue;
            }
            n_u65 += 1;
            let h = people.household[i];
            let ratio = people.household_income(h).dollars().max(0.0) / cov.fpl(people.living_members(h).count().max(1));
            for hd in people.active_holdings(id, now) {
                let p = &prods[hd.product.idx()];
                if p.segment != hs_coverage::product::Segment::Individual {
                    continue;
                }
                let e = by.entry(format!("{:?} exch={} role={:?}", p.kind, p.on_exchange, hd.holder_role)).or_default();
                e[0] += 1;
                e[1] += people.offered_esi[i] as u64;
                e[2] += people.employment[i].is_employed() as u64;
                e[3] += (cov.premium_flow(id).subsidy.cents() > 0) as u64;
                e[4] += (ratio >= 4.0) as u64;
                e[5] += (ratio < 1.38) as u64;
            }
        }
        // Premium per covered life of primary holders, by the holder's age band, and the share of each band holding a plan.
        let mut pb = [[0f64; 3]; 3];
        let mut popb = [0u64; 3];
        for id in people.alive_ids() {
            let age = people.age_years(id, now);
            if !(19..65).contains(&age) {
                continue;
            }
            let b = if age < 35 { 0 } else if age < 55 { 1 } else { 2 };
            popb[b] += 1;
            let f = cov.premium_flow(id);
            let Some(pid) = f.product else { continue };
            if prods[pid.idx()].segment != hs_coverage::product::Segment::Individual || f.gross.cents() <= 0 {
                continue;
            }
            pb[b][0] += 1.0;
            pb[b][1] += f.gross.dollars() / f.lives.max(1) as f64;
            pb[b][2] += people.risk_class[id.idx()] as f64;
        }
        for (b, name) in ["19-34", "35-54", "55-64"].iter().enumerate() {
            let n = pb[b][0].max(1.0);
            println!("primary individual holders {name}: {} ({:.1}% of the band), mean gross premium per life {:.0}, mean risk class {:.2}", pb[b][0], pb[b][0] / popb[b].max(1) as f64 * 100.0, pb[b][1] / n, pb[b][2] / n);
        }
        println!("under-65 pop {n_u65}; individual-segment holdings: n | offered-esi | employed | subsidised(head) | >=400fpl | <138fpl");
        for (k, v) in by {
            println!("{k:50} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6}", v[0], v[1], v[2], v[3], v[4], v[5]);
        }
    }
    if what == "senior" {
        use hs_coverage::product::ProductKind as K;
        let (mut n, mut mcr, mut gap, mut ma, mut ret, mut dual, mut pdp, mut mcd65, mut unins) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
        let mut n65 = 0u64;
        for id in people.alive_ids() {
            let a = people.age_years(id, now);
            if a >= 65 {
                n65 += 1;
            }
            let (mut m, mut g, mut ma_, mut r, mut d, mut pd) = (false, false, false, false, false, false);
            for h in people.active_holdings(id, now) {
                let p = &prods[h.product.idx()];
                match p.kind {
                    K::Wraparound => g = true,
                    K::RetireeSupplement => r = true,
                    K::MedicareAdvantage => ma_ = true,
                    K::Public(hs_market_api::PublicProgram::Medicare) => {
                        if Some(h.product) == cov.part_d_product() { pd = true } else { m = true }
                    }
                    K::Public(hs_market_api::PublicProgram::Medicaid) => d = true,
                    _ => {}
                }
            }
            if a >= 65 && !people.is_insured(id, now) {
                unins += 1;
            }
            if m {
                n += 1;
                mcr += 1;
                gap += g as u64;
                ma += ma_ as u64;
                ret += r as u64;
                dual += d as u64;
                pdp += pd as u64;
            }
            if a >= 65 && d {
                mcd65 += 1;
            }
        }
        let f = |x: u64| x as f64 / mcr.max(1) as f64;
        let trad = mcr - ma;
        println!("65+: {n65}; Medicare beneficiaries {mcr}: MA {ma} ({:.3}), traditional {trad}: Medigap {gap} ({:.3} of trad), retiree {ret} ({:.3} of bene), duals {dual} ({:.3}), stand-alone PartD {pdp} ({:.3} of trad); 65+ Medicaid {mcd65}; 65+ uninsured {unins}", f(ma), gap as f64 / trad.max(1) as f64, f(ret), f(dual), pdp as f64 / trad.max(1) as f64);
        let _ = n;
    }
}
