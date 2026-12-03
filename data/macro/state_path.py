"""Project a supplied national historical macro path onto a state's realized unemployment."""
import argparse
import csv
from pathlib import Path

RATES = Path(__file__).with_name("state_unemployment.csv")


def write_path(national, state, output):
    with RATES.open() as f:
        reader = csv.DictReader(f)
        if state not in reader.fieldnames:
            raise ValueError(f"Missing state {state} in {RATES.name}")
        rates = {row["date"]: float(row[state]) / 100 for row in reader}
    with national.open() as f, output.open("x") as dest:
        reader = csv.DictReader(f)
        writer = csv.DictWriter(dest, fieldnames=reader.fieldnames, lineterminator="\n")
        writer.writeheader()
        for row in reader:
            row["unemployment_rate"] = format(rates[row["date"][:7]], ".6f")
            writer.writerow(row)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("national", type=Path)
    p.add_argument("state")
    p.add_argument("output", type=Path)
    a = p.parse_args()
    write_path(a.national, a.state, a.output)
