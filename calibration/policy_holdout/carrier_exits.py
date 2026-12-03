"""Extract end-of-month exits from HEALTHSIM_CARRIER_BOOKS=1 policy_holdout JSONL histories."""
import argparse
import csv
import json
import sys
from pathlib import Path


def exits(path):
    previous = {}
    last_date = None
    with path.open() as stream:
        for line in stream:
            row = json.loads(line)
            date = 12 * row["year"] + row["month"]
            if last_date is not None and date != last_date + 1:
                raise ValueError(f"Nonconsecutive months in {path}")
            last_date = date
            current = {}
            for firm in row["carrier_books"]:
                issuer = firm["id"]
                if firm["status"]["state"] == "active":
                    current[issuer] = firm
                    continue
                prior = previous.get(issuer)
                yield [row["state"], row["seed"], row["year"], row["month"], issuer,
                       firm["name"], firm["founded"], firm["status"]["reason"],
                       f'{firm["capital"]:.2f}', prior["group_members"] if prior else ""]
            previous = current


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("history", type=Path, nargs="+")
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["state", "seed", "year", "month", "carrier_id", "carrier_name",
                     "founded_simulation_month", "reason", "capital_dollars", "group_members_previous_month"])
    for path in args.history:
        writer.writerows(exits(path))
