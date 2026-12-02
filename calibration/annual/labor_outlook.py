"""Write the historical next year's unemployment path as a partial forecast input."""
import csv
import sys
from pathlib import Path


def labor_outlook(origin):
    series = "us_2017_2024.csv" if origin >= 2019 else "us_2010_2024.csv"
    if origin <= 2012:
        series = "us_2006_2013.csv"
    with (Path(__file__).resolve().parents[2] / "data" / "macro" / series).open() as f:
        rates = {row["date"]: float(row["unemployment_rate"]) for row in csv.DictReader(f)}
    for month in range(1, 13):
        date = f"{origin + 1:04d}-{month:02d}"
        print(f'[months."{date}"]\nunemployment_rate = {rates[date]}\n')


if __name__ == "__main__":
    labor_outlook(int(sys.argv[1]))
