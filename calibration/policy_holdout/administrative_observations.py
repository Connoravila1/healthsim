"""Extract the registered local and state observations after numerical forecasts are published."""
import argparse
import csv
import io
import json
import re
import zipfile
import subprocess
from decimal import Decimal
from pathlib import Path

from administrative_forecast import COUNTIES, STATES, STUDY
from hcai_score import registered_reports
from observations import fetch, source_digest

SAHIE = "https://www2.census.gov/programs-surveys/sahie/datasets/time-series/estimates-acs/sahie-{}-csv.zip"
MEDICAID = "https://download.medicaid.gov/data/pi-dataset-november-2026-release.csv"
CMS_REPORTS = {
    2018: "https://www.cms.gov/CCIIO/Programs-and-Initiatives/Health-Insurance-Marketplaces/Downloads/2018-07-02-Trends-Report-1.pdf",
    2020: "https://www.cms.gov/cciio/resources/forms-reports-and-other-resources/downloads/early-2020-2019-effectuated-enrollment-report.pdf",
    2022: "https://www.cms.gov/files/document/early-2022-and-full-year-2021-effectuated-enrollment-report.pdf",
}


def sahie(path, year):
    result = {}
    with zipfile.ZipFile(path) as archive:
        filename, = [n for n in archive.namelist() if n.lower().endswith(".csv") and not n.startswith("__MACOSX/")]
        with archive.open(filename) as raw, io.TextIOWrapper(raw, encoding="latin1") as file:
            reader = csv.reader(file, skipinitialspace=True)
            for line in reader:
                header = [c.strip().lower().lstrip("#").strip() for c in line]
                if {"year", "agecat", "iprcat", "pctui", "pctui_moe"} <= set(header):
                    break
            else:
                raise ValueError(f"No SAHIE header in {path}")
            pos = {c: i for i, c in enumerate(header)}
            for row in reader:
                if len(row) != len(header) or row[pos["year"]].strip() != str(year):
                    continue
                if row[pos["statefips"]].strip().lstrip("0") != "6":
                    continue
                if any(row[pos[k]].strip() != v for k, v in (("geocat", "50"), ("agecat", "1"), ("iprcat", "3"), ("sexcat", "0"), ("racecat", "0"))):
                    continue
                fips = "06" + row[pos["countyfips"]].strip().zfill(3)
                if fips not in COUNTIES:
                    continue
                version = row[pos["version"]].strip() if "version" in pos else ""
                if year == 2013 and version.lower() != "updated":
                    continue
                if fips in result:
                    raise ValueError(f"Duplicate county observation for {fips}, {year}")
                result[fips] = {"uninsured": float(row[pos["pctui"]]), "uninsured_moe": float(row[pos["pctui_moe"]]),
                                "uninsured_people": int(row[pos["nui"]]), "eligible_people": int(row[pos["nipr"]]),
                                "version": version}
    if set(result) != set(COUNTIES) and year != 2009:
        raise ValueError(f"Missing registered group in {year}: {list(result)}")
    return result


def medicaid(path):
    result = {s: {} for s in STATES}
    periods = {f"{y}{m:02d}" for y in (2022, 2023) for m in (3, 6, 12)}
    with path.open(encoding="utf-8-sig", newline="") as stream:
        rows = csv.DictReader(stream)
        rows.fieldnames = [re.sub("[^a-z0-9]+", "_", c.lower()).strip("_") for c in rows.fieldnames]
        for row in rows:
            state, period = row["state_abbreviation"], row["reporting_period"]
            updated = row.get("preliminary_or_updated", row.get("preliminary_updated"))
            if state not in STATES or period not in periods or updated != "U":
                continue
            stamp = period[:4] + "-" + period[4:]
            if stamp in result[state]:
                raise ValueError(f"Duplicate updated Medicaid count in {state}, {stamp}")
            n = int(row["total_medicaid_and_chip_enrollment"].replace(",", ""))
            if n <= 0:
                raise ValueError(f"Invalid Medicaid count in {state}, {stamp}")
            result[state][stamp] = {"medicaid_lives": n, "final_report": row["final_report"],
                                    "footnote": row["total_medicaid_and_chip_enrollment_footnotes"]}
    if any(len(cells) != 6 for cells in result.values()):
        raise ValueError("Missing updated Medicaid observations")
    return result


def cms_report(path, year):
    pages = subprocess.check_output(["pdftotext", "-layout", str(path), "-"]).decode().split("\f")
    count_page, price_page = (4, 6) if year == 2020 else (3, 5)
    counts, prices = pages[count_page-1], pages[price_page-1]
    if not all(f"February {year}" in " ".join(page.split()) for page in (counts, prices)):
        raise ValueError(f"Wrong reporting period in {path}")

    def tokens(page, state):
        line, = [line for line in page.splitlines() if line.split()[:1] == [state]]
        return line.split()[1:]

    rows = {}
    for state in STATES:
        n, assisted, share, _, _ = tokens(counts, state)
        n, assisted = int(n.replace(",", "")), int(assisted.replace(",", ""))
        if abs(float(share.strip("%"))-100*assisted/n) > 0.51:
            raise ValueError(f"CMS rounded assistance share disagrees in {state}, {year}")
        costs = tokens(prices, state)
        if len(costs) != (3 if year == 2022 else 2) or any(not c.startswith("$") for c in costs):
            raise ValueError(f"Unexpected CMS premium columns in {state}, {year}")
        cents = [int(100 * Decimal(c.strip("$").replace(",", ""))) for c in costs]
        rows[state] = {"exchange_lives": n, "exchange_assisted_lives": assisted, "reported_assisted_percent": share,
                       "average_gross_cents": cents[0], "average_credit_cents": cents[1]}
        if len(cents) == 3:
            rows[state]["average_net_cents"] = cents[2]
    return {"url":CMS_REPORTS[year], "sha256":source_digest(path), "enrollment_page":count_page,
            "premium_page":price_page, "rows":rows}


def assemble(cache):
    forecast = json.loads((STUDY / "forecast.json").read_text())
    inventory = STUDY / "reporting_periods.csv"
    if source_digest(inventory) != forecast["inventory_sha256"] or len(forecast["history_sha256"]) != 30:
        raise ValueError("Missing or inconsistent registered forecasts")
    sources, county = {}, {}
    for year in (2009, 2010, 2012, 2013, 2014, 2018):
        url = SAHIE.format(year)
        file = fetch(url, cache)
        sources[url] = source_digest(file)
        county[str(year)] = sahie(file, year)
    hospitals = registered_reports(cache, inventory)
    for year, levels in hospitals["levels"].items():
        for fips, name in COUNTIES.items():
            county[str(year)][fips]["hospital"] = levels[name]
    file = fetch(MEDICAID, cache)
    sources[MEDICAID] = source_digest(file)
    states = medicaid(file)
    reports = {}
    for year, url in CMS_REPORTS.items():
        file = fetch(url, cache)
        sources[url] = source_digest(file)
        report = reports[str(year)] = cms_report(file, year)
        if report["url"] != url or report["sha256"] != sources[url] or set(report["rows"]) != set(STATES):
            raise ValueError(f"CMS source mismatch in {year}")
        for state, cells in report["rows"].items():
            lives, assisted = cells["exchange_lives"], cells["exchange_assisted_lives"]
            if not 0 < assisted <= lives or not 0 < cells["average_credit_cents"] <= cells["average_gross_cents"] * lives / assisted:
                raise ValueError(f"Invalid CMS cells for {state}, {year}")
            states[state][f"{year}-02"] = {**cells, "exchange_credit_cents": assisted * cells["average_credit_cents"],
                                           "exchange_gross_cents": lives * cells["average_gross_cents"]}
    return {"source_sha256": sources, "source_reports": reports, "hospital_financials": hospitals,
            "county": county, "states": states}


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--cache", required=True, type=Path)
    a = p.parse_args()
    a.cache.mkdir(parents=True, exist_ok=True)
    print(json.dumps(assemble(a.cache), indent=2, sort_keys=True, allow_nan=False))
