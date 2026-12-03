"""Score the frozen employee-plus-one forecasts against AHRQ MEPS-IC state tables."""
import argparse
import csv
import io
import zipfile
from pathlib import Path

from observations import ROOT, fetch, source_digest

DIRECTORY = ROOT / "development/employer_funding"
STATES = {"IL": "Illinois", "MO": "Missouri"}


def percent(cell):
    value = cell.strip().strip("*").strip()
    return float(value[:-1]) if value.endswith("%") else None


def observation(state, year, cache):
    name = STATES[state] + str(year)
    url = f"https://meps.ahrq.gov/mepsweb/data_stats/summ_tables/insr/excel/{year}/{name}.zip"
    archive = fetch(url, cache)
    with zipfile.ZipFile(archive) as z:
        files = [n for n in z.namelist() if n.lower().endswith(("-tableii.csv", "_tableii.csv"))]
        if len(files) != 1:
            raise ValueError(f"Missing state firm-size table in {archive}")
        with io.TextIOWrapper(z.open(files[0]), encoding="cp1252") as f:
            reader = csv.reader(f)
            header = next((row for row in reader if row and row[0].strip() == "Table No."), None)
            if header is None:
                raise ValueError(f"Missing table header in {archive}")
            keys = [label.strip() for label in header]
            rows = [dict(zip(keys, row)) for row in reader if row and row[0].strip().lower().rstrip(".") == "ii.e.4.b"]
    if not rows:
        return None, None, url, source_digest(archive)
    row, = rows
    description = row["Table Description"].lower().replace(" ", "-")
    if "self-insured" not in description or "employee-plus-one" not in description:
        raise ValueError(f"Unexpected table identity for {name}: {description}")
    return percent(row["Total"]), percent(row["Std. Err. Total"]), url, source_digest(archive)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", required=True, type=Path)
    args = parser.parse_args()
    args.cache.mkdir(parents=True, exist_ok=True)
    with (DIRECTORY / "forecasts.csv").open() as f:
        forecasts = list(csv.DictReader(f))
    expected = [(s, y) for s in STATES for y in range(2017, 2024)]
    if [(r["state"], int(r["year"])) for r in forecasts] != expected:
        raise ValueError("Incomplete or reordered frozen state-year forecasts")
    results = []
    prior = {}
    for row in forecasts:
        state, year = row["state"], int(row["year"])
        forecast = float(row["forecast_pct"])
        actual, se, url, digest = observation(state, year, args.cache)
        error = forecast - actual if actual is not None else None
        model_delta = observed_delta = None
        if state in prior and actual is not None and prior[state][1] is not None:
            model_delta, observed_delta = forecast - prior[state][0], actual - prior[state][1]
        results.append(dict(state=state, year=year, forecast_pct=forecast, observed_pct=actual,
                            survey_se_pp=se, error_pp=error, forecast_change_pp=model_delta,
                            observed_change_pp=observed_delta, source=url, source_sha256=digest))
        prior[state] = forecast, actual
    with (DIRECTORY / "results.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=list(results[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(results)


if __name__ == "__main__":
    main()
