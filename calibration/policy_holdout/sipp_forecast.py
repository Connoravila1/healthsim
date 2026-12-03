"""Freeze national December coverage differentials for the pooled SIPP comparison."""
import argparse
import json
from dataclasses import dataclass
from pathlib import Path
import re
from statistics import mean

from score import read_months


@dataclass(frozen=True)
class Comparison:
    reform: str
    metric: str
    exposed: str
    comparison: str
    before: int
    after: int
    tolerance: float

    @property
    def period(self):
        return "aca" if self.reform == "expansion" else "recent"

    @property
    def preperiod(self):
        return {"expansion": None, "credits": 2017, "unwinding": 2021}[self.reform]


ROWS = [
    Comparison("expansion", "uninsured", "early", "non", 2013, year, 2.0) for year in (2014, 2018)
] + [
    Comparison("credits", metric, "older", "younger", 2019, 2022, 1.5) for metric in ("uninsured", "direct")
] + [
    Comparison("unwinding", metric, "low", "middle", 2022, 2023, 2.0) for metric in ("medicaid", "uninsured")
]


def differential(cells, row):
    def rate(group):
        c = cells[group]
        if c["people"] <= 0 or not 0 <= c[row.metric] <= c["people"]:
            raise ValueError(f"Invalid coverage cell for {group}, {row.metric}")
        return 100.0 * c[row.metric] / c["people"]
    return rate(row.exposed) - rate(row.comparison)


def freeze(directory, revision, run):
    if not re.fullmatch(r"[0-9a-f]{40}", revision) or run <= 0:
        raise ValueError("Expected a model revision and hosted run ID")
    hashes, levels, predictions = {}, {}, []
    for seed in range(3):
        for period, paths in [("aca", ["history", "without-expansion"]),
                              ("recent", ["history", "without-credits", "without-unwinding"])]:
            reference = None
            for path in paths:
                rows, digest = read_months(directory, "US", period, path, seed)
                if any(r["initial_people"] != 100_000 for r in rows):
                    raise ValueError("National study requires 100,000 starting people")
                if path == "history":
                    reference = rows
                else:
                    start = {"without-expansion": (2014, 1), "without-credits": (2021, 4), "without-unwinding": (2023, 4)}[path]
                    for a, b in zip(reference, rows, strict=True):
                        if (a["year"], a["month"]) >= start:
                            break
                        if {**a, "path": path} != b:
                            raise ValueError(f"Policy paths diverged before {start} for {period}, {seed}, {path}")
                key = f"{period}-{seed}-{path}"
                hashes[key] = digest
                levels[key] = {r["year"]: r["december_survey"] for r in rows if "december_survey" in r}
    for row in ROWS:
        def change(seed, path, before, after):
            years = levels[f"{row.period}-{seed}-{path}"]
            return differential(years[after], row) - differential(years[before], row)
        values = [change(seed, "history", row.before, row.after) for seed in range(3)]
        off = [change(seed, "without-" + row.reform, row.before, row.after) for seed in range(3)]
        pre = [] if row.preperiod is None else [change(seed, "history", row.preperiod, row.before) for seed in range(3)]
        predictions.append({**vars(row), "predicted": mean(values), "seeds": values,
                            "policy_off": mean(off), "off_seeds": off, "pretrend_seeds": pre})
    # The original interview added only read-only measurements to the registered county engine.
    engine = ("90f103626aa1b1900ada9fd3d6ee4bcbfd3ff8fc"
              if revision == "80bbd0b4a845f52cfd7659a5379710850b62a8fe" else revision)
    return {"engine": engine, "interview_revision": revision, "run": run,
            "histories_sha256": hashes, "december_counts": levels, "predictions": predictions}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--raw", required=True, type=Path)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--run", required=True, type=int)
    args = parser.parse_args()
    print(json.dumps(freeze(args.raw, args.revision, args.run), indent=2, sort_keys=True, allow_nan=False))
