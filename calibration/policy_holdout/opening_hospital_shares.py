"""Compare the first simulated year's facility volumes with pre-origin state filings."""
import argparse
import csv
import json
from pathlib import Path

from county_hospital_starts import RESOURCE
from hospital_filings import monthly_accounts
from observations import source_digest

COUNTIES = {"FRESNO": "06019", "KERN": "06029"}


def compare(source, raw, revision, run):
    with source.open(encoding="utf-8-sig", newline="") as stream:
        reports = [r for r in csv.DictReader(stream) if r["TYPE_CARE"] == "GENERAL" and r["COUNTY"] in COUNTIES]
    counties = {}
    for name, fips in COUNTIES.items():
        observed = {}
        for r in reports:
            if r["COUNTY"] != name:
                continue
            id_ = int(r["FAC_NO"])
            days = int(r["DAY_PER"])
            if id_ in observed or days <= 0 or r["END_DATE"][:4] not in {"2007", "2008"}:
                raise ValueError(f"Invalid opening return for {id_}")
            observed[id_] = {"name": r["FAC_NAME"], "report_end": r["END_DATE"], "days": days,
                             "acute": int(r["DIS_ACUTE"]), "total": int(r["DIS_TOT"])}
        if len(observed) != {"06019": 8, "06029": 9}[fips]:
            raise ValueError(f"Incomplete opening roster for {name}")
        for field in ("acute", "total"):
            per_day = {h: v[field] / v["days"] for h, v in observed.items()}
            for h, v in observed.items():
                v[field + "_share_pct"] = 100 * per_day[h] / sum(per_day.values())

        seeds = []
        for seed in range(3):
            path, = raw.rglob(f"{fips}-{seed}-history.jsonl")
            with path.open() as stream:
                first = json.loads(next(stream))
            if (first["county"], first["year"], first["month"], first["initial_people"], first["seed"], first["path"]) != (
                    fips, 2010, 1, 30_000, seed, "history"):
                raise ValueError(f"Unexpected scenario in {path}")
            named = {}
            accounts = monthly_accounts(path, named, ("admissions",))
            if set(named) != set(observed):
                raise ValueError(f"Opening hospital IDs differ in {path}")
            months = range(2010 * 12, 2011 * 12)
            admissions = {p: sum(v[0] for m, v in values.items() if m in months) for p, values in accounts.items()}
            total = sum(admissions[p] for p in named.values())
            facilities = {}
            for h, p in named.items():
                if months[0] not in accounts[p]:
                    raise ValueError(f"Hospital {h} did not open in January")
                facilities[h] = {"admissions": admissions[p], "months_reporting": sum(m in accounts[p] for m in months),
                                 "share_pct": 100 * admissions[p] / total}
            seeds.append({"seed": seed, "sha256": source_digest(path), "opening_admissions": total,
                          "other_admissions": sum(admissions.values()) - total, "facilities": facilities})
        counties[fips] = {"observed": observed, "simulated": seeds}
    return {"revision": revision, "run": run, "source": "https://data.chhs.ca.gov/datastore/dump/" + RESOURCE,
            "source_sha256": source_digest(source), "counties": counties}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", required=True, type=Path)
    parser.add_argument("--raw", required=True, type=Path)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--run", required=True, type=int)
    args = parser.parse_args()
    print(json.dumps(compare(args.source, args.raw, args.revision, args.run), indent=2, sort_keys=True, allow_nan=False))
