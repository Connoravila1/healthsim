use hs_core::care::ServiceLine;
use hs_core::scenario::Scenario;
use hs_sim::*;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(3000);
    let regions: u8 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(20);
    let sc = Scenario { regions, population_size: n, years: 2, warmup_years: 1, runs: 1, start_year: Some(2019), ..Scenario::default() };
    let params = load_params(default_params_dir()).unwrap();
    let mut w = World::new(&sc, &params, 0, &SimOptions::default()).unwrap();
    w.diag = Some(Default::default());
    let mut c = [0.0f64; 3];
    while !w.finished() {
        if w.month().0 % 12 == 11 {
            c[0] += w.ctx.sink.counter("market.nocap.no_offers");
            c[1] += w.ctx.sink.counter("market.nocap.booking");
            c[2] += w.ctx.sink.counter("delivery.refused_no_capacity");
        }
        w.step_month();
    }
    println!("NoCapacity (all years incl. warm-up): no offers {} booking refused {} (delivery counter {})", c[0], c[1], c[2]);
    {
        use hs_market_api::DeliveryView;
        print!("utilization by service (mean over regions):");
        for s in ServiceLine::ALL {
            let u: f64 = (0..regions as u32).map(|r| w.market.delivery.utilization(hs_core::ids::RegionId(r as _), *s) as f64).sum::<f64>() / regions as f64;
            print!(" {}={:.2}", s.slug(), u);
        }
        println!();
    }
    let d = w.diag.clone().unwrap();
    let years = 2.0;
    let pm = [d.person_months[0] as f64, d.person_months[1] as f64];
    println!("person-years: uninsured {:.0} insured {:.0}", pm[0] / 12.0, pm[1] / 12.0);
    println!("{:28} | needs/py (unins ins) | delivered% (unins ins) | $/delivered (unins ins) | units/need | $/py (unins ins) | forgone reasons ins [NotSought Unaff Refused NoCap NotAvail Died]", "service");
    let mut pot = 0.0;
    let mut tot = [0.0f64; 2];
    let mut totn = [0.0f64; 2];
    for (i, s) in ServiceLine::ALL.iter().enumerate() {
        let r = &d.rows[i];
        let f = |k: usize| r[k].needs as f64 / (pm[k] / 12.0).max(1.0);
        let dl = |k: usize| r[k].delivered as f64 / (r[k].needs as f64).max(1.0) * 100.0;
        let pd = |k: usize| r[k].billed_cents as f64 / 100.0 / (r[k].delivered as f64).max(1.0);
        let up = (r[0].base_units + r[1].base_units) / ((r[0].needs + r[1].needs) as f64).max(1.0);
        let dpy = |k: usize| r[k].billed_cents as f64 / 100.0 / (pm[k] / 12.0).max(1.0);
        for k in 0..2 { tot[k] += dpy(k); totn[k] += f(k); }
        let price = if r[1].delivered > 0 { pd(1) } else if r[0].delivered > 0 { pd(0) } else { 0.0 };
        pot += f(1) * price;
        if r[0].needs + r[1].needs == 0 { continue; }
        println!("{:28} | {:6.2} {:6.2} | {:5.0} {:5.0} | {:8.0} {:8.0} | {:5.2} | {:7.0} {:7.0} | {:?}", s.slug(), f(0), f(1), dl(0), dl(1), pd(0), pd(1), up, dpy(0), dpy(1), r[1].forgone);
    }
    println!("TOTAL needs/py {:.1} {:.1}   spend $/py {:.0} {:.0}", totn[0], totn[1], tot[0], tot[1]);
    println!("potential insured spend if every need were delivered at the observed price: ${pot:.0} per person-year");
    let _ = years;
}
