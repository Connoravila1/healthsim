// healthsim public page. Reads data/summary.json (made by web/build_data.py) and draws every section for the system
// the reader picks. No dependencies. The current US is the reference throughout; runs are paired by seed.

const US_PEOPLE = 331e6;
const MINUS = "−";
const $ = (s) => document.querySelector(s);
const NS = "http://www.w3.org/2000/svg";

let D = null;          // the summary
let ref = null;        // the Current US scenario
let alt = null;        // the scenario being compared
let when = "final";    // "final" year or "mean" of all years
let dim = "income";    // grouping on the Who section

// ------------------------------------------------------------------------------------------- definitions

// Shown only for results made after the financing fix (see staleResults): before it, taxes did not pay for
// public spending and a tax-inclusive total would make public systems look almost free.
const TOTAL_PAID = { key: "total_paid_pc", label: "Total paid per person", unit: "a year: health taxes, premiums and out-of-pocket costs", fmt: "usd", better: 0 };

const OUTCOMES = [
  { key: "spend_pc", label: "Cost of care", unit: "per person a year, whoever paid: households, insurers or government", fmt: "usd", better: 0 },
  { key: "uninsured", label: "People without insurance", unit: "share of everyone", fmt: "pct", better: -1 },
  { key: "forgone_pp", label: "Care needs left unmet", unit: "per person a year", fmt: "num", better: -1 },
  { key: "deaths_forgone_100k", label: "Deaths from care not received", unit: "per 100,000 people a year", fmt: "num", better: -1 },
  { key: "bankrupt_100k", label: "Medical bankruptcies", unit: "per 100,000 people a year", fmt: "num", better: -1 },
  { key: "debt_pc", label: "Medical debt", unit: "dollars per person, end of year", fmt: "usd", better: -1 },
  { key: "admin_share", label: "Spent on administration", unit: "share of health spending", fmt: "pct", better: -1 },
  { key: "wait_primary", label: "Wait for primary care", unit: "days, average", fmt: "days", better: -1 },
];

const OVER_TIME = ["spend_pc", "uninsured", "forgone_pp", "deaths_forgone_100k", "wait_primary", "admin_share"];

const WHO = [
  { key: "uninsured", label: "Uninsured", unit: "share of months", fmt: "pct" },
  { key: "forgone_pp", label: "Care needs left unmet", unit: "per person a year", fmt: "num" },
  { key: "oop_burden", label: "Out-of-pocket costs", unit: "share of income", fmt: "pct" },
];
const GROUP_NAMES = {
  income: ["Lowest fifth", "Second fifth", "Middle fifth", "Fourth fifth", "Highest fifth"],
  age: ["0 to 17", "18 to 34", "35 to 49", "50 to 64", "65 to 74", "75 and over"],
  risk: ["Low", "Medium", "High"],
};

const PAYERS = [
  { name: "Government (from taxes)", keys: ["payer_public"], color: "var(--pay-1)", ink: "#fff" },
  { name: "Private insurance", keys: ["payer_private_insurance"], color: "var(--pay-2)", ink: "#141414" },
  { name: "Households", keys: ["payer_out_of_pocket"], color: "var(--pay-3)", ink: "#141414" },
  { name: "Charity and unpaid bills", keys: ["payer_charity", "payer_uncompensated"], color: "var(--pay-4)", ink: "#141414" },
];

// What a reader should know before trusting a scenario's numbers (from KNOWN_GAPS.md).
const MORAL_HAZARD = "Known gap: people do not use more care when it gets cheaper at the point of use, so spending here is likely too low.";
const CAVEATS = {
  single_payer: MORAL_HAZARD,
  transition_us_to_single_payer: MORAL_HAZARD,
  ucc_flat: MORAL_HAZARD,
  ucc_income: MORAL_HAZARD,
  universal_basic: MORAL_HAZARD,
  free_market: "Spending includes care that was billed but never paid: uninsured people are charged full list prices.",
  free_market_no_emtala: "Spending includes care that was billed but never paid: uninsured people are charged full list prices.",
  mandate_subsidy: "Known gap: in a small simulated market private insurers fail over the years, and a public fallback plan ends up covering most people.",
};

// ------------------------------------------------------------------------------------------- numbers

const mean = (a) => a.reduce((s, x) => s + x, 0) / a.length;
function quantile(a, q) {
  const s = [...a].sort((x, y) => x - y);
  const i = (s.length - 1) * q, lo = Math.floor(i), hi = Math.ceil(i);
  return s[lo] + (s[hi] - s[lo]) * (i - lo);
}
function reduce(series) {
  const v = series.filter((x) => x != null);
  if (!v.length) return null;
  return when === "final" ? v[v.length - 1] : mean(v);
}
function pairedRuns() {
  const out = [];
  for (const a of ref.runs) {
    const b = alt.runs.find((r) => r.run_index === a.run_index && r.seed === a.seed);
    if (b) out.push([a, b]);
  }
  return out;
}
// Compared minus reference, over runs paired by seed. `noise` when the 5-95% range of the differences includes zero.
function change(key) {
  const p = pairedRuns().map(([a, b]) => [reduce(a.years[key]), reduce(b.years[key])]).filter(([x, y]) => x != null && y != null);
  if (!p.length) return null;
  const d = p.map(([x, y]) => y - x);
  const lo = quantile(d, 0.05), hi = quantile(d, 0.95);
  return { ref: mean(p.map((x) => x[0])), alt: mean(p.map((x) => x[1])), diff: mean(d), lo, hi, n: p.length, noise: lo <= 0 && hi >= 0 };
}
function verdict(c, better) {
  if (c.noise) return "noise";
  if (!better) return "neutral";
  return Math.sign(c.diff) === Math.sign(better) ? "better" : "worse";
}
// Mean over runs of a yearly series.
function meanSeries(scn, key) {
  const runs = scn.runs.map((r) => r.years[key]);
  return runs[0].map((_, i) => mean(runs.map((s) => s[i]).filter((x) => x != null)));
}

// ------------------------------------------------------------------------------------------- formatting

const grouped = (v, d = 0) => v.toLocaleString("en-US", { minimumFractionDigits: d, maximumFractionDigits: d });
function fmt(v, kind) {
  if (v == null || !isFinite(v)) return "n/a";
  switch (kind) {
    case "usd": return "$" + grouped(Math.round(v));
    case "pct": return grouped(v * 100, 1) + "%";
    case "days": return grouped(v, 1) + " days";
    default: return Math.abs(v) >= 100 ? grouped(Math.round(v)) : grouped(v, 1);
  }
}
function fmtDiff(v, kind) {
  if (v == null || !isFinite(v)) return "n/a";
  const s = v > 0 ? "+" : v < 0 ? MINUS : "";
  const a = Math.abs(v);
  switch (kind) {
    case "usd": return s + "$" + grouped(Math.round(a));
    case "pct": return s + grouped(a * 100, 1) + " pts";
    case "days": return s + grouped(a, 1) + " days";
    default: return s + (a >= 100 ? grouped(Math.round(a)) : grouped(a, 1));
  }
}
function pctChange(c) {
  if (!(Math.abs(c.ref) > 1e-9)) return "";
  const p = (c.diff / Math.abs(c.ref)) * 100;
  const a = Math.abs(p);
  if (a < 0.05) return "0%";
  return (p > 0 ? "+" : MINUS) + (a >= 10 ? grouped(Math.round(a)) : grouped(a, 1)) + "%";
}
// A count at US scale in words: "about 160 million", "45,000".
function usScale(perPerson) {
  const n = Math.abs(perPerson * US_PEOPLE);
  const sig = (x) => { const p = Math.pow(10, Math.floor(Math.log10(x)) - 1); return Math.round(x / p) * p; };
  if (n >= 1e6) return grouped(sig(n) / 1e6, n >= 1e7 ? 0 : 1) + " million";
  if (n >= 1000) return grouped(sig(n));
  return grouped(Math.round(n));
}
const yearLabel = () => (when === "final" ? "in the final year" : "averaged over all years");

// ------------------------------------------------------------------------------------------- dom helpers

function el(tag, attrs = {}, ...kids) {
  const svg = ["svg", "g", "line", "path", "circle", "rect", "text", "polyline"].includes(tag);
  const e = svg ? document.createElementNS(NS, tag) : document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null) continue;
    if (k === "class") e.setAttribute("class", v);
    else if (k === "text") e.textContent = v;
    else if (k === "html") e.innerHTML = v;
    else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else e.setAttribute(k, v);
  }
  for (const k of kids.flat()) if (k != null) e.append(k);
  return e;
}
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));

const tip = $("#tip");
function showTip(evt, html) {
  tip.innerHTML = html;
  tip.hidden = false;
  const pad = 14, w = tip.offsetWidth, h = tip.offsetHeight;
  let x = evt.clientX + pad, y = evt.clientY + pad;
  if (x + w > innerWidth - 8) x = evt.clientX - w - pad;
  if (y + h > innerHeight - 8) y = evt.clientY - h - pad;
  tip.style.left = x + "px";
  tip.style.top = y + "px";
}
const hideTip = () => { tip.hidden = true; };

function legend(node, items) {
  node.replaceChildren(...items.map(([name, color, shape]) =>
    el("span", {}, el("i", { class: "sw " + (shape || ""), style: `background:${color}` }), name)));
}
const pairLegend = (node, shape) => legend(node, [["Current US", "var(--ref)", shape], [alt.label, "var(--alt)", shape]]);

// ------------------------------------------------------------------------------------------- sections

function drawLead() {
  $("#desc").textContent = alt.description;
  $("#caveat").textContent = staleResults() && alt.name === "mandate_subsidy"
    ? "These results predate a fix: here the mandate leaves almost half of people uninsured, which was a bug. They need to be recomputed."
    : CAVEATS[alt.name] || "";
  $("#bar-pair").innerHTML = `Current US vs <b>${esc(alt.label)}</b> · ${yearLabel()}`;

  const s = [];
  const who = `Under ${alt.phrase}`;
  const sp = change("spend_pc");
  if (sp) {
    if (sp.noise) s.push(`${who}, care costs about the same per person as today, counting every payer.`);
    else s.push(`${who}, care costs <em>${fmtDiff(sp.diff, "usd").slice(1)} ${sp.diff > 0 ? "more" : "less"}</em> per person a year (${pctChange(sp)}), counting what households, insurers and government pay together.`);
  }
  const un = change("uninsured");
  if (un) {
    if (un.noise || Math.abs(un.diff) < 0.002) s.push("About the same share of people go without insurance.");
    else s.push(`${grouped(Math.abs(un.diff) * 100, 1)} percentage points ${un.diff > 0 ? "more" : "fewer"} people are uninsured: about ${usScale(un.diff)} people at US scale.`);
  }
  const de = change("deaths_forgone_100k");
  if (de) {
    if (de.noise) s.push("Deaths from care people needed but did not get show no clear change.");
    else s.push(`About ${usScale(de.diff / 1e5)} ${de.diff > 0 ? "more" : "fewer"} deaths a year from care people needed but did not get, at US scale.`);
  }
  const bk = change("bankrupt_100k");
  if (bk && !bk.noise) s.push(`About ${usScale(bk.diff / 1e5)} ${bk.diff > 0 ? "more" : "fewer"} medical bankruptcies a year.`);
  const n = sp ? sp.n : 0;
  $("#short").innerHTML = s.map((x) => `<p>${x}</p>`).join("") +
    `<p class="fine">Measured ${yearLabel()} of ${ref.runs[0].years.spend_pc.length}, mean of ${n} paired run${n === 1 ? "" : "s"}. US-scale counts multiply a simulated rate by 331 million people.</p>`;
}

// Change bar: log2 of compared over reference, so halving and doubling are the same length. Capped at a quarter and four times.
const CAP = 2;
function changeBar(c, v) {
  const W = 300, H = 22, mid = W / 2, u = (W / 2 - 8) / CAP;
  const lr = (d) => { const r = (c.ref + d) / c.ref; return r > 0 ? Math.max(-CAP, Math.min(CAP, Math.log2(r))) : -CAP; };
  const svg = el("svg", { class: "dbar", viewBox: `0 0 ${W} ${H}`, preserveAspectRatio: "none", "aria-hidden": "true" });
  for (const t of [-2, -1, 1, 2]) svg.append(el("line", { class: "grid", x1: mid + t * u, x2: mid + t * u, y1: 2, y2: H - 2 }));
  svg.append(el("line", { class: "axis", x1: mid, x2: mid, y1: 0, y2: H }));
  if (!(c.ref > 0) || !(c.alt >= 0)) return svg;
  const x = mid + lr(c.diff) * u;
  const color = v === "noise" ? "var(--faint)" : "var(--alt)";
  svg.append(el("rect", { x: Math.min(mid, x), y: 7, width: Math.max(1.5, Math.abs(x - mid)), height: 8, fill: color }));
  if (c.n > 1) {
    const a = mid + lr(c.lo) * u, b = mid + lr(c.hi) * u;
    svg.append(el("line", { x1: a, x2: b, y1: 11, y2: 11, stroke: "var(--text)", "stroke-width": 1, opacity: 0.6 }));
  }
  if (Math.abs(Math.log2(c.alt / c.ref)) > CAP) {
    const right = c.diff > 0;
    const tx = right ? W - 6 : 6;
    svg.append(el("path", { d: right ? `M${tx - 5},5 L${tx},11 L${tx - 5},17` : `M${tx + 5},5 L${tx},11 L${tx + 5},17`, stroke: color, "stroke-width": 2, fill: "none" }));
  }
  return svg;
}

function drawOutcomes() {
  $("#th-alt").textContent = alt.label;
  const head = document.querySelector(".outcomes th.bar-col");
  head.innerHTML = `<span class="vh">Change as a bar</span><svg class="dbar" viewBox="0 0 300 14" preserveAspectRatio="none" aria-hidden="true">
    ${[[-2, "¼"], [-1, "half"], [0, "same"], [1, "double"], [2, "4×"]].map(([t, s]) =>
      `<text x="${150 + t * 71}" y="11" text-anchor="middle">${s}</text>`).join("")}</svg>`;
  const body = $("#outcome-table tbody");
  const rows = staleResults() ? OUTCOMES : [TOTAL_PAID, ...OUTCOMES];
  body.replaceChildren(...rows.map((o) => {
    const c = change(o.key);
    if (!c) return null;
    const v = verdict(c, o.better);
    const word = { better: "better", worse: "worse", noise: "within noise", neutral: c.diff > 0 ? "higher" : "lower" }[v];
    return el("tr", {},
      el("td", {}, el("span", { class: "o-label", text: o.label }), el("span", { class: "o-unit", text: o.unit })),
      el("td", { class: "num o-ref", text: fmt(c.ref, o.fmt) }),
      el("td", { class: "num", text: fmt(c.alt, o.fmt) }),
      el("td", { class: `num o-chg v-${v}` }, fmtDiff(c.diff, o.fmt), el("small", { text: [pctChange(c), word].filter(Boolean).join(" · ") })),
      el("td", { class: "bar-col" }, changeBar(c, v)));
  }));
}

function niceStep(span, n) {
  const raw = span / n, p = Math.pow(10, Math.floor(Math.log10(raw))), m = raw / p;
  return (m < 1.5 ? 1 : m < 3 ? 2 : m < 7 ? 5 : 10) * p;
}
function domain(values) {
  const v = values.filter((x) => x != null && isFinite(x));
  let lo = Math.min(...v), hi = Math.max(...v);
  if (lo >= 0 && lo < hi * 0.5) lo = 0;
  if (hi === lo) hi = lo + (Math.abs(lo) || 1);
  const step = niceStep(hi - lo, 3);
  lo = Math.floor(lo / step) * step;
  hi = Math.ceil(hi / step) * step;
  return { lo, hi, step };
}
function tickText(v, kind) {
  if (kind === "pct") return grouped(v * 100, v * 100 < 10 && v !== 0 && v * 100 % 1 ? 1 : 0) + "%";
  if (kind === "usd") return v >= 1000 ? "$" + grouped(v / 1000, v % 1000 ? 1 : 0) + "k" : "$" + grouped(v);
  if (kind === "days") return grouped(v, v % 1 ? 1 : 0);
  return grouped(v, v % 1 ? 1 : 0);
}

function lineChart(o) {
  const a = meanSeries(ref, o.key), b = meanSeries(alt, o.key);
  const W = 300, H = 150, L = 34, R = 8, T = 8, B = 20;
  const { lo, hi, step } = domain([...a, ...b]);
  const n = a.length;
  const x = (i) => L + (i / (n - 1)) * (W - L - R);
  const y = (v) => T + (1 - (v - lo) / (hi - lo)) * (H - T - B);
  const svg = el("svg", { viewBox: `0 0 ${W} ${H}`, role: "img", "aria-label": `${o.label} over ${n} years: Current US ${fmt(a[n - 1], o.fmt)} and ${alt.label} ${fmt(b[n - 1], o.fmt)} in the final year` });
  for (let v = lo; v <= hi + step / 2; v += step) {
    svg.append(el("line", { class: v === lo ? "axis" : "grid", x1: L, x2: W - R, y1: y(v), y2: y(v) }));
    svg.append(el("text", { x: L - 6, y: y(v) + 3.5, "text-anchor": "end", text: tickText(v, o.fmt) }));
  }
  for (const i of [0, Math.floor((n - 1) / 2), n - 1]) svg.append(el("text", { x: x(i), y: H - 5, "text-anchor": "middle", text: i === 0 ? "Year 1" : String(i + 1) }));
  const path = (s) => s.map((v, i) => (v == null ? "" : `${i && s[i - 1] != null ? "L" : "M"}${x(i).toFixed(1)},${y(v).toFixed(1)}`)).join("");
  svg.append(el("path", { class: "l-ref", d: path(a) }), el("path", { class: "l-alt", d: path(b) }));
  const cross = el("line", { class: "cross", y1: T, y2: H - B, visibility: "hidden" });
  const dA = el("circle", { r: 3.5, fill: "var(--ref)", visibility: "hidden" });
  const dB = el("circle", { r: 3.5, fill: "var(--alt)", visibility: "hidden" });
  svg.append(cross, dA, dB);
  const hit = el("rect", { x: L, y: 0, width: W - L - R, height: H - B, fill: "transparent" });
  hit.addEventListener("pointermove", (e) => {
    const box = svg.getBoundingClientRect();
    const px = ((e.clientX - box.left) / box.width) * W;
    const i = Math.max(0, Math.min(n - 1, Math.round(((px - L) / (W - L - R)) * (n - 1))));
    for (const [node, attr] of [[cross, { x1: x(i), x2: x(i) }], [dA, { cx: x(i), cy: y(a[i]) }], [dB, { cx: x(i), cy: y(b[i]) }]]) {
      for (const [k, v] of Object.entries(attr)) node.setAttribute(k, v);
      node.setAttribute("visibility", "visible");
    }
    showTip(e, `<b>Year ${i + 1}</b><br><span class="k-alt">${esc(alt.label)}</span> ${fmt(b[i], o.fmt)}<br><span class="k-ref">Current US</span> ${fmt(a[i], o.fmt)}`);
  });
  hit.addEventListener("pointerleave", () => { for (const nd of [cross, dA, dB]) nd.setAttribute("visibility", "hidden"); hideTip(); });
  svg.append(hit);
  return svg;
}

function drawTime() {
  pairLegend($("#time-legend"));
  $("#multiples").replaceChildren(...OVER_TIME.map((k) => {
    const o = OUTCOMES.find((x) => x.key === k);
    return el("figure", { class: "mult", style: "margin:0" }, el("h4", { text: o.label }), el("p", { class: "unit", text: o.unit }), lineChart(o));
  }));
}

function groupValue(scn, i, key) {
  const pick = (g) => key === "uninsured" ? 1 - g.coverage : key === "forgone_pp" ? g.forgone_100k / 1e5 : g[key];
  const v = scn.runs.map((r) => r.groups[dim][i]).filter(Boolean).map(pick).filter((x) => x != null && isFinite(x));
  return v.length ? mean(v) : null;
}
function drawWho() {
  pairLegend($("#who-legend"), "dot");
  const names = GROUP_NAMES[dim];
  const kids = [el("div", { class: "db-head", text: "" })];
  for (const w of WHO) kids.push(el("div", { class: "db-head" }, w.label, el("small", { text: w.unit })));
  const scale = {};
  for (const w of WHO) {
    const vals = names.flatMap((_, i) => [groupValue(ref, i, w.key), groupValue(alt, i, w.key)]).filter((x) => x != null);
    const top = Math.max(...vals) || 1;
    const step = niceStep(top, 2);
    scale[w.key] = Math.ceil(top / step) * step;
  }
  names.forEach((name, i) => {
    kids.push(el("div", { class: "db-name", text: name }));
    for (const w of WHO) {
      const a = groupValue(ref, i, w.key), b = groupValue(alt, i, w.key);
      const W = 200, pad = 6, x = (v) => pad + (v / scale[w.key]) * (W - 2 * pad);
      const svg = el("svg", { viewBox: `0 0 ${W} 22`, preserveAspectRatio: "none", role: "img",
        "aria-label": `${name}, ${w.label}: Current US ${fmt(a, w.fmt)}, ${alt.label} ${fmt(b, w.fmt)}` });
      svg.append(el("line", { class: "grid", x1: pad, x2: W - pad, y1: 11, y2: 11 }));
      if (a != null && b != null) {
        svg.append(el("line", { x1: x(a), x2: x(b), y1: 11, y2: 11, stroke: "var(--rule-strong)", "stroke-width": 3 }));
        svg.append(el("circle", { cx: x(a), cy: 11, r: 4.5, fill: "var(--ref)", stroke: "var(--bg)", "stroke-width": 2 }));
        svg.append(el("circle", { cx: x(b), cy: 11, r: 4.5, fill: "var(--alt)", stroke: "var(--bg)", "stroke-width": 2 }));
      }
      const cell = el("div", { class: "db-cell" }, svg);
      cell.addEventListener("pointermove", (e) => showTip(e, `<b>${esc(name)}</b> · ${esc(w.label.toLowerCase())}<br><span class="k-alt">${esc(alt.label)}</span> ${fmt(b, w.fmt)}<br><span class="k-ref">Current US</span> ${fmt(a, w.fmt)}`));
      cell.addEventListener("pointerleave", hideTip);
      kids.push(cell);
    }
  });
  kids.push(el("div", {}));
  for (const w of WHO) kids.push(el("div", { class: "db-axis" }, el("span", { text: tickText(0, w.fmt) }), el("span", { text: tickText(scale[w.key], w.fmt) })));
  $("#dumbbells").replaceChildren(...kids);
}

function payerShares(scn) {
  const v = PAYERS.map((p) => mean(scn.runs.map((r) => p.keys.reduce((s, k) => s + (reduce(r.years[k]) || 0), 0))));
  const t = v.reduce((s, x) => s + x, 0) || 1;
  return v.map((x) => x / t);
}
function drawMoney() {
  legend($("#pay-legend"), PAYERS.map((p) => [p.name, p.color, "blk"]));
  const row = (scn, cls) => {
    const sh = payerShares(scn);
    return el("div", { class: "stack-row" }, el("div", { class: "stack-name " + cls, text: scn.label }),
      el("div", { class: "stack", role: "img", "aria-label": `${scn.label}: ` + PAYERS.map((p, i) => `${p.name} ${fmt(sh[i], "pct")}`).join(", ") },
        ...PAYERS.map((p, i) => {
          if (sh[i] < 0.0005) return null;
          const seg = el("div", { style: `flex:${sh[i]} 1 0;background:${p.color};color:${p.ink}`, text: sh[i] >= 0.07 ? grouped(sh[i] * 100) + "%" : "" });
          seg.addEventListener("pointermove", (e) => showTip(e, `<b>${esc(scn.label)}</b><br>${esc(p.name)}: ${fmt(sh[i], "pct")}`));
          seg.addEventListener("pointerleave", hideTip);
          return seg;
        })));
  };
  $("#stacks").replaceChildren(row(ref, ""), row(alt, "alt"));
  $("#paid-note").textContent = staleResults()
    ? "A total per person that adds up taxes, premiums and out-of-pocket costs needs these results recomputed with the corrected tax accounting."
    : "The first row of Outcomes adds up what people pay through each channel.";
  const facts = [
    ["gov_pc", "usd", "Government health spending per person"],
    ["spend_pc", "usd", "Cost of care per person, every payer"],
    ["admin_share", "pct", "Spent on administration"],
  ];
  $("#money-facts").replaceChildren(...facts.map(([k, f, lab]) => {
    const c = change(k);
    if (!c) return null;
    return el("div", { class: "fact" },
      el("div", { class: "f-num", html: `${fmt(c.alt, f)} <small>vs ${fmt(c.ref, f)}</small>` }),
      el("div", { class: "f-lab", text: `${lab}, ${yearLabel()}` }));
  }));
}

function drawTrust() {
  const A = D.accuracy;
  $("#trust-facts").replaceChildren(
    el("div", { class: "fact" }, el("div", { class: "f-num", html: `${A.snapshot_2019.passed} <small>of ${A.snapshot_2019.computed}</small>` }),
      el("div", { class: "f-lab", text: "real 2019 figures matched: spending, coverage, deaths, prices and employer benefits" })),
    el("div", { class: "fact" }, el("div", { class: "f-num", html: `${A.aca.test.passed} <small>of ${A.aca.test.computed}</small>` }),
      el("div", { class: "f-lab", text: "2014 to 2019 figures matched by a model fitted only on 2012 and 2013" })));

  const u = A.aca.uninsured.filter(Boolean);
  const at = (y) => u.find((p) => p.year === y);
  const r13 = at(2013), r16 = at(2016);
  $("#aca-note").textContent = r13 && r16
    ? `The model was fitted to 2012 and 2013, frozen, and then asked to predict 2014 to 2019 as the Affordable Care Act took effect. ` +
      `In reality the share of people without insurance fell from ${fmt(r13.real, "pct")} to ${fmt(r16.real, "pct")} by 2016; the model stayed near ${fmt(r16.model, "pct")}. ` +
      `Medicaid and marketplace enrollment come out about right, so the miss is in people leaving other coverage. Fixing it is the current work.`
    : "";
  legend($("#aca-legend"), [["Real (Census)", "var(--text)"], ["Model", "var(--alt)"]]);

  const W = 640, H = 220, L = 40, R = 60, T = 22, B = 24;
  const ys = u.map((p) => p.year), y0 = Math.min(...ys), y1 = Math.max(...ys);
  const hi = Math.ceil(Math.max(...u.flatMap((p) => [p.real, p.model])) * 20) / 20;
  const x = (yr) => L + ((yr - y0) / (y1 - y0)) * (W - L - R);
  const y = (v) => T + (1 - v / hi) * (H - T - B);
  const svg = el("svg", { viewBox: `0 0 ${W} ${H}`, role: "img", "aria-label": "Share of people without insurance, 2012 to 2019: " + u.map((p) => `${p.year} real ${fmt(p.real, "pct")}, model ${fmt(p.model, "pct")}`).join("; ") });
  svg.append(el("rect", { x: x(2013.5), y: T, width: x(y1) - x(2013.5), height: H - T - B, fill: "var(--alt-soft)" }));
  svg.append(el("text", { x: x(2013.5) + 6, y: T - 8, text: "Predicted: ACA in effect, model frozen" }));
  svg.append(el("text", { x: L, y: T - 8, text: "Fitted" }));
  for (let v = 0; v <= hi + 1e-9; v += 0.05) {
    svg.append(el("line", { class: v === 0 ? "axis" : "grid", x1: L, x2: W - R, y1: y(v), y2: y(v) }));
    svg.append(el("text", { x: L - 6, y: y(v) + 3.5, "text-anchor": "end", text: grouped(v * 100) + "%" }));
  }
  for (const yr of ys) svg.append(el("text", { x: x(yr), y: H - 6, "text-anchor": "middle", text: String(yr) }));
  const line = (k) => u.map((p, i) => `${i ? "L" : "M"}${x(p.year).toFixed(1)},${y(p[k]).toFixed(1)}`).join("");
  svg.append(el("path", { class: "l-real", d: line("real") }), el("path", { class: "l-alt", d: line("model") }));
  for (const p of u) {
    svg.append(el("circle", { cx: x(p.year), cy: y(p.real), r: 3.5, fill: "var(--text)", stroke: "var(--bg)", "stroke-width": 2 }));
    svg.append(el("circle", { cx: x(p.year), cy: y(p.model), r: 3.5, fill: "var(--alt)", stroke: "var(--bg)", "stroke-width": 2 }));
  }
  const last = u[u.length - 1];
  svg.append(el("text", { class: "t-strong", x: x(last.year) + 8, y: y(last.real) + 4, text: "Real" }));
  svg.append(el("text", { class: "t-alt", x: x(last.year) + 8, y: y(last.model) + 4, text: "Model" }));
  const hit = el("rect", { x: L, y: T, width: W - L - R, height: H - T - B, fill: "transparent" });
  hit.addEventListener("pointermove", (e) => {
    const box = svg.getBoundingClientRect();
    const yr = Math.round(y0 + ((((e.clientX - box.left) / box.width) * W - L) / (W - L - R)) * (y1 - y0));
    const p = at(Math.max(y0, Math.min(y1, yr)));
    if (p) showTip(e, `<b>${p.year}</b><br>Real ${fmt(p.real, "pct")}<br><span class="k-alt">Model</span> ${fmt(p.model, "pct")}`);
  });
  hit.addEventListener("pointerleave", hideTip);
  svg.append(hit);
  $("#aca").replaceChildren(svg);
}

// Results bundled before the financing fix (commit b5d353e, 2026-11-28 16:24 UTC) still carry its bugs.
const FINANCING_FIX = "20261128-162435";
const staleResults = () => D.created < FINANCING_FIX;

function drawFooter() {
  const c = D.created.match(/^(\d{4})(\d{2})(\d{2})/);
  const date = c ? new Date(Date.UTC(+c[1], +c[2] - 1, +c[3])).toLocaleDateString("en-US", { day: "numeric", month: "long", year: "numeric", timeZone: "UTC" }) : D.created;
  $("#provenance").textContent = `Results computed ${date}: ${grouped(D.people)} simulated people, ${ref.runs.length} paired runs per system, ${ref.runs[0].years.spend_pc.length} measured years.` +
    (staleResults() ? " These results predate the 28 November financing fix and need to be recomputed; the mandate scenario in particular is wrong." : "");
}

// ------------------------------------------------------------------------------------------- wiring

function drawAll() {
  drawLead();
  drawOutcomes();
  drawTime();
  drawWho();
  drawMoney();
}

function setAlt(name) {
  alt = D.scenarios.find((s) => s.name === name) || D.scenarios.find((s) => s.name === "single_payer") || D.scenarios.find((s) => s !== ref);
  $("#pick").value = alt.name;
  const q = new URLSearchParams(location.search);
  q.set("vs", alt.name);
  if (when !== "final") q.set("when", when); else q.delete("when");
  history.replaceState(null, "", "?" + q.toString() + location.hash);
  drawAll();
}

function fitSelect() {
  // Size the select to its chosen label so the question reads as one sentence.
  const s = $("#pick");
  const probe = el("span", { style: "position:absolute;visibility:hidden;white-space:pre;font:inherit", text: s.options[s.selectedIndex].text });
  s.parentNode.append(probe);
  s.style.width = `calc(${Math.ceil(probe.getBoundingClientRect().width)}px + 1.25em + 10px)`;
  probe.remove();
}

async function main() {
  const res = await fetch("data/summary.json");
  if (!res.ok) throw new Error(`data/summary.json: ${res.status}`);
  D = await res.json();
  ref = D.scenarios.find((s) => s.name === D.reference);

  const pick = $("#pick");
  for (const [kind, label] of [["system", "Other health systems"], ["shock", "The current US system, through"]]) {
    const g = el("optgroup", { label });
    for (const s of D.scenarios.filter((x) => x.kind === kind)) g.append(el("option", { value: s.name, text: s.phrase }));
    pick.append(g);
  }
  pick.addEventListener("change", () => { setAlt(pick.value); fitSelect(); });

  for (const b of document.querySelectorAll(".seg button")) {
    b.addEventListener("click", () => {
      when = b.dataset.when;
      for (const x of document.querySelectorAll(".seg button")) x.setAttribute("aria-checked", String(x === b));
      setAlt(alt.name);
    });
  }
  for (const b of document.querySelectorAll(".tabs button")) {
    b.addEventListener("click", () => {
      dim = b.dataset.dim;
      for (const x of document.querySelectorAll(".tabs button")) x.setAttribute("aria-selected", String(x === b));
      drawWho();
    });
  }
  $("#theme").addEventListener("click", () => {
    const dark = getComputedStyle(document.documentElement).colorScheme.includes("dark");
    const next = dark ? "light" : "dark";
    document.documentElement.dataset.theme = next;
    try { localStorage.setItem("hs-theme", next); } catch (_) {}
  });

  new IntersectionObserver(([e]) => $("#bar-pair").classList.toggle("on", !e.isIntersecting), { rootMargin: "-48px 0px 0px 0px" }).observe($(".ask"));

  const q = new URLSearchParams(location.search);
  if (q.get("when") === "mean") {
    when = "mean";
    for (const x of document.querySelectorAll(".seg button")) x.setAttribute("aria-checked", String(x.dataset.when === "mean"));
  }
  setAlt(q.get("vs"));
  fitSelect();
  addEventListener("resize", fitSelect);
  drawTrust();
  drawFooter();
}

main().catch((err) => {
  $("#short").innerHTML = `<p>The results did not load (${esc(err.message)}). Reload the page; if it keeps failing, the data file is missing from this build.</p>`;
});
