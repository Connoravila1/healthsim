"""Estimate insurance sources by income and citizenship before California county expansions."""
import argparse
from collections import defaultdict
import json
import math
from pathlib import Path

from observations import fetch, source_digest
from opening_households import COUNTY_PUMAS, records

SOURCE = "https://www2.census.gov/programs-surveys/acs/data/pums/2008/1-Year/csv_pca.zip"
N_REPLICATES = 80
FIELDS = ["PUMA", "AGEP", "RELP|REL", "ESR", "POVPIP", "CIT", "HICOV", "HINS1", "HINS2", "HINS3", "HINS4"]


def count_estimate(weights):
    estimate, *replicates = weights
    variance = 4 / N_REPLICATES * sum((r - estimate) ** 2 for r in replicates)
    return {"estimate": estimate, "margin90": round(1.645 * math.sqrt(variance))}


def extract(path):
    county_for = {p: county for county, pumas in COUNTY_PUMAS.items() for p in pumas}
    counts = defaultdict(lambda: [0] * (1 + N_REPLICATES))
    fields = FIELDS + ["PWGTP"] + [f"PWGTP{i}" for i in range(1, N_REPLICATES + 1)]
    for row in records(path, fields):
        puma, age, relation, employment, poverty, citizenship, covered, job, direct, medicare, medicaid = row[:len(FIELDS)]
        county = county_for.get(int(puma))
        if not county or not 19 <= int(age) <= 64 or int(relation) == 16 or employment in ("4", "5") or not poverty:
            continue
        if int(poverty) > 138:
            continue
        if citizenship not in ("1", "2", "3", "4", "5") or any(v not in ("1", "2") for v in (covered, job, direct, medicare, medicaid)):
            raise ValueError(f"Unexpected citizenship or coverage code in {county}")
        weights = list(map(int, row[len(FIELDS):]))
        band = "0_to_80" if int(poverty) <= 80 else "81_to_138"
        sources = ["residents"]
        if covered == "2":
            sources.append("uninsured")
        for key, value in (("employer_union", job), ("direct_purchase", direct), ("medicare", medicare), ("medicaid_means_tested", medicaid)):
            if value == "1":
                sources.append(key)
        for group in ("all", "noncitizen" if citizenship == "5" else "citizen"):
            for source in sources:
                cell = counts[county, band, group, source]
                for i, w in enumerate(weights):
                    cell[i] += w
    if set(county_for.values()) != {k[0] for k in counts}:
        raise ValueError("Missing opening county")
    cells = [{"county": c, "poverty_percent": b, "citizenship": g, "coverage": k, **count_estimate(w)}
             for (c, b, g, k), w in sorted(counts.items())]
    return {"source": SOURCE, "source_sha256": source_digest(path), "year": 2008, "cells": cells}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", type=Path, required=True)
    cache = parser.parse_args().cache
    cache.mkdir(parents=True, exist_ok=True)
    result = extract(fetch(SOURCE, cache))
    print(json.dumps(result, indent=2, allow_nan=False))
