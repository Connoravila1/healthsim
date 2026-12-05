"""Build starting general-hospital inventories from HCAI's September 2009 release."""
import argparse
import csv
import json
import sys
import urllib.parse
from pathlib import Path

from observations import fetch, source_digest

RESOURCE = "43d9e2f2-a283-425d-8954-6f9cfc6d694b"
COUNTIES = {"FRESNO": "06019", "KERN": "06029"}
FIELDS = ("FAC_NO", "COUNTY", "END_DATE", "TYPE_CNTRL", "TYPE_CARE", "TEACH_RURL", "MCAR_PRO#", "HFPA", "BED_ACUTE")


def inventory(cache):
    query = urllib.parse.urlencode(dict(resource_id=RESOURCE, fields=",".join(FIELDS),
                                        filters=json.dumps({"COUNTY": list(COUNTIES)}), sort="_id", limit=1000))
    path = fetch("https://data.chhs.ca.gov/api/3/action/datastore_search?" + query, cache)
    response = json.loads(path.read_bytes())
    data = response["result"]
    if not response["success"] or len(data["records"]) != data["total"]:
        raise ValueError("Incomplete opening hospital archive")
    records = []
    for row in data["records"]:
        if row["TYPE_CARE"] != "GENERAL":
            continue
        if row["COUNTY"] not in COUNTIES or str(row["END_DATE"])[:4] not in ("2007", "2008"):
            raise ValueError("Unexpected county or fiscal-year inventory")
        number = str(row["MCAR_PRO#"]).strip().replace("-", "")
        if not number.isdigit() or len(number) != 6 or int(row["BED_ACUTE"]) <= 0:
            raise ValueError(f"Missing hospital certification number or beds at {row['FAC_NO']}")
        kind = ("critical_access" if 1300 <= int(number[-4:]) <= 1399 else
                "academic" if row["TEACH_RURL"] == "TEACHING" else "community")
        ownership = {"DISTRICT": "public", "CITY/COUNTY": "public", "INVESTOR": "for_profit", "NON-PROFIT": "nonprofit"}[row["TYPE_CNTRL"]]
        records.append((COUNTIES[row["COUNTY"]], int(row["HFPA"]), int(row["FAC_NO"]), kind, ownership, int(row["BED_ACUTE"])))
    if len({r[2] for r in records}) != len(records) or {r[0] for r in records} != set(COUNTIES.values()):
        raise ValueError("Duplicate or missing county inventory")
    print(f"Source SHA-256 {source_digest(path)}", file=sys.stderr)
    return sorted(records)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--cache", type=Path, required=True)
    a = p.parse_args()
    a.cache.mkdir(parents=True, exist_ok=True)
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(("county", "planning_area", "facility", "type", "ownership", "acute_beds"))
    out.writerows(inventory(a.cache))
