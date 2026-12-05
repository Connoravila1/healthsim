"""Replay open county comparisons using equally weighted synthetic hospital financial returns."""
import argparse
import csv
import json
from collections import defaultdict
from datetime import date
from pathlib import Path
from statistics import mean

from hcai_forecast import COUNTIES, LOCAL, PATHS, freeze, ordinal_month

FIELDS = ("gross_charges", "operating_expense", "charity", "bad_debt", "admissions")
YEARS = (2012, 2013, 2014, 2018)


def monthly_accounts(path, facility_ids=None, fields=FIELDS):
    provider_facilities = {}
    history = defaultdict(dict)
    previous = {}
    with path.open() as stream:
        for row in map(json.loads, stream):
            stamp = row["year"] * 12 + row["month"] - 1
            current = {}
            for b in row["hospital_filings"]:
                provider = b["id"]
                if provider in current:
                    raise ValueError("Duplicate hospital in a simulated month")
                if facility_ids is not None:
                    facility = b.get("opening_facility")
                    if provider_facilities.setdefault(provider, facility) != facility:
                        raise ValueError(f"Provider {provider} changed its opening facility")
                    if facility is not None and facility_ids.setdefault(facility, provider) != provider:
                        raise ValueError(f"Duplicate opening facility {facility}")
                current[provider] = tuple(b[k] for k in fields)
                prior = None if row["hospital_books_reset"] else previous.get(provider)
                delta = current[provider] if prior is None else tuple(x-y for x,y in zip(current[provider], prior, strict=True))
                if any(x < 0 for x in delta):
                    raise ValueError(f"Hospital accounts went backward for {provider}, {stamp}")
                history[provider][stamp] = delta
            previous = current
    return history


def hospital_rate(report):
    gross, expense, charity, debt, admissions = report
    # Financial amounts are cents. Public appropriations are separate from the
    # state's other operating revenue line. Nonpatient sales are absent in the model.
    return (charity + debt) * expense / gross / admissions / 100


def facility_levels(accounts, periods, restrict_to=None):
    windows = defaultdict(dict)
    for row in periods:
        start, end = (ordinal_month(date.fromisoformat(row[k])) for k in ("start", "end"))
        if end-start != 11:
            raise ValueError("Expected twelve reporting months")
        windows[row["facility"]][int(row["year"])] = range(start, end+1)
    levels = defaultdict(list)
    cohorts = {}
    for real_id, dates in windows.items():
        if set(dates) != set(YEARS):
            raise ValueError("Incomplete reporting schedule")
        rates = defaultdict(list)
        matched = []
        for provider, months in accounts.items():
            if restrict_to is not None and provider not in restrict_to[real_id]:
                continue
            if any(m not in months for span in dates.values() for m in span):
                continue
            reports = {y: tuple(map(sum, zip(*(months[m] for m in span), strict=True))) for y, span in dates.items()}
            if any(values[0] <= 0 or values[-1] <= 0 for values in reports.values()):
                continue
            matched.append(provider)
            for y, values in reports.items():
                rates[y].append(hospital_rate(values))
        if not matched:
            raise ValueError(f"No balanced simulated hospitals for schedule {real_id}")
        cohorts[real_id] = sorted(matched)
        for y, values in rates.items():
            levels[y].append(mean(values))
    return {y: mean(v) for y,v in levels.items()}, cohorts


def replay(raw, revision, run):
    old = freeze(raw, revision, run)
    with (LOCAL / "reporting_periods.csv").open() as stream:
        periods = list(csv.DictReader(stream))
    levels, common_levels, cohorts = {}, {}, {}
    for seed in range(3):
        levels[seed] = {policy: {} for policy in PATHS}
        common_levels[seed] = {policy: {} for policy in PATHS}
        for county, fips in COUNTIES.items():
            accounts = {}
            county_periods = [r for r in periods if r["county"] == county]
            eligible = {}
            for policy in PATHS:
                filename = f"{fips}-{seed}-{policy}.jsonl"
                file, = raw.rglob(filename)
                accounts[policy] = monthly_accounts(file)
                value, cohort = facility_levels(accounts[policy], county_periods)
                levels[seed][policy][county] = value
                eligible[policy] = cohort
                cohorts[filename] = cohort
            # A policy can change whether a synthetic hospital has later admissions.
            # Hold the set of hospitals fixed across arms for a sensitivity comparison.
            common = {r["facility"]: set.intersection(*(set(eligible[p][r["facility"]]) for p in PATHS))
                      for r in county_periods}
            for policy in PATHS:
                common_levels[seed][policy][county], _ = facility_levels(accounts[policy], county_periods, common)
    observed = json.loads((LOCAL / "hospital_results.json").read_text())["rows"]
    scores = {}
    for first, last in [(2012, 2013), (2013, 2014), (2013, 2018)]:
        period = f"{first}-{last}"
        scores[period] = {"observed": observed[period]["observed"]}
        for policy in PATHS:
            values, common_values = [], []
            for seed in range(3):
                fresno, kern = (levels[seed][policy][n] for n in COUNTIES)
                values.append((fresno[last]-fresno[first]) - (kern[last]-kern[first]))
                fresno, kern = (common_levels[seed][policy][n] for n in COUNTIES)
                common_values.append((fresno[last]-fresno[first]) - (kern[last]-kern[first]))
            scores[period][policy] = {"facility_mean": mean(values), "seeds": values,
                                      "common_facilities": mean(common_values), "common_seeds": common_values,
                                      "former_method": old["contrasts"][policy][period]["mean"]}
    return {"revision": revision, "run": run, "histories_sha256": old["histories_sha256"],
            "county_levels": levels, "simulated_cohorts": cohorts, "comparisons": scores}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--raw", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--run", type=int, required=True)
    args = parser.parse_args()
    print(json.dumps(replay(args.raw, args.revision, args.run), sort_keys=True, allow_nan=False, indent=2))
