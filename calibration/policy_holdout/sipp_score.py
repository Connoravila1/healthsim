"""Compare locked December forecasts with SIPP and publish precision separately from point errors."""
import argparse
import json
import math
from pathlib import Path
from statistics import mean

from sipp_forecast import ROWS


def score(forecast, observations):
    rows = []
    for spec, pred in zip(ROWS, forecast["predictions"], strict=True):
        if any(pred[k] != v for k,v in vars(spec).items()):
            raise ValueError("Forecast definition disagrees with the registered comparison")
        name = spec.reform + "_" + spec.metric
        def annual(year):
            return observations[year]["estimates"][name]
        before, after = annual(spec.before), annual(spec.after)
        observed = after["differential"] - before["differential"]
        error = pred["predicted"] - observed
        margin = 1.645 * (after["se"] + before["se"])
        if not all(math.isfinite(n) for n in (observed, error, margin)) or margin < 0:
            raise ValueError(f"Invalid estimate in {name}")
        limit = spec.tolerance
        pretrend = None if spec.preperiod is None else before["differential"] - annual(spec.preperiod)["differential"]
        rows.append({**pred, "observed": observed, "error": error, "within": abs(error) <= limit,
                     "correct_direction": observed * pred["predicted"] > 0,
                     "observed_margin90_bound": margin, "observed_pretrend": pretrend,
                     "trend_prediction": None if pretrend is None else pretrend * (spec.after-spec.before)/(spec.before-spec.preperiod),
                     "precision": "confirmed" if abs(error)+margin <= limit else "clear miss" if abs(error)-margin > limit else "inconclusive"})
    reforms = {}
    for reform in ("expansion", "credits", "unwinding"):
        group = [r for r in rows if r["reform"] == reform]
        mae = mean(abs(r["error"])/r["tolerance"] for r in group)
        flat = mean(abs(r["observed"])/r["tolerance"] for r in group)
        off = mean(abs(r["observed"]-r["policy_off"])/r["tolerance"] for r in group)
        reforms[reform] = {"normalized_mae": mae, "zero_normalized_mae": flat, "off_normalized_mae": off,
                            "point_pass": mae < flat and all(r["within"] and
                                (abs(r["observed"]) <= r["tolerance"] or r["correct_direction"]) for r in group),
                            "both_confirmed": all(r["precision"] == "confirmed" for r in group)}
    return {"engine": forecast["engine"], "rows": rows, "reforms": reforms, "observations": observations}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--forecast", required=True, type=Path)
    parser.add_argument("--observations", required=True, type=Path)
    args = parser.parse_args()
    observed = {}
    for path in args.observations.rglob("sipp-observed-*.json"):
        data = json.loads(path.read_text())
        if data["year"] in observed:
            raise ValueError("Duplicate annual SIPP estimates")
        observed[data["year"]] = data
    print(json.dumps(score(json.loads(args.forecast.read_text()), observed), indent=2, sort_keys=True, allow_nan=False))
