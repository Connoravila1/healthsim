"""Compute registered December SIPP contrasts and design-based variances on a hosted runner."""
import argparse
import csv
import io
import json
import math
import zipfile
from contextlib import contextmanager
from pathlib import Path
from statistics import mean

from observations import fetch, source_digest
from sipp_forecast import ROWS
from sipp_sample import FILES, cohort

DATA = Path(__file__).resolve().parents[2] / "data"
BASE = "https://www2.census.gov/programs-surveys/sipp/data/datasets/"
PUBLIC = {**FILES, 2017: "2018/pu2018_csv.zip", 2021: "2022/pu2022_csv.zip"}
MISSING = ("", ".")


@contextmanager
def table(path):
    with zipfile.ZipFile(path) as archive:
        member, = [i for i in archive.namelist() if i.lower().endswith((".csv", ".txt")) and "readme" not in i.lower()]
        with io.TextIOWrapper(archive.open(member), encoding="utf-8-sig") as stream:
            first = stream.readline()
            delimiter = "|" if "|" in first else ","
            header = [v.strip().upper() for v in next(csv.reader([first], delimiter=delimiter))]
            yield {col: i for i, col in enumerate(header)}, csv.reader(stream, delimiter=delimiter)


def state_groups():
    with (DATA / "states/states.csv").open() as f:
        states = {int(r["fips"]): r["postal"] for r in csv.DictReader(f)}
    with (DATA / "states/policy_events.csv").open() as f:
        adopted = {r["state"]: r["effective_date"][:7] for r in csv.DictReader(f)
                   if r["rule"] == "medicaid_expansion" and r["value"] == "1"}
    return {fips: ("early" if adopted.get(st) == "2014-01" else "non" if adopted.get(st, "9999") >= "2020" else None)
            for fips, st in states.items()}


def indicators(get, reference_year, metrics):
    def yes(name):
        value = get(name)
        if value not in ("1", "2"):
            raise ValueError(f"Missing or unexpected {name} in an eligible December record")
        return value == "1"

    direct = yes("RPRITYPE2") if "direct" in metrics else None
    insured = yes("RHLTHMTH") if "uninsured" in metrics else None
    medicaid = yes("RPUBTYPE2") if "medicaid" in metrics else None
    if 2017 <= reference_year <= 2022:
        def expired(name):
            v = get(name)
            return v not in MISSING and int(v) < 12
        mc, md, other = (expired(name) for name in ("EMC_EMONTH", "EMD_EMONTH", "EOT_EMONTH"))
        if mc or md or other:
            # Rebuild the monthly indicators only for rows with an overrun spell. Keep valid
            # employer and directly purchased coverage when a separate public spell ends.
            medical_assistance = (not md and get("EMDMTH") == "1") or (not other and get("EOTHCOVTYPE") == "1")
            medicare = not mc and any(get("EMCPART" + str(i)) == "1" for i in (1, 2, 3, 4))
            military = get("EMILITYPE") in ("1", "2", "3")
            insured = yes("RPRITYPE1") or yes("RPRITYPE2") or medicare or medical_assistance or military
            if md or (other and get("EOTHCOVTYPE") == "1"):
                medicaid = False
    return {m: {"uninsured": not insured, "direct": direct, "medicaid": medicaid}[m] for m in metrics}


def person_key(row, cols, fields):
    # Different releases pad numeric person numbers differently in the two files.
    ssuid = row[cols["SSUID"]].strip()
    return (ssuid, *(int(row[cols[c]].strip()) for c in fields))


def observations(year, cache, components=False):
    definitions = {r.reform + "_" + r.metric: r for r in ROWS if year in (r.before, r.after, r.preperiod)}
    needed = {}
    for r in definitions.values():
        for group in (r.exposed, r.comparison):
            needed.setdefault(group, set()).add(r.metric)
    if components:
        for metrics in needed.values():
            metrics.update(("medicaid", "direct", "uninsured"))
    states = state_groups()
    core = fetch(BASE + PUBLIC[year], cache)
    # The 2019 release's replicate file identifies a December person by SSUID
    # and PNUM. Other releases also publish the panel and interview wave.
    fields = ("PNUM",) if year == 2018 else ("SPANEL", "SWAVE", "PNUM")
    subjects = {}
    counts = {g: 0 for g in needed}
    with table(core) as (cols, rows):
        for row in rows:
            if row[cols["MONTHCODE"]].strip() != "12":
                continue
            def get(c):
                return row[cols[c]].strip()
            values = [get(c) for c in ("TAGE_EHC", "TEHC_ST", "TFCYINCPOV", "WPFINWGT")]
            if any(v in MISSING for v in values):
                continue
            age, state, ratio, weight = int(values[0]), int(values[1]), float(values[2]), float(values[3])
            if state not in states or ratio < 0 or weight <= 0:
                continue
            group = cohort(age, ratio)
            if group == "low" and "early" in needed:
                group = states[state]
            if group not in needed:
                continue
            key = person_key(row, cols, fields)
            if key in subjects:
                raise ValueError("Duplicate eligible December person")
            subjects[key] = (group, weight, indicators(get, year, needed[group]))
            counts[group] += 1

    weights_file = {2013: "2014/w1/rw14w1.zip", 2014: "2014/w2/rw14w2.zip"}.get(year, f"{year+1}/rw{year+1}_csv.zip")
    weights = fetch(BASE + weights_file, cache)
    totals = {g: {m: [0.] * 241 for m in ["people", *needed[g]]} for g in needed}
    max_weight_difference = 0.
    matched = set()
    with table(weights) as (cols, rows):
        prefix = "REPWGT" if "REPWGT240" in cols else "REPWT"
        indexes = [cols[prefix + str(i)] for i in range(241)]
        for row in rows:
            if row[cols["MONTHCODE"]].strip() != "12":
                continue
            key = person_key(row, cols, fields)
            if key in matched:
                raise ValueError("Duplicate December replicate row for an eligible person")
            person = subjects.pop(key, None)
            if person is None:
                continue
            matched.add(key)
            group, weight, flags = person
            values = [float(row[i]) for i in indexes]
            if not all(math.isfinite(w) and w >= 0 for w in values):
                raise ValueError("Invalid SIPP replicate weight")
            max_weight_difference = max(max_weight_difference, abs(values[0] - weight))
            values[0] = weight
            for metric in ["people", *(m for m, yes in flags.items() if yes)]:
                accum = totals[group][metric]
                for i, w in enumerate(values):
                    accum[i] += w
    if subjects or not all(counts.values()):
        raise ValueError(f"December join left {len(subjects)} eligible people unmatched, group counts {counts}")
    estimates = {}
    for name, r in definitions.items():
        rates = {}
        for g in (r.exposed, r.comparison):
            rates[g] = [100*n/d for n,d in zip(totals[g][r.metric], totals[g]["people"], strict=True)]
        full, *rep = [a-b for a,b in zip(rates[r.exposed], rates[r.comparison], strict=True)]
        estimates[name] = {"differential": full, "se": math.sqrt(4*mean((x-full)**2 for x in rep)),
                           "rates": {g: v[0] for g,v in rates.items()}}
    details = {}
    if components:
        details["sources_by_group"] = {
            g: {metric: 100 * t[metric][0] / t["people"][0] for metric in sorted(needed[g])}
            for g, t in totals.items()
        }
    return {**details, "year": year, "sample_counts": counts, "weighted_people": {g:t["people"][0] for g,t in totals.items()},
            "replicate_count": 240, "largest_weight0_difference": max_weight_difference,
            "core_sha256": source_digest(core), "weights_sha256": source_digest(weights), "estimates": estimates}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("year", type=int, choices=PUBLIC)
    parser.add_argument("--cache", required=True, type=Path)
    parser.add_argument("--components", action="store_true", help="add source-specific rates for diagnostics on opened outcomes")
    args = parser.parse_args()
    args.cache.mkdir(parents=True, exist_ok=True)
    print(json.dumps(observations(args.year, args.cache, args.components), sort_keys=True, allow_nan=False))
