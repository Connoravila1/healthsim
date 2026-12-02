"""Score saved one-year predictions only after simulation. Uses Python 3.11+."""
import argparse
import csv
import json
import statistics
import tomllib
from pathlib import Path

METRICS = {
    "derived:community_hospitals": "Community hospitals (facilities)",
    "derived:community_hospital_system_share": "Hospitals in a system",
    "uninsured_rate": "Uninsured",
    "derived:coverage_share_employer": "Employer coverage",
    "derived:coverage_share_direct_purchase": "Direct purchase",
    "derived:coverage_share_medicaid": "Medicaid coverage",
    "derived:coverage_share_medicare": "Medicare coverage",
    "derived:nhe_per_capita_usd": "National health spending per person",
    "derived:phc_out_of_pocket_per_capita_usd": "Out-of-pocket care spending per person",
    "derived:phc_medicare_per_capita_usd": "Medicare care spending per person",
    "derived:phc_medicaid_per_capita_usd": "Medicaid care spending per person",
    "derived:age_adjusted_death_rate_per_100k": "Age-adjusted mortality",
    "derived:service_per_capita_usd_dental": "Dental spending per person",
    "derived:service_per_capita_usd_home_health": "Home health spending per person",
}
CASES = ("unchanged", "policy", "outlook", "supplied")


def score(directory, panel):
    series = {s["metric"]: s for s in panel["series"]}
    details = []
    origins = set()
    for path in sorted(directory.glob("annual-*.json")):
        run = json.loads(path.read_text())
        origin, year = run["origin"], run["year"]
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
                opening = series[key]["values"].get(str(origin))
                if row["origin_observed"] != opening or row["unit"] != series[key]["unit"]:
                    raise ValueError(f"forecast observations differ from scoring panel for {key} in {origin}")
                r = dict(origin=origin, year=year, case=case, metric=key, unit=row["unit"],
                         effective_people=run["people"], seeds=run["runs"], observed=observed,
                         anchor_year=row["anchor_year"], anchor_value=row["anchor_value"],
                         carry_forward=row["carry_forward"], trend=row["historical_trend"], drift_weight=row["drift_weight"])
                for label in ("prediction", "raw", "anchored_structural", "scenario_effect"):
                    stat = row[label]
                    if stat and stat["n"] != run["runs"]:
                        raise ValueError(f"incomplete seed samples in {path}")
                    r[label] = stat["mean"] if stat else None
                r["seed_min"] = row["prediction"]["min"] if row["prediction"] else None
                r["seed_max"] = row["prediction"]["max"] if row["prediction"] else None
                details.append(r)
    if not origins:
        raise ValueError("no annual forecast files")
    return details, sorted(origins)


def report(details, origins):
    lines = ["# One-year US health forecasts", "",
             f"Forecast origins {', '.join(map(str, origins))}. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.",
             "", "## Mean absolute error across matched years", "",
             "Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.", "",
             "| Outcome | Years | Carry prior year | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs |",
             "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|"]
    for key in dict.fromkeys(r["metric"] for r in details):
        cases = {c: {r["year"]: r for r in details if r["metric"] == key and r["case"] == c} for c in CASES}
        years = [y for y,r in cases["supplied"].items() if r["anchor_year"] == r["origin"] and
                 all(r[k] is not None for k in ("observed","carry_forward","trend","raw","anchored_structural")) and
                 all(cases[c][y]["prediction"] is not None for c in CASES)]
        scale = 100 if next(iter(cases["supplied"].values()))["unit"] == "fraction" else 1
        def mae(case, col):
            return f'{scale*statistics.mean(abs(cases[case][y][col]-cases[case][y]["observed"]) for y in years):,.2f}' if years else "—"
        vals = [mae("supplied",c) for c in ("carry_forward","trend","raw","anchored_structural")] + [mae(c,"prediction") for c in CASES]
        lines.append(f'| {METRICS.get(key,key)} | {len(years)} | '+" | ".join(vals)+" |")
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
    lines+=["","The detailed file includes forecasts with a missing origin measurement. Those rows advance the latest observed level by the simulated change since that observation, or use the raw simulation if no observation exists in the measured window. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions.csv)"]
    return "\n".join(lines)+"\n"


if __name__ == "__main__":
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("directory", type=Path)
    ap.add_argument("--observations",type=Path,default=Path(__file__).with_name("us.toml"))
    ap.add_argument("--out",type=Path,required=True)
    args=ap.parse_args()
    data,origins=score(args.directory,tomllib.loads(args.observations.read_text()))
    args.out.write_text(report(data,origins))
    with args.out.with_name("predictions.csv").open("w",newline="") as out:
        writer=csv.DictWriter(out,fieldnames=list(data[0]),lineterminator="\n")
        writer.writeheader()
        writer.writerows(data)
