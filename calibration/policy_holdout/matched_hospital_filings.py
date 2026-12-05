"""Compare identified historical hospitals with their own simulated books."""
import argparse
import csv
import json
from datetime import date
from pathlib import Path
from statistics import mean

from hcai_forecast import COUNTIES, LOCAL, PATHS, freeze, ordinal_month
from hospital_filings import YEARS, hospital_rate, monthly_accounts

CONTRASTS = ((2012, 2013), (2013, 2014), (2013, 2018))


def month_label(stamp):
    year, month = divmod(stamp, 12)
    return f"{year:04d}-{month+1:02d}"


def facility_reports(periods, accounts, named):
    reports = {}
    for row in periods:
        facility, year = int(row["facility"]), int(row["year"])
        start, end = (ordinal_month(date.fromisoformat(row[k])) for k in ("start", "end"))
        returns = reports.setdefault(facility, {})
        if end-start != 11 or year in returns:
            raise ValueError(f"Invalid filing schedule for {facility}, {year}")
        provider = named.get(facility)
        months = accounts.get(provider, {})
        missing = [month_label(m) for m in range(start, end+1) if m not in months]
        data = {"provider": provider, "missing_months": missing, "cost_per_discharge": None}
        if missing:
            data["status"] = "no_monthly_filing"
        else:
            values = tuple(map(sum, zip(*(months[m] for m in range(start, end+1)), strict=True)))
            data["annual_totals"] = dict(zip(("gross_cents", "expense_cents", "charity_cents", "debt_cents",
                                              "admissions"), values, strict=True))
            if values[0] <= 0 or values[-1] <= 0:
                data["status"] = "zero_denominator"
            else:
                data.update(status="measured", cost_per_discharge=hospital_rate(values))
        returns[year] = data
    if any(set(returns) != set(YEARS) for returns in reports.values()):
        raise ValueError("Expected all four reports for every registered facility")
    return reports


def county_level(reports):
    eligible = [f for f, annual in reports.items() if all(r["status"] == "measured" for r in annual.values())]
    levels = None
    if len(eligible) == len(reports) and eligible:
        levels = {year: mean(reports[f][year]["cost_per_discharge"] for f in eligible) for year in YEARS}
    return {"eligible": eligible, "required": len(reports), "levels": levels}


def replay(raw, revision, run, people_per_county=30_000):
    validated = freeze(raw, revision, run, people_per_county)
    with (LOCAL / "reporting_periods.csv").open() as stream:
        periods = list(csv.DictReader(stream))
    with (LOCAL.parents[2] / "data/states/county_hospital_openings_2009.csv").open() as stream:
        roster = list(csv.DictReader(stream))
    observed = json.loads((LOCAL / "hospital_results.json").read_text())["rows"]
    reports, inventory, levels, opening = {}, {}, {}, {}
    for seed in range(3):
        levels[seed] = {path: {} for path in PATHS}
        for county, fips in COUNTIES.items():
            schedule = [r for r in periods if r["county"] == county]
            expected = {int(r["facility"]) for r in roster if r["county"] == fips}
            before = None
            for path in PATHS:
                filename = f"{fips}-{seed}-{path}.jsonl"
                file, = raw.rglob(filename)
                named = {}
                accounts = monthly_accounts(file, named)
                if named.keys() - expected:
                    raise ValueError(f"Unrecognized opening hospital in {filename}")
                inventory[filename] = {
                    f: [month_label(min(accounts[named[f]])), month_label(max(accounts[named[f]]))]
                    if f in named else None for f in sorted(expected)}
                areas = {int(r["facility"]): int(r["planning_area"]) for r in roster if r["county"] == fips}
                admissions = dict.fromkeys(areas.values(), 0)
                for f, provider in named.items():
                    admissions[areas[f]] += sum(values[-1] for month, values in accounts[provider].items() if month//12 == 2010)
                opening[filename] = admissions
                pre = {f: {m: v for m, v in accounts[named[f]].items() if m < 2014*12}
                       for f in named}
                if before is not None and pre != before:
                    raise ValueError(f"Named hospital histories diverged before expansion in {county}, seed {seed}")
                before = pre
                reports[filename] = facility_reports(schedule, accounts, named)
                levels[seed][path][county] = county_level(reports[filename])

    comparisons = {}
    for first, last in CONTRASTS:
        period = f"{first}-{last}"
        actual = observed[period]["observed"]
        row = comparisons[period] = {"observed": actual}
        for path in PATHS:
            values = []
            for seed in range(3):
                fresno, kern = (levels[seed][path][county]["levels"] for county in COUNTIES)
                values.append(None if fresno is None or kern is None else
                              (fresno[last]-fresno[first]) - (kern[last]-kern[first]))
            value = mean(values) if None not in values else None
            row[path] = {"seeds": values, "mean": value,
                         "within": None if value is None else abs(value-actual) <= 250,
                         "direction": None if value is None else value*actual > 0}
        row["county_encounter_method"] = {p: validated["contrasts"][p][period]["mean"] for p in PATHS}
    post = [comparisons[f"{a}-{b}"] for a,b in CONTRASTS[1:]]
    beats_zero = None
    passes = None
    if all(r["history"]["mean"] is not None for r in post):
        beats_zero = sum(abs(r["history"]["mean"]-r["observed"]) for r in post) < sum(abs(r["observed"]) for r in post)
        passes = beats_zero and all(r["history"]["within"] and (abs(r["observed"]) <= 250 or
                                     r["history"]["direction"]) for r in post)
    return {"revision": revision, "run": run, "people_per_county": people_per_county, "histories_sha256": validated["histories_sha256"],
            "inventory_sha256": validated["inventory_sha256"], "opening_facility_first_last_month": inventory,
            "opening_2010_admissions_by_area": opening, "filings": reports, "counties": levels, "comparisons": comparisons, "beats_zero": beats_zero,
            "point_gate": passes, "observed_pretrend_within": abs(observed["2012-2013"]["observed"]) <= 250}


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--raw", type=Path, required=True)
    p.add_argument("--revision", required=True)
    p.add_argument("--run", type=int, required=True)
    p.add_argument("--people-per-county", type=int, choices=(30_000, 60_000), default=30_000)
    a = p.parse_args()
    print(json.dumps(replay(a.raw, a.revision, a.run, a.people_per_county), sort_keys=True, indent=2, allow_nan=False))
