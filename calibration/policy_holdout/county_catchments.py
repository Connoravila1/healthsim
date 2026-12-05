"""Allocate 2000 tract residents to the nearest pre-policy general hospital's planning area."""
import argparse
import csv
import json
import math
import sys
import urllib.parse
import zipfile
from collections import Counter
from pathlib import Path

from county_hospital_starts import COUNTIES, RESOURCE
from observations import fetch, source_digest

GAZETTEER = "https://www2.census.gov/geo/docs/maps-data/data/gazetteer/"
# Both counts are the 2000 Census enumerations, before the market origin.
TOTALS = {"06019": 799407, "06029": 661645, "06077": 563598, "06099": 446997}


def angle(lat1, lon1, lat2, lon2):
    a, b = map(math.radians, (lat1, lat2))
    return math.sin((b-a)/2)**2 + math.cos(a)*math.cos(b)*math.sin(math.radians(lon2-lon1)/2)**2


def extract(cache):
    query = urllib.parse.urlencode(dict(resource_id=RESOURCE, fields="FAC_NO,COUNTY,HFPA,ZIP_CODE,TYPE_CARE",
                                        filters=json.dumps({"COUNTY": list(COUNTIES)}), sort="_id", limit=1000))
    addresses = fetch("https://data.chhs.ca.gov/api/3/action/datastore_search?" + query, cache)
    tracts, zctas = [fetch(GAZETTEER + name, cache) for name in ("ustracts2k.zip", "zcta5.zip")]
    for p in (addresses, tracts, zctas):
        print(p.name, source_digest(p), file=sys.stderr)
    raw = json.loads(addresses.read_bytes())
    if not raw["success"] or len(raw["result"]["records"]) != raw["result"]["total"]:
        raise ValueError("Incomplete opening addresses")
    hospitals = {fips: [] for fips in COUNTIES.values()}
    with zipfile.ZipFile(zctas) as archive:
        member, = archive.namelist()
        with archive.open(member) as stream:
            points = {r[2:7].decode(): (float(r[136:146]), float(r[146:157])) for r in stream if r[:2] == b"CA"}
    for r in raw["result"]["records"]:
        if r["TYPE_CARE"] == "GENERAL":
            zip_code = str(r["ZIP_CODE"]).strip()[:5]
            # The financial return uses a mailing ZIP with no 2000 ZCTA. The state's
            # 2008 utilization return gives its street ZIP, filed April 9, 2009.
            # https://lfis.hcai.ca.gov/Utilization/Report/32798
            if (int(r["FAC_NO"]), zip_code) == (106100717, "93715"):
                zip_code = "93721"
            hospitals[COUNTIES[r["COUNTY"]]].append((int(r["FAC_NO"]), int(r["HFPA"]), *points[zip_code]))
    counts = Counter()
    with zipfile.ZipFile(tracts) as archive:
        member, = archive.namelist()
        with archive.open(member) as stream:
            for row in stream:
                fips = row[2:7].decode()
                if fips not in hospitals:
                    continue
                population = int(row[13:22])
                lat, lon = map(float, row[87:].split())
                nearest = min(hospitals[fips], key=lambda h: (angle(lat, lon, h[2], h[3]), h[0]))
                counts[fips, nearest[1]] += population
    for fips, total in TOTALS.items():
        if sum(n for (county, _), n in counts.items() if county == fips) != total:
            raise ValueError(f"Tract population did not reconcile for {fips}")
        if {a for (c, a), n in counts.items() if c == fips and n > 0} != {h[1] for h in hospitals[fips]}:
            raise ValueError(f"Missing planning area for {fips}")
    return [(county, area, n) for (county, area), n in sorted(counts.items())]


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--cache", required=True, type=Path)
    a = p.parse_args()
    a.cache.mkdir(exist_ok=True, parents=True)
    rows = extract(a.cache)
    output = csv.writer(sys.stdout, lineterminator="\n")
    output.writerow(("county", "planning_area", "resident_population_2000"))
    output.writerows(rows)
