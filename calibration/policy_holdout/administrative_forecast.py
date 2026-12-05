"""Freeze all registered administrative predictions before retrieving the observation tables."""
import argparse
import csv
import json
import re
from pathlib import Path
from statistics import mean

from matched_hospital_filings import county_level, facility_reports
from hospital_filings import monthly_accounts
from observations import source_digest

STUDY = Path(__file__).resolve().parent / "administrative"
COUNTIES = {"06099": "Stanislaus", "06077": "San Joaquin"}
STATES = ("OR", "WA")
STARTS = {"without-expansion": (2014, 1), "without-credits": (2021, 4), "without-unwinding": (2023, 4)}


def read(raw, market, seed, path):
    file, = raw.rglob(f"{market}-{seed}-{path}.jsonl")
    county = market in COUNTIES
    years = range(2010, 2020) if county else range(2017, 2024)
    rows = {}
    previous_roll = None
    for line in file.open():
        r = json.loads(line)
        if (r["state"], r.get("county"), r["initial_people"], r["seed"], r["path"]) != (
                "CA" if county else market, market if county else None, 30_000 if county else 100_000, seed, path):
            raise ValueError(f"Misidentified scenario in {file}")
        stamp = r["year"], r["month"]
        a = r["administrative"]
        if stamp in rows or any(not isinstance(v, int) or v < 0 for v in a.values()):
            raise ValueError(f"Invalid record at {stamp} in {file}")
        if (a["exchange_lives"] < a["exchange_assisted_lives"] or a["exchange_gross_cents"] < a["exchange_credit_cents"]
                or a["low_income_uninsured"] > a["low_income_adults"]):
            raise ValueError(f"Inconsistent accounts at {stamp} in {file}")
        flows = ("medicaid_first_observed_entries", "medicaid_repeat_entries", "medicaid_living_exits", "medicaid_deaths")
        if any(k in a for k in flows):
            entries, returns, exits, deaths = (a[k] for k in flows)
            if previous_roll is None:
                if any((entries, returns, exits, deaths)):
                    raise ValueError(f"Opening roll counted as transitions in {file}")
            elif a["medicaid_lives"] != previous_roll + entries + returns - exits - deaths:
                raise ValueError(f"Monthly enrollment does not reconcile at {stamp} in {file}")
        previous_roll = a["medicaid_lives"]
        rows[stamp] = r
    if list(rows) != [(y, m) for y in years for m in range(1, 13)]:
        raise ValueError(f"Incomplete or unordered monthly history in {file}")
    return file, rows


def levels(file, rows, market, inventory):
    if market in COUNTIES:
        named = {}
        accounts = monthly_accounts(file, named)
        filings = facility_reports([r for r in inventory if r["county"] == COUNTIES[market]], accounts, named)
        matched = county_level(filings)
        annual = {}
        for y in (2010, 2012, 2013, 2014, 2018):
            months = [rows[y, m]["administrative"] for m in range(1, 13)]
            counts = {k: sum(a[k] for a in months) for k in months[0] if k.startswith(("low_income", "uninsured_noninstitutional"))}
            if counts["low_income_adults"] <= 0:
                raise ValueError(f"No eligible adults in {market} in {y}")
            annual[y] = {**counts, "uninsured": 100 * counts["low_income_uninsured"] / counts["low_income_adults"],
                         "hospital": None if not matched["levels"] else matched["levels"].get(y)}
        return {"annual": annual, "filings": filings, "matched": matched}
    return {f"{y}-{m:02}": rows[y, m]["administrative"] for y,m in
            [(2018,2),(2020,2),(2022,2),(2022,3),(2022,6),(2022,12),(2023,3),(2023,6),(2023,12)]}


def state_change(cells, metric, before, after):
    a, b = cells[before], cells[after]
    if metric == "enrollment":
        return 100*(b["medicaid_lives"]/a["medicaid_lives"]-1) if a["medicaid_lives"] else None
    def value(c):
        return c["exchange_credit_cents"]/100 / c["exchange_lives"] if metric == "credits_per_life" else 100*c["exchange_assisted_lives"]/c["exchange_lives"]
    return value(b)-value(a) if a["exchange_lives"] and b["exchange_lives"] else None


def county_change(cells, metric, before, after):
    values = []
    for fips in COUNTIES:
        a, b = (cells[fips]["annual"][y][metric] for y in (before, after))
        if a is None or b is None:
            return None
        values.append(b-a)
    return values[0]-values[1]


def forecasts(paths):
    rows = []
    def add(reform, metric, market, after, tol, calc):
        row = {"reform": reform, "metric": metric, "market": market, "after": after, "tolerance": tol}
        for policy in ("history", "without-"+reform):
            seeds = [calc(paths[i][policy]) for i in range(3)]
            row[policy] = {"seeds": seeds, "mean": mean(seeds) if None not in seeds else None}
        rows.append(row)
    for y in (2014, 2018):
        for metric, tol in (("uninsured", 2), ("hospital", 250)):
            add("expansion", metric, "06099-06077", str(y), tol, lambda s: county_change(s, metric, 2013, y))
    for market in STATES:
        for metric, tol in (("credits_per_life", 25), ("assisted_share", 2)):
            add("credits", metric, market, "2022-02", tol, lambda s: state_change(s[market], metric, "2020-02", "2022-02"))
        for end in ("2023-06", "2023-12"):
            add("unwinding", "enrollment", market, end, 2, lambda s: state_change(s[market], "enrollment", "2023-03", end))
    return rows


def freeze(raw, revision, run):
    if not re.fullmatch(r"[0-9a-f]{40}", revision) or run <= 0:
        raise ValueError("Expected an immutable engine revision and a hosted run")
    inventory_file = STUDY / "reporting_periods.csv"
    with inventory_file.open() as f:
        inventory = list(csv.DictReader(f))
    paths, hashes = {}, {}
    for seed in range(3):
        paths[seed] = {}
        for market in [*COUNTIES, *STATES]:
            policies = ["history", "without-expansion"] if market in COUNTIES else ["history", "without-credits", "without-unwinding"]
            for policy in policies:
                file, rows = read(raw, market, seed, policy)
                if policy == "history":
                    reference = rows
                else:
                    for month, row in rows.items():
                        if month >= STARTS[policy]: break
                        if row != {**reference[month], "path": policy}:
                            raise ValueError(f"Paired runs differ before intervention at {market}, {seed}, {month}, {policy}")
                hashes[file.name] = source_digest(file)
                paths[seed].setdefault(policy,{})[market] = levels(file, rows, market, inventory)
    return {"engine": revision, "run": run, "inventory_sha256": source_digest(inventory_file),
            "history_sha256": hashes, "forecasts": forecasts(paths), "source_levels": paths}


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--raw", type=Path, required=True)
    p.add_argument("--revision", required=True)
    p.add_argument("--run", type=int, required=True)
    a = p.parse_args()
    print(json.dumps(freeze(a.raw, a.revision, a.run), indent=2, sort_keys=True, allow_nan=False))
