"""Compare carrier book entries with calendar-year CMS group claims and premiums."""
import argparse
import csv
import io
import json
import sys
import zipfile
from collections import defaultdict
from decimal import Decimal
from pathlib import Path

from observations import fetch, source_digest

URL = "https://www.cms.gov/cciio/resources/data-resources/downloads/"
FILES = {2017: "mlr_datafilespuf_20181205.zip", 2018: "public-use-file-2018.zip"}
STATES = ("IL", "MO")
PREMIUM = "TOTAL_DIRECT_PREMIUM_EARNED"
CLAIMS = "CLM_ALL_INCU_DATES_PAID_REP_YR"
EXPOSURE = "MEMBER_MONTHS"
MARKETS = ("CMM_SMALL_GROUP_YEARLY", "CMM_LARGE_GROUP_YEARLY")


def filings(path):
    with zipfile.ZipFile(path) as archive:
        with io.TextIOWrapper(archive.open("MR_Submission_Template_Header.csv"), encoding="cp1252") as stream:
            ids = {}
            for row in csv.DictReader(stream):
                if row["BUSINESS_STATE"] in STATES:
                    key = row["MR_SUBMISSION_TEMPLATE_ID"]
                    if key in ids:
                        raise ValueError(f"Duplicate filing {key}")
                    ids[key] = row["BUSINESS_STATE"]
        totals = defaultdict(Decimal)
        seen = set()
        with io.TextIOWrapper(archive.open("Part1_2_Summary_Data_Premium_Claims.csv"), encoding="cp1252") as stream:
            reader = csv.reader(stream)
            header = next(reader)
            ij = [header.index(k) for k in ("MR_SUBMISSION_TEMPLATE_ID", "ROW_LOOKUP_CODE", *MARKETS)]
            for row in reader:
                key, code = row[ij[0]], row[ij[1]]
                if key not in ids or code not in (PREMIUM, CLAIMS, EXPOSURE):
                    continue
                if (key, code) in seen:
                    raise ValueError(f"Duplicate {code} in {key}")
                seen.add((key, code))
                for col in ij[2:]:
                    if row[col].strip():
                        totals[ids[key], code] += Decimal(row[col])
        missing = {(key, code) for key in ids for code in (PREMIUM, CLAIMS, EXPOSURE)} - seen
        if missing:
            raise ValueError(f"Missing lines in {len(missing)} filing/line combinations")
    return totals


def forecast(directory, state, year):
    path, = directory.rglob(f"{state}-history.jsonl")
    with path.open() as stream:
        months = [r for r in map(json.loads, stream) if r["year"] == year]
    if [r["month"] for r in months] != list(range(1, 13)):
        raise ValueError(f"Incomplete {state} {year}")
    if any((r["state"], r["path"], r["seed"], r["initial_people"]) != (state, "history", 0, 30000) for r in months):
        raise ValueError("Unexpected simulation")
    # A closing balance is published in the exit month, then the issuer leaves the monthly file.
    active, closed = set(), {}
    members = 0
    for month in months:
        books = {b["id"]: b for b in month["carrier_books"]}
        if len(books) != len(month["carrier_books"]) or active - books.keys() or closed.keys() & books.keys():
            raise ValueError(f"Incomplete or duplicated issuer history in {state} {year}-{month['month']}")
        members += sum(b["group_members"] for b in books.values())
        closed.update((i, b) for i, b in books.items() if b["status"]["state"] == "exited")
        active = books.keys() - closed.keys()
        if month["month"] == 12:
            closed.update(books)
    return sum(b["group_claims_ytd"] for b in closed.values()), sum(b["group_premiums_ytd"] for b in closed.values()), members


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--raw", required=True, type=Path)
    parser.add_argument("--cache", required=True, type=Path)
    args = parser.parse_args()
    args.cache.mkdir(exist_ok=True, parents=True)
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["state", "year", "claims_forecast", "premiums_forecast", "claims_filed", "premiums_filed",
                     "forecast_pct", "observed_pct", "error_pp", "within_5pp", "forecast_change_pp", "observed_change_pp",
                     "change_error_pp", "flat_change_error_pp", "member_months_forecast", "member_months_filed",
                     "claims_pmpm_forecast", "claims_pmpm_filed", "premium_pmpm_forecast", "premium_pmpm_filed", "source_sha256"])
    previous = {}
    for year, name in FILES.items():
        path = fetch(URL + name, args.cache)
        totals = filings(path)
        digest = source_digest(path)
        for state in STATES:
            claims, premium, members = forecast(args.raw, state, year)
            actual_claims, actual_premium, actual_members = (totals[state, k] for k in (CLAIMS, PREMIUM, EXPOSURE))
            if min(premium, actual_premium, actual_claims, members, actual_members) <= 0:
                raise ValueError(f"Missing group business in {state} {year}")
            pred = 100 * claims / premium
            observed = float(100 * actual_claims / actual_premium)
            change = [None] * 4
            if state in previous:
                dp, do = pred - previous[state][0], observed - previous[state][1]
                change = [dp, do, dp - do, -do]
            writer.writerow([state, year, round(claims, 2), round(premium, 2), f"{actual_claims:.2f}", f"{actual_premium:.2f}",
                             pred, observed, pred - observed, abs(pred - observed) <= 5, *change, members, int(actual_members),
                             claims / members, float(actual_claims / actual_members), premium / members, float(actual_premium / actual_members), digest])
            previous[state] = pred, observed


if __name__ == "__main__":
    main()
