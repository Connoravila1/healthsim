"""Extract plant expenses from California's complete fiscal-year hospital reports."""
import argparse
import time
import csv
import json
import re
import xml.etree.ElementTree as ET
from datetime import date, datetime, timedelta
from decimal import Decimal
from pathlib import Path
from statistics import median
from zipfile import ZipFile

from observations import fetch, source_digest

ROOT = Path(__file__).resolve().parent
BASE = "https://data.chhs.ca.gov/dataset/73f46925-ec89-4ba8-b2d4-c8e371a7776b/resource/"
FILES = {
    "opening": "6641c27f-0ab2-454b-a661-6770f4ff0003/download/fy-2007-2008-33hospitaldata.xlsx",
    "2010-11": "9a53f5e5-57cc-47c0-981c-f86733a98ebc/download/fy-2010-2011-36hospitaladr51612.xlsx",
    "2011-12": "daee4914-66f2-45de-8b7d-d50744c36a3e/download/fy-2011-2012-37hospitaldata.xlsx",
}
NS = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
ACCOUNTS = {(8, 1, 200): "operating_expense", (18, 7, 365): "depreciation", (18, 8, 365): "leases"}
for line, center in [(125, "plant_operation"), (130, "plant_maintenance")]:
    for c, name in [(1, "wages"), (2, "benefits"), (3, "reclassified_compensation"), (4, "fees"),
                    (5, "supplies"), (6, "purchased"), (7, "depreciation"), (8, "leases"), (9, "other"), (10, "total")]:
        ACCOUNTS[18, c, line] = center + "_" + name


def cell_value(cell, strings):
    v = cell.findtext(NS + "v")
    if v is None:
        return None
    return strings[int(v)] if cell.get("t") == "s" else v


def period_end(value):
    try:
        return (date(1899, 12, 30) + timedelta(days=int(float(value)))).isoformat()
    except ValueError:
        for fmt in ("%Y-%m-%d", "%m/%d/%Y", "%m/%d/%y"):
            try:
                return datetime.strptime(value, fmt).date().isoformat()
            except ValueError:
                pass
        raise ValueError(f"Unknown closing date {value!r}")


def integer(value):
    if value is None:
        return None
    value = Decimal(value)
    if value != int(value):
        raise ValueError(f"Expected whole dollars or an integer field, got {value}")
    return int(value)


def read_sheet(sheet, strings, ids, published):
    headers, selected, results = {}, {}, []
    for _, row in ET.iterparse(sheet, events=("end",)):
        if row.tag != NS + "row":
            continue
        n = int(row.get("r"))
        cells = row.findall(NS + "c")
        if n <= 3:
            for cell in cells:
                col = re.match("[A-Z]+", cell.get("r")).group()
                if col in ("A", "B"):
                    continue
                v = cell_value(cell, strings)
                if v is not None:
                    headers.setdefault(col, []).append(v)
            if n == 3:
                for col, raw in headers.items():
                    if len(raw) == 3 and Decimal(raw[0]) in (18, 8):
                        code = tuple(integer(v) for v in raw)
                        if code in ACCOUNTS:
                            selected[col] = ACCOUNTS[code]
                if not selected:
                    return []  # cost-allocation worksheet
                if set(selected.values()) != set(ACCOUNTS.values()) or len(selected) != len(ACCOUNTS):
                    raise ValueError(f"Incomplete or repeated expense columns: {selected}")
        elif n >= 5 and cells:
            rowref = {re.match("[A-Z]+", c.get("r")).group():c for c in cells}
            if "A" in rowref and (raw_id := cell_value(rowref["A"], strings)) and raw_id.isdigit() and int(raw_id) in ids:
                facility, end = int(raw_id), period_end(cell_value(rowref["B"], strings))
                if published is None or (facility, end) in published:
                    accounts = {key:integer(cell_value(rowref[col], strings)) if col in rowref else None for col,key in selected.items()}
                    if published is not None:
                        o = published[facility, end]
                        for k, ref in [("operating_expense",o["TOT_OP_EXP"]),("depreciation",o["expense_components"]["EXP_DEPRE"]),
                                       ("leases",o["expense_components"]["EXP_LEASES"])]:
                            if (accounts[k] or 0) != (ref or 0):
                                raise ValueError(f"Control total differs at {facility} {end} {k}: {accounts[k]} != {ref}")
                    results.append({"facility":facility, "end":end, "accounts":accounts})
        row.clear()
    return results


def extract(cache):
    roster = ROOT.parents[1] / "data/states/county_hospital_openings_2009.csv"
    ids = {int(r["facility"]) for r in csv.DictReader(roster.open())}
    audit = json.loads((ROOT / "development/hospital_components_14886ae.json").read_text())
    published = {(int(f), r["end"]):r["observed"] for f, reports in audit["facilities"].items() for r in reports}
    result, hashes, vintage = {}, {}, {}
    for batch, suffix in FILES.items():
        file = cache / Path(suffix).name
        if not file.exists():
            # The catalog redirects to a short-lived signed download. An old cached
            # redirect can outlive that URL; keep the canonical URL in provenance.
            fetched = fetch(f"{BASE}{suffix}?download={time.time_ns()}", cache)
            fetched.replace(file)
        hashes[BASE + suffix] = source_digest(file)
        rows = []
        with ZipFile(file) as archive:
            properties = ET.fromstring(archive.read("docProps/core.xml"))
            vintage[batch] = {e.tag.split("}")[-1]: e.text for e in properties
                              if e.tag.split("}")[-1] in ("created", "modified", "description")}
            strings = ["".join(e.itertext()) for e in ET.fromstring(archive.read("xl/sharedStrings.xml"))]
            for sheet in sorted(n for n in archive.namelist() if re.fullmatch(r"xl/worksheets/sheet\d+\.xml", n)):
                with archive.open(sheet) as stream:
                    rows.extend(read_sheet(stream, strings, ids, None if batch == "opening" else published))
        result[batch] = sorted(rows, key=lambda r:(r["facility"],r["end"]))
    opening_ids = [r["facility"] for r in result["opening"]]
    later = [(r["facility"],r["end"]) for batch in ("2010-11","2011-12") for r in result[batch]]
    if len(set(opening_ids)) != len(opening_ids) or set(opening_ids) != ids:
        raise ValueError(f"Opening coverage mismatch: {opening_ids}")
    if len(later) != len(published) or set(later) != set(published):
        raise ValueError(f"Matched 2011 filing mismatch: {later}")
    return {"resources_sha256": hashes, "archive_metadata": vintage, "filings": result}


def compare(filings_file, model_file):
    filings = json.loads(filings_file.read_text())
    model = json.loads(model_file.read_text())
    later = {(r["facility"], r["end"]): r["accounts"] for b in ("2010-11", "2011-12") for r in filings["filings"][b]}
    matched = [[], [], []]
    for facility, periods in model["facilities"].items():
        for r in periods:
            obs = r["observed"]
            if not r["twelve_complete_months"] or not obs["TOT_OP_EXP"] or not obs["DIS_TOT"]:
                continue
            a = later[int(facility), r["end"]]
            if a["operating_expense"] != obs["TOT_OP_EXP"]:
                raise ValueError(f"Changed observed expense at {facility}, {r['end']}")
            rent = (a["depreciation"] or 0) + (a["leases"] or 0)
            payroll, nonpayroll = 0, 0
            for center in ("plant_operation_", "plant_maintenance_"):
                wages = sum(a[center + key] or 0 for key in ("wages", "benefits", "reclassified_compensation"))
                operating = sum(a[center + key] or 0 for key in ("fees", "supplies", "purchased", "other"))
                capital = (a[center + "depreciation"] or 0) + (a[center + "leases"] or 0)
                if wages + operating + capital != (a[center + "total"] or 0):
                    raise ValueError(f"Unreconciled plant expenses at {facility}, {center}")
                payroll += wages
                nonpayroll += operating
            if len(r["simulated"]) != len(matched):
                raise ValueError("Expected three registered seeds")
            for group, sim in zip(matched, r["simulated"], strict=True):
                if not sim.get("admissions") or sim.get("missing_months"):
                    continue
                price = sim["expense_components"]["capital"] / sim["admissions"]
                comparable = (rent + nonpayroll) / obs["DIS_TOT"]
                group.append({"facility": facility, "end": r["end"], "modeled": price,
                              "depreciation_and_leases": rent / obs["DIS_TOT"],
                              "plus_nonpayroll_plant": comparable,
                              "including_plant_payroll": comparable + payroll / obs["DIS_TOT"]})
    return {"engine": model["engine"], "run": model["run"], "model_sha256": source_digest(model_file),
            "filings_sha256": source_digest(filings_file), "matched": matched,
            "medians_per_discharge": [{k: median(r[k] for r in g) for k in
                ("modeled", "depreciation_and_leases", "plus_nonpayroll_plant", "including_plant_payroll")} if g else None
                for g in matched]}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group(required=True)
    modes.add_argument("--cache", type=Path, help="Extract expense accounts from the complete official workbooks")
    modes.add_argument("--compare", type=Path, metavar="MODEL", help="Match model and recorded expenses per discharge")
    parser.add_argument("--filings", type=Path, default=ROOT / "development/hospital_plant_filings.json")
    args = parser.parse_args()
    if args.cache:
        args.cache.mkdir(parents=True, exist_ok=True)
        result = extract(args.cache)
    else:
        result = compare(args.filings, args.compare)
    print(json.dumps(result, indent=2, sort_keys=True, allow_nan=False))
