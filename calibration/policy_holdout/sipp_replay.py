"""Compare a national model replay with already opened SIPP outcomes and coverage sources."""
import argparse
import csv
import json
from pathlib import Path
from statistics import mean

from hcai_forecast import LOCAL
from sipp_forecast import ROWS, freeze
from sipp_score import score


def write_rows(path, rows):
    if not rows:
        raise ValueError(f"No data for {path}")
    with path.open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def replay(raw, revision, run, components, output):
    forecast = freeze(raw, revision, run)
    locked = json.loads((LOCAL / "coverage_results.json").read_text())["observations"]
    opening = json.loads((LOCAL / "coverage_forecast.json").read_text())["december_counts"]
    result = score(forecast, {int(y): v for y, v in locked.items()})
    output.mkdir(parents=True, exist_ok=True)
    metadata = {k: forecast[k] for k in ("engine", "interview_revision", "run", "histories_sha256")}
    metadata.update(rows=result["rows"], reforms=result["reforms"])
    (output / "coverage.json").write_text(json.dumps(metadata, indent=2, sort_keys=True, allow_nan=False) + "\n")

    required = {(year, group) for row in ROWS for year in (row.before, row.after)
                for group in (row.exposed, row.comparison)}
    seen, sources = set(), []
    for path in sorted(components.rglob("sipp-observed-*.json")):
        record = json.loads(path.read_text())
        groups = record.pop("sources_by_group")
        year = record["year"]
        if locked[str(year)] != record:
            raise ValueError(f"Source decomposition differs from the original observation for {year}")
        for group, estimates in groups.items():
            if (year, group) in seen:
                raise ValueError(f"Duplicate group {year} {group}")
            seen.add((year, group))
            period = "aca" if group in ("early", "non") else "recent"
            for metric, observed in sorted(estimates.items()):
                def predicted(levels, y):
                    cells = [levels[f"{period}-{seed}-history"][y][group] for seed in range(3)]
                    return mean(100 * v[metric] / v["people"] for v in cells)
                sources.append(dict(year=year, group=group, source=metric, survey_percent=observed,
                                    frozen_percent=predicted(opening, str(year)),
                                    replay_percent=predicted(forecast["december_counts"], year)))
    if not required <= seen:
        raise ValueError(f"Missing coverage sources for {sorted(required - seen)}")
    write_rows(output / "sources.csv", sources)

    market_rows = []
    missing = 0
    for path in sorted(raw.rglob("US-recent-*-history.jsonl")):
        with path.open() as stream:
            for row in map(json.loads, stream):
                market = row.get("individual_market")
                if market is None:
                    missing += 1
                    continue
                sellers = market["exchange_sellers_by_region"]
                market_rows.append(dict(seed=row["seed"], year=row["year"], month=row["month"],
                                        medical_sellers=market["medical_sellers"], regions=len(sellers),
                                        regions_with_exchange_seller=sum(v > 0 for v in sellers),
                                        exchange_members=market["exchange_members"],
                                        off_exchange_members=market["off_exchange_members"],
                                        reported_benchmark_age_27=row["benchmark_premium_age_27"]))
    if market_rows:
        if missing:
            raise ValueError("Incomplete individual market history")
        write_rows(output / "individual_market.csv", market_rows)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--raw", required=True, type=Path)
    p.add_argument("--revision", required=True)
    p.add_argument("--run", required=True, type=int)
    p.add_argument("--components", required=True, type=Path)
    p.add_argument("--out", required=True, type=Path)
    a = p.parse_args()
    replay(a.raw, a.revision, a.run, a.components, a.out)
