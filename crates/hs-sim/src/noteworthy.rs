//! The `noteworthy` findings of a search: frontier, interactions, cliffs, distributional surprises,
//! unexpected neighbours, a diverse set, and suspicious results. Every explanation is generated from the
//! numbers shown next to it.

use crate::search::{Evaluated, OBJECTIVES, name_of};
use hs_core::explore::{Candidate, KeyNumber, NoteKind, Noteworthy};

fn unit_of(k: usize) -> &'static str {
    match OBJECTIVES[k] {
        "spending_per_capita" => "dollars",
        "uninsured_rate" | "admin_share" => "share",
        _ => "number",
    }
}

fn label_of(k: usize) -> &'static str {
    match OBJECTIVES[k] {
        "spending_per_capita" => "Spending per person per year",
        "deaths_per_100k" => "Deaths from forgone care per 100,000",
        "uninsured_rate" => "Uninsured share",
        "forgone_needs_per_100k" => "Unmet needs per 100,000",
        "medical_bankruptcies_per_100k" => "Medical bankruptcies per 100,000",
        _ => "Administrative share of cost",
    }
}

fn fmt(k: usize, x: f64) -> String {
    match unit_of(k) {
        "dollars" => format!("{}${:.0}", if x < 0.0 { "-" } else { "" }, x.abs()),
        "share" => format!("{:.1}%", x * 100.0),
        _ => format!("{x:.1}"),
    }
}

fn num(k: usize, x: f64) -> KeyNumber {
    KeyNumber { label: label_of(k).into(), value: x, unit: unit_of(k).into() }
}

fn key(label: &str, value: f64, unit: &str) -> KeyNumber {
    KeyNumber { label: label.into(), value, unit: unit.into() }
}

/// Range of each objective across candidates (never zero).
#[allow(clippy::needless_range_loop)]
fn ranges(ev: &Evaluated) -> [f64; 6] {
    let mut r = [1e-12; 6];
    for k in 0..6 {
        let (lo, hi) = ev.evals.iter().fold((f64::MAX, f64::MIN), |(l, h), e| (l.min(e.mean[k]), h.max(e.mean[k])));
        r[k] = (hi - lo).max(1e-12);
    }
    r
}

fn hamming(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).filter(|(x, y)| x != y).count()
}

fn diff_dims(a: &[u8], b: &[u8]) -> Vec<usize> {
    (0..a.len()).filter(|i| a[*i] != b[*i]).collect()
}

fn sd_se(v: &[f64]) -> (f64, f64) {
    let n = v.len() as f64;
    let m = v.iter().sum::<f64>() / n.max(1.0);
    if v.len() < 2 {
        return (m, f64::INFINITY);
    }
    let var = v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (n - 1.0);
    (m, (var / n).sqrt())
}

/// Build the findings.
#[allow(clippy::needless_range_loop)]
pub fn noteworthy(ev: &Evaluated, cands: &[Candidate]) -> Vec<Noteworthy> {
    let mut out = Vec::new();
    let n = ev.vectors.len();
    let id = |i: usize| cands[i].id.clone();
    let rng = ranges(ev);
    let nm = |i: usize| name_of(&ev.space, &ev.vectors[i]);
    let find = |v: &[u8]| ev.vectors.iter().position(|x| x == v);
    let dist = |i: usize, j: usize| -> f64 { (0..6).map(|k| ((ev.evals[i].mean[k] - ev.evals[j].mean[k]) / rng[k]).powi(2)).sum::<f64>().sqrt() / 6f64.sqrt() };

    // Frontier.
    let nd: Vec<usize> = (0..n).filter(|i| cands[*i].non_dominated).collect();
    if !nd.is_empty() {
        let mut by_spend = nd.clone();
        by_spend.sort_by(|a, b| ev.evals[*a].mean[0].total_cmp(&ev.evals[*b].mean[0]));
        let shown: Vec<usize> = by_spend.iter().copied().take(8).collect();
        let (lo, hi) = (shown[0], *shown.last().unwrap());
        let robust = nd.iter().filter(|i| cands[**i].robustness.is_some_and(|r| r >= 0.5)).count();
        out.push(Noteworthy {
            kind: NoteKind::Frontier,
            candidates: shown.iter().map(|i| id(*i)).collect(),
            title: "Trade-off frontier".into(),
            numbers: vec![num(0, ev.evals[lo].mean[0]), num(0, ev.evals[hi].mean[0]), key("Candidates on the frontier", nd.len() as f64, "count"), key("Frontier candidates robust in at least half the assumption draws", robust as f64, "count")],
            explanation: format!(
                "{} of {} candidates are not beaten on every measure; they run from {} per person (\"{}\") to {} (\"{}\"), and {} of them stay on the frontier in at least half of the assumption draws.",
                nd.len(), n, fmt(0, ev.evals[lo].mean[0]), nm(lo), fmt(0, ev.evals[hi].mean[0]), nm(hi), robust
            ),
        });
        // Most robust frontier candidate.
        if let Some(best) = nd.iter().copied().filter(|i| cands[*i].robustness.is_some()).max_by(|a, b| cands[*a].robustness.partial_cmp(&cands[*b].robustness).unwrap()) {
            let r = cands[best].robustness.unwrap_or(0.0);
            out.push(Noteworthy {
                kind: NoteKind::Frontier,
                candidates: vec![id(best)],
                title: "Most robust frontier candidate".into(),
                numbers: vec![key("Share of assumption draws on the frontier", r, "share"), num(0, ev.evals[best].mean[0]), num(2, ev.evals[best].mean[2])],
                explanation: format!("\"{}\" stays on the frontier in {:.0}% of the assumption draws, at {} per person and {} uninsured.", nm(best), r * 100.0, fmt(0, ev.evals[best].mean[0]), fmt(2, ev.evals[best].mean[2])),
            });
        }
    }

    // Interactions: pair candidate versus the two single switches and the reference.
    for (c, v) in ev.vectors.iter().enumerate() {
        let dims = diff_dims(&ev.vectors[0], v);
        if dims.len() != 2 {
            continue;
        }
        let single = |d: usize| {
            let mut s = vec![0u8; v.len()];
            s[d] = v[d];
            find(&s)
        };
        let (Some(a), Some(b)) = (single(dims[0]), single(dims[1])) else { continue };
        for k in 0..6 {
            let per: Vec<f64> = (0..ev.evals[c].runs.len().min(ev.evals[0].runs.len()).min(ev.evals[a].runs.len()).min(ev.evals[b].runs.len()))
                .map(|r| ev.evals[c].runs[r].objectives[k] - ev.evals[a].runs[r].objectives[k] - ev.evals[b].runs[r].objectives[k] + ev.evals[0].runs[r].objectives[k])
                .collect();
            let (mean, se) = sd_se(&per);
            let size = mean.abs() / rng[k];
            let sig = if se.is_finite() { mean.abs() > 2.0 * se } else { true };
            if sig && size > 0.12 {
                let sum_eff = (ev.evals[a].mean[k] - ev.evals[0].mean[k]) + (ev.evals[b].mean[k] - ev.evals[0].mean[k]);
                let combo = ev.evals[c].mean[k] - ev.evals[0].mean[k];
                out.push(Noteworthy {
                    kind: NoteKind::Interaction,
                    candidates: vec![id(c), id(a), id(b), id(0)],
                    title: format!("{} and {} interact", ev.space[dims[0]].name, ev.space[dims[1]].name),
                    numbers: vec![key("Effect of both together", combo, unit_of(k)), key("Sum of the two single effects", sum_eff, unit_of(k)), key("Noise (standard error of the difference)", if se.is_finite() { se } else { f64::NAN }, unit_of(k))],
                    explanation: format!(
                        "{}: together \"{}\" and \"{}\" change {} by {} but the two on their own add up to {}, {} the noise in the paired runs.",
                        label_of(k), ev.space[dims[0]].levels[v[dims[0]] as usize].label, ev.space[dims[1]].levels[v[dims[1]] as usize].label, label_of(k).to_lowercase(), fmt(k, combo), fmt(k, sum_eff),
                        if se.is_finite() && se > 0.0 { format!("{:.1} times", mean.abs() / se) } else { "well above".into() }
                    ),
                });
            }
        }
    }

    // Cliffs: adjacent levels in one dimension from the same base vector.
    for (i, a) in ev.vectors.iter().enumerate() {
        for (j, b) in ev.vectors.iter().enumerate() {
            let d = diff_dims(a, b);
            if i >= j || d.len() != 1 || !ev.space[d[0]].ordered || (a[d[0]] as i32 - b[d[0]] as i32).abs() != 1 {
                continue;
            }
            for k in 0..6 {
                let change = (ev.evals[j].mean[k] - ev.evals[i].mean[k]).abs() / rng[k];
                if change > 0.35 {
                    out.push(Noteworthy {
                        kind: NoteKind::Cliff,
                        candidates: vec![id(i), id(j)],
                        title: format!("A jump in {}", ev.space[d[0]].name),
                        numbers: vec![num(k, ev.evals[i].mean[k]), num(k, ev.evals[j].mean[k]), key("Share of the whole range covered by this step", change, "share")],
                        explanation: format!("Moving from \"{}\" to \"{}\" changes {} from {} to {}, {:.0}% of the whole range seen across candidates.", ev.space[d[0]].levels[a[d[0]] as usize].label, ev.space[d[0]].levels[b[d[0]] as usize].label, label_of(k).to_lowercase(), fmt(k, ev.evals[i].mean[k]), fmt(k, ev.evals[j].mean[k]), change * 100.0),
                    });
                }
            }
        }
    }

    // Distributional surprises: a better average with a worse group, or the reverse.
    for c in 1..n {
        let Some((gname, g_ref, g_c)) = ev.evals[c].runs.first().map(|r| r.group_uninsured.keys().cloned().collect::<Vec<_>>()).and_then(|labels| {
            labels
                .into_iter()
                .filter_map(|l| Some((ev.evals[c].group_uninsured(&l)? - ev.evals[0].group_uninsured(&l)?, l)))
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(dlt, l)| (l.clone(), ev.evals[0].group_uninsured(&l).unwrap_or(0.0), ev.evals[0].group_uninsured(&l).unwrap_or(0.0) + dlt))
        }) else {
            continue;
        };
        let avg_delta = ev.evals[c].mean[2] - ev.evals[0].mean[2];
        if avg_delta < -0.02 && g_c - g_ref > 0.03 {
            out.push(Noteworthy {
                kind: NoteKind::Distributional,
                candidates: vec![id(c), id(0)],
                title: "Better on average, worse for one group".into(),
                numbers: vec![num(2, ev.evals[c].mean[2]), num(2, ev.evals[0].mean[2]), key(&format!("Uninsured share, {gname}"), g_c, "share"), key(&format!("Uninsured share, {gname}, current US"), g_ref, "share")],
                explanation: format!("\"{}\" cuts the uninsured share from {} to {} overall, yet for {gname} it rises from {} to {}.", nm(c), fmt(2, ev.evals[0].mean[2]), fmt(2, ev.evals[c].mean[2]), fmt(2, g_ref), fmt(2, g_c)),
            });
        } else if avg_delta > 0.02 {
            // Worse on average: does some group do better?
            let best = ev.evals[c].runs.first().map(|r| r.group_uninsured.keys().cloned().collect::<Vec<_>>()).unwrap_or_default().into_iter().filter_map(|l| Some((ev.evals[0].group_uninsured(&l)? - ev.evals[c].group_uninsured(&l)?, l))).max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((gain, l)) = best.filter(|(g, _)| *g > 0.03) {
                out.push(Noteworthy {
                    kind: NoteKind::Distributional,
                    candidates: vec![id(c), id(0)],
                    title: "Worse on average, better for one group".into(),
                    numbers: vec![num(2, ev.evals[c].mean[2]), num(2, ev.evals[0].mean[2]), key(&format!("Fewer uninsured, {l}"), gain, "share")],
                    explanation: format!("\"{}\" raises the uninsured share overall from {} to {}, but {l} have {:.1} points fewer uninsured.", nm(c), fmt(2, ev.evals[0].mean[2]), fmt(2, ev.evals[c].mean[2]), gain * 100.0),
                });
            }
        }
    }

    // Unexpected neighbours: far apart as policies, close as outcomes.
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for i in 0..n {
        for j in (i + 1)..n {
            if hamming(&ev.vectors[i], &ev.vectors[j]) * 2 >= ev.space.len().min(6) && dist(i, j) < 0.05 {
                pairs.push((dist(i, j), i, j));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (d, i, j) in pairs.into_iter().take(5) {
        out.push(Noteworthy {
            kind: NoteKind::UnexpectedNeighbors,
            candidates: vec![id(i), id(j)],
            title: "Different policies, similar results".into(),
            numbers: vec![key("Policy dimensions that differ", hamming(&ev.vectors[i], &ev.vectors[j]) as f64, "count"), key("Outcome distance (share of range)", d, "share"), num(0, ev.evals[i].mean[0]), num(0, ev.evals[j].mean[0])],
            explanation: format!("\"{}\" and \"{}\" differ in {} policy dimensions but land within {:.1}% of the outcome range of each other ({} against {} per person).", nm(i), nm(j), hamming(&ev.vectors[i], &ev.vectors[j]), d * 100.0, fmt(0, ev.evals[i].mean[0]), fmt(0, ev.evals[j].mean[0])),
        });
    }

    // Diversity: farthest-first centres by policy vector, the best of each cluster.
    let score = |i: usize| -> f64 { (0..6).map(|k| (ev.evals[i].mean[k] - ev.evals[0].mean[k]) / rng[k]).sum() };
    let mut centres = vec![0usize];
    while centres.len() < 5.min(n) {
        let next = (0..n).filter(|i| !centres.contains(i)).max_by_key(|i| centres.iter().map(|c| hamming(&ev.vectors[*i], &ev.vectors[*c])).min().unwrap_or(0));
        match next {
            Some(x) => centres.push(x),
            None => break,
        }
    }
    for (ci, c) in centres.iter().enumerate() {
        let members: Vec<usize> = (0..n).filter(|i| centres.iter().min_by_key(|k| hamming(&ev.vectors[*i], &ev.vectors[**k])) == Some(c)).collect();
        if let Some(best) = members.iter().copied().min_by(|a, b| score(*a).total_cmp(&score(*b))) {
            out.push(Noteworthy {
                kind: NoteKind::ClusterBest,
                candidates: vec![id(best)],
                title: format!("Best of cluster {}", ci + 1),
                numbers: vec![key("Candidates in the cluster", members.len() as f64, "count"), num(0, ev.evals[best].mean[0]), num(1, ev.evals[best].mean[1]), num(2, ev.evals[best].mean[2])],
                explanation: format!("Among {} candidates built around \"{}\", \"{}\" does best overall: {} per person, {} uninsured, {:.1} deaths from forgone care per 100,000.", members.len(), nm(*c), nm(best), fmt(0, ev.evals[best].mean[0]), fmt(2, ev.evals[best].mean[2]), ev.evals[best].mean[1]),
            });
        }
    }

    // Suspicious: probably artefacts, flagged and not ranked.
    for c in 0..n {
        let e = &ev.evals[c];
        let public = matches!(ev.vectors[c].first(), Some(1..=5)) || ev.vectors[c].first() == Some(&1);
        let mut flag = |title: &str, numbers: Vec<KeyNumber>, why: String| out.push(Noteworthy { kind: NoteKind::Suspicious, candidates: vec![id(c)], title: title.into(), numbers, explanation: why });
        let resid = e.mean_of(|r| r.residual_cents.abs() as f64 + r.collection_gaps.abs() as f64) / 100.0;
        if resid > 1.0 {
            flag("Money does not balance", vec![key("Residual dollars", resid, "number")], format!("\"{}\" leaves ${resid:.0} of care payments unaccounted for, so its money flows are wrong somewhere.", nm(c)));
        }
        let admin = e.mean[5];
        if admin > 0.45 || (admin < 0.01 && c != 0 && e.mean[0] > 0.0) {
            flag("Extreme administrative share", vec![num(5, admin)], format!("\"{}\" has an administrative share of {}, outside anything plausible; likely an artefact of how its enterprises are paid.", nm(c), fmt(5, admin)));
        }
        let prem = e.mean_of(|r| r.premium_per_capita);
        if !public && prem < 20.0 && e.mean[2] < 0.15 && c != 0 {
            flag("Large enrolment at near-zero premiums", vec![key("Premium per person per year", prem, "dollars"), num(2, e.mean[2])], format!("\"{}\" shows only ${prem:.0} of premiums per person while {} are uninsured, so many people appear to be insured for free.", nm(c), fmt(2, e.mean[2])));
        }
        let (pr, fr) = (e.mean_of(|r| r.provider_ratio), e.mean_of(|r| r.firm_ratio));
        if pr < 0.5 || fr < 0.3 {
            flag("Mass exit", vec![key("Providers left, share of start", pr, "share"), key("Firms left, share of start", fr, "share")], format!("\"{}\" ends with {:.0}% of its providers and {:.0}% of its firms; a collapse that large usually means a modelling edge, not a policy result.", nm(c), pr * 100.0, fr * 100.0));
        }
        let sp = e.mean[0] / ev.evals[0].mean[0].max(1.0);
        if c != 0 && !(0.3..=3.0).contains(&sp) {
            flag("Implausible spending", vec![num(0, e.mean[0]), num(0, ev.evals[0].mean[0])], format!("\"{}\" spends {} per person against {} today, a factor of {sp:.1}.", nm(c), fmt(0, e.mean[0]), fmt(0, ev.evals[0].mean[0])));
        }
    }
    out
}
