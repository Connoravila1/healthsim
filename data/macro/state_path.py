"""Project a supplied national historical macro path onto a state's realized unemployment."""
import argparse
import csv
from pathlib import Path

RATES = Path(__file__).with_name("state_unemployment.csv")


def write_path(national, state, output, rates_file=RATES, through=None):
    with rates_file.open() as f:
        reader = csv.DictReader(f)
        if state not in reader.fieldnames:
            raise ValueError(f"Missing area {state} in {rates_file.name}")
        rates = {row["date"]: float(row[state]) / 100 for row in reader}
    with national.open() as f, output.open("x") as dest:
        reader = csv.DictReader(f)
        writer = csv.DictWriter(dest, fieldnames=reader.fieldnames, lineterminator="\n")
        writer.writeheader()
        last = None
        for row in reader:
            month = row["date"][:7]
            if through and month > through:
                break
            row["unemployment_rate"] = format(rates[month], ".6f")
            writer.writerow(row)
            last = month
        if through and through != last:
            raise ValueError(f"Historical path did not reach {through}")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("national", type=Path)
    p.add_argument("state")
    p.add_argument("output", type=Path)
    p.add_argument("--rates", type=Path, default=RATES)
    p.add_argument("--through", help="last month required, YYYY-MM")
    a = p.parse_args()
    write_path(a.national, a.state, a.output, a.rates, a.through)
