"""Extract state cross-sections from the ACS PUMS and CMS cost reports."""
import argparse
import csv
import hashlib
import io
import json
import os
import shutil
import time
import urllib.request
import zipfile
from collections import defaultdict
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent
PANELS = {"dev": ["IL", "MO"], "panel": ["KY", "TN", "WV", "VA"], "reserve": ["AR", "MS", "OH", "NC"]}
GEOGRAPHY_DESIGN = ROOT / "geography/design.json"
if GEOGRAPHY_DESIGN.exists():
    PANELS["geography"] = json.loads(GEOGRAPHY_DESIGN.read_text())["states"]
ACS_YEARS = [2012, 2013, 2014, 2017, 2018, 2019, 2021, 2022, 2023]
HOSPITAL_YEARS = [2012, 2013, 2014, 2018]
DISCHARGES = "Total Discharges (V + XVIII + XIX + Unknown)"


def fetch(url, directory):
    target = directory / url.split("/")[-1]
    if len(target.name.encode()) > 200:
        target = directory / hashlib.sha256(url.encode()).hexdigest()
    # ACS names repeat across years.
    if url.endswith(".zip"):
        target = directory / (url.split("/")[-3] + "-" + target.name)
    if not target.exists():
        tmp = target.with_suffix(".part")
        for attempt in range(4):
            try:
                req = urllib.request.Request(url, headers={"User-Agent": "HealthSim historical validation"})
                with urllib.request.urlopen(req, timeout=150) as source, tmp.open("wb") as dest:
                    shutil.copyfileobj(source, dest)
                os.replace(tmp, target)
                break
            except OSError:
                tmp.unlink(missing_ok=True)
                if attempt == 3:
                    raise
                time.sleep(2 ** attempt)
    return target


def source_digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def acs(path):
    counts = {g: [0] * 4 for g in ("low", "middle", "older", "younger")}
    replicates = {g: [[0]*4 for _ in range(80)] for g in counts}
    with zipfile.ZipFile(path) as archive:
        members = [n for n in archive.namelist() if n.lower().endswith(".csv")]
        if not members:
            raise ValueError(f"No person CSV in {path}")
        for name in members:
            with archive.open(name) as binary, io.TextIOWrapper(binary, encoding="utf-8-sig") as stream:
                rd = csv.reader(stream)
                columns = [column.strip().upper() for column in next(rd)]
                relationship = "RELSHIPP" if "RELSHIPP" in columns else "RELP"
                # Old layout uses RELP 16 for institutionalized GQ, new layout RELSHIPP 37.
                ix = [columns.index(k) for k in ("AGEP", "POVPIP", relationship, "ESR", "PWGTP", "HICOV", "HINS2", "HINS4")]
                replicate_ix = [columns.index(f"PWGTP{i}") for i in range(1, 81)]
                for row in rd:
                    age, pov, rel, esr, wt, insured, direct, medicaid = [row[j].strip() for j in ix]
                    if not pov or not 19 <= int(age) <= 64 or esr in ("4", "5"):
                        continue
                    if int(rel) == (37 if relationship == "RELSHIPP" else 16):
                        continue
                    age, pov, weight = int(age), int(pov), int(wt)
                    if pov < 138:
                        group = "low"
                    elif 250 <= pov <= 399:
                        group = "middle"
                    elif 401 <= pov <= 500 and 50 <= age <= 64:
                        group = "older"
                    elif 401 <= pov <= 500 and 26 <= age <= 39:
                        group = "younger"
                    else:
                        continue
                    if {insured, direct, medicaid} - {"1", "2"}:
                        raise ValueError(f"Missing insurance for a member of {group}")
                    cell = counts[group]
                    cell[0] += weight
                    cell[1] += weight * (insured == "2")
                    cell[2] += weight * (direct == "1")
                    cell[3] += weight * (medicaid == "1")
                    outcomes = (insured == "2", direct == "1", medicaid == "1")
                    for j, rep in zip(replicate_ix, replicates[group]):
                        w = int(row[j])
                        rep[0] += w
                        for k, present in enumerate(outcomes, 1):
                            if present:
                                rep[k] += w
    names = ("people", "uninsured", "direct", "medicaid")
    result = {g: dict(zip(names, cell)) for g, cell in counts.items()}
    for g, reps in replicates.items():
        result[g]["replicate_rates"] = {key: [100*r[j]/r[0] for r in reps] for j,key in enumerate(names) if j}
    return result


def hospital_rows(files, states, years, schedule_only, facilities=False):
    records = {}
    for path in files:
        with path.open(encoding="utf-8-sig") as stream:
            for row in csv.DictReader(stream):
                state = row["State Code"]
                if state not in states or row["CCN Facility Type"] not in ("STH", "CAH") or row["Provider Type"] != "1":
                    continue
                begin, end = [datetime.strptime(row[f"Fiscal Year {part} Date"], "%m/%d/%Y") for part in ("Begin", "End")]
                if end.year not in years or not 330 <= (end - begin).days + 1 <= 400:
                    continue
                key = (state, end.year, row["Provider CCN"])
                priority = (end, int(row["rpt_rec_num"]))
                if key not in records or priority > records[key][0]:
                    volume = float(row[DISCHARGES]) if row[DISCHARGES].strip() else 0
                    cost = None
                    if not schedule_only and row["Cost of Uncompensated Care"].strip():
                        cost = float(row["Cost of Uncompensated Care"])
                    records[key] = priority, volume, cost
    if facilities:
        return hospital_changes(records, states)
    totals = defaultdict(lambda: dict(cost=0, discharges=0, all_discharges=0, facilities=0,
                                      eligible=0, close_discharges=[0]*12))
    for (state, year, _), ((end, _), volume, cost) in records.items():
        cell = totals[state, year]
        cell["eligible"] += 1
        if volume <= 0:
            continue
        cell["all_discharges"] += volume
        cell["close_discharges"][end.month-1] += volume
        if cost is not None:
            cell["facilities"] += 1
            cell["discharges"] += volume
            cell["cost"] += cost
    return {s: {y: totals[s, y] for y in years} for s in states}



def hospital_changes(records, states):
    result = {}
    for state in states:
        state_years = defaultdict(dict)
        for (s, year, ccn), (_, volume, cost) in records.items():
            if s == state and volume > 0 and cost is not None:
                state_years[year][ccn] = (cost, volume)
        state_results = {}
        for end in (2014, 2018):
            before, after = state_years[2013], state_years[end]
            before_d = sum(d for _, d in before.values())
            after_d = sum(d for _, d in after.values())
            classes = defaultdict(lambda: {"facilities": 0, "change_per_discharge": 0})
            contributions = []
            for ccn in sorted(before.keys() | after.keys()):
                old, volume_old = before.get(ccn, (0, 0))
                new, volume_new = after.get(ccn, (0, 0))
                if ccn not in before:
                    group = "enters_report_sample"
                elif ccn not in after:
                    group = "leaves_report_sample"
                elif old == 0 and new > 0:
                    group = "zero_to_positive"
                elif old > 0 and new == 0:
                    group = "positive_to_zero"
                else:
                    group = "other_matched"
                contribution = new/after_d - old/before_d
                classes[group]["facilities"] += 1
                classes[group]["change_per_discharge"] += contribution
                contributions.append(dict(ccn=ccn, group=group, change_per_discharge=contribution,
                                          cost_before=old, cost_after=new, discharges_before=volume_old,
                                          discharges_after=volume_new))
            common = before.keys() & after.keys()
            matched = sum(after[i][0] for i in common)/sum(after[i][1] for i in common)
            matched -= sum(before[i][0] for i in common)/sum(before[i][1] for i in common)
            state_results[end] = dict(groups=classes, matched_facility_change=matched,
                                       largest=sorted(contributions, key=lambda x: -abs(x["change_per_discharge"]))[:5])
        result[state] = state_results
    return result

def merge_observations(files, expected):
    sources, states = {}, {}
    for file in files:
        shard = json.loads(file.read_text())
        if states.keys() & shard["states"].keys():
            raise ValueError(f"Duplicate state in {file}")
        for url, digest in shard["sources"].items():
            if url in sources and sources[url] != digest:
                raise ValueError(f"Inconsistent public source vintage for {url}")
            sources[url] = digest
        states.update(shard["states"])
    if set(states) != set(expected):
        raise ValueError(f"Geography differs from the design by {set(states) ^ set(expected)}")
    return dict(sources=sources, states=states)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("panel", choices=PANELS)
    p.add_argument("mode", choices=("schedule", "observed", "facilities"))
    p.add_argument("output", type=Path)
    p.add_argument("--cache", type=Path, required=True)
    group = p.add_mutually_exclusive_group()
    group.add_argument("--shard", type=int, choices=range(8))
    group.add_argument("--merge-shards", type=Path)
    a = p.parse_args()
    if a.panel == "geography" and a.mode == "observed":
        lock = ROOT / a.panel
        freeze = json.loads((lock / "freeze.json").read_text())
        if (freeze["panel"] != a.panel or freeze["design_sha256"] != source_digest(GEOGRAPHY_DESIGN)
                or freeze["predictions_sha256"] != source_digest(lock / "predictions.csv")):
            raise ValueError("Geographic observations require published forecasts matching the registered design")
    if (a.shard is not None or a.merge_shards) and (a.mode != "observed" or a.panel != "geography"):
        p.error("shards apply to observations for the geographic confirmation")
    if a.merge_shards:
        files = [a.merge_shards / f"observed-geography-{i}.json" for i in range(8)]
        result = merge_observations(files, PANELS[a.panel])
        a.output.write_text(json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n")
        return
    a.cache.mkdir(parents=True, exist_ok=True)
    states = PANELS[a.panel] if a.shard is None else PANELS[a.panel][a.shard::8]
    schedule_only = a.mode == "schedule"
    years = [2013] if schedule_only else HOSPITAL_YEARS
    manifest = json.loads((ROOT / "cms_files.json").read_text())
    # Include adjoining source-file years, since the primary key here is actual fiscal close.
    files, digests = [], {}
    for vintage, url in manifest.items():
        if min(abs(int(vintage) - y) for y in years) <= 1:
            path = fetch(url, a.cache)
            digests[url] = source_digest(path)
            files.append(path)
    if a.mode == "facilities":
        if not (ROOT / a.panel / "results.csv").is_file():
            raise ValueError("Facility diagnostics require an already scored panel")
        output = dict(sources=digests, states=hospital_rows(files, states, years, False, facilities=True))
        a.output.write_text(json.dumps(output, indent=2, sort_keys=True) + "\n")
        return
    cms = hospital_rows(files, states, years, schedule_only)
    result = {"sources": digests, "states": {}}
    for state in states:
        if schedule_only:
            weights = cms[state][2013]["close_discharges"]
            if sum(weights) <= 0:
                raise ValueError(f"Missing baseline discharges for {state}")
            result["states"][state] = weights
            continue
        surveys = {}
        for year in ACS_YEARS:
            url = f"https://www2.census.gov/programs-surveys/acs/data/pums/{year}/1-Year/csv_p{state.lower()}.zip"
            path = fetch(url, a.cache)
            digests[url] = source_digest(path)
            surveys[year] = acs(path)
            if a.shard is not None:
                path.unlink()
        result["states"][state] = dict(acs=surveys, cms=cms[state])
    a.output.write_text(json.dumps(result, indent=2, sort_keys=True) + "\n")


if __name__ == "__main__":
    main()
