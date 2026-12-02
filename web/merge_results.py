#!/usr/bin/env python3
"""Join result bundles written by `healthsim-cli bundle --only <scenario>` into one bundle.

    python3 web/merge_results.py part/baseline_us part/single_payer ... --out results

Each part is a directory with an index.json and its scenario files. The merged index lists the reference
scenario first and the rest by name, as `healthsim-cli bundle` does, and takes `created` and `people` from the
reference's part. Every part must have been run with the reference's seed (`--only` keeps it), the same people
count, and must not repeat a scenario.
"""

import argparse
import json
import shutil
from pathlib import Path

REFERENCE = "baseline_us"


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("parts", nargs="+")
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    sets, ref_index, people = {}, None, set()
    for part in map(Path, a.parts):
        index = json.loads((part / "index.json").read_text())
        people.add(index["people"])
        for s in index["sets"]:
            if s["name"] in sets:
                raise SystemExit(f"{s['name']} appears in more than one part")
            shutil.copyfile(part / s["file"], out / s["file"])
            sets[s["name"]] = s
            if s["name"] == REFERENCE:
                ref_index = index
    if ref_index is None:
        raise SystemExit(f"no part holds the reference scenario {REFERENCE}")
    if len(people) != 1:
        raise SystemExit(f"parts were run at different sizes: {sorted(people)}")
    order = [REFERENCE] + sorted(n for n in sets if n != REFERENCE)
    merged = {"version": ref_index["version"], "created": ref_index["created"], "people": ref_index["people"],
              "reference": REFERENCE, "sets": [sets[n] for n in order]}
    (out / "index.json").write_text(json.dumps(merged, separators=(",", ":")))
    print(f"merged {len(order)} scenarios into {out}")


if __name__ == "__main__":
    main()
