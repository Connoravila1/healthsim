"""Identify eligible California hospital reporting periods without retrieving financial or discharge data."""
import argparse
import calendar
import csv
import json
import sys
import urllib.parse
from datetime import date, timedelta
from pathlib import Path

from observations import fetch, source_digest


RESOURCES = {
    2012: "3721ee6a-3dbb-48d9-9011-ee116f0d7afe",
    2013: "0e6d1890-ca81-49cf-af9e-4b9f64eecdc2",
    2014: "cea4b41a-5d9d-4898-b0aa-fad2aabbc132",
    2018: "efcd34e6-5718-4457-92fb-786f753cabdf",
}
COUNTIES = ("Fresno", "Kern")
FIELDS = ("FAC_NO", "COUNTY", "BEG_DATE", "END_DATE", "DAY_PER", "TYPE_CARE", "TYPE_HOSP", "DATA_IND")


def periods(year, rows, counties=COUNTIES):
    eligible = {}
    for row in rows:
        if (row["COUNTY"] not in counties or row["TYPE_CARE"] != "General"
                or row["TYPE_HOSP"] != "Comparable" or row["DATA_IND"] != "Audited"):
            continue
        start, end = (date.fromisoformat(row[k][:10]) for k in ("BEG_DATE", "END_DATE"))
        if (end - start).days + 1 != int(row["DAY_PER"]) or end.year != year:
            raise ValueError(f"Inconsistent hospital reporting dates in {year}")
        if start.day != 1 or end.day != calendar.monthrange(end.year, end.month)[1]:
            continue
        next_month = end + timedelta(days=1)
        if next_month.replace(year=next_month.year - 1) != start:
            continue
        key = row["COUNTY"], int(row["FAC_NO"])
        if key in eligible:
            raise ValueError(f"Duplicate full-year report for {key} in {year}")
        eligible[key] = (start, end)
    return eligible


def inventory(cache, counties=COUNTIES):
    reports, digests = {}, {}
    for year, resource in RESOURCES.items():
        query = urllib.parse.urlencode({"resource_id": resource, "fields": ",".join(FIELDS),
                                        "sort": "_id", "limit": 1000})
        path = fetch("https://data.chhs.ca.gov/api/3/action/datastore_search?" + query, cache)
        response = json.loads(path.read_bytes())
        if not response["success"]:
            raise ValueError(f"HCAI archive query failed for {year}")
        data = response["result"]
        if len(data["records"]) != data["total"] or any(set(r) != set(FIELDS) for r in data["records"]):
            raise ValueError(f"Incomplete or unexpected inventory in {year}")
        reports[year] = periods(year, data["records"], counties)
        digests[year] = source_digest(path)
    common = set.intersection(*(set(v) for v in reports.values()))
    if {county for county, _ in common} != set(counties):
        raise ValueError("Missing a comparison county in the balanced hospital panel")
    for county, facility in sorted(common):
        for year, table in reports.items():
            yield (county, facility, year, *table[county, facility], RESOURCES[year], digests[year])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--counties", nargs=2, default=COUNTIES)
    args = parser.parse_args()
    args.cache.mkdir(parents=True, exist_ok=True)
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("county", "facility", "year", "start", "end", "resource_id", "inventory_sha256"))
    writer.writerows(inventory(args.cache, args.counties))
