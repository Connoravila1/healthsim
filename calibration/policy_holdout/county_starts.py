"""Pre-policy 2008 ACS population and labor inputs for the California county comparison."""
import argparse
import json
from pathlib import Path

from observations import fetch, source_digest
from start_population import extract
from opening_households import COUNTY_PUMAS


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", required=True, type=Path)
    args = parser.parse_args()
    args.cache.mkdir(parents=True, exist_ok=True)
    url = "https://www2.census.gov/programs-surveys/acs/data/pums/2008/1-Year/csv_pca.zip"
    path = fetch(url, args.cache)
    digest = source_digest(path)
    # California Department of Finance's 2000-vintage county to PUMA concordance.
    for county, pumas in COUNTY_PUMAS.items():
        profile = extract(path, pumas)
        print(json.dumps(dict(state=county, year=2008, source_sha256=digest, **profile), separators=(",", ":")))
