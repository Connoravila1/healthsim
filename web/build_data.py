#!/usr/bin/env python3
"""Condense the precomputed results bundle and the calibration reports into web/data/summary.json.

The bundle written by `healthsim-cli bundle` is about 55 MB of JSON, mostly life histories and market events that the
web page does not show. This keeps, for every scenario and run, the yearly headline series and the whole-run group
outcomes, and adds the accuracy figures from the calibration reports. The result is small enough to load at once.

    python3 web/build_data.py [--results crates/hs-app/assets/results] [--out web/data/summary.json]

Standard library only. Money in the bundle is in cents; everything written here is in dollars, shares or rates
per 100,000 people.
"""

import argparse
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Display name, the phrase that completes "What would change for the same people under ...?", and the kind.
SCENARIOS = {
    "baseline_us": ("Current US", "the current US system", "reference"),
    "single_payer": ("Single payer", "single payer", "system"),
    "transition_us_to_single_payer": ("Current US to single payer", "a switch to single payer in year 3", "system"),
    "mandate_subsidy": ("Mandate with subsidies", "an insurance mandate with subsidies", "system"),
    "universal_basic": ("Universal basic", "a universal basic plan", "system"),
    "ucc_flat": ("Universal catastrophic (flat)", "catastrophic coverage with a flat deductible", "system"),
    "ucc_income": ("Universal catastrophic (income-scaled)", "catastrophic coverage scaled to income", "system"),
    "free_market": ("Free market", "a free market", "system"),
    "free_market_no_emtala": ("Free market, no EMTALA", "a free market without EMTALA", "system"),
    "us_2008_crisis": ("2008-style crisis", "a 2008-style financial crisis", "shock"),
    "us_covid": ("COVID-like pandemic", "a COVID-like pandemic", "shock"),
}

PAYERS = ["out_of_pocket", "private_insurance", "public", "charity", "uncompensated"]
WAIT_PRIMARY, WAIT_SPECIALIST = 0, 8  # indices in ServiceLine::ALL (crates/hs-core/src/care.rs)
GROUPS = {
    "age": ["age 0-17", "age 18-34", "age 35-49", "age 50-64", "age 65-74", "age 75+"],
    "income": ["income Q1", "income Q2", "income Q3", "income Q4", "income Q5"],
    "risk": ["low risk", "medium risk", "high risk"],
}


def r(x, nd=4):
    return None if x is None else round(float(x), nd)


def year_series(years):
    out = {k: [] for k in [
        "spend_pc", "uninsured", "underinsured", "forgone_pp", "deaths_100k", "deaths_forgone_100k",
        "dalys_100k", "bankrupt_100k", "debt_pc", "admin_share", "gov_pc", "wait_primary", "wait_specialist",
        "taxes_pc", "premiums_paid_pc", "oop_pc", "total_paid_pc",
    ] + ["payer_" + p for p in PAYERS]}
    for y in years:
        pop = max(y["population"], 1)
        per = lambda v: v / pop * 1e5
        out["spend_pc"].append(r(y["spending_per_capita"] / 100, 1))
        out["uninsured"].append(r(y["uninsured_rate"]))
        out["underinsured"].append(r(y["underinsured_rate"]))
        out["forgone_pp"].append(r(sum(y["forgone_by_urgency"]) / pop, 3))
        out["deaths_100k"].append(r(per(y["deaths_total"]), 2))
        out["deaths_forgone_100k"].append(r(per(y["deaths_attributable_to_forgone_care"]), 2))
        out["dalys_100k"].append(r(per(y["dalys_lost"]), 1))
        out["bankrupt_100k"].append(r(per(y["medical_bankruptcies"]), 2))
        out["debt_pc"].append(r(y["medical_debt_outstanding"] / 100 / pop, 1))
        out["admin_share"].append(r(y["admin_share"]))
        out["gov_pc"].append(r(y.get("government_spending", 0) / 100 / pop, 1))
        # What people pay, as in web/build_sweep.py: health taxes, premiums (private claims plus private insurers'
        # share of administration) and out-of-pocket costs.
        sp = y["spending_by_payer"]
        claims = sp["private_insurance"] + sp["public"]
        private_admin = y["admin_costs"]["insurer_admin"] * (sp["private_insurance"] / claims if claims else 0)
        taxes, prem, oop = y.get("health_taxes", 0) / 100 / pop, (sp["private_insurance"] + private_admin) / 100 / pop, sp["out_of_pocket"] / 100 / pop
        out["taxes_pc"].append(r(taxes, 1))
        out["premiums_paid_pc"].append(r(prem, 1))
        out["oop_pc"].append(r(oop, 1))
        out["total_paid_pc"].append(r(taxes + prem + oop, 1))
        w = y["mean_wait_days_by_service"]
        out["wait_primary"].append(r(w[WAIT_PRIMARY], 2))
        out["wait_specialist"].append(r(w[WAIT_SPECIALIST], 2))
        total = sum(y["spending_by_payer"].values()) or 1
        for p in PAYERS:
            out["payer_" + p].append(r(y["spending_by_payer"][p] / total))
    return out


def group_outcomes(groups):
    by = {g["label"]: g for g in groups}
    out = {}
    for dim, labels in GROUPS.items():
        rows = []
        for lab in labels:
            g = by.get(lab)
            if not g or g["person_months"] <= 0:
                rows.append(None)
                continue
            py = g["person_months"] / 12
            rows.append({
                "people": g["people"],
                "coverage": r(g["coverage_rate"]),
                "deaths_forgone_100k": r(g["deaths_attributable_to_forgone_care"] / py * 1e5, 2),
                "bankrupt_100k": r(g["bankruptcies"] / py * 1e5, 2),
                "forgone_100k": r(g["forgone_episodes"] / py * 1e5, 1),
                "oop_burden": r(g["oop_burden"]),
            })
        out[dim] = rows
    return out


def scenario(path):
    d = json.loads(path.read_text())
    name = d["runs"][0]["scenario_name"] if d["runs"] else path.stem
    label, phrase, kind = SCENARIOS.get(name, (name.replace("_", " ").capitalize(), name.replace("_", " "), "system"))
    desc = re.search(r'^description\s*=\s*"(.*)"\s*$', d.get("scenario", ""), re.M)
    return {
        "name": name, "label": label, "phrase": phrase, "kind": kind,
        "description": desc.group(1) if desc else "",
        "runs": [{
            "run_index": run["run_index"], "seed": str(run["seed"]),
            "years": year_series(run["years"]),
            "groups": group_outcomes(run["groups"]),
        } for run in d["runs"]],
    }


# ---------------------------------------------------------------------------------------------------------------
# Accuracy, from the calibration reports
# ---------------------------------------------------------------------------------------------------------------

ROW = re.compile(r"^\| (\S+) \| (\S+) \| (\d{4}) \| ([^|]+) \| ([^|]+) \| ([^|]+) \| ([^|]*) \| (\S+)")


def report(path):
    text = path.read_text()
    head = re.search(r"(\d+) of (\d+) computed targets pass", text)
    rows = {}
    for line in text.splitlines():
        m = ROW.match(line)
        if not m or m.group(6).strip().startswith("not"):
            continue
        tid, metric, year, target, band, sim, spread, result = (g.strip() for g in m.groups())
        lo, hi = (float(x) for x in band.split(" to "))
        rows[tid] = {"metric": metric, "year": int(year), "target": float(target), "low": lo, "high": hi,
                     "sim": float(sim), "pass": result == "pass"}
    return {"created": re.search(r"report (\S+)", text).group(1), "passed": int(head.group(1)),
            "computed": int(head.group(2)), "rows": rows}


def series(reports, prefix, years):
    pts = []
    for y in years:
        row = next((rep["rows"].get(f"{prefix}_{y}") for rep in reports if f"{prefix}_{y}" in rep["rows"]), None)
        pts.append(None if row is None else {"year": y, "real": row["target"], "model": row["sim"], "pass": row["pass"]})
    return pts


def accuracy():
    cal = ROOT / "calibration"
    snap = report(cal / "report-latest.md")
    fit = report(cal / "aca" / "report-2012-2013.md")
    test = report(cal / "aca" / "report-2014-2019.md")
    years = list(range(2012, 2020))
    return {
        "snapshot_2019": {"created": snap["created"], "passed": snap["passed"], "computed": snap["computed"]},
        "aca": {
            "fit": {"passed": fit["passed"], "computed": fit["computed"]},
            "test": {"passed": test["passed"], "computed": test["computed"], "created": test["created"]},
            "uninsured": series([fit, test], "uninsured_rate", years),
            "medicaid": series([fit, test], "medicaid_chip_share", years),
            "marketplace": series([fit, test], "marketplace_share", years),
            "employer": series([fit, test], "coverage_share_employer", years),
        },
    }


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--results", default=str(ROOT / "crates/hs-app/assets/results"))
    ap.add_argument("--out", default=str(ROOT / "web/data/summary.json"))
    a = ap.parse_args()
    res = Path(a.results)
    index = json.loads((res / "index.json").read_text())
    if not index.get("sets"):
        raise SystemExit(f"{res}/index.json lists no results; run `healthsim-cli bundle` first (see docs/WEB.md)")
    out = {
        "created": index["created"], "people": index["people"], "reference": index["reference"],
        "scenarios": [scenario(res / s["file"]) for s in index["sets"]],
        "accuracy": accuracy(),
    }
    Path(a.out).parent.mkdir(parents=True, exist_ok=True)
    Path(a.out).write_text(json.dumps(out, separators=(",", ":")))
    print(f"wrote {a.out}: {Path(a.out).stat().st_size / 1024:.0f} KiB, {len(out['scenarios'])} scenarios")


if __name__ == "__main__":
    main()
