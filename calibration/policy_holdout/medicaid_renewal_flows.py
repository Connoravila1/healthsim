"""Compare month-end Medicaid rolls with reported renewal actions in Oregon and Washington."""
import argparse
import csv
import json
from pathlib import Path

from administrative_forecast import STATES, read
from administrative_observations import MEDICAID
from observations import source_digest

RENEWALS = "https://download.medicaid.gov/data/renewal-dataset-november-2026-release.csv"
DISPOSITIONS = {
    "due": "Beneficiaries with a Renewal Due",
    "renewed": "Beneficiaries Whose Coverage Was Renewed (Total)",
    "terminations": "Beneficiaries Disenrolled at Renewal (Total)",
    "ineligible": "Beneficiaries Determined Ineligible at Renewal",
    "procedural": "Beneficiaries Disenrolled for Procedural Reasons at Renewal",
    "pending": "Beneficiaries with a Pending Renewal",
}
ROLLS = {
    "enrolled": "Total Medicaid and CHIP Enrollment",
    "children": "Medicaid and CHIP Child Enrollment",
    "medicaid_application_eligible": "Individuals Determined Eligible for Medicaid at Application",
    "chip_application_eligible": "Individuals Determined Eligible for CHIP at Application",
}


def cells(path, fields, report_type):
    rows = {}
    with path.open(encoding="utf-8-sig") as stream:
        for r in csv.DictReader(stream):
            month, state = r["Reporting Period"], r["State Abbreviation"]
            if state not in STATES or not "202303" <= month <= "202312":
                continue
            key = (state, month, r[report_type])
            if key in rows:
                raise ValueError(f"Duplicate {key}")
            values, notes = {}, {}
            for k, label in fields.items():
                raw = r[label].strip().replace(",", "")
                values[k] = int(raw) if raw else None
                if r[label + " - footnotes"]:
                    notes[k] = r[label + " - footnotes"]
            rows[key] = {**values, "footnotes": notes}
    return rows


def observed(renewals, enrollment):
    decisions = cells(renewals, DISPOSITIONS, "Original or Updated")
    stocks = cells(enrollment, ROLLS, "Preliminary or Updated")
    result = {}
    for state in STATES:
        result[state] = {}
        for m in range(3, 13):
            month = f"2023{m:02}"
            d = {k: decisions[state, month, k] for k in ("O", "U")}
            for r in d.values():
                if r["terminations"] is not None and r["procedural"] is not None and r["ineligible"] is not None:
                    if r["terminations"] != r["procedural"] + r["ineligible"]:
                        raise ValueError(f"Renewal dispositions disagree for {state} {month}")
            result[state][month] = {"updated_roll": stocks[state, month, "U"],
                                    "original_decisions": d["O"], "updated_decisions": d["U"]}
    return {"files": {RENEWALS: source_digest(renewals), MEDICAID: source_digest(enrollment)}, "months": result}


def simulated(raw):
    paths, hashes = {}, {}
    for state in STATES:
        for seed in range(3):
            for policy in ("history", "without-unwinding"):
                f, reports = read(raw, state, seed, policy)
                hashes[f.name] = source_digest(f)
                months = {}
                for m in range(3, 13):
                    a = reports[2023, m]["administrative"]
                    months[f"2023{m:02}"] = {k: a[k] for k in ("medicaid_lives", "medicaid_first_observed_entries",
                        "medicaid_repeat_entries", "medicaid_living_exits", "medicaid_deaths")}
                paths.setdefault(state, {}).setdefault(str(seed), {})[policy] = months
    return {"trajectory_sha256": hashes, "months": paths}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="mode", required=True)
    obs = sub.add_parser("observed")
    obs.add_argument("renewals", type=Path)
    obs.add_argument("enrollment", type=Path)
    pred = sub.add_parser("simulated")
    pred.add_argument("raw", type=Path)
    args = parser.parse_args()
    result = observed(args.renewals, args.enrollment) if args.mode == "observed" else simulated(args.raw)
    print(json.dumps(result, indent=2, sort_keys=True, allow_nan=False))
