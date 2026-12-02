#!/usr/bin/env python3
"""Merge policy-sweep shards (`healthsim-cli sweep`) and fit the estimate the custom mode uses between them.

    python3 web/build_sweep.py shards/*.json --out web/data/sweep.json

For every simulated combination the page shows the mean over its runs exactly. For the rest it uses a ridge
regression per outcome on the levers: one term per lever level, plus the interaction of every coverage model
with every other lever level (the coverage model changes what the other levers do). Each outcome's 5-fold
cross-validated error is written next to it so the page can say how rough an estimate is.

What a person pays, in dollars per person and year:
  taxes     health taxes (everything taxes finance, including the reference part every scenario pays)
  premiums  claims paid by private insurance plus its share of insurer administration (administration is split
            between private and public payers by their claims; the public share is inside taxes)
  out of pocket
  total     the three together
Standard library only.
"""

import argparse
import json
import random
from pathlib import Path

OUTCOMES = ["spend_pc", "total_paid_pc", "taxes_pc", "premiums_paid_pc", "oop_pc", "uninsured", "deaths_forgone_100k",
            "forgone_pp", "bankrupt_100k", "admin_share", "wait_primary"]


def derived(run):
    r = dict(run)
    claims = r["private_pc"] + r["public_pc"]
    private_admin = r["insurer_admin_pc"] * (r["private_pc"] / claims if claims > 0 else 0.0)
    r["premiums_paid_pc"] = r["private_pc"] + private_admin
    r["total_paid_pc"] = r["taxes_pc"] + r["premiums_paid_pc"] + r["oop_pc"]
    return r


def features(levels, dims):
    """Intercept, one-hot of every non-reference level, and coverage level x every other non-reference level."""
    x = [1.0]
    onehot = []
    for d, dim in enumerate(dims):
        for lv in range(1, len(dim["levels"])):
            onehot.append((d, lv, 1.0 if levels[d] == lv else 0.0))
    x += [v for _, _, v in onehot]
    cov = [v for d, _, v in onehot if d == 0]
    rest = [v for d, _, v in onehot if d != 0]
    x += [c * o for c in cov for o in rest]
    return x


def feature_names(dims):
    names = ["intercept"]
    one = [(d, lv) for d, dim in enumerate(dims) for lv in range(1, len(dim["levels"]))]
    names += [[d, lv] for d, lv in one]
    names += [[0, c, d, lv] for (dc, c) in one if dc == 0 for (d, lv) in one if d != 0]
    return names


def solve(a, b):
    """Gaussian elimination with partial pivoting."""
    n = len(a)
    m = [row[:] + [b[i]] for i, row in enumerate(a)]
    for c in range(n):
        p = max(range(c, n), key=lambda r: abs(m[r][c]))
        m[c], m[p] = m[p], m[c]
        piv = m[c][c] or 1e-12
        for r in range(n):
            if r != c and m[r][c]:
                f = m[r][c] / piv
                row_c = m[c]
                m[r] = [x - f * y for x, y in zip(m[r], row_c)]
    return [m[i][n] / (m[i][i] or 1e-12) for i in range(n)]


def ridge(xs, ys, lam):
    k = len(xs[0])
    a = [[0.0] * k for _ in range(k)]
    b = [0.0] * k
    for x, y in zip(xs, ys):
        nz = [(i, v) for i, v in enumerate(x) if v]
        for i, vi in nz:
            b[i] += vi * y
            row = a[i]
            for j, vj in nz:
                row[j] += vi * vj
    for i in range(1, k):
        a[i][i] += lam
    return solve(a, b)


def predict(beta, x):
    return sum(b * v for b, v in zip(beta, x) if v)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("shards", nargs="+")
    ap.add_argument("--out", required=True)
    ap.add_argument("--ridge", type=float, default=1.0)
    a = ap.parse_args()
    shards = [json.loads(Path(p).read_text()) for p in a.shards]
    head = shards[0]
    n = head["shard"][1]
    got = sorted(s["shard"][0] for s in shards)
    if got != list(range(n)):
        raise SystemExit(f"expected shards 0..{n - 1}, got {got}")
    dims = head["dims"]
    points = {}
    for s in shards:
        for p in s["points"]:
            runs = [derived(r) for r in p["runs"] if r]
            if not runs:
                continue
            points[",".join(map(str, p["levels"]))] = {k: round(sum(r[k] for r in runs) / len(runs), 5) for k in OUTCOMES}
    keys = list(points)
    xs = [features(list(map(int, k.split(","))), dims) for k in keys]
    model, err = {}, {}
    rng = random.Random(1)
    folds = [rng.randrange(5) for _ in keys]
    for o in OUTCOMES:
        ys = [points[k][o] for k in keys]
        model[o] = [round(b, 6) for b in ridge(xs, ys, a.ridge)]
        sq = []
        for f in range(5):
            tr = [i for i in range(len(keys)) if folds[i] != f]
            beta = ridge([xs[i] for i in tr], [ys[i] for i in tr], a.ridge)
            sq += [(predict(beta, xs[i]) - ys[i]) ** 2 for i in range(len(keys)) if folds[i] == f]
        err[o] = round((sum(sq) / max(len(sq), 1)) ** 0.5, 5)
    out = {
        "created": min(s["created"] for s in shards), "people": head["people"], "years": head["years"],
        "runs": head["runs"], "sample": head["sample"], "dims": dims, "outcomes": OUTCOMES,
        "points": points, "features": feature_names(dims), "model": model, "cv_rmse": err,
    }
    Path(a.out).parent.mkdir(parents=True, exist_ok=True)
    Path(a.out).write_text(json.dumps(out, separators=(",", ":")))
    print(f"{len(points)} combinations simulated, {len(out['features'])} terms per outcome. Cross-validated error:")
    for o in OUTCOMES:
        print(f"  {o}: {err[o]}")


if __name__ == "__main__":
    main()
