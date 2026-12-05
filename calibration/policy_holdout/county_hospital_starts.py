"""Build starting general-hospital inventories from HCAI's September 2009 release."""
import argparse
import csv
import sys
from pathlib import Path

from observations import fetch, source_digest

RESOURCE = "43d9e2f2-a283-425d-8954-6f9cfc6d694b"
COUNTIES = {"FRESNO": "06019", "KERN": "06029", "SAN JOAQUIN": "06077", "STANISLAUS": "06099"}
NUMERIC = ("FAC_NO", "HFPA", "BED_ACUTE", "DAY_PER", "VIS_ER", "SURG_IP", "SURG_OP", "NAT_BIRTHS", "C_SECTIONS",
           "CASH", "TOT_OP_EXP", "TOT_LTDEBT", "EXP_DEPRE", "EXP_LEASES", "EXP_GEN")


def inventory(cache):
    path = fetch("https://data.chhs.ca.gov/datastore/dump/" + RESOURCE, cache)
    with path.open(encoding="utf-8-sig", newline="") as stream:
        rows = [r for r in csv.DictReader(stream) if r["TYPE_CARE"] == "GENERAL" and r["COUNTY"] in COUNTIES]
    records = []
    for row in rows:
        for key in NUMERIC:
            raw = row[key].strip()
            row[key] = int(raw) if raw else None
        if str(row["END_DATE"])[:4] not in ("2007", "2008"):
            raise ValueError("Unexpected county or fiscal-year inventory")
        number = str(row["MCAR_PRO#"]).strip().replace("-", "")
        if not number.isdigit() or len(number) != 6 or int(row["BED_ACUTE"]) <= 0:
            raise ValueError(f"Missing hospital certification number or beds at {row['FAC_NO']}")
        kind = ("critical_access" if 1300 <= int(number[-4:]) <= 1399 else
                "academic" if row["TEACH_RURL"] == "TEACHING" else "community")
        ownership = {"DISTRICT": "public", "CITY/COUNTY": "public", "INVESTOR": "for_profit", "NON-PROFIT": "nonprofit"}[row["TYPE_CNTRL"]]
        owner = row["OWNER"].strip()
        # Zero expenses indicate the hospital did not file facility-level financials.
        # A reported zero cash balance at a hospital with expenses is meaningful.
        cash = int(row["CASH"]) if row["TOT_OP_EXP"] and row["TOT_OP_EXP"] > 0 else None
        raw_debt = row["TOT_LTDEBT"]
        debt = int(raw_debt) if cash is not None and raw_debt is not None else None
        if debt is not None and (raw_debt != debt or debt < 0):
            raise ValueError(f"Invalid reported long-term debt at {row['FAC_NO']}")
        if not owner or "," in owner or cash is not None and cash < 0:
            raise ValueError(f"Invalid licensee or cash at {row['FAC_NO']}")
        days = int(row["DAY_PER"])
        if days <= 0:
            raise ValueError(f"Invalid financial year at {row['FAC_NO']}")
        volumes = [row[k] for k in ("VIS_ER", "SURG_IP", "SURG_OP", "NAT_BIRTHS", "C_SECTIONS")]
        if any(v is not None and (int(v) != v or v < 0) for v in volumes):
            raise ValueError(f"Invalid opening service tally at {row['FAC_NO']}")
        births = None if None in volumes[-2:] else sum(volumes[-2:])
        plant = [row[k] for k in ("EXP_DEPRE", "EXP_LEASES", "EXP_GEN")]
        if cash is None or any(v is None for v in plant):
            plant = [None, None, None]
        elif any(v != int(v) or v < 0 for v in plant):
            raise ValueError(f"Invalid reported opening plant expenses at {row['FAC_NO']}")
        else:
            plant = list(map(int, plant))
        records.append((COUNTIES[row["COUNTY"]], int(row["HFPA"]), int(row["FAC_NO"]), kind, ownership, int(row["BED_ACUTE"]), owner, cash,
                        days, *volumes[:3], births, debt, *plant))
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
    out.writerow(("county", "planning_area", "facility", "type", "ownership", "acute_beds", "licensee", "cash_usd",
                  "report_days", "emergency_visits", "inpatient_surgeries", "outpatient_surgeries", "births", "long_term_debt_usd",
                  "depreciation_usd", "leases_usd", "general_services_usd"))
    out.writerows(inventory(a.cache))
