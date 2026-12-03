"""Score saved one-year predictions only after simulation. Uses Python 3.11+."""
import argparse
import csv
import json
import math
import statistics
import tomllib
from pathlib import Path

METRICS = {
    "derived:community_hospitals": "Community hospitals (facilities)",
    "derived:community_hospital_operating_loss_share": "Hospitals with operating losses",
    "derived:community_hospital_system_share": "Hospitals in a system",
    "derived:survey_coverage_uninsured": "Uninsured",
    "derived:survey_coverage_employer": "Employer coverage",
    "derived:survey_coverage_direct_purchase": "Direct purchase",
    "derived:survey_coverage_medicaid": "Medicaid coverage",
    "derived:survey_coverage_medicare": "Medicare coverage",
    "derived:nhe_per_capita_usd": "National health spending per person",
    "derived:phc_out_of_pocket_per_capita_usd": "Out-of-pocket care spending per person",
    "derived:phc_medicare_per_capita_usd": "Medicare care spending per person",
    "derived:phc_medicaid_per_capita_usd": "Medicaid care spending per person",
    "derived:age_adjusted_death_rate_per_100k": "Age-adjusted mortality",
    "derived:service_per_capita_usd_dental": "Dental spending per person",
    "derived:service_per_capita_usd_home_health": "Home health spending per person",
}
CASES = ("unchanged", "policy", "outlook", "supplied")


def score(directory, panel, lag=0):
    series = {s["metric"]: s for s in panel["series"]}
    details = []
    origins = set()
    prefix = "annual" if lag == 0 else "lagged"
    for path in sorted(directory.glob(f"{prefix}-*.json")):
        run = json.loads(path.read_text())
        origin, year = run["origin"], run["year"]
        cutoff = run.get("observed_through", origin)
        if cutoff != origin - lag:
            raise ValueError(f"unexpected observation cutoff in {path}")
        if origin in origins or year != origin + 1:
            raise ValueError(f"duplicate or invalid forecast origin in {path}")
        origins.add(origin)
        cases = dict(run["cases"])
        if set(cases) != set(CASES):
            raise ValueError(f"annual scoring requires all four cases in {path}")
        for case in CASES:
            rows = cases[case]
            if {r["metric"] for r in rows} != set(series) or len(rows) != len(series):
                raise ValueError(f"inconsistent metrics in {path}")
            for row in rows:
                key = row["metric"]
                observed = series[key]["values"].get(str(year))
                opening = series[key]["values"].get(str(origin)) if cutoff >= origin else None
                if row["anchor_year"] is not None and row["anchor_year"] > cutoff:
                    raise ValueError(f"observation leakage in {path}")
                if row["origin_observed"] != opening or row["unit"] != series[key]["unit"]:
                    raise ValueError(f"forecast observations differ from scoring panel for {key} in {origin}")
                r = dict(origin=origin, observed_through=cutoff, year=year, case=case, metric=key, unit=row["unit"],
                         effective_people=run["people"], seeds=run["runs"], observed=observed,
                         anchor_year=row["anchor_year"], anchor_value=row["anchor_value"],
                         carry_forward=row["carry_forward"], trend=row["historical_trend"], drift_weight=row["drift_weight"], response_weight=row.get("response_weight", 1.0))
                for label in ("prediction", "raw", "anchored_structural", "scenario_effect", "unshrunk_prediction", "unshrunk_scenario_effect"):
                    stat = row.get(label, row.get(label.removeprefix("unshrunk_")))
                    if stat and stat["n"] != run["runs"]:
                        raise ValueError(f"incomplete seed samples in {path}")
                    r[label] = stat["mean"] if stat else None
                r["seed_min"] = row["prediction"]["min"] if row["prediction"] else None
                r["seed_max"] = row["prediction"]["max"] if row["prediction"] else None
                details.append(r)
    if not origins:
        raise ValueError("no annual forecast files")
    return details, sorted(origins)


def report(details, origins, lag=0):
    lines = ["# One-year US health forecasts", "",
             f"Recorded health outcomes through {'the origin' if lag == 0 else 'the preceding calendar year'}. Forecast origins {', '.join(map(str, origins))}. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.",
             "", "## Mean absolute error across matched years", "",
             "Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.", "",
             "| Outcome | Years | Last observation | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs | All inputs, full paired response |",
             "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"]
    pairs = {case: [0, 0, 0] for case in CASES[1:]}
    for key in dict.fromkeys(r["metric"] for r in details):
        cases = {c: {r["year"]: r for r in details if r["metric"] == key and r["case"] == c} for c in CASES}
        years = [y for y,r in cases["supplied"].items() if r["anchor_year"] == r["observed_through"] and
                 all(r[k] is not None for k in ("observed","carry_forward","trend","raw","anchored_structural")) and
                 all(cases[c][y]["prediction"] is not None for c in CASES)]
        for y in years:
            obs = cases["supplied"][y]["observed"]
            control_error = abs(cases["unchanged"][y]["prediction"] - obs)
            for case, counts in pairs.items():
                error = abs(cases[case][y]["prediction"] - obs)
                if math.isclose(error, control_error, rel_tol=1e-10, abs_tol=1e-10):
                    counts[2] += 1
                elif error < control_error:
                    counts[0] += 1
                else:
                    counts[1] += 1
        scale = 100 if next(iter(cases["supplied"].values()))["unit"] == "fraction" else 1
        def mae(case, col):
            return f'{scale*statistics.mean(abs(cases[case][y][col]-cases[case][y]["observed"]) for y in years):,.2f}' if years else "—"
        vals = [mae("supplied",c) for c in ("carry_forward","trend","raw","anchored_structural")] + [mae(c,"prediction") for c in CASES] + [mae("supplied","unshrunk_prediction")]
        lines.append(f'| {METRICS.get(key,key)} | {len(years)} | '+" | ".join(vals)+" |")
    lines.extend(["", "## Does supplying the policy improve the forecast?", "",
                  "Each cell compares the absolute error with the unchanged-policy case at the same origin, "
                  "for the same outcome and seeds. The policy-only comparison holds the economic outlook fixed. "
                  "Outcomes in the same year can move together. These counts measure predictive value "
                  "against the observed next year and do not identify the causal effect.", "",
                  "| Inputs supplied | Closer to observation | Farther from observation | Tied |",
                  "|---|---:|---:|---:|"])
    labels = {"policy": "Policy only", "outlook": "Policy and unemployment", "supplied": "Policy, economy and shocks"}
    for case, (closer, farther, tied) in pairs.items():
        lines.append(f"| {labels[case]} | {closer} | {farther} | {tied} |")
    lines += ["", "## National health spending and mortality by target year", "",
              "Columns show the observed level followed by the forecast under each input assumption. A year without a major new law still allows existing people, insurers and providers to evolve.", "",
              "| Year | Health spending observed | Unchanged | Policy | Policy and unemployment | All inputs | Mortality observed | Unchanged | Policy | Policy and unemployment | All inputs |",
              "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"]
    for o in origins:
        vals = []
        for key in ("derived:nhe_per_capita_usd","derived:age_adjusted_death_rate_per_100k"):
            rows={r["case"]:r for r in details if r["origin"]==o and r["metric"]==key}
            if not rows: vals.extend(["—"]*(len(CASES)+1)); continue
            vs=[rows["supplied"]["observed"]]+[rows[c]["prediction"] for c in CASES]
            vals.extend(f"{v:,.1f}" if v is not None else "—" for v in vs)
        lines.append(f"| {o+1} | "+" | ".join(vals)+" |")
    lines+=["","The headline table requires a measured anchor in the last allowed observation year. The detailed file also includes forecasts missing that measurement. Those rows advance the latest observation using the estimated trend and changes in the simulation. They use the raw simulation when no earlier observation is available. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions.csv)"]
    return "\n".join(lines)+"\n"


if __name__ == "__main__":
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("directory", type=Path)
    ap.add_argument("--observations",type=Path,default=Path(__file__).with_name("us.toml"))
    ap.add_argument("--out",type=Path,required=True)
    ap.add_argument("--lag", type=int, choices=(0, 1), default=0)
    ap.add_argument("--expected-origins", nargs=2, type=int, metavar=("FIRST", "LAST"))
    args=ap.parse_args()
    data,origins=score(args.directory,tomllib.loads(args.observations.read_text()), args.lag)
    if args.expected_origins and origins != list(range(args.expected_origins[0], args.expected_origins[1]+1)):
        raise ValueError(f"incomplete forecast origin panel: {origins}")
    filesuffix = "-lagged" if args.lag else ""
    content = report(data,origins,args.lag).replace("(predictions.csv)", f"(predictions{filesuffix}.csv)")
    args.out.write_text(content)
    with args.out.with_name(f"predictions{filesuffix}.csv").open("w",newline="") as out:
        writer=csv.DictWriter(out,fieldnames=list(data[0]),lineterminator="\n")
        writer.writeheader()
        writer.writerows(data)
