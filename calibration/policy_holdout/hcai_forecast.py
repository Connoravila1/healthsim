"""Freeze county market predictions over the registered hospital financial reporting periods."""
import argparse
import csv
import hashlib
import json
import math
import re
from collections import defaultdict
from datetime import date
from pathlib import Path
from statistics import mean


LOCAL = Path(__file__).resolve().parent / "local"
COUNTIES = {"Fresno": "06019", "Kern": "06029"}
PATHS = ("history", "without-expansion")


def ordinal_month(day):
    return 12 * day.year + day.month - 1


def history(path, county, seed, policy, people_per_county):
    raw = path.read_bytes()
    months = {}
    for line in raw.splitlines():
        row = json.loads(line)
        stamp = row["year"] * 12 + row["month"] - 1
        if (row["county"], row["state"], row["path"], row["seed"], row["initial_people"]) != (county, "CA", policy, seed, people_per_county):
            raise ValueError(f"Wrong scenario in {path}")
        cost, admissions = row["hospital_all_payer_cost"], row["admissions"]
        if (not math.isfinite(cost) or cost < row["hospital_cost"] or row["hospital_cost"] < 0
                or not isinstance(admissions, int) or admissions < 0 or stamp in months):
            raise ValueError(f"Invalid hospital flows or duplicate month in {path}")
        months[stamp] = (cost, admissions)
    if set(months) != set(range(2010 * 12, 2020 * 12)):
        raise ValueError(f"Incomplete county history in {path}")
    return months, hashlib.sha256(raw).hexdigest()


def county_levels(months, periods):
    annual = defaultdict(list)
    for row in periods:
        first, last = (ordinal_month(date.fromisoformat(row[k])) for k in ("start", "end"))
        flows = [months[m] for m in range(first, last + 1)]
        cost, discharges = map(sum, zip(*flows))
        if len(flows) != 12 or discharges <= 0:
            raise ValueError(f"Unmeasurable report for {row['facility']} in {row['year']}")
        annual[int(row["year"])].append(cost / discharges)
    return {year: mean(values) for year, values in annual.items()}


def freeze(raw, revision, run, people_per_county=30_000):
    if not re.fullmatch(r"[0-9a-f]{40}", revision) or run <= 0:
        raise ValueError("Expected an immutable model revision and hosted run ID")
    inventory_file = LOCAL / "reporting_periods.csv"
    with inventory_file.open() as stream:
        inventory = list(csv.DictReader(stream))
    levels, hashes, contrasts = {}, {}, {}
    for seed in range(3):
        levels[seed] = {}
        for name, fips in COUNTIES.items():
            rows = [r for r in inventory if r["county"] == name]
            series = {}
            for policy in PATHS:
                filename = f"{fips}-{seed}-{policy}.jsonl"
                path, = raw.rglob(filename)
                series[policy], hashes[filename] = history(path, fips, seed, policy, people_per_county)
                levels[seed].setdefault(policy, {})[name] = county_levels(series[policy], rows)
            if any(series[PATHS[0]][m] != series[PATHS[1]][m] for m in range(2010*12, 2014*12)):
                raise ValueError(f"Policy paths diverged before statewide expansion in {name}, seed {seed}")
    for policy in PATHS:
        contrasts[policy] = {}
        for first, last in [(2012, 2013), (2013, 2014), (2013, 2018)]:
            values = []
            for seed in range(3):
                fresno, kern = (levels[seed][policy][county] for county in COUNTIES)
                values.append((fresno[last] - fresno[first]) - (kern[last] - kern[first]))
            contrasts[policy][f"{first}-{last}"] = {"mean": mean(values), "seeds": values}
    return {"revision": revision, "run": run, "people_per_county": people_per_county,
            "inventory_sha256": hashlib.sha256(inventory_file.read_bytes()).hexdigest(),
            "histories_sha256": hashes, "county_levels": levels, "contrasts": contrasts}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--raw", required=True, type=Path)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--run", required=True, type=int)
    args = parser.parse_args()
    print(json.dumps(freeze(args.raw, args.revision, args.run), indent=2, sort_keys=True, allow_nan=False))
