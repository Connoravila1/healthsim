"""Scale observed monthly model participation in two early county rollout scenarios."""
import argparse
import csv
import json
import sys
from pathlib import Path

from administrative_forecast import COUNTIES
from observations import source_digest


def extract(raw):
    county_file = Path(__file__).resolve().parents[2] / "data/states/county_markets.csv"
    with county_file.open() as f:
        populations = {r["county_fips"]: int(r["population_estimate_2008"]) for r in csv.DictReader(f)}
    expected = [(y, m) for y in range(2010, 2014) for m in range(1, 13)]
    result = []
    for market in COUNTIES:
        for seed in range(3):
            path, = raw.rglob(f"{market}-{seed}-history.jsonl")
            with path.open() as stream:
                rows = [json.loads(line) for line in stream]
            if [(r["year"], r["month"]) for r in rows] != expected:
                raise ValueError(f"Incomplete monthly history in {path}")
            digest = source_digest(path)
            for r in rows:
                if (r["state"], r["county"], r["seed"], r["path"], r["initial_people"]) != ("CA", market, seed, "history", 30000):
                    raise ValueError(f"Unexpected scenario in {path}")
                admin = r["administrative"]
                n = admin["medicaid_county_waiver_only"]
                if not 0 <= n <= admin["medicaid_lives"]:
                    raise ValueError(f"Inconsistent coverage count in {path}")
                result.append({"county": market, "seed": seed, "year": r["year"], "month": r["month"],
                               "participants": n, "initial_people": r["initial_people"], "origin_residents": populations[market],
                               "county_estimate": round(n * populations[market] / r["initial_people"], 2), "trajectory_sha256": digest})
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("raw", type=Path)
    rows = extract(parser.parse_args().raw)
    out = csv.DictWriter(sys.stdout, fieldnames=rows[0], lineterminator="\n")
    out.writeheader()
    out.writerows(rows)
