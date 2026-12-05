"""Score the preregistered local hospital forecasts using only the selected facilities."""
import argparse
import csv
import hashlib
import json
import math
import urllib.parse
import urllib.request
from collections import defaultdict
from pathlib import Path
from statistics import mean

from hcai_forecast import LOCAL
from hcai_inventory import RESOURCES


AMOUNTS = ("CHAR_HB", "CHAR_OTH", "BAD_DEBT", "TOT_OP_EXP", "OTH_OP_REV", "GR_PT_REV", "DIS_TOT")


def facility_rate(amounts):
    if not all(math.isfinite(n) for n in amounts.values()) or amounts["GR_PT_REV"] <= 0 or amounts["DIS_TOT"] <= 0:
        raise ValueError("Invalid gross patient revenue, discharges or financial component")
    ratio = (amounts["TOT_OP_EXP"] - amounts["OTH_OP_REV"]) / amounts["GR_PT_REV"]
    return (amounts["CHAR_HB"] + amounts["CHAR_OTH"] + amounts["BAD_DEBT"]) * ratio / amounts["DIS_TOT"]


def registered_reports(cache, inventory):
    with inventory.open() as stream:
        periods = list(csv.DictReader(stream))
    reports, annual, hashes = [], defaultdict(lambda: defaultdict(list)), {}
    unavailable = []
    for year, resource in RESOURCES.items():
        expected = {(int(x["facility"]), x["start"], x["end"]): x["county"] for x in periods if int(x["year"]) == year}
        fields = ["FAC_NO", "BEG_DATE", "END_DATE", *AMOUNTS]
        query = urllib.parse.urlencode({"resource_id": resource, "fields": ",".join(fields),
                                        "filters": json.dumps({"FAC_NO": sorted(f for f, _, _ in expected)}),
                                        "sort": "_id", "limit": 1000})
        url = "https://data.chhs.ca.gov/api/3/action/datastore_search?" + query
        path = cache / (hashlib.sha256(url.encode()).hexdigest() + ".json")
        if not path.exists():
            with urllib.request.urlopen(url, timeout=90) as response:
                contents = response.read()
            data = json.loads(contents)
            if not data["success"]:
                raise ValueError(f"HCAI query failed in {year}")
            path.write_bytes(contents)
        raw = path.read_bytes()
        result = json.loads(raw)["result"]
        hashes[year] = hashlib.sha256(raw).hexdigest()
        if len(result["records"]) != result["total"]:
            raise ValueError(f"Incomplete archive response for {year}")
        seen = set()
        for r in result["records"]:
            key = int(r["FAC_NO"]), r["BEG_DATE"][:10], r["END_DATE"][:10]
            if key not in expected:
                continue
            if key in seen:
                raise ValueError(f"Duplicate registered facility and period {key}")
            seen.add(key)
            record = {"county": expected[key], "facility": key[0], "year": year, "start": key[1], "end": key[2],
                      "amounts": {k:r[k] for k in AMOUNTS}}
            try:
                amounts = {k: float(r[k]) for k in AMOUNTS}
                record["cost_per_discharge"] = facility_rate(amounts)
                annual[year][expected[key]].append(record["cost_per_discharge"])
            except (ValueError, TypeError) as error:
                unavailable.append({"facility": key[0], "year": year, "reason": str(error),
                                    "missing": [k for k in AMOUNTS if r[k] is None or r[k] == ""]})
            reports.append(record)
        for missing in sorted(expected.keys() - seen):
            unavailable.append({"facility": missing[0], "year": year, "reason": "Missing registered report"})
    result = {"source_sha256": hashes, "reports": reports, "unavailable": unavailable}
    incomplete_years = {r["year"] for r in unavailable}
    levels = {year: {county: mean(values) for county, values in counties.items()}
              for year, counties in annual.items() if year not in incomplete_years}
    return {**result, "levels": levels}


def score(forecast, cache, inventory):
    if forecast["inventory_sha256"] != hashlib.sha256(inventory.read_bytes()).hexdigest():
        raise ValueError("The hospital inventory differs from the frozen forecast")
    result = registered_reports(cache, inventory)
    levels = result["levels"]
    unavailable = result["unavailable"]
    rows = {}
    for before, after in [(2012, 2013), (2013, 2014), (2013, 2018)]:
        period = f"{before}-{after}"
        if before not in levels or after not in levels:
            continue
        observed = ((levels[after]["Fresno"]-levels[before]["Fresno"]) - (levels[after]["Kern"]-levels[before]["Kern"]))
        predicted = forecast["contrasts"]["history"][period]["mean"]
        off = forecast["contrasts"]["without-expansion"][period]["mean"]
        rows[period] = {"observed": observed, "predicted": predicted, "policy_off": off, "error": predicted-observed,
                        "within": abs(predicted-observed) <= 250, "direction": predicted*observed > 0,
                        "trend_prediction": (after-before)*rows["2012-2013"]["observed"] if "2012-2013" in rows else None}
    if unavailable:
        return {**result, "levels": levels, "rows": rows, "status": "unavailable"}
    primary = [rows[k] for k in ("2013-2014", "2013-2018")]
    beats_zero = sum(abs(r["error"]) for r in primary) < sum(abs(r["observed"]) for r in primary)
    passed = beats_zero and all(r["within"] and (abs(r["observed"]) <= 250 or r["direction"]) for r in primary)
    return {**result, "levels": levels, "rows": rows, "beats_zero": beats_zero, "passed": passed,
            "pretrend_within": abs(rows["2012-2013"]["observed"]) <= 250, "status": "scored"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", required=True, type=Path)
    args = parser.parse_args()
    args.cache.mkdir(parents=True, exist_ok=True)
    print(json.dumps(score(json.loads((LOCAL / "forecast.json").read_text()), args.cache, LOCAL / "reporting_periods.csv"),
                     indent=2, sort_keys=True, allow_nan=False))
