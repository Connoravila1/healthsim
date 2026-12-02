// healthsim custom mode. Reads data/levers.json (plain-language levers, the market-government lean, country
// mappings) and data/sweep.json (simulated lever combinations and a fitted estimate between them, made by
// web/build_sweep.py). Everything is computed in the page; the state lives in the URL (?levels=0,1,...).

const $ = (s) => document.querySelector(s);
const MINUS = "−";
let L = null;   // levers.json
let S = null;   // sweep.json, or null until the sweep has run
let levels = [];

const EFFECTS = [
  { key: "total_paid_pc", label: "Total paid per person", unit: "a year: health taxes, premiums and out-of-pocket costs", fmt: "usd", better: 0, parts: true },
  { key: "spend_pc", label: "Cost of care", unit: "per person a year, every payer", fmt: "usd", better: 0 },
  { key: "uninsured", label: "People without insurance", unit: "share of everyone", fmt: "pct", better: -1 },
  { key: "deaths_forgone_100k", label: "Deaths from care not received", unit: "per 100,000 people a year", fmt: "num", better: -1 },
  { key: "bankrupt_100k", label: "Medical bankruptcies", unit: "per 100,000 people a year", fmt: "num", better: -1 },
  { key: "wait_primary", label: "Wait for primary care", unit: "days, average", fmt: "days", better: -1 },
];
const PARTS = [
  { key: "taxes_pc", name: "Health taxes", color: "var(--pay-1)" },
  { key: "premiums_paid_pc", name: "Premiums", color: "var(--pay-2)" },
  { key: "oop_pc", name: "Out of pocket", color: "var(--pay-3)" },
];

// ------------------------------------------------------------------------------------------- formatting

const grouped = (v, d = 0) => v.toLocaleString("en-US", { minimumFractionDigits: d, maximumFractionDigits: d });
function fmt(v, kind) {
  if (v == null || !isFinite(v)) return "n/a";
  if (kind === "usd") return "$" + grouped(Math.round(v));
  if (kind === "pct") return grouped(v * 100, 1) + "%";
  if (kind === "days") return grouped(v, 1) + " days";
  return Math.abs(v) >= 100 ? grouped(Math.round(v)) : grouped(v, 1);
}
function fmtDiff(v, kind) {
  const s = v > 0 ? "+" : v < 0 ? MINUS : "±";
  const a = Math.abs(v);
  if (kind === "usd") return s + "$" + grouped(Math.round(a));
  if (kind === "pct") return s + grouped(a * 100, 1) + " pts";
  if (kind === "days") return s + grouped(a, 1) + " days";
  return s + (a >= 100 ? grouped(Math.round(a)) : grouped(a, 1));
}
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));

const tip = $("#tip");
function showTip(e, html) {
  tip.innerHTML = html;
  tip.hidden = false;
  const w = tip.offsetWidth, h = tip.offsetHeight;
  let x = e.clientX + 14, y = e.clientY + 14;
  if (x + w > innerWidth - 8) x = e.clientX - w - 14;
  if (y + h > innerHeight - 8) y = e.clientY - h - 14;
  tip.style.left = x + "px";
  tip.style.top = y + "px";
}
const hideTip = () => { tip.hidden = true; };

// ------------------------------------------------------------------------------------------- lean and countries

// Where a set of levels sits between the market (0) and government (1): the weighted mean of each lever's lean.
function lean(v) {
  let s = 0, w = 0;
  L.levers.forEach((lv, d) => { s += lv.weight * lv.levels[v[d]].lean; w += lv.weight; });
  return s / w;
}

// Similarity of two coverage models (1 the same, 0 unrelated), from the `similar` pairs.
function coverageSim(a, b) {
  if (a === b) return 1;
  const p = (L.levers[0].similar || []).find(([x, y]) => (x === a && y === b) || (x === b && y === a));
  return p ? p[2] : 0;
}
// Weighted agreement of two lever settings, 0 to 1.
function match(a, b) {
  let s = 0, w = 0;
  L.levers.forEach((lv, d) => {
    s += lv.weight * (d === 0 ? coverageSim(a[0], b[0]) : a[d] === b[d] ? 1 : 0);
    w += lv.weight;
  });
  return s / w;
}

// ------------------------------------------------------------------------------------------- outcomes

function featureValue(f, v) {
  if (f === "intercept") return 1;
  if (f.length === 2) return v[f[0]] === f[1] ? 1 : 0;
  return v[0] === f[1] && v[f[2]] === f[3] ? 1 : 0;
}
// Outcomes of a lever setting: exact if it was simulated, otherwise the fitted estimate.
function outcomes(v) {
  const exact = S.points[v.join(",")];
  if (exact) return { values: exact, exact: true };
  const x = S.features.map((f) => featureValue(f, v));
  const values = {};
  for (const o of S.outcomes) {
    let y = S.model[o].reduce((s, b, i) => s + b * x[i], 0);
    if (o === "uninsured" || o === "admin_share") y = Math.min(1, Math.max(0, y));
    else y = Math.max(0, y);
    values[o] = y;
  }
  return { values, exact: false };
}

// ------------------------------------------------------------------------------------------- drawing

function drawLevers() {
  const form = $("#levers");
  form.replaceChildren();
  L.levers.forEach((lv, d) => {
    const group = document.createElement("fieldset");
    group.className = "lever";
    const legend = document.createElement("legend");
    legend.textContent = lv.title;
    group.append(legend);
    const opts = document.createElement("div");
    opts.className = "opts";
    lv.levels.forEach((level, i) => {
      const id = `lv-${d}-${i}`;
      const input = document.createElement("input");
      Object.assign(input, { type: "radio", name: lv.name, id, value: String(i), checked: levels[d] === i });
      input.addEventListener("change", () => { levels[d] = i; update(); });
      const label = document.createElement("label");
      label.htmlFor = id;
      label.textContent = level.label;
      opts.append(input, label);
    });
    group.append(opts);
    const p = document.createElement("p");
    p.className = "explain";
    p.id = `explain-${d}`;
    group.append(p);
    form.append(group);
  });
}

function drawPresets() {
  const box = $("#presets");
  const label = document.createElement("span");
  label.className = "controls-label";
  label.textContent = "Start from";
  box.replaceChildren(label, ...L.countries.map((c) => {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = c.name;
    b.addEventListener("click", () => {
      levels = [...c.levels];
      for (const [d] of L.levers.entries()) document.getElementById(`lv-${d}-${levels[d]}`).checked = true;
      update();
    });
    return b;
  }));
}

function drawSpectrum() {
  const me = lean(levels);
  const box = $("#spectrum");
  const ticks = L.countries.map((c) => {
    const t = document.createElement("span");
    t.className = "tick";
    t.style.left = `${lean(c.levels) * 100}%`;
    t.addEventListener("pointermove", (e) => showTip(e, `<b>${esc(c.name)}</b>`));
    t.addEventListener("pointerleave", hideTip);
    return t;
  });
  const dot = document.createElement("span");
  dot.className = "you";
  dot.style.left = `${me * 100}%`;
  dot.setAttribute("aria-label", `Your system: ${Math.round(me * 100)} of 100 towards government`);
  box.replaceChildren(...ticks, dot);

  const ranked = L.countries.map((c) => ({ c, m: match(levels, c.levels) })).sort((a, b) => b.m - a.m);
  const best = ranked[0];
  const pct = Math.round(best.m * 100);
  $("#closest").innerHTML = pct >= 99
    ? `This is <b>${esc(best.c.name)}</b>'s system, as the model can express it. <span class="muted">${esc(best.c.note)}</span>`
    : pct < 65
    ? `No country runs a system much like this. <span class="muted">The nearest is ${esc(best.c.name)}, ${pct}% alike.</span>`
    : `Closest to <b>${esc(best.c.name)}</b> <span class="muted">(${pct}% alike${ranked[1] ? `; then ${esc(ranked[1].c.name)}, ${Math.round(ranked[1].m * 100)}%` : ""})</span>. <span class="muted">${esc(best.c.note)}</span>`;
}

function drawEffects() {
  const box = $("#effects");
  if (!S) {
    box.innerHTML = `<p class="pending">The outcomes appear here once the policy sweep has been simulated. The bar and the country match above already work.</p>`;
    $("#effects-note").textContent = "";
    $("#mini").textContent = "";
    return;
  }
  const ref = outcomes(levels.map(() => 0));
  const mine = outcomes(levels);
  const isRef = levels.every((x) => x === 0);
  const rows = EFFECTS.map((e) => {
    const a = ref.values[e.key], b = mine.values[e.key];
    const d = b - a;
    const err = S.cv_rmse[e.key] || 0;
    const clear = mine.exact ? Math.abs(d) > 1e-9 : Math.abs(d) > err;
    const v = !clear || isRef ? "noise" : !e.better ? "neutral" : Math.sign(d) === Math.sign(e.better) ? "better" : "worse";
    let html = `<div class="eff"><div class="eff-head"><span class="eff-label">${esc(e.label)}</span>
      <span class="eff-val">${mine.exact ? "" : "≈ "}${fmt(b, e.fmt)}</span></div>
      <div class="eff-sub"><span>${esc(e.unit)}</span><span class="v-${v}">${isRef ? "today's US" : `${fmtDiff(d, e.fmt)} vs today`}</span></div>`;
    if (e.parts) {
      const total = PARTS.reduce((s, p) => s + Math.max(0, mine.values[p.key] || 0), 0) || 1;
      html += `<div class="stack stack-thin">${PARTS.map((p) => {
        const x = Math.max(0, mine.values[p.key] || 0);
        return `<div style="flex:${x / total} 1 0;background:${p.color}" data-tip="${esc(p.name)}: ${fmt(x, "usd")}"></div>`;
      }).join("")}</div><div class="legend legend-tight">${PARTS.map((p) => `<span><i class="sw blk" style="background:${p.color}"></i>${esc(p.name)} ${fmt(mine.values[p.key], "usd")}</span>`).join("")}</div>`;
    }
    return html + "</div>";
  });
  box.innerHTML = rows.join("");
  for (const seg of box.querySelectorAll("[data-tip]")) {
    seg.addEventListener("pointermove", (e) => showTip(e, esc(seg.dataset.tip)));
    seg.addEventListener("pointerleave", hideTip);
  }
  $("#effects-note").textContent = (mine.exact
    ? "This exact system was simulated: "
    : "This combination was not simulated itself; the figures marked ≈ are estimated from the ones that were (typical error shown as noise in the change colour). Simulations: ") +
    `${grouped(S.people)} people, ${S.years} years, mean of ${S.runs} paired runs. Health taxes include what every system pays for today's programs.`;
  const t = mine.values.total_paid_pc;
  $("#mini").innerHTML = `<span class="mini-lean"><i style="left:${lean(levels) * 100}%"></i></span><span>${mine.exact ? "" : "≈ "}${fmt(t, "usd")} paid per person</span>`;
}

function update() {
  L.levers.forEach((lv, d) => { $(`#explain-${d}`).textContent = lv.levels[levels[d]].explain; });
  drawSpectrum();
  drawEffects();
  const q = new URLSearchParams(location.search);
  q.set("levels", levels.join(","));
  history.replaceState(null, "", "?" + q.toString());
}

async function main() {
  L = await (await fetch("data/levers.json")).json();
  try {
    const r = await fetch("data/sweep.json");
    if (r.ok) S = await r.json();
  } catch (_) { S = null; }
  if (S && S.dims.map((d) => d.name).join() !== L.levers.map((l) => l.name).join()) {
    console.warn("sweep.json levers do not match levers.json; outcomes hidden");
    S = null;
  }
  const q = (new URLSearchParams(location.search).get("levels") || "").split(",").map(Number);
  levels = L.levers.map((lv, d) => (Number.isInteger(q[d]) && q[d] >= 0 && q[d] < lv.levels.length ? q[d] : 0));
  drawLevers();
  drawPresets();
  update();
  $("#theme").addEventListener("click", () => {
    const next = getComputedStyle(document.documentElement).colorScheme.includes("dark") ? "light" : "dark";
    document.documentElement.dataset.theme = next;
    try { localStorage.setItem("hs-theme", next); } catch (_) {}
  });
}

main().catch((e) => { $("#effects").textContent = `The levers did not load (${e.message}). Reload the page.`; });
