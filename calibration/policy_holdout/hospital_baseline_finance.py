"""Compare hospital financial accounts before the Fresno–Kern Medicaid expansions."""
import argparse
import calendar
import csv
import json
import urllib.parse
from datetime import date
from pathlib import Path

from hcai_forecast import ordinal_month
from hospital_filings import monthly_accounts
from observations import fetch, source_digest

ROOT = Path(__file__).resolve().parent
RESOURCE = "f71cccc9-5927-4b1c-b9b5-ed4057014299"
FIELDS = ("FAC_NO", "FAC_NAME", "BEG_DATE", "END_DATE", "DAY_PER", "DATA_IND", "DIS_TOT",
          "NET_PT_REV", "TOT_OP_EXP", "OTH_OP_REV", "NET_FRM_OP")
ACCOUNTS = ("admissions", "patient_revenue", "operating_expense")


def measures(discharges, net_revenue, expenses):
    if not discharges or not expenses or net_revenue is None:
        return None
    return {"net_patient_revenue_per_discharge": net_revenue / discharges,
            "expense_per_discharge": expenses / discharges,
            "net_patient_revenue_less_cost_pct_of_cost": 100 * (net_revenue / expenses - 1)}


def audit(raw, cache, revision, run):
    roster = ROOT.parents[1] / "data/states/county_hospital_openings_2009.csv"
    names = {int(r["facility"]): r["county"] for r in csv.DictReader(roster.open()) if r["county"] in ("06019","06029")}
    query = urllib.parse.urlencode({"resource_id": RESOURCE, "fields": ",".join(FIELDS),
                                    "filters":json.dumps({"FAC_NO": sorted(names)}), "sort":"_id", "limit":1000})
    url = "https://data.chhs.ca.gov/api/3/action/datastore_search?" + query
    source = fetch(url, cache)
    data = json.loads(source.read_text())["result"]
    if data["total"] != len(data["records"]):
        raise ValueError("Incomplete HCAI extract")
    paths, raw_hash = {}, {}
    for county in sorted(set(names.values())):
        for seed in range(3):
            file, = raw.rglob(f"{county}-{seed}-history.jsonl")
            raw_hash[file.name] = source_digest(file)
            ids = {}
            accounts = monthly_accounts(file, ids, ACCOUNTS)
            subsidy = {}
            for row in map(json.loads, file.open()):
                stamp = 12 * row["year"] + row["month"] - 1
                for b in row["hospital_filings"]:
                    subsidy[b["id"], stamp] = b["subsidy_received"]
            paths[county, seed] = ids, accounts, subsidy
    reports = {f: [] for f in names}
    for r in data["records"]:
        f = int(r["FAC_NO"])
        start, end = (date.fromisoformat(r[k][:10]) for k in ("BEG_DATE", "END_DATE"))
        if end.year != 2011 or (end-start).days + 1 != r["DAY_PER"]:
            raise ValueError(f"Incorrect reporting dates for {f}")
        lo, hi = ordinal_month(start), ordinal_month(end)
        full = start.day == 1 and end.day == calendar.monthrange(end.year, end.month)[1] and hi-lo == 11
        if any(p["start"] == start.isoformat() and p["end"] == end.isoformat() for p in reports[f]):
            raise ValueError(f"Duplicate filing for {f}")
        historical = {k:r[k] for k in ("DIS_TOT","NET_PT_REV","TOT_OP_EXP","OTH_OP_REV","NET_FRM_OP")}
        if full:
            historical["measures"] = measures(r["DIS_TOT"],r["NET_PT_REV"],r["TOT_OP_EXP"])
        models = []
        for seed in range(3):
            ids, accounts, subsidy = paths[names[f],seed]
            provider = ids.get(f)
            months = accounts.get(provider,{})
            window = range(lo,hi+1)
            missing = [m for m in window if m not in months]
            if missing or not full:
                models.append({"measures":None, "missing_months":[f"{m//12}-{m%12+1:02}" for m in missing]})
                continue
            n, patient, expense = map(sum,zip(*(months[m] for m in window),strict=True))
            models.append({"admissions":n, "patient_revenue":patient/100, "expenses":expense/100,
                           "operating_support":sum(subsidy[provider,m] for m in window)/100,
                           "measures":measures(n,patient/100,expense/100)})
        reports[f].append({"county":names[f], "name":r["FAC_NAME"], "start":start.isoformat(), "end":end.isoformat(),
                           "data_indicator":r["DATA_IND"], "twelve_complete_months":full,
                           "observed":historical, "simulated":models})
    return {"engine":revision, "run":run,
            "source_url":url, "source_sha256":source_digest(source), "trajectory_sha256":raw_hash,
            "facilities":reports}


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--raw", type=Path, required=True)
    p.add_argument("--cache", type=Path, required=True)
    p.add_argument("--revision", required=True)
    p.add_argument("--run", required=True, type=int)
    a = p.parse_args()
    a.cache.mkdir(parents=True, exist_ok=True)
    print(json.dumps(audit(a.raw, a.cache, a.revision, a.run), indent=2, sort_keys=True, allow_nan=False))
