"""Score the twelve registered rows without dropping missing facilities or paths."""
import argparse
import json
from pathlib import Path
from statistics import mean

from administrative_forecast import COUNTIES, STATES, STUDY, county_change, state_change
from observations import source_digest


def county_difference(levels, first, last, field):
    differences = []
    for fips in COUNTIES:
        a = levels.get(str(first), {}).get(fips)
        b = levels.get(str(last), {}).get(fips)
        if a is None or b is None or a.get(field) is None or b.get(field) is None:
            return None
        differences.append(b[field] - a[field])
    return differences[0] - differences[1]


def measurements(observations, row):
    metric, reform, market = (row[k] for k in ("metric", "reform", "market"))
    horizon = row["after"]
    if reform == "expansion":
        levels = observations["county"]
        year = int(horizon)
        change = county_difference(levels, 2013, year, metric)
        pre = county_difference(levels, 2012, 2013, metric)
        earlier = county_difference(levels, 2009, 2010, metric) if metric == "uninsured" else None
        margin = None
        if metric == "uninsured" and change is not None:
            margin = sum(levels[str(y)][fips]["uninsured_moe"] for y in (2013, year) for fips in COUNTIES)
        return change, pre, earlier, None if pre is None else (year - 2013) * pre, margin
    cells = observations["states"][market]
    if reform == "credits":
        pre = state_change(cells, metric, "2018-02", "2020-02")
        change = state_change(cells, metric, "2020-02", horizon)
    else:
        pre = state_change(cells, metric, "2022-03", horizon.replace("2023", "2022"))
        change = state_change(cells, metric, "2023-03", horizon)
    return change, pre, None, pre, None


def model_pretrend(forecast, row):
    seeds = []
    for data in forecast["source_levels"].values():
        cells = data["history"]
        if row["reform"] == "expansion":
            # county_change uses integer years in the simulator and JSON serializes them as strings.
            delta = county_change(cells, row["metric"], "2012", "2013")
        elif row["reform"] == "credits":
            delta = state_change(cells[row["market"]], row["metric"], "2018-02", "2020-02")
        else:
            delta = state_change(cells[row["market"]], "enrollment", "2022-03", row["after"].replace("2023", "2022"))
        seeds.append(delta)
    return mean(seeds) if None not in seeds else None


def evaluate(forecast, observations):
    expected = {(r, m, s, h): t for r, m, markets, horizons, t in (
        ("expansion", "uninsured", ("06099-06077",), ("2014", "2018"), 2),
        ("expansion", "hospital", ("06099-06077",), ("2014", "2018"), 250),
        ("credits", "credits_per_life", STATES, ("2022-02",), 25),
        ("credits", "assisted_share", STATES, ("2022-02",), 2),
        ("unwinding", "enrollment", STATES, ("2023-06", "2023-12"), 2),
    ) for s in markets for h in horizons}
    rows = []
    for f in forecast["forecasts"]:
        key = tuple(f[k] for k in ("reform", "metric", "market", "after"))
        tol = expected.pop(key)
        if tol != f["tolerance"]:
            raise ValueError(f"Unregistered tolerance on {key}")
        observed, pre, earlier, trend, margin = measurements(observations, f)
        pred = f["history"]["mean"]
        off = f["without-" + f["reform"]]["mean"]
        error = None if pred is None or observed is None else pred - observed
        uncertainty = None
        if margin is not None and error is not None:
            uncertainty = ("fits" if abs(error) + margin <= tol else
                           "misses" if abs(error) - margin > tol else "intersects")
        direction = None if error is None or abs(observed) <= tol else pred * observed > 0
        rows.append({**f, "observed": observed, "error": error, "direction_when_required": direction,
                     "point_pass": error is not None and abs(error) <= tol and direction is not False,
                     "observed_pretrend": pre, "modeled_pretrend": model_pretrend(forecast, f),
                     "earlier_pretrend": earlier, "pretrend_prediction": trend,
                     "pretrend_exceeds_tolerance": None if pre is None else abs(pre) > tol or (earlier is not None and abs(earlier) > tol),
                     "sum_cell_margins": margin, "uncertainty_interval": uncertainty,
                     "normalized_absolute_errors": {
                         k: None if v is None or observed is None else abs(v-observed) / tol
                         for k, v in (("history", pred), ("policy_off", off), ("zero", 0), ("trend", trend))}})
    if expected:
        raise ValueError(f"Missing registered forecasts: {expected}")
    reforms = {}
    for reform in ("expansion", "credits", "unwinding"):
        group = [r for r in rows if r["reform"] == reform]
        means = {}
        for method in ("history", "policy_off", "zero", "trend"):
            values = [r["normalized_absolute_errors"][method] for r in group]
            means[method] = mean(values) if None not in values else None
        beats = {k: None if means["history"] is None or means[k] is None else means["history"] < means[k]
                 for k in ("policy_off", "zero")}
        reforms[reform] = {"points_passing": sum(r["point_pass"] for r in group),
                           "unavailable": sum(r["error"] is None for r in group), "registered_points": len(group),
                           "mean_normalized_error": means, "beats": beats,
                           "passed": all(r["point_pass"] for r in group) and all(beats.values())}
    return {"rows": rows, "reforms": reforms, "passed": all(r["passed"] for r in reforms.values())}


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--forecast", type=Path, default=STUDY / "forecast.json")
    p.add_argument("--observations", type=Path, default=STUDY / "observations.json")
    args = p.parse_args()
    forecast = json.loads(args.forecast.read_text())
    obs = json.loads(args.observations.read_text())
    if source_digest(STUDY / "reporting_periods.csv") != forecast["inventory_sha256"]:
        raise ValueError("Registered hospital inventory changed")
    result = {"engine": forecast["engine"], "run": forecast["run"], "forecast_sha256": source_digest(args.forecast),
              "observations_sha256": source_digest(args.observations), **evaluate(forecast, obs)}
    print(json.dumps(result, indent=2, sort_keys=True, allow_nan=False))
