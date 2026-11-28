use hs_core::scenario::Scenario;
use hs_core::units::Month;
use hs_sim::*;

fn main() {
    let sc = Scenario { population_size: 3000, years: 2, warmup_years: 1, runs: 1, ..Scenario::default() };
    let params = load_params(default_params_dir()).unwrap();
    let mut w = World::new(&sc, &params, 0, &SimOptions::default()).unwrap();
    let report = |w: &World, tag: &str| {
        let now = if tag=="after build" { w.month() } else { Month(w.month().0-1) };
        let alive: Vec<_> = w.people.alive_ids().collect();
        let ins = alive.iter().filter(|p| w.people.is_insured(**p, now)).count();
        let emp = alive.iter().filter(|p| w.people.employment[p.idx()].is_employed()).count();
        let offered = alive.iter().filter(|p| w.people.offered_esi[p.idx()]).count();
        let hold = alive.iter().filter(|p| !w.people.coverage[p.idx()].is_empty()).count();
        let ins65 = alive.iter().filter(|p| w.people.age_years(**p, now) >= 65 && w.people.is_insured(**p, now)).count();
        let n65 = alive.iter().filter(|p| w.people.age_years(**p, now) >= 65).count();
        println!("{tag} month {} alive {} insured {} holdings {} employed {} offered {} 65+: {}/{}", now.0, alive.len(), ins, hold, emp, offered, ins65, n65);
    };
    report(&w, "after build");
    for _ in 0..30 {
        w.step_month();
        if w.month().0 % 3 == 1 { report(&w, "after step"); let e=&w.market.employers; { let c=&w.market.coverage; let act: Vec<_>=c.bearers().iter().filter(|(id,_)| w.market.ents.get(**id).is_active()).map(|(id,b)| format!("{}: cap {:.1}M prem {:.2}M claims {:.2}M last_profit {:.2}M", id, w.market.ents.get(*id).capital.dollars()/1e6, b.premium_ytd.dollars()/1e6, b.claims_ytd.dollars()/1e6, b.last_profit.dollars()/1e6)).collect(); println!("   bearers active {} of {}: {:?}", act.len(), c.bearers().len(), act); }
 println!("   lapses {} ended {} ", w.ctx.sink.counter("coverage.lapses_nonpayment"), w.ctx.sink.counter("coverage.employer_plan_ended")); println!("   offering {} drops {}", e.iter().filter(|x| x.offers_coverage()).count(), w.ctx.sink.counter("esi.employers_dropping")); }
    }
    {
        let now = Month(w.month().0 - 1);
        let mut by: std::collections::BTreeMap<String,(u32,u32)> = Default::default();
        for p in w.people.alive_ids() {
            let a = w.people.age_years(p, now);
            let band = if a < 18 {"00-17"} else if a < 26 {"18-25"} else if a < 45 {"26-44"} else if a<65 {"45-64"} else {"65+"};
            let emp = match w.people.employment[p.idx()] { hs_core::people::EmploymentStatus::Employed{..} => if w.people.offered_esi[p.idx()] {"emp+offer"} else {"emp-nooffer"}, hs_core::people::EmploymentStatus::Child => "child", hs_core::people::EmploymentStatus::Retired => "retired", _ => "notemp" };
            let e = by.entry(format!("{band} {emp}")).or_default();
            e.0 += 1; e.1 += w.people.is_insured(p, now) as u32;
        }
        for (k,(n,i)) in by { println!("   {k:20} n {n:5} insured {:.2}", i as f64 / n as f64); }
    }
    { let mut a: Vec<f64> = w.people.alive_ids().filter(|p| w.people.age_years(*p, w.month())>=18).map(|p| w.people.assets[p.idx()].dollars()).collect(); a.sort_by(f64::total_cmp); let n=a.len(); println!("   assets p10 {:.0} p50 {:.0} p90 {:.0}", a[n/10], a[n/2], a[n*9/10]);
      let mut a: Vec<f64> = w.people.alive_ids().filter(|p| w.people.employment[p.idx()].is_employed()).map(|p| w.people.income[p.idx()].dollars()).collect(); a.sort_by(f64::total_cmp); let n=a.len(); println!("   worker income p10 {:.0} p50 {:.0} p90 {:.0}", a[n/10], a[n/2], a[n*9/10]); }
    { let v: Vec<f32> = w.people.alive_ids().filter(|p| w.people.age_years(*p, w.month())>=18).map(|p| w.people.risk_score[p.idx()]).collect(); let m = v.iter().sum::<f32>()/v.len() as f32; let mx = v.iter().cloned().fold(0.0,f32::max); println!("   risk_score mean {m:.2} max {mx:.2}");
      let c: Vec<u8> = w.people.alive_ids().map(|p| w.people.risk_class[p.idx()]).collect(); let mut h=[0u32;12]; for x in c { h[(x as usize).min(11)]+=1; } println!("   risk_class hist {h:?}"); }
    let e = &w.market.employers;
    let offering = e.iter().filter(|x| x.offers_coverage()).count();
    println!("employers {} offering {} products {}", e.len(), offering, w.market.coverage.products().len());
    let _ = Month(0);
}
