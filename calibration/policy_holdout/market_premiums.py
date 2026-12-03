"""Compare filed exchange prices to predictions already emitted by a frozen run."""
import argparse
import csv
import json
from pathlib import Path
from statistics import mean

from observations import ROOT, source_digest
from score import save_csv


def january_rates(raw, state, lock):
    runs = []
    for seed in lock["seeds"]:
        key = f"{state}-recent-{seed}-history"
        matches = list(raw.rglob(key + ".jsonl"))
        if len(matches) != 1 or source_digest(matches[0]) != lock["input_hashes"][key]:
            raise ValueError(f"Missing or changed historical path for {key}")
        rows = [json.loads(line) for line in matches[0].read_text().splitlines()]
        runs.append({r["year"]: r["benchmark_premium_age_27"] for r in rows if r["month"] == 1})
    return {year: [run[year] for run in runs] for year in range(2017, 2022)}


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--raw", required=True, type=Path)
    p.add_argument("--out", required=True, type=Path)
    a = p.parse_args()
    lock = json.loads((ROOT / "geography/freeze.json").read_text())
    states = set(json.loads((ROOT / "geography/design.json").read_text())["states"])
    comparisons = []
    with (ROOT / "development/cms_benchmark_age27.csv").open() as f:
        for row in csv.DictReader(f):
            state = row["state"]
            if state not in states:
                continue
            rates = january_rates(a.raw, state, lock)
            for year, prices in rates.items():
                observation = row[str(year)]
                present = sum(price > 0 for price in prices)
                estimate = mean(prices) if present == len(prices) else None
                actual_change = model_change = None
                if year > 2017 and observation and row[str(year-1)]:
                    actual_change = float(observation) - float(row[str(year-1)])
                    if estimate is not None and min(rates[year-1]) > 0:
                        model_change = estimate - mean(rates[year-1])
                comparisons.append(dict(state=state, year=year, observed=observation, predicted=estimate,
                                        seeds_with_market=present, seed_prices=json.dumps(prices),
                                        observed_change=actual_change, predicted_change=model_change))
    save_csv(a.out, comparisons)
    for year in range(2018, 2022):
        observed = [r for r in comparisons if r["year"] == year and r["observed_change"] is not None]
        matched = [r for r in observed if r["predicted_change"] is not None]
        if not matched:
            print(f"{year}: no fully simulated markets among {len(observed)} observed changes")
            continue
        model = mean(abs(r["predicted_change"] - r["observed_change"]) for r in matched)
        zero = mean(abs(r["observed_change"]) for r in matched)
        print(f"{year}: {len(matched)}/{len(observed)} markets, change MAE {model:.2f}, zero {zero:.2f}")


if __name__ == "__main__":
    main()
