"""Compare the direction and incremental predictive value of policy in published annual forecasts."""
import argparse
import csv
import math
from collections import Counter
from pathlib import Path

from score import METRICS


def evaluate(path):
    cases = {}
    with path.open() as stream:
        for r in csv.DictReader(stream):
            cell = cases.setdefault((r["metric"], r["year"]), {})
            if r["case"] in cell:
                raise ValueError(f"Duplicate {r['metric']} {r['year']} {r['case']}")
            cell[r["case"]] = r
    for metric, label in METRICS.items():
        counts = dict(changed=0, model=0, trend=0, improved=0, worsened=0, tied=0)
        against_trend, policy_switch = Counter(), Counter()
        for (key, _), cell in cases.items():
            if key != metric:
                continue
            supplied = cell["supplied"]
            if supplied["anchor_year"] != supplied["observed_through"] or not all(supplied[k] for k in
                    ("observed", "carry_forward", "trend", "raw", "anchored_structural")):
                continue
            if not all(cell[c]["prediction"] for c in ("supplied", "policy", "unchanged", "outlook")):
                continue
            observed, base = float(supplied["observed"]), float(supplied["carry_forward"])
            if observed != base:
                counts["changed"] += 1
                def direction(value):
                    agreement = (float(value) - base) * (observed - base)
                    return (agreement > 0) - (agreement < 0)

                model, trend = direction(supplied["prediction"]), direction(supplied["trend"])
                counts["model"] += model == 1
                counts["trend"] += trend == 1
                against_trend[trend, model] += 1
                policy_switch[direction(cell["unchanged"]["prediction"]), direction(cell["policy"]["prediction"])] += 1
            policy, unchanged = (abs(float(cell[c]["prediction"]) - observed) for c in ("policy", "unchanged"))
            if math.isclose(policy, unchanged, rel_tol=1e-10, abs_tol=1e-10):
                counts["tied"] += 1
            elif policy < unchanged:
                counts["improved"] += 1
            else:
                counts["worsened"] += 1
        yield label, counts, against_trend, policy_switch


def render(path):
    print("# One-year direction and policy information by outcome\n")
    print("Each direction is measured from the latest observed level. A flat observation is excluded from the direction columns. The three policy columns count matched years where supplying that year's policy changes, with the economic outlook fixed, reduced, increased or left absolute forecast error unchanged. The units are outcome-years. These comparisons do not identify causal effects.\n")
    print("| Outcome | Changed years | Direction correct, combined model | Direction correct, prior trend | Policy closer | Policy farther | Tied |")
    print("|---|---:|---:|---:|---:|---:|---:|")
    totals = {}
    against_trend, policy_switch = Counter(), Counter()
    for name, values, trend_cases, policy_cases in evaluate(path):
        against_trend.update(trend_cases)
        policy_switch.update(policy_cases)
        for k, count in values.items():
            totals[k] = totals.get(k, 0) + count
        print("|", name, "|", " | ".join(map(str, values.values())), "|")
    print("| Total |", " | ".join(map(str, totals.values())), "|")
    labels = {1: "Correct", -1: "Opposite", 0: "Flat"}
    for comparison, first, second, matrix in (
        ("When the trend misses a change", "Prior trend", "Combined model", against_trend),
        ("When supplying policy changes the forecast direction", "Existing policy", "Supplied policy", policy_switch),
    ):
        if sum(matrix.values()) != totals["changed"]:
            raise ValueError("Direction counts must include every changing outcome-year exactly once")
        print(f"\n## {comparison}\n")
        print(f"Rows show {first.lower()} and columns show {second.lower()} relative to the observed direction. "
              "A flat forecast predicts the last observed level. Each cell counts changing outcome-years.\n")
        print(f"| {first} | {second} correct | {second} opposite | {second} flat |")
        print("|---|---:|---:|---:|")
        for a, name in labels.items():
            print("|", name, "|", " | ".join(str(matrix[a, b]) for b in labels), "|")
    print(f"\n[All source forecasts]({path.name})")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("predictions", type=Path)
    render(parser.parse_args().predictions)
