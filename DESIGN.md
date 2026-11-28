# healthsim: design draft 0.1

*Working name. Draft, 2026-11-27.*

An emergent, agent-based simulation of a health-care economy. It is for
comparing how different systems would play out (the current US system, single
payer, universal basic coverage, universal catastrophic coverage, a
mostly-free market, and anything in between) over the same population and the
same run of illnesses and accidents.

---

## 1. Purpose

Answer "what follows if…" questions about health-care systems, such as:

- Under a mostly-free market with and without EMTALA, who ends up without
  coverage, what happens to them, and how many die or are disabled from
  delayed care?
- Do products like health-status insurance (Cochrane), life-maintenance
  organizations (Hanson) or unbundled care (Christensen) appear on their own
  under some rules and not under others?
- How do total spending, who pays it, prices and access change over 1, 5 and
  20 years when one rule changes (certificate-of-need, licensing, the
  employer tax exclusion, posted-price rules, subsidies)?
- Do LLM agents placed in the same positions decide differently from the
  rule-based or "rational" agents, and does that change the outcome?

### Non-goals

- Forecasting. The output is "what follows from these assumptions," never
  "what will happen."
- Advocacy. The model must treat every system the same way. Any assumption
  that favors one system has to be a visible setting, not built into the code.
- Replacing CBO-style scoring of a specific bill.

---

## 2. Principles

1. **Emergence over fixed numbers.** Prices, products, insurer and provider
   entry and exit, and coverage are results of agent behavior. No scenario
   writes in "prices fall X%."
2. **Every uncertain assumption is a named setting with a range.** Each one
   carries a default, a plausible range and a source or "no evidence; guess."
3. **Calibrate before comparing.** The current-system baseline has to
   reproduce the targets in §11 before any other scenario's results are
   believed.
4. **Common random numbers.** Health events, accidents and births come from
   random streams that do not depend on decisions. Every scenario sees the
   same illnesses for the same people, so differences come from the system,
   not luck.
5. **Results are ranges.** Every scenario runs many times, and results are
   reported as distributions.
6. **Fully reproducible.** A run is defined by its config, seed, data version
   and decision log, and replaying it gives identical bytes.

---

## 3. Languages and architecture

| Layer | Language | Why |
|---|---|---|
| Simulation engine | **Rust** | Speed (millions of agent-months per second), parallel runs, reproducibility |
| Data prep, calibration, analysis | **Python** | Survey microdata tooling, Optuna and approximate Bayesian computation (ABC) calibration, plotting |
| LLM decision service | **Python** | Model SDKs, caching, logging prompts and responses |
| Dashboard | **TypeScript** (later) | Interactive scenario comparison and individual life histories |

```
healthsim/
  crates/
    engine/        time loop, event queue, random streams, people stored as columns
    world/         population, health, money, employment
    actors/        consumers, providers, insurers, firms, employers, charity
    contracts/     the contract building blocks (§6), legality checks
    markets/       enrollment, provider-insurer bargaining, entry and exit, labor
    policy/        policy switches (§8)
    decide/        the decision-module interface plus the rule-based, optimizer and learned modules
    io/            configs (TOML), output (Arrow/Parquet), decision log
    cli/           run, sweep, replay
  py/
    dataprep/      survey microdata to synthetic population
    calibrate/     fit the baseline to the targets in §11
    llm_agent/     decision service (local socket, JSON)
    analysis/      notebooks, charts, reports
  scenarios/       one TOML file per scenario
  data/            versioned derived inputs (raw microdata not committed)
```

The engine talks to the LLM decision service through one interface (§9). Other
decision modules are built into the engine.

---

## 4. World model

### Time
- Monthly steps. Annual events: open enrollment, contract negotiations,
  employer benefit decisions, firm product launches, provider entry and exit.
- Runs last 1 to 40 years, plus a 5-year warm-up started from the baseline
  state.

### Population
- 100k to 1M simulated people built from Census (the Current Population
  Survey's March supplement and the American Community Survey) plus the
  Medical Expenditure Panel Survey (MEPS), with assets and debt from the Survey
  of Income and Program Participation (SIPP) and the Survey of Consumer
  Finances (SCF).
- Households, so family coverage, dependents and births are modeled.
- Each person has: age, sex, region, household, income process, assets and
  debt, employment and employer, health state, coverage, and behavioral traits
  (risk aversion, how much they discount the future, health literacy,
  inertia).

### Health
- Disease models for the conditions that drive costs: cancers (from the SEER
  cancer registry), cardiovascular disease, diabetes, kidney disease, chronic
  lung disease, mental illness and substance use, injuries, pregnancy and
  birth, congenital conditions, and dementia.
- Each condition has incidence, progression stages, treatment options and
  outcomes **with and without timely care**. That last part is how coverage
  affects deaths and disability, and it is the most uncertain piece in the
  model (§12).
- Background mortality comes from CDC life tables, adjusted for the conditions
  modeled.
- Health events come from the shared random stream (Principle 4).

### Money
- Income, savings, borrowing, medical debt, collections, default and
  bankruptcy, with real-world thresholds and asset exemptions.
- Crowdfunding as a stochastic outcome that depends on the size of a person's
  social network.

---

## 5. Actors

| Actor | Main decisions | Count |
|---|---|---|
| **Person / household** | Which coverage to buy, whether and where to seek care, whether to follow treatment, saving, paying or defaulting | 10^5–10^6 |
| **Provider** (primary care, urgent care, hospital, surgical center, specialist, telehealth or AI clinic) | Prices, capacity, network participation, entry and exit, mergers, charity care, whether to treat people who can't pay | 10^3–10^4 |
| **Insurer / product firm** | Product design from the building blocks in §6, pricing, provider networks, reserves, entry and exit | 10–10^3 |
| **Employer** | Whether to offer benefits and what kind, how pay responds | 10^3–10^4 |
| **Charity / mutual aid** | Budgets and rules for who gets help (hospital charity care, sharing ministries, foundations) | 10–10^2 |
| **Clinician pool** | Supply of doctors, nurse practitioners and others, subject to licensing and residency rules | aggregate, with training pipeline delays |
| **Government** | Not an agent. A set of policy settings (§8) plus a budget | 1 |

### Employment-based coverage (granular)

**Employers** come from Census business statistics, by size and industry.
Each one has:
- **Basics:** size band, industry, region, sector (private, public or
  nonprofit) and unionized share.
- **Workforce:** headcount, full-time and part-time mix, wages and spread of
  wages, age mix.
- **How the plan is funded:** fully insured with a carrier; self-funded, with
  a third-party administrator, a pharmacy benefit manager and stop-loss
  insurance; an ICHRA allowance (money for workers to buy their own plans); or
  direct contracts with providers.
- **Plan design:** the plan menu (HDHP/HSA, PPO, HMO, narrow-network,
  reference-priced, capitated), contribution shares for single and family
  coverage, waiting periods, eligibility (hour thresholds, part-timers,
  spouses, retirees), broker and broker pay, onsite clinics, wellness
  programs.
- **Finances:** revenue, payroll, health costs, margin, cash.
- **Labor market position:** vacancies, quit rate, wage premium over the
  market.
- **Objectives:** how much it cares about cost, retention, productivity,
  worker welfare and compliance risk.

**Workers** have:
- wage (separate from household income), hours, tenure, occupation and union
  status
- whether they were offered coverage and what they chose (declined, self
  only, family, covered as a spouse's dependent)
- marginal tax rate, which sets how much the tax exclusion is worth to them
- COBRA status
- a **job-lock** counter: months spent in a job mainly to keep its coverage

**Rules modeled:**
- the employer mandate (FTE threshold, hours threshold, penalty,
  affordability test)
- ERISA preemption: state benefit mandates don't apply to self-funded plans
- ICHRA, COBRA, nondiscrimination rules
- the employer tax exclusion

**Emergent outputs:**
- offer and take-up rates by firm size
- the self-funded share
- wage-for-premium pass-through: how fast employers turn benefits into
  wages, or wages into benefits, when the rules change
- job lock: workers who turn down better-paying jobs to keep coverage
- employers dropping coverage in recessions
- sicker workers sorting toward firms with good benefits

**Data:** Census Statistics of U.S. Businesses (SUSB), KFF Employer Health
Benefits Survey, MEPS Insurance Component, BLS National Compensation Survey.

### Emergent actor types

The table lists the actors present at the start. Market actors are **not**
fixed types. Every one is a generic **enterprise** whose role comes from a
**business model** built from capabilities:

- deliver care (which services, how much capacity)
- bear risk (insurance-like contracts, §6)
- reinsure
- advise (navigators and brokers; paid by fee, commission or subscription)
- inform (price-comparison and quality-rating services)
- finance (medical credit, loans)
- pool (mutual aid, sharing ministries, charity)
- broker (medical tourism, direct contracting with employers)
- act as a death-benefit counterparty (Hanson's MDC)
- employ

Each year, **entrepreneur** logic looks at market signals: unmet demand,
segments nobody serves, observed margins, and what the current rules allow.
It can found a new enterprise with any legal combination of capabilities. An
enterprise that loses its capital exits. So a fee-only health advisor, a
health-status insurer, an LMO paired with an MDC, a cash-price surgery
network or a medical-credit lender can appear when the conditions reward it,
even though none exists at the start. LLM entrepreneurs can propose
combinations too.

Each enterprise also has a **conduct** trait (honesty, how aggressively it
denies claims). Predatory actors can therefore emerge, such as a sharing plan
that refuses to pay, and the strength of consumer protection and enforcement
has something real to act on.

**Limit:** emergence is combinatorial. The model can produce any combination
its mechanics can express. It cannot invent a kind of activity that has no
mechanics in the model. Adding a capability is how the space grows.
Market history records the first appearance of each capability combination,
so the dashboard can show which actor types emerged, when, and under which
rules.

---

## 6. Contract building blocks

Products are **not** hard-coded. A product is a combination of building
blocks that the policy rules (§8) check for legality:

- **What's covered:** care categories, conditions, provider network,
  geography.
- **How it pays:** per service, per person (capitation), bundled episode,
  reference price, cash indemnity.
- **What triggers payment:** a medical bill, a diagnosis, a reclassification
  to a higher risk class (Cochrane), death, disability or a pain/function
  measure (Hanson).
- **Cost-sharing:** deductible, coinsurance, copays, out-of-pocket maximum,
  each optionally scaled by income.
- **Duration:** one year, multi-year, guaranteed renewable, lifetime.
- **Pricing:** risk-rated, community-rated, front-loaded, age-banded.
- **Portability:** lump-sum settlement, transfer rights.
- **Warranties:** the provider pays for complications for N days.
- **Bundling:** combine any of the above into one product.

Firms **search** this space each year. Their methods (pluggable, §7) include
evolutionary search with a profit-based fitness test, a gradient-free optimizer
over a fixed menu, or an LLM proposing designs. Launching a product costs
money, and a product that loses money gets dropped. Whether Cochrane-, Hanson-
or Christensen-style products appear on their own is an output of the model,
not something written in.

Known risk: in a contract space this large, firms can find pathological
contracts that exploit simplifications in the model. Every product a firm
discovers is logged so a person can review it.

---

## 7. Decision modules

Every actor type uses one interface:

```
decide(actor_state, visible_world, options) -> choice (+ optional reason)
```

Implementations:

1. **Rule-based (default).** Rules of thumb taken from research:
   inertia, choice errors (Handel and Kolstad; Abaluck and Gruber),
   responsiveness to price (the RAND Health Insurance Experiment;
   Brot-Goldberg et al. 2017), present bias.
2. **Optimizer ("textbook rational").** Expected-utility maximization given
   what the actor believes about risk and its risk aversion.
3. **Learned.** Mainly for firms and providers: reinforcement learning or
   evolutionary strategies trained across many runs.
4. **LLM agent.** See §9.

The module can be chosen per actor type and per subgroup, for example
"rule-based for everyone except an LLM-driven sample of 500 people and all
insurers."

---

## 8. Policy settings

Each scenario is a TOML file that sets these:

- **Public coverage:** none / Medicare-Medicaid as today / single payer /
  universal basic (Einav-Finkelstein) / universal catastrophic (flat or
  income-scaled) / mandate with subsidies (Swiss or Dutch style).
- **Tax treatment:** employer exclusion on or off; health-savings-account
  rules; flat credits.
- **Insurance rules:** community rating, guaranteed issue, required benefits,
  minimum share of premiums spent on care, whether health-status insurance is
  legal, limits on short-term and catastrophic plans.
- **Price rules:** posted prices, one price for every payer, reference
  pricing, rate-setting for all payers, site-neutral payment, surprise-billing
  protection.
- **Supply rules:** certificate-of-need, the ban on physician-owned hospitals,
  scope of practice, licensing reciprocity, residency caps, AI-clinician
  licensing, FDA reciprocity.
- **Emergency care:** EMTALA on or off.
- **Consumer protection:** bans on rescission, fraud enforcement strength,
  advisor-fee rules.
- **Safety net:** none, charity only, a backstop for people who could not have
  insured themselves (for example, funded health-status accounts for children
  born sick), Medicaid-like.

---

## 9. LLM agents

**Role.** A third model of behavior, set beside the rule-based and optimizer
modules. It is not assumed to be the rational one.

**Where to use them.**
- Actors with few members: insurers, hospital systems, product firms.
- A **sample** of consumers (10^2–10^3) followed in detail alongside the
  rule-based majority. Results are reported for the sample and for matched
  rule-based twins with the same health histories.

**Reproducibility.**
- Every LLM decision is stored in a decision log keyed by (actor, period,
  hash of the visible state).
- Replays read from the log, so a replay is deterministic.
- Identical situations reuse the logged decision (configurable).
- LLM decisions never draw from the health-event random stream.

**Prompting.**
- The prompt contains the agent's role, the facts it can see (money, health,
  products and prices on offer) and its options, and asks for structured
  output.
- Keep the agent blind to which scenario is running and to policy labels such
  as "free market," so it responds to the situation and not to a political
  frame.

**Cost.** Decide yearly instead of monthly, reuse logged decisions, and use
smaller samples. LLM-heavy runs are a separate, slower experiment mode.

---

## 10. Experiments

- **Monte Carlo:** N runs per scenario (default 100). Health-event random
  streams are shared across scenarios, and decision random streams are
  independent.
- **Sensitivity sweeps:** global sensitivity analysis (Sobol indices) over the
  uncertain settings, reporting which assumptions actually change each result.
- **Paired comparisons:** because health events are shared, every metric can
  be reported as scenario A minus scenario B for the same people.

---

## 11. Calibration targets for the current-system baseline

Fit using simulation-based methods (approximate Bayesian computation or
Bayesian optimization). The baseline has to reproduce all of these together:

- National health spending and its split by payer (CMS National Health
  Expenditure accounts).
- Spending concentration: the top 1%, 5% and 10% of spenders' share (MEPS).
- Uninsured rate overall and by age and income (Census, National Health
  Interview Survey).
- Employer premium levels and the employee share (KFF Employer Health Benefits
  Survey).
- Price dispersion within a market for common services (insurer
  price-transparency files, Health Care Cost Institute).
- Hospital market concentration (an industry concentration measure such as
  the Herfindahl index).
- Medical debt and bankruptcy rates (Dobkin et al. 2018; CFPB).
- How often uninsured and insured people use care (MEPS).
- Mortality by age (CDC).

Validation checks the model against **past natural experiments** it was not
fitted to:
- the Oregon Medicaid lottery (Baicker et al.)
- the ACA Medicaid expansion and mortality (Miller, Johnson and Wherry 2021)
- the IRS outreach letters and mortality (Goldin, Lurie and McCubbin 2021)
- the CalPERS reference-pricing price response (Robinson and Brown)
- certificate-of-need repeals in particular states

---

## 12. Biggest uncertainties (to be shown, not hidden)

1. **How much timely care affects health, by condition.** This drives every
   mortality result. The evidence is mixed (Oregon showed no mortality effect
   in two years; later studies show real effects). Show the result as a range.
2. **How providers set prices under deregulation.** Untested at scale. It
   comes out of the bargaining model, but that model's settings are still
   guesses.
3. **How firms innovate.** The contract space and search method shape which
   products are found.
4. **Charity and mutual aid capacity** with no government. History is a weak
   guide.
5. **How people behave in regimes they have never lived in.**

---

## 13. Outputs and dashboard

- Scenario comparison over time: spending, who pays, prices, coverage,
  bankruptcies, deaths, disability, unpaid care. Every number comes with a
  range.
- **"Left behind" view:** who ends up without coverage or care, broken out by
  age, income, health at the start, and how they got there.
- **Individual life histories:** follow one person through the same life under
  different systems. LLM agents show their reasons.
- **Market history:** products launched, products that won, firm entry and
  exit, price paths.
- **Sensitivity view:** which assumptions drive which result.

---

## 14. Milestones

- **M0 – Skeleton.** Rust workspace, time loop, health-event random streams
  kept separate from decision streams, people stored as columns, TOML
  scenarios, Parquet output, replay.
  Done when: identical replays; 1M agent-months/sec on this laptop.
- **M1 – Population and health.** Synthetic population from Census, MEPS and
  SIPP; 5–6 disease models that drive costs; mortality.
  Done when: age structure, disease prevalence and mortality match within
  tolerance.
- **M2 – Baseline market, rule-based.** People choose coverage; insurers use
  fixed product templates; providers and insurers bargain over prices; the
  employer tax exclusion; Medicare and Medicaid; EMTALA.
  Done when: the calibration targets in §11 are met within tolerance.
- **M3 – Validation.** Reproduce at least two of the natural experiments in
  §11 without refitting.
- **M4 – Policy settings and first comparisons.** Single payer, Einav and
  Finkelstein, universal catastrophic coverage, mostly-free market with and
  without EMTALA. Paired comparisons and sensitivity sweeps.
- **M5 – Emergent products.** Contract building blocks plus firm search;
  logging of what firms discover.
- **M6 – LLM agents.** Decision service, decision log, matched-twin
  comparisons.
- **M7 – Dashboard.**

Nothing after M2 is trusted until M3 passes.

---

## 15. Mechanisms added after review (2026-11-27)

**Interfaces now in the core:**
- **Policy timelines.** A scenario can change rules partway through a run,
  for example 10 years of the current system followed by a switch to a
  free-market regime. The transition is often the most important result.
- **Quality and reputation.** Each provider has a quality level patients
  can't see, plus a reputation they can (ratings, word of mouth). Quality
  affects outcomes, and reputation is learned over time.
- **Administrative cost.** It's counted separately from the cost of care and
  broken down by who bears it, so overhead from many payers and contracts is
  something the model produces, not a fixed number.
- **Waits.** When capacity is short, care is rationed by queue, and wait
  times are reported for systems that ration by waiting instead of by price.
- **Wages versus premiums.** Employer health costs and wages are tracked so
  the tradeoff between them can be reported.

**Planned modules:**
- **Medical technology over time.** New treatments arrive through R&D, and
  drug development responds to how large and how well-paying a market is.
  Without this, a 20-year run assumes 2026 medicine forever.
- **Clinician careers.** Entering medicine, choosing a specialty, hours
  worked, and immigration and emigration all respond to pay and licensing
  rules, replacing the fixed aggregate pool.
- **Prevention and behavior.** Interventions and habits that lower disease
  incidence, so arrangements that pay for health (Hanson, capitation) have a
  way to work, and so insurance can change how people look after themselves.
- **Health and work.** Sickness reduces work and income, and recovery
  restores them. Taxes and premiums affect take-home pay.
- **Long-term care and family caregivers.** Nursing homes, home care, and
  unpaid care by family members.
- **Courts and disputes.** Malpractice claims, contract disputes (such as a
  Cochrane-style insurer disputing a reclassification payout), and
  enforcement.
- **Shocks.** Pandemics, recessions, and the failure of a large insurer.
- **Political feedback (optional).** Lobbying, budget pressure, and
  regulators coming to serve the industry, which changes the rules over
  time. Off by default, so each policy can be judged on its own first.
- **Social diffusion.** People adopt products and providers that the people
  they know use.

### Service lines, disability and benefits (2026-11-28)
- **Service lines.** Care is priced in 26 lines. Besides the hospital, office, drug and long-term care lines there
  are skilled nursing, home health, hospice and dental care. Hospital needs carry a companion need of physician
  time (professional fees, priced as specialist-visit units) and office visits carry the tests and procedures of
  the visit, so that physician and clinical services are not left to the facility price. Physician-administered
  drugs (infusions, injections) are a general need of the chemotherapy line.
- **Disability.** A work-limiting disability state (population crate) carries its own burden in the health crate:
  recurring care, higher rates of general care, and for a stable share of people under 65 personal care and
  home- and community-based services, raised as long-term care needs at the same levels as the frailty-driven
  needs of older people. Medicaid pays for custodial care (the only public program that does; no private plan
  covers it); a nursing-home resident's income goes to the cost of care, community services carry no such liability.
- **Hospice.** Hospice follows the death hazard and foreseen deaths: a death within the prognosis window is
  foreseen (a positional read of the death draw), and a share of those people elect hospice. About half of deaths at
  65 and over are meant to be in hospice (NHPCO); the model gives the figure printed by `payer_dec`.
- **Births and newborns (2026-11-28).** Conception is timed so that births per 1,000 women match the age table
  after time blocked by pregnancy and the birth gap; losses end the pregnancy early and cost no delivery. Newborn
  intensive care is admitted by risk group (late preterm, heart defect, other anomaly), each with its own draw.
- **End of life.** A person likely to die in the next three months (read ahead from the positional death draws)
  may have a terminal hospital stay (condition code 147); hospice patients have fewer. Hospital stays have a
  long-stay tail (mean preserved). Care-gap death hazards are scaled by `health.general.gap_hazard_scale`.
- **Benefits table.** `BenefitRules` (hs-core policy) states, in every scenario, which public programs cover dental
  care and custodial care; Medicare covers neither by default and Medicaid covers adult dental care.
- **Prices of drugs and Medicaid.** Drug prices are net of manufacturer rebates (the NHE basis). Medicaid pays
  hospitals about the Medicare level through supplemental payments (an uplift on its fee schedule), and pays for
  deliveries and newborn stays of people under the pregnancy income limit.
- **Cost sharing of Medicare and employer plans.** Traditional Medicare charges a hospital stay the Part A
  deductible (one per stay) and no coinsurance; every other service the small Part B deductible and 20% coinsurance.
  The old blend (one $1,700 deductible and 20% on everything) pushed the cost of stays onto supplements, households
  and Medicaid. Employer plan designs (deductible, out-of-pocket maximum) are parameters (`coverage.group.*`), set
  from KFF survey averages and kept within the 2019 legal limits. A child who holds Medicaid or CHIP is left off the
  family policy except for a small stable share (`coverage.medicaid.dual_child_share`), so that coverage of both
  is rare, as in the surveys; when both exist, Medicaid pays after the private plan, up to its own rate.

### Financing and scenario fairness (2026-11-28)
- **One tax rule for every scenario.** Households already pay for the current system's general-revenue health
  spending (Medicare, Medicaid, CHIP and credits, net of enrollee premiums) through the income and payroll taxes in
  their take-home pay. That reference amount (`coverage.public.baseline_general_revenue`, per person and year in
  reference dollars, scaled with CPI and the living population) is the same in every scenario. A scenario's net
  public spending above it is levied; below it (a policy that abolishes or replaces programs) is returned as lower
  taxes, after a 36-month start-up transient. The old rule took the program's own first 12 months as the baseline
  and charged only savings, so a policy that began as single payer was almost free.
- **How the levy reaches households.** Each adult's share, proportional to income^(1 + `tax_progressivity`), is stored
  in `People::health_tax`; the life course takes it out of take-home pay the next month before the household saves,
  so saving, debt, medical debt and bankruptcy follow. Only `coverage.public.deficit_share` (0 by default) is
  borrowed. `health_taxes` reports everything the taxes finance, including the reference part, and `wages_total`
  shows the employer-premium pass-through into wages.
- **Mandate with subsidies.** The subsidy covers the cheapest basic plan above the income-share cap (the benchmark
  silver plan alone left poor households with unpayable premiums and was dropped when insurers retired it); every
  insurer must keep a silver plan on sale; households are placed in a plan they can pay (automatic enrollment, the
  mandate's enforcement, `coverage.public.mandate_auto_enroll`) and anyone without a plan is enrolled in the first one
  on sale. A guarantee fund tops up the capital of failing exchange insurers to the solvency minimum; the money is
  public spending and so taxed.

### Economic conditions and shocks

The economy is **input to the model, not something the model produces**. A
macro path sets unemployment, wages, inflation, the Fed's policy rate, bond
yields, asset returns, GDP and the credit cycle month by month. The Fed is
deliberately **not** an agent: health policy barely moves monetary policy, and
trying to model it would add assumptions without adding insight.

The path comes from its own random stream, so under a given seed every
scenario lives through the same recessions.

Three ways to set the path:
- **Stochastic:** recessions and expansions alternate with frequencies
  calibrated to post-war US history.
- **Historical replay:** for example 2008–2012, 2020–2022, the 1970s
  stagflation, or the 2022 rate hikes.
- **Steady state:** constant conditions.

**Where economic conditions reach the health system:**
- **Jobs.** Job loss means losing employer coverage. In recessions,
  enrollment in public programs rises just as state budgets, which must
  balance, come under pressure.
- **Household money.** Savings and home values are people's buffer against
  medical bills. When they fall, bankruptcies and unpaid bills rise.
- **Charity.** Donations shrink exactly when need grows.
- **Interest rates:**
  - insurers' investment income on premiums they hold before paying claims
  - the present value of long-term contracts (a Cochrane-style lump sum
    depends heavily on the discount rate)
  - the cost of financing new hospitals and clinics
  - how much borrowed money private equity can use to buy up practices
- **Inflation.** Through wages, prices and how quickly contract prices are
  adjusted.

**Shocks** are scheduled events:
- **Pandemic:** illness and deaths, suspended elective care, sudden demand on
  capacity, and the economic damage that comes with it.
- **Financial crisis.**
- **Failure of a large insurer.**

The question these answer is which systems hold up under stress and who gets
dropped when they don't.

### Innovation modes (planned, after the baseline is calibrated)

How much the market is allowed to invent is a scenario setting, `innovation`:

| Mode | What can be new | Use |
|---|---|---|
| `menu` (default) | Which of the defined product kinds and business models exist, their terms and prices | Policy comparison, calibration, search. Interpretable and comparable to data. |
| `recombine` | New combinations of contract building blocks and enterprise capabilities, found by evolutionary search with profit and survival as fitness | Exploring market designs nobody specified, still described in the known vocabulary. |
| `generative` | Contracts as small programs over observables (events, measurements, time, prices, other contracts); an abstract technology space where R&D combines existing technologies into new capabilities and new observables (after Arthur and Polak 2006); optionally LLM entrepreneurs proposing designs | Looking for genuinely new institutions. Results are path-dependent and need interpretation. |

Rules:
- Scenarios compared against each other must use the same mode; the report states the mode.
- `generative` results are reported across many seeds, never from one path, and every winning invention is shown with its program and a plain description.
- A contract or technology discovered in `recombine` or `generative` can be saved to a library and then used as an ordinary product kind in `menu` runs, so discoveries can be tested under calibrated conditions.
- Suspected exploits (inventions that work only because something is unpriced or unenforced) are flagged, not ranked.

## 16. Open questions

- Geography: national average, or regional markets so concentration can vary?
  (Leaning toward ~20 synthetic regions.)
- How much detail for pharmaceuticals: a full drug market, or a simple cost
  component in the first version?
- How to represent quality, which patients can't easily observe and providers
  can cut corners on?
- Whether to model politics feeding back (budgets shrinking under pressure)
  or keep policy fixed per run. Fixed first.
- License and whether the project is public.
