//! Spending decomposition of the last year: by age band and payer, per enrollee of each program, and by
//! service line and payer, from the `dec.*` and `enr.*` year-end extras.
//! Usage: payer_dec [people] [params dir]
use hs_core::care::ServiceLine;
use hs_core::scenario::Scenario;
use hs_market::extras::{DEC_AGE_NAMES, DEC_COMPS};
use hs_sim::*;

fn main() {
    let n: u32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20000);
    let dir = std::env::args().nth(2).map(std::path::PathBuf::from).unwrap_or_else(default_params_dir);
    let sc = Scenario { population_size: n, years: 2, warmup_years: 1, runs: 1, start_year: Some(2019), ..Scenario::default() };
    let params = load_params(dir).unwrap();
    let mut w = World::new(&sc, &params, 0, &SimOptions::default()).unwrap();
    w.run_to_end();
    println!("\nprovider books of the last year by type: n, aggregate margin, median margin, cost shares of revenue (labor, nonlabor, capital, admin+contracting, bad debt+charity)");
    for t in hs_delivery::types::ProviderType::ALL {
        let mut v: Vec<(f64, hs_delivery::provider::Books)> = w.market.delivery.providers_iter().filter(|p| p.ptype == t && p.last_books.revenue.dollars() > 0.0).map(|p| (p.last_books.profit().dollars() / p.last_books.revenue.dollars(), p.last_books.clone())).collect();
        if v.is_empty() {
            continue;
        }
        v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let (rev, prof): (f64, f64) = v.iter().fold((0.0, 0.0), |a, x| (a.0 + x.1.revenue.dollars(), a.1 + x.1.profit().dollars()));
        let sh = |f: &dyn Fn(&hs_delivery::provider::Books) -> f64| v.iter().map(|x| f(&x.1)).sum::<f64>() / rev * 100.0;
        println!(
            "{:28} n {:4} agg {:6.1}% median {:6.1}% | labor {:4.0}% nonlabor {:4.0}% capital {:4.0}% admin {:4.0}% baddebt+charity {:4.0}% | public share of revenue {:3.0}%",
            t.slug(),
            v.len(),
            prof / rev * 100.0,
            v[v.len() / 2].0 * 100.0,
            sh(&|b| b.labor.dollars()),
            sh(&|b| b.nonlabor.dollars()),
            sh(&|b| b.capital.dollars()),
            sh(&|b| (b.admin + b.contracting).dollars()),
            sh(&|b| (b.bad_debt + b.charity).dollars()),
            sh(&|b| b.revenue_public.dollars()),
        );
    }
    let hs = w.health.stats().deaths_65plus;
    println!("\ndeaths at 65 and over in hospice (whole run): {} of {} ({:.0}%)", hs[1], hs[0], hs[1] as f64 / hs[0].max(1) as f64 * 100.0);
    let r = w.finish();
    let y = r.years.iter().find(|y| y.year == 2019).unwrap_or(r.years.last().unwrap());
    let x = |k: &str| y.extras.get(k).copied().unwrap_or(0.0);
    let pop = y.population as f64;
    let tot = y.spending_total.dollars();
    println!("year {} population {} spending/capita ${:.0}", y.year, y.population, tot / pop);
    println!(
        "concentration: top 1% {:.3}, top 5% {:.3}, top 10% {:.3}, bottom 50% {:.3}; people who died in the year hold {:.3} of spending",
        x("spend.top1"), x("spend.top5"), x("spend.top10"), x("spend.bottom50"), x("spend.decedent_share")
    );
    println!(
        "disability: prevalence 0-17 {:.4}, 18-64 {:.4}, all {:.4}; SSI recipients {:.4} of population; Medicare under 65 {:.4} of population; Medicare {:.4}, Medicaid {:.4} of population",
        x("dis.prevalence_0_17"), x("dis.prevalence_18_64"), x("dis.share_all"), x("ssi.recipients_share"), x("cov.medicare_under65"), x("cov.medicare"), x("cov.medicaid")
    );
    let head = DEC_COMPS.iter().map(|c| format!("{c:>9}")).collect::<String>();
    println!("\nper capita by age band ($/person/year)\n{:8} {:>7} {:>8}{head}", "age", "pop", "total");
    for a in DEC_AGE_NAMES {
        let p = x(&format!("dec.pop.{a}")).max(1.0);
        let row: Vec<f64> = DEC_COMPS.iter().map(|c| x(&format!("dec.age.{a}.{c}")) / p).collect();
        println!("{a:8} {p:7.0} {:8.0}{}", row.iter().sum::<f64>(), row.iter().map(|v| format!("{v:9.0}")).collect::<String>());
    }
    println!("\nper enrollee (all care of people holding the program at year end, $/person/year)\n{:16} {:>7} {:>8}{head}", "group", "n", "total");
    for g in ["all", "medicare", "medicare_dual", "ma", "medicare_u65", "medicaid", "medicaid_dual", "medicaid_0_18", "medicaid_19_64", "medicaid_65plus", "medicaid_disabled", "disabled", "uninsured", "esi_19_64", "indiv_19_64", "esi_0_18"] {
        let p = x(&format!("enr.{g}.n")).max(1.0);
        let row: Vec<f64> = DEC_COMPS.iter().map(|c| x(&format!("enr.{g}.{c}")) / p).collect();
        println!("{g:16} {p:7.0} {:8.0}{}", row.iter().sum::<f64>(), row.iter().map(|v| format!("{v:9.0}")).collect::<String>());
    }
    println!("\nneeds per enrollee-year and what happened to them (% of needs)\n{:16} {:>7} {:>9} {:>9} {:>10} {:>12} {:>8} {:>11}", "group", "n", "needs", "delivered", "not sought", "unaffordable", "refused", "no capacity");
    for g in ["all", "medicare", "ma", "medicaid", "medicaid_0_18", "medicaid_19_64", "medicaid_65plus", "medicaid_disabled", "esi_19_64", "indiv_19_64", "esi_0_18", "uninsured"] {
        let p = x(&format!("enr.{g}.n")).max(1.0);
        let nd = x(&format!("enr.{g}.needs")).max(1.0);
        let pc = |k: &str| x(&format!("enr.{g}.{k}")) / nd * 100.0;
        println!("{g:16} {p:7.0} {:9.1} {:8.1}% {:9.1}% {:11.1}% {:7.1}% {:10.1}%", nd / p, pc("delivered"), pc("not_sought"), pc("unaffordable"), pc("refused"), pc("no_capacity"));
    }
    println!("\nby service line (share of all spending, and payer mix of the line)\n{:26} {:>6} {:>9}{}", "service", "share", "$/capita", DEC_COMPS.iter().map(|c| format!("{:>8}", &c[..c.len().min(7)])).collect::<String>());
    for s in ServiceLine::ALL {
        let slug = s.slug();
        let row: Vec<f64> = DEC_COMPS.iter().map(|c| x(&format!("dec.svc.{slug}.{c}"))).collect();
        let t: f64 = row.iter().sum();
        if t <= 0.0 {
            continue;
        }
        println!("{slug:26} {:5.1}% {:9.0}{}", t / tot * 100.0, t / pop, row.iter().map(|v| format!("{:7.0}%", v / t * 100.0)).collect::<String>());
    }
    println!("\nper 1,000 people by age band: needs / delivered episodes, and $ per delivered episode");
    for s in ServiceLine::ALL {
        let slug = s.slug();
        let mut line = format!("{slug:26}");
        for a in DEC_AGE_NAMES {
            let p = x(&format!("dec.pop.{a}")).max(1.0);
            let (nd, dl, d) = (x(&format!("dec.needs.{a}.{slug}")), x(&format!("dec.delivered.{a}.{slug}")), x(&format!("dec.agesvc.{a}.{slug}")));
            line += &format!(" | {:6.0}/{:<6.0} ${:<6.0}", nd / p * 1000.0, dl / p * 1000.0, d / dl.max(1.0));
        }
        println!("{line}");
    }
    println!("{:26} | {}", "", DEC_AGE_NAMES.iter().map(|a| format!("{a:16}")).collect::<Vec<_>>().join(" | "));
    println!("\nage x service $/capita-of-band for 65_74 and 19_44 (top lines)");
    for a in ["19_44", "65_74", "85plus"] {
        let p = x(&format!("dec.pop.{a}")).max(1.0);
        let mut v: Vec<(String, f64)> = ServiceLine::ALL.iter().map(|s| (s.slug(), x(&format!("dec.agesvc.{a}.{}", s.slug())) / p)).collect();
        v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        println!("{a}: {}", v.iter().take(9).map(|(k, v)| format!("{k} {v:.0}")).collect::<Vec<_>>().join(", "));
    }
    println!("\nMedicaid dollars per capita of the whole population, by service line and age band (sum over bands is the line's Medicaid dollars per capita)");
    let tp: f64 = DEC_AGE_NAMES.iter().map(|a| x(&format!("dec.pop.{a}"))).sum::<f64>().max(1.0);
    for s in ServiceLine::ALL {
        let slug = s.slug();
        let row: Vec<f64> = DEC_AGE_NAMES.iter().map(|a| x(&format!("dec.agemcd.{a}.{slug}")) / tp).collect();
        let t: f64 = row.iter().sum();
        if t > 0.5 {
            println!("{slug:26} {t:7.1} |{}", row.iter().map(|v| format!("{v:8.1}")).collect::<String>());
        }
    }
}
