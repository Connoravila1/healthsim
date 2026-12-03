"""Diagnose coverage composition in an already-opened low-income adult baseline."""
import argparse
import csv
import io
import json
import zipfile
from pathlib import Path
from observations import fetch, source_digest


def survey_cells(path):
    counts = [[0]*6 for _ in range(36)]
    with zipfile.ZipFile(path) as archive:
        members = [name for name in archive.namelist() if name.lower().endswith(".csv")]
        if not members:
            raise ValueError("No Census person CSV")
        children = set()
        for name in members:
            with archive.open(name) as raw, io.TextIOWrapper(raw, encoding="utf-8-sig") as stream:
                rd = csv.reader(stream)
                cols = [c.strip().upper() for c in next(rd)]
                sid, age, rel = [cols.index(k) for k in ("SERIALNO", "AGEP", "RELP")]
                for row in rd:
                    if int(row[age]) < 18 and int(row[rel]) < 16:
                        children.add(row[sid].strip())
        for name in members:
            with archive.open(name) as raw, io.TextIOWrapper(raw, encoding="utf-8-sig") as stream:
                rd = csv.reader(stream)
                cols = [c.strip().upper() for c in next(rd)]
                ix = [cols.index(k) for k in ("SERIALNO", "AGEP", "RELP", "POVPIP", "ESR", "PWGTP", "HICOV", "HINS4", "HINS1", "HINS2", "HINS3")]
                for row in rd:
                    sid, age, rel, pov, esr, wt, any_cov, medicaid, employer, direct, medicare = [row[i].strip() for i in ix]
                    age = int(age)
                    if not pov or not 19 <= age <= 64 or int(pov) >= 138 or int(rel) == 16 or esr in ("4","5"):
                        continue
                    poverty = int(pov)
                    age_band = int(age >= 26) + int(age >= 50)
                    poverty_band = int(poverty >= 50) + int(poverty >= 100)
                    group = ((age_band * 3 + poverty_band) * 2 + (sid in children)) * 2 + (esr in ("1","2"))
                    flags = (True, any_cov == "2", medicaid == "1", employer == "1", direct == "1", medicare == "1")
                    for i, flag in enumerate(flags):
                        counts[group][i] += int(wt) * flag
    return counts


def summarize(model, survey):
    model_n, survey_n = sum(r[0] for r in model), sum(r[0] for r in survey)
    covered = sum(s[0] for m,s in zip(model, survey, strict=True) if m[0])
    if not covered:
        raise ValueError("No overlap between survey and simulated cells")
    def rates(rows, n):
        return [100*sum(r[i] for r in rows)/n for i in range(1,6)]
    standardized = [100*sum(s[0]*m[i]/m[0] for m,s in zip(model,survey) if m[0])/covered for i in range(1,6)]
    return dict(outcomes=["uninsured", "medicaid", "employer", "direct", "medicare"],
                model=rates(model, model_n), observed=rates(survey, survey_n),
                model_at_survey_composition=standardized, survey_support_share=covered/survey_n,
                model_medicaid_eligible=100*sum(r[6] for r in model)/model_n)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("state")
    parser.add_argument("model", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--cache", type=Path, required=True)
    a = parser.parse_args()
    a.cache.mkdir(parents=True, exist_ok=True)
    url = f"https://www2.census.gov/programs-surveys/acs/data/pums/2013/1-Year/csv_p{a.state.lower()}.zip"
    source = fetch(url, a.cache)
    survey = survey_cells(source)
    rows = [r for line in a.model.read_text().splitlines() if (r:=json.loads(line))["year"] == 2013]
    if [r["month"] for r in rows] != list(range(1, 13)) or any(r["state"] != a.state or r["path"] != "history" for r in rows):
        raise ValueError("Missing baseline history")
    model = [[sum(r["low_income_cells"][g][i] for r in rows) for i in range(7)] for g in range(36)]
    if sum(c[0] for c in model) != sum(r["low"]["people"] for r in rows):
        raise ValueError("Baseline cells do not cover registered low-income group")
    out = dict(state=a.state, seed=rows[0]["seed"], initial_people=rows[0]["initial_people"],
               survey_source=url, survey_sha256=source_digest(source), data_year=2013,
               dimensions=["ages 19–25, 26–49, 50–64","poverty 0–49, 50–99, 100–137",
                           "child under 18 in home (no, yes)", "employed (no, yes)"],
               columns=["people","uninsured","medicaid","employer","direct","medicare","eligible (model only)"],
               model_cells=model, survey_cells=survey, **summarize(model,survey))
    a.output.write_text(json.dumps(out, separators=(",",":")) + "\n")
