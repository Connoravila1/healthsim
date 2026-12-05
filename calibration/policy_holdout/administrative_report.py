"""Render the public comparison directly from the locked predictions and scored rows."""
import json
from statistics import mean

from administrative_forecast import COUNTIES, STATES, STUDY

LABEL = {"uninsured": "Low-income uninsurance, pp", "hospital": "Hospital cost per discharge, $",
         "credits_per_life": "Federal credit per member, $/month", "assisted_share": "Members with credit, pp",
         "enrollment": "Medicaid and CHIP enrollment, % change", "06099-06077": "Stanislaus minus San Joaquin",
         "OR": "Oregon", "WA": "Washington", "expansion": "Medicaid expansion", "credits": "Enhanced credits",
         "unwinding": "End of continuous enrollment"}


def fmt(value):
    return "Unavailable" if value is None else f"{value:,.2f}"


def span(values):
    return "Unavailable" if None in values else f"{fmt(min(values))} to {fmt(max(values))}"


def report(forecast, score, observations):
    reforms = score["reforms"]
    passed = sum(r["passed"] for r in reforms.values())
    points = sum(r["points_passing"] for r in reforms.values())
    missing = sum(r["unavailable"] for r in reforms.values())
    measurable = [r for r in score["rows"] if r["error"] is not None and r["observed"] != 0]
    directions = sum(r["history"]["mean"] * r["observed"] > 0 for r in measurable)
    md = ["# Three US health policy changes in four local markets", "",
          f"Engine `{forecast['engine'][:7]}` met the full registered criteria for **{passed} of 3 reforms**. "
          f"{points} of 12 comparisons were within their point tolerances and had the required direction. "
          f"{missing} comparisons lacked complete forecasts for the named hospitals. Of the {len(measurable)} measurable changes, "
          f"{directions} had the observed sign. "
          "Each policy-off comparison uses the same opening market, realized economy and simulation seed. "
          "[Registration](PROTOCOL.md) · [Frozen predictions and denominators](forecast.json) · "
          "[Source cells and hospital accounts](observations.json) · [Full score](score.json) · "
          f"[Hosted trajectories](https://github.com/Connoravila1/healthsim/actions/runs/{forecast['run']})", "",
          "| Market | Outcome | Through | Predicted | Three-seed range | Observed | Policy off | Pretrend forecast | Tolerance | Point result |",
          "|---|---|---|---:|---:|---:|---:|---:|---:|---|"]
    for row in score["rows"]:
        p = row["history"]
        result = "Within" if row["point_pass"] else "Unavailable" if row["error"] is None else "Miss"
        md.append("| " + " | ".join((LABEL[row["market"]], LABEL[row["metric"]], row["after"], fmt(p["mean"]),
                    span(p["seeds"]), fmt(row["observed"]), fmt(row["without-"+row["reform"]]["mean"]),
                    fmt(row["pretrend_prediction"]), fmt(row["tolerance"]), result)) + " |")
    md += ["", "## Comparisons with simple forecasts", "",
           "The values below are mean absolute errors divided by the registered tolerance for each row. "
           "Each reform requires all four point comparisons and lower error than both zero change and the policy-off path. "
           "A missing required row makes that method’s four-row mean unavailable.", "",
           "| Reform | Points within limits | Historical path | Zero change | Policy off | Pretrend |",
           "|---|---:|---:|---:|---:|---:|"]
    for name, r in reforms.items():
        errors = r["mean_normalized_error"]
        md.append("| " + " | ".join((LABEL[name], f"{r['points_passing']}/4",
                  *(fmt(errors[k]) for k in ("history", "zero", "policy_off", "trend")))) + " |")
    md += ["", "## County uncertainty and hospital observation", ""]
    seen = set()
    for r in score["rows"]:
        if r["reform"] != "expansion":
            continue
        if r["metric"] not in seen:
            seen.add(r["metric"])
            md.append(f"The observed 2012–13 differential for {LABEL[r['metric']]} was {fmt(r['observed_pretrend'])}, "
                      f"compared with {fmt(r['modeled_pretrend'])} in the model. "
                      + (f"The observed 2009–10 differential was {fmt(r['earlier_pretrend'])}. " if r["metric"] == "uninsured" else "")
                      + ("The pretrend exceeded tolerance, so the causal interpretation is inconclusive."
                         if r["pretrend_exceeds_tolerance"] else "This comparison includes San Joaquin’s early coverage program."))
            md.append("")
        if r["metric"] == "uninsured":
            md += [f"For {r['after']}, the sum of the four published county margins is {fmt(r['sum_cell_margins'])} points. "
                   f"The resulting uncertainty interval {r['uncertainty_interval']} the registered prediction band.", ""]
    md += ["Counts below are named hospitals with four complete financial returns in each of three simulation seeds.", "",
           "| County | Required | Historical | Expansion off |", "|---|---:|---:|---:|"]
    for fips, name in COUNTIES.items():
        data = forecast["source_levels"]
        cells = [data[str(s)]["history"][fips]["matched"] for s in range(3)]
        off = [len(data[str(s)]["without-expansion"][fips]["matched"]["eligible"]) for s in range(3)]
        md.append(f"| {name} | {cells[0]['required']} | {', '.join(str(len(c['eligible'])) for c in cells)} | {', '.join(map(str,off))} |")
    md += ["", "The county estimates use person-months in Census families and exclude institutional group quarters. "
           "The sensitivity below excludes all group quarters. Entries are the historical county differential averaged across seeds.", "",
           "| Through | Primary, pp | Excluding all group quarters, pp |", "|---|---:|---:|"]
    for end in ("2014", "2018"):
        diffs = []
        for path in forecast["source_levels"].values():
            deltas = []
            for fips in COUNTIES:
                def rate(y):
                    c = path["history"][fips]["annual"][y]
                    return 100*(c["low_income_uninsured"]-c["uninsured_noninstitutional_group"])/(c["low_income_adults"]-c["low_income_noninstitutional_group"])
                deltas.append(rate(end)-rate("2013"))
            diffs.append(deltas[0]-deltas[1])
        original = next(r["history"]["mean"] for r in score["rows"] if r["metric"] == "uninsured" and r["after"] == end)
        md.append(f"| {end} | {fmt(original)} | {fmt(mean(diffs))} |")
    md += ["", "## State enrollment and premiums", "",
           "The model counts people in 100,000-person starting simulations. The model columns report means across three seeds. "
           "CMS counts people in the entire state. Gross premiums and advance credits here are monthly dollars per covered member, including members with zero credit.", "",
           "| State | February | CMS members | Model members | CMS gross | Model gross | CMS credit | Model credit |",
           "|---|---|---:|---:|---:|---:|---:|---:|"]
    for market in STATES:
        for year in ("2018","2020","2022"):
            stamp = year + "-02"
            real = observations["states"][market][stamp]
            cells = [p["history"][market][stamp] for p in forecast["source_levels"].values()]
            values = [f"{real['exchange_lives']:,}", f"{mean(c['exchange_lives'] for c in cells):,.0f}"]
            for field in ("exchange_gross_cents","exchange_credit_cents"):
                values += [fmt(real[field] / real["exchange_lives"] / 100),
                           fmt(mean(c[field] / c["exchange_lives"] / 100 for c in cells))]
            md.append("| " + " | ".join((LABEL[market],year,*values)) + " |")
    md += ["", "Hospital spending and uninsurance both showed county differences before statewide expansion. "
           "The state credit and enrollment series are before-and-after comparisons with concurrent changes in premiums, employment, eligibility and administrative operations. "
           "The records establish the point errors. They do not identify how much of each error is attributable to a single rule.", "",
           "CMS marked every selected Medicaid state-month as updated and final. "
           + ("The source lists state reporting notes in the observation file." if any(c.get("footnote") for m in STATES for c in observations["states"][m].values())
              else "The source supplied no footnotes for these twelve total-enrollment cells."), "",
           "The enhanced-credit pretrend benchmark extrapolates the February 2018–2020 pretrend for comparison. "
           "The enrollment benchmark uses the same months in 2022. State-level comparisons include other contemporaneous changes. "
           "The three-seed range measures simulation variability. Only the Census series includes survey-estimation margins. "
           "The national and state targets previously used in modeling overlap these markets. "
           "[Annual national forecast performance](../../annual/frozen-ec139cb/README.md)"]
    return "\n".join(md) + "\n"


if __name__ == "__main__":
    forecast, score, observations = (json.loads((STUDY / name).read_text()) for name in ("forecast.json", "score.json", "observations.json"))
    print(report(forecast, score, observations), end="")
