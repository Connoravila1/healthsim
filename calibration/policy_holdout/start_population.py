"""Build state starting conditions using only demographic & earnings PUMS columns."""
import argparse
import csv
import io
import json
import zipfile
from bisect import bisect_right
from pathlib import Path
from observations import fetch

STATES = [row["state"] for row in csv.DictReader((Path(__file__).resolve().parents[2] / "data/states/population_2010.csv").open())]
LABOR_AGES = [16, 20, 25, 35, 45, 55, 65, 75]


def weighted_median(samples):
    if not samples:
        raise ValueError("Empty full-time earnings cell")
    middle = sum(w for _, w in samples)/2
    so_far = 0
    for wage, weight in sorted(samples):
        so_far += weight
        if so_far >= middle:
            return wage


def extract(path, puma_range=None):
    male, female = [0]*18, [0]*18
    workers, adults = [[0]*8 for _ in range(2)], [[0]*8 for _ in range(2)]
    schooling, wages = [[0]*5 for _ in range(3)], [[] for _ in range(5)]
    with zipfile.ZipFile(path) as archive:
        for member in archive.namelist():
            if not member.lower().endswith(".csv"):
                continue
            with archive.open(member) as raw, io.TextIOWrapper(raw, encoding="utf-8-sig") as f:
                rd = csv.reader(f)
                names = next(rd)
                ix = [names.index(n) for n in ("AGEP", "SEX", "PWGTP", "ESR", "SCHL", "WAGP", "WKHP", "WKW", "ADJINC")]
                puma = names.index("PUMA") if puma_range is not None else None
                for row in rd:
                    if puma is not None and int(row[puma]) not in puma_range:
                        continue
                    age, sex, weight, esr, school, wage, hours, weeks, adj = [row[i].strip() for i in ix]
                    age, sex, weight = int(age), int(sex)-1, int(weight)
                    (male, female)[sex][min(age//5,17)] += weight
                    if age < 16 or esr in ("4","5"):
                        continue
                    band = bisect_right(LABOR_AGES, age)-1
                    adults[sex][band] += weight
                    workers[sex][band] += weight*(esr in ("1","2","3"))
                    if age < 18 or not school:
                        continue
                    education = bisect_right([16,18,21,22], int(school))
                    schooling[int(age>=35)+int(age>=65)][education] += weight
                    if 30 <= age <= 39 and wage and int(wage)>0 and int(hours or 0)>=35 and weeks=="1":
                        wages[education].append((int(wage)*int(adj)/1_000_000, weight))
    total = sum(male)+sum(female)
    return dict(age_share=[(m+f)/total for m,f in zip(male,female)],
                male_share=[m/(m+f) for m,f in zip(male,female)],
                labor=[[w/a for w,a in zip(ws,ns)] for ws,ns in zip(workers,adults)],
                schooling=[[x/sum(cohort) for x in cohort] for cohort in schooling],
                wage=[round(weighted_median(cell),2) for cell in wages])


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("shard", type=int)
    ap.add_argument("--cache", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    a=ap.parse_args()
    a.cache.mkdir(parents=True, exist_ok=True)
    profiles={}
    for state in STATES[a.shard::8]:
        profiles[state]={}
        for y in [2008,2015]:
            url=f"https://www2.census.gov/programs-surveys/acs/data/pums/{y}/1-Year/csv_p{state.lower()}.zip"
            profiles[state][y]=extract(fetch(url, a.cache))
    a.out.write_text(json.dumps(profiles,sort_keys=True)+'\n')
