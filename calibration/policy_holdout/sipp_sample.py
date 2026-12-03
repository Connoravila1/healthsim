"""Count December survey records in candidate cohorts without extracting insurance outcomes."""
import argparse
import csv
import io
import sys
import zipfile
from pathlib import Path

from observations import fetch, source_digest

FILES = {
    2013: "2014/w1/pu2014w1_csv.zip", 2014: "2014/w2/pu2014w2_csv.zip",
    2018: "2019/pu2019_csv.zip", 2019: "2020/pu2020_csv.zip",
    2022: "2023/pu2023_csv.zip", 2023: "2024/pu2024_csv.zip",
}
GROUPS = ("low", "middle", "older", "younger")
COLUMNS = ("MONTHCODE", "TAGE_EHC", "TEHC_ST", "TFCYINCPOV", "WPFINWGT")


def cohort(age, ratio):
    if 19 <= age <= 64:
        if ratio < 1.38:
            return "low"
        if 2.50 <= ratio < 4.00:
            return "middle"
        if 4.01 <= ratio <= 5.00:
            if 50 <= age <= 64:
                return "older"
            if 26 <= age <= 39:
                return "younger"
    return None


def count(stream, states):
    reader = csv.reader(stream, delimiter="|")
    header = [v.upper().strip() for v in next(reader)]
    imonth, iage, istate, iratio, iwgt = (header.index(c) for c in COLUMNS)
    cells = {(state, group): [0, 0., 0.] for state in states.values() for group in GROUPS}
    for row in reader:
        if row[imonth].strip() != "12":
            continue
        values = [row[i].strip() for i in (iage, istate, iratio, iwgt)]
        if any(v in ("", ".") for v in values):
            continue
        age, state, ratio, weight = map(float, values)
        where = states.get(state)
        group = cohort(age, ratio)
        if where is not None and group and weight > 0:
            cell = cells[where, group]
            cell[0] += 1
            cell[1] += weight
            cell[2] += weight**2
    if not all(any(n for (st, g), (n, _, _) in cells.items() if g == group) for group in GROUPS):
        raise ValueError("No eligible records in one or more national cohorts")
    return cells


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("year", type=int, choices=FILES)
    p.add_argument("--cache", type=Path, required=True)
    args = p.parse_args()
    args.cache.mkdir(exist_ok=True, parents=True)
    with (Path(__file__).resolve().parents[2] / "data/states/states.csv").open() as f:
        states = {int(r["fips"]): r["postal"] for r in csv.DictReader(f)}
    url = "https://www2.census.gov/programs-surveys/sipp/data/datasets/" + FILES[args.year]
    path = fetch(url, args.cache)
    with zipfile.ZipFile(path) as archive:
        member, = [i for i in archive.namelist() if i.lower().endswith(".csv")]
        with io.TextIOWrapper(archive.open(member), encoding="utf-8-sig") as f:
            cells = count(f, states)
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["year", "state", "cohort", "december_records", "weight_only_effective_n", "archive_sha256"])
    digest = source_digest(path)
    for (state, group), (n, w, w2) in sorted(cells.items()):
        writer.writerow([args.year, state, group, n, w*w/w2 if w2 else 0., digest])


if __name__ == "__main__":
    main()
