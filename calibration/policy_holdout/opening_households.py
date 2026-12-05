"""Build weighted household rosters from pre-origin ACS demographic and relationship records."""
import argparse
import csv
import hashlib
import io
import json
import zipfile
from collections import defaultdict
from pathlib import Path

from observations import fetch, source_digest
from start_population import STATES

DRAWS = 2048
# California Department of Finance's 2000-PUMA concordance (the 2008 county origin).
COUNTY_PUMAS = {"06019": range(3301, 3403), "06029": range(3800, 3904),
                "06077": range(1901, 2003), "06099": range(2500, 2603)}


def records(path, fields):
    """Read only the requested columns. Each name can have a vintage-specific alias."""
    with zipfile.ZipFile(path) as archive:
        for member in archive.namelist():
            if not member.lower().endswith(".csv"):
                continue
            with archive.open(member) as raw, io.TextIOWrapper(raw, encoding="utf-8-sig", newline="") as stream:
                rows = csv.reader(stream)
                header = [k.strip().upper() for k in next(rows)]
                indexes = [next(header.index(k) for k in field.split("|") if k in header) for field in fields]
                for row in rows:
                    yield [row[i].strip() for i in indexes]


def draw(rows):
    """Systematic PPS sample with integer midpoints after stratification and stable tie-breaking."""
    rows.sort(key=lambda r: (len(r[2])//3, r[2][0]//5, r[2][1]//32,
                             hashlib.blake2s(r[0].encode(), digest_size=8).digest()))
    total = sum(weight for _, weight, _ in rows)
    if not total:
        raise ValueError("No weighted records")
    sampled = []
    i, cumulative = 0, rows[0][1]
    for k in range(DRAWS):
        while 2 * DRAWS * cumulative <= (2*k+1)*total:
            i += 1
            cumulative += rows[i][1]
        sampled.append(rows[i][2])
    return total, sampled


def composition(rows):
    weight = people = children = links = 0
    age_bands = [0]*18
    for w, members in rows:
        weight += w
        people += w * (len(members)//3)
        for age, role in zip(members[::3], members[1::3], strict=True):
            age_bands[min(age//5, 17)] += w
            children += w * (age < 18)
            links += w * (role % 32 in (2, 3, 4))
    return {"mean_size": people/weight, "under18_share": children/people, "child_of_head_share": links/people,
            "age_shares": [n/people for n in age_bands]}


def write_market(out, code, year, households, singles, sources):
    before = sum(len(members)//3 * weight for _, weight, members in households)
    weights, sample = draw(households)
    group_count, group_sample = draw(singles) if singles else (0, [])
    block = bytearray()
    for members in sample + group_sample:
        block.append(len(members)//3)
        block.extend(members)
    name = f"{code}-{year}"
    (out / (name+".bin")).write_bytes(block)
    audit = {"market": code, "year": year, "households": weights, "household_residents": before,
             "group_residents": group_count, "household_draws": len(sample), "group_draws": len(group_sample),
             "source_sha256": sources, "roster_sha256": hashlib.sha256(block).hexdigest(),
             "source_households": composition((w, m) for _, w, m in households),
             "sample_households": composition((1, m) for m in sample)}
    if group_sample:
        audit["source_group_quarters"] = composition((w, m) for _, w, m in singles)
        audit["sample_group_quarters"] = composition((1, m) for m in group_sample)
    (out / (name+".json")).write_text(json.dumps(audit, sort_keys=True)+"\n")


def extract(state, year, cache, out):
    base = f"https://www2.census.gov/programs-surveys/acs/data/pums/{year}/1-Year/"
    housing, persons = [fetch(base+f"csv_{kind}{state.lower()}.zip", cache) for kind in ("h", "p")]
    units = {}
    for serial, kind, count, w, puma in records(housing, ["SERIALNO", "TYPE", "NP", "WGTP", "PUMA"]):
        if kind == "1" and int(count or 0) > 0:
            if serial in units or int(w) <= 0:
                raise ValueError(f"Invalid housing weight or duplicate address {serial}")
            units[serial] = (int(w), int(count), int(puma), [])
    group = defaultdict(list)
    for serial, order, age, sex, role, sub, relation, w, puma in records(persons,
            ["SERIALNO", "SPORDER", "AGEP", "SEX", "RELP|REL", "SFN", "SFR", "PWGTP", "PUMA"]):
        role, age, sex = int(role), int(age), int(sex)
        sub, relation = int(sub or 0), int(relation or 0)
        if not (0 <= role <= 17 and 0 <= age <= 115 and sex in (1, 2) and 0 <= sub <= 4 and 0 <= relation <= 6):
            raise ValueError("Unknown ACS relationship or age code")
        data = bytes((age, role + 32*(sex-1), sub*8 + relation))
        if role in (16, 17):
            group[int(puma)].append((serial+"-"+order, int(w), data))
        else:
            units[serial][3].append((int(order), data))
    homes = defaultdict(list)
    for serial, (w, count, puma, members) in units.items():
        members.sort()
        if len(members) != count or members[0][1][1] % 32 != 0 or any(data[1]%32 == 0 for _, data in members[1:]):
            raise ValueError(f"Unmatched ACS householder or resident count at {serial}")
        homes[puma].append((serial, w, b"".join(data for _, data in members)))
    sources = {"housing": source_digest(housing), "people": source_digest(persons)}
    areas = {state: set(homes) | set(group)}
    if (state, year) == ("CA", 2008):
        areas.update(COUNTY_PUMAS)
    for code, pumas in areas.items():
        write_market(out, code, year, [row for p in pumas for row in homes[p]],
                     [row for p in pumas for row in group[p]], sources)


def assemble(raw, out):
    expected = {(s, y) for s in STATES for y in (2008, 2015)} | {(s, 2008) for s in COUNTY_PUMAS}
    index, diagnostics, binary = [], [], bytearray()
    for path in sorted(raw.rglob("*.json")):
        data = json.loads(path.read_bytes())
        key = (data["market"], data["year"])
        if key not in expected:
            raise ValueError(f"Duplicate or unexpected market {key}")
        expected.remove(key)
        block = path.with_suffix(".bin").read_bytes()
        if hashlib.sha256(block).hexdigest() != data["roster_sha256"]:
            raise ValueError("Opening roster digest mismatch")
        index.append((*key, data["households"], data["group_residents"], data["household_draws"], data["group_draws"], len(binary), len(block)))
        diagnostics.append(data)
        binary.extend(block)
    if expected:
        raise ValueError(f"Missing markets {expected}")
    (out / "acs_opening_households.bin").write_bytes(binary)
    with (out / "acs_opening_households.csv").open("w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(("market", "survey_year", "households", "group_residents", "household_draws", "group_draws", "offset", "length"))
        writer.writerows(index)
    (out / "acs_opening_households_audit.jsonl").write_text("".join(json.dumps(d, sort_keys=True)+"\n" for d in diagnostics))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    g = p.add_mutually_exclusive_group(required=True)
    g.add_argument("--shard", type=int, choices=range(8))
    g.add_argument("--assemble", type=Path)
    p.add_argument("--cache", type=Path)
    p.add_argument("--out", required=True, type=Path)
    a = p.parse_args()
    a.out.mkdir(parents=True, exist_ok=True)
    if a.assemble:
        assemble(a.assemble, a.out)
    else:
        a.cache.mkdir(parents=True, exist_ok=True)
        for state in STATES[a.shard::8]:
            for year in (2008, 2015):
                extract(state, year, a.cache, a.out)
