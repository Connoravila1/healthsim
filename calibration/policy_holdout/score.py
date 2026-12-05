"""Freeze model estimates before scoring their eight registered historical contrasts."""
import argparse
import csv
import json
from collections import defaultdict
from dataclasses import dataclass
from pathlib import Path
from statistics import mean
from observations import GEOGRAPHY_DESIGN, PANELS, source_digest
from functools import lru_cache


@dataclass(frozen=True)
class Outcome:
    reform: str
    metric: str
    before: int
    after: int
    exposed: str
    control: str
    tolerance: float

    @property
    def period(self):
        return "aca" if self.reform == "expansion" else "recent"

    @property
    def placebo(self):
        return {"expansion": (2012, 2013), "credits": (2017, 2019), "unwinding": (2021, 2022)}[self.reform]


ROWS = [
    Outcome("expansion", metric, 2013, year, group, "", tol)
    for year in (2014, 2018)
    for metric, group, tol in (("uninsured", "low", 2), ("cost/discharge", "hospital", 250))
] + [
    Outcome("credits", metric, 2019, 2022, "older", "younger", 1.5) for metric in ("uninsured", "direct")
] + [
    Outcome("unwinding", metric, 2022, 2023, "low", "middle", 2) for metric in ("medicaid", "uninsured")
]


def read_months(directory, state, period, path, seed):
    name = f"{state}-{period}-{seed}-{path}.jsonl"
    files = list(directory.rglob(name))
    if len(files) != 1:
        raise ValueError(f"Expected one artifact file {name}, got {len(files)}")
    rows = [json.loads(line) for line in files[0].read_text().splitlines()]
    start, stop = (2010, 2019) if period == "aca" else (2017, 2023)
    expected = [(y, m) for y in range(start, stop + 1) for m in range(1, 13)]
    if [(r["year"], r["month"]) for r in rows] != expected:
        raise ValueError(f"Incomplete or repeated months in {files[0]}")
    if any((r["state"], r["path"], r["seed"]) != (state, path, seed) for r in rows):
        raise ValueError(f"File content disagrees with its name: {files[0]}")
    return rows, source_digest(files[0])


def annual_model(rows, fiscal_weights):
    years = {}
    for i, row in enumerate(rows):
        y = row["year"]
        annual = years.setdefault(y, {})
        for group in ("low", "middle", "older", "younger"):
            cell = annual.setdefault(group, defaultdict(int))
            for name, value in row[group].items():
                cell[name] += value
        weight = fiscal_weights[row["month"] - 1] / sum(fiscal_weights)
        if i >= 11 and weight > 0:
            fiscal = rows[i-11:i+1]
            discharges = sum(r["admissions"] for r in fiscal)
            if discharges <= 0:
                raise ValueError("Hospital window without a discharge")
            value = sum(r["hospital_cost"] for r in fiscal) / discharges
            annual["cost/discharge"] = annual.get("cost/discharge", 0) + weight * value
    return years


def level(data, state, year, group, metric):
    row = data[state][year]
    if group == "hospital":
        return row[metric]
    cell = row[group]
    return 100 * cell[metric] / cell["people"]


@lru_cache
def expansion_comparisons(states):
    if list(states) == PANELS.get("geography"):
        groups = json.loads(GEOGRAPHY_DESIGN.read_text())["expansion_controls"]
        if not all(t in states and cs and all(c in states for c in cs) for t, cs in groups.items()):
            raise ValueError("Invalid registered expansion comparison")
        return list(groups.items())
    return [(t, [c]) for t,c in zip(states[::2], states[1::2], strict=True)]


def contrast(data, states, row, before, after):
    def delta(state, group):
        return level(data, state, after, group, row.metric) - level(data, state, before, group, row.metric)
    if row.reform == "expansion":
        return [delta(t, row.exposed) - mean(delta(c, row.exposed) for c in controls)
                for t, controls in expansion_comparisons(tuple(states))]
    return [delta(s, row.exposed) - delta(s, row.control) for s in states]


def margin(levels, states, row, before, after):
    if row.exposed == "hospital" or "replicate_rates" not in levels[states[0]][before][row.exposed]:
        return None
    variance = 0.0
    for year in (before, after):
        def estimate(rep):
            def rate(state, group):
                if rep is None:
                    return level(levels, state, year, group, row.metric)
                return levels[state][year][group]["replicate_rates"][row.metric][rep]
            if row.reform == "expansion":
                return mean(rate(t, row.exposed) - mean(rate(c, row.exposed) for c in controls)
                            for t, controls in expansion_comparisons(tuple(states)))
            return mean(rate(s, row.exposed)-rate(s, row.control) for s in states)
        full = estimate(None)
        variance += (4/80)*sum((estimate(r)-full)**2 for r in range(80))
    return 1.645 * variance**0.5


def save_csv(path, rows):
    with path.open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def freeze(args):
    states = PANELS[args.panel]
    schedules = json.loads(args.schedule.read_text())["states"]
    fingerprints, model, levels = {}, {}, []
    history_by_seed = {}
    for state in states:
        for period, paths in (("aca", ["history", "without-expansion"]), ("recent", ["history", "without-credits", "without-unwinding"])):
            for path in paths:
                for seed in range(3):
                    months, digest = read_months(args.raw, state, period, path, seed)
                    if any(row.get("initial_people", 30000) != 30000 for row in months):
                        raise ValueError("Registered sample requires 30,000 initial people")
                    if args.panel in ("reserve", "geography") and any("initial_people" not in row for row in months):
                        raise ValueError("Reserve simulations must record their initial population")
                    history_key = (state, period, seed)
                    if path == "history":
                        history_by_seed[history_key] = months
                    else:
                        start = {"without-expansion": (2014, 1), "without-credits": (2021, 4),
                                 "without-unwinding": (2023, 4)}[path]
                        for actual, withheld in zip(history_by_seed[history_key], months, strict=True):
                            if (actual["year"], actual["month"]) >= start:
                                break
                            if any(actual[key] != withheld[key] for key in actual if key != "path"):
                                raise ValueError(f"Paths diverged before {start}: {state}, {path}, seed {seed}")
                    fingerprints[f"{state}-{period}-{seed}-{path}"] = digest
                    annual = annual_model(months, schedules[state])
                    model.setdefault((period, path, seed), {})[state] = annual
                    for year, annual_row in annual.items():
                        levels.append(dict(state=state, period=period, path=path, seed=seed, year=year, values=annual_row))
    forecasts = []
    for row in ROWS:
        item = dict(reform=row.reform, metric=row.metric, year=row.after, tolerance=row.tolerance)
        for path, label in (("history", "predicted"), ("without-"+row.reform, "without_policy")):
            seeds = []
            for seed in range(3):
                estimates = contrast(model[row.period, path, seed], states, row, row.before, row.after)
                seeds.append(mean(estimates))
                item[f"{label}_state_contrasts_{seed}"] = json.dumps(estimates)
            item[label] = mean(seeds)
            item[label+"_seeds"] = json.dumps(seeds)
        placebo = [mean(contrast(model[row.period, "history", seed], states, row, *row.placebo)) for seed in range(3)]
        item["predicted_placebo"] = mean(placebo)
        item["policy_contribution"] = item["predicted"] - item["without_policy"]
        forecasts.append(item)
    args.out.mkdir(parents=True, exist_ok=True)
    save_csv(args.out / "predictions.csv", forecasts)
    (args.out / "model_levels.json").write_text(json.dumps(levels, separators=(",", ":")) + "\n")
    manifest = dict(panel=args.panel, model_commit=args.revision, runner=args.run, people=30000,
                    seeds=[0,1,2], input_hashes=fingerprints, schedule_sha256=source_digest(args.schedule),
                    predictions_sha256=source_digest(args.out / "predictions.csv"),
                    levels_sha256=source_digest(args.out / "model_levels.json"))
    if args.panel == "geography":
        manifest["design_sha256"] = source_digest(GEOGRAPHY_DESIGN)
    (args.out / "freeze.json").write_text(json.dumps(manifest, indent=2) + "\n")


def score(args):
    states = PANELS[args.panel]
    observed = json.loads(args.observed.read_text())["states"]
    levels = {s: {int(y): dict(cells) for y, cells in observed[s]["acs"].items()} for s in states}
    for state in states:
        for y, cms in observed[state]["cms"].items():
            levels[state][int(y)]["cost/discharge"] = cms["cost"] / cms["discharges"]
    manifest = json.loads((args.out / "freeze.json").read_text())
    if args.panel == "geography" and manifest.get("design_sha256") != source_digest(GEOGRAPHY_DESIGN):
        raise ValueError("Geographic design changed since the forecasts were locked")
    if manifest["panel"] != args.panel or manifest["predictions_sha256"] != source_digest(args.out / "predictions.csv"):
        raise ValueError("Panel or prediction file changed since freeze")
    predictions = list(csv.DictReader((args.out / "predictions.csv").open()))
    results = []
    local = []
    for row, saved in zip(ROWS, predictions, strict=True):
        if (saved["reform"], saved["metric"], int(saved["year"])) != (row.reform, row.metric, row.after):
            raise ValueError("Unexpected prediction order")
        values = contrast(levels, states, row, row.before, row.after)
        actual = mean(values)
        predicted = float(saved["predicted"])
        prior = contrast(levels, states, row, *row.placebo)
        placebo = mean(prior)
        if args.panel == "geography":
            units = list(dict(expansion_comparisons(tuple(states)))) if row.reform == "expansion" else states
            history = [json.loads(saved[f"predicted_state_contrasts_{seed}"]) for seed in range(3)]
            alternative = [json.loads(saved[f"without_policy_state_contrasts_{seed}"]) for seed in range(3)]
            historical_means = [mean(xs) for xs in zip(*history, strict=True)]
            alternative_means = [mean(xs) for xs in zip(*alternative, strict=True)]
            span = (row.after - row.before) / (row.placebo[1] - row.placebo[0])
            for state, observed_change, forecast, counterfactual, previous in zip(
                    units, values, historical_means, alternative_means, prior, strict=True):
                local.append(dict(reform=row.reform, metric=row.metric, year=row.after, state=state,
                                  observed=observed_change, predicted=forecast, without_policy=counterfactual,
                                  historical_trend=previous * span, tolerance=row.tolerance,
                                  error=forecast - observed_change, within=abs(forecast - observed_change) <= row.tolerance))
        error = predicted - actual
        results.append(dict(reform=row.reform, metric=row.metric, year=row.after, actual=actual, predicted=predicted,
                            sampling_moe90=margin(levels, states, row, row.before, row.after),
                            placebo_moe90=margin(levels, states, row, *row.placebo),
                            error=error, tolerance=row.tolerance, within=abs(error)<=row.tolerance,
                            sign=(abs(actual)<=row.tolerance or predicted*actual>0),
                            placebo=placebo, pretrend_ok=abs(placebo)<=row.tolerance,
                            policy_contribution=float(saved["policy_contribution"]), components=json.dumps(values)))
    save_csv(args.out / "results.csv", results)
    if local:
        save_csv(args.out / "local_results.csv", local)
    comparison = {}
    for reform in ("expansion", "credits", "unwinding"):
        rows = [r for r in results if r["reform"] == reform]
        model = mean(abs(r["error"])/r["tolerance"] for r in rows)
        zero = mean(abs(r["actual"])/r["tolerance"] for r in rows)
        comparison[reform] = dict(rows=len(rows), within=sum(r["within"] and r["sign"] for r in rows),
                                 normalized_mae=model, zero_normalized_mae=zero, beats_zero=model < zero,
                                 pretrends_within=all(r["pretrend_ok"] for r in rows))
        print(f"{reform}: normalized MAE {model:.2f}, zero {zero:.2f}, within {sum(r['within'] and r['sign'] for r in rows)}/{len(rows)}, pretrend {all(r['pretrend_ok'] for r in rows)}")
    passed = all(r["within"] and r["sign"] for r in results) and all(v["beats_zero"] for v in comparison.values())
    report = dict(panel=args.panel, model_commit=manifest["model_commit"],
                  forecast_gate_passed=passed, pretrends_within=all(r["pretrend_ok"] for r in results),
                  observation_sha256=source_digest(args.observed), reforms=comparison)
    (args.out / "score.json").write_text(json.dumps(report, indent=2) + "\n")
    for r in results:
        print(f"{r['reform']:10} {r['year']} {r['metric']:15} observed {r['actual']:8.2f} forecast {r['predicted']:8.2f} policy {r['policy_contribution']:8.2f} placebo {r['placebo']:8.2f}")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("panel", choices=PANELS)
    p.add_argument("--out", type=Path, required=True)
    actions = p.add_subparsers(dest="action", required=True)
    f = actions.add_parser("freeze")
    f.add_argument("--schedule", required=True, type=Path)
    f.add_argument("--raw", required=True, type=Path)
    f.add_argument("--revision", required=True)
    f.add_argument("--run", required=True)
    s = actions.add_parser("score")
    s.add_argument("--observed", type=Path, required=True)
    a = p.parse_args()
    (freeze if a.action == "freeze" else score)(a)


if __name__ == "__main__":
    main()
