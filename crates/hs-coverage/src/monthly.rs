//! The monthly step: policy changes, public program enrollment, premium collection, special enrollment,
//! job loss and COBRA, health-status and death-benefit payouts, taxes, investment income and solvency.

use crate::Coverage;
use crate::choice::Occasion;
use crate::product::{Owner, ProductKind, Segment};
use crate::state::Source;
use crate::util::money;
use hs_core::contract::{PaymentMode, Trigger};
use hs_core::ctx::Ctx;
use hs_core::ids::{EnterpriseId, PersonId, ProductId};
use hs_core::metrics::LifeEventKind;
use hs_core::people::{HolderRole, People};
use hs_core::sink::keys;
use hs_core::units::{Money, Month};
use hs_market_api::{Enterprises, PublicProgram};

/// Months before the start-up transient is over and tax relief can be paid out.
const TAX_RETURN_AFTER_MONTHS: u32 = 36;

impl Coverage {
    /// Pick up the policy in force this month.
    pub(crate) fn sync_policy(&mut self, ctx: &Ctx) {
        if let Some(h) = &mut self.history { h.current = ctx.month; }
        if self.pol != *ctx.policy() {
            let continuous = ctx.policy().benefits.medicaid_continuous_enrollment;
            if self.pol.benefits.medicaid_continuous_enrollment && !continuous {
                self.medicaid_unwind_start = Some(ctx.month);
            } else if continuous {
                self.medicaid_unwind_start = None;
            }
            // A renewal rule changes incumbent Medicaid reviews. Its effective date
            // does not reopen employer and individual plans for the entire country.
            self.pol.benefits.medicaid_continuous_enrollment = continuous;
            self.pol.benefits.medicaid_magi_annual_renewal = ctx.policy().benefits.medicaid_magi_annual_renewal;
            // Changing who funds CSR affects the issuer's books, not the member's
            // current benefits or right to enroll outside open enrollment.
            self.pol.benefits.reimburse_exchange_cost_sharing = ctx.policy().benefits.reimburse_exchange_cost_sharing;
            self.pol.insurance.marketplace_window.clone_from(&ctx.policy().insurance.marketplace_window);
            self.policy_dirty |= self.pol != *ctx.policy();
            self.pol = ctx.policy().clone();
        }
    }

    /// Take `amount` from restricted accounts, assets and then credit; all or nothing.
    pub(crate) fn pay_from_household(&mut self, people: &mut People, person: PersonId, amount: Money, now: Month) -> bool {
        if amount <= Money::ZERO {
            return true;
        }
        let i = person.idx();
        let acct = self.pc.status_acct[i].non_negative();
        let assets = people.assets[i].non_negative();
        let room = self.credit_room(people, person, now, self.last_spread);
        if acct + assets + room < amount {
            return false;
        }
        let mut left = amount;
        let a = acct.min(left);
        self.pc.status_acct[i] -= a;
        left -= a;
        let b = assets.min(left);
        people.assets[i] -= b;
        left -= b;
        if left > Money::ZERO {
            people.debt_unsecured[i] += left;
            self.debtor_note_pub(person);
        }
        true
    }

    /// Pay a monthly premium: the part within the household's premium budget (a share of its income) comes out of
    /// current consumption, which the population model does not track; only the rest touches savings and credit.
    pub(crate) fn pay_premium(&mut self, people: &mut People, person: PersonId, amount: Money, now: Month) -> bool {
        let family = crate::family::resources(people, person, now, false);
        let budget_key = if people.has_family_roster() { crate::family::filer(people, person, now).idx() }
            else { people.household[person.idx()].idx() };
        let budget = family.income.non_negative().mul_f64(self.p.fin_premium_income_share / 12.0);
        let available = (budget - self.income_used_for_premiums[budget_key]).non_negative();
        let from_income = (amount - self.pc.status_acct[person.idx()].non_negative()).non_negative().min(available);
        if !self.pay_from_household(people, person, amount - from_income, now) {
            return false;
        }
        self.income_used_for_premiums[budget_key] += from_income;
        true
    }

    pub(crate) fn debtor_note_pub(&mut self, person: PersonId) {
        if !self.pc.in_debt_list[person.idx()] {
            self.pc.in_debt_list[person.idx()] = true;
            self.debtors.push(person);
        }
    }

    pub(crate) fn grow_tables(&mut self, people: &People) {
        let n = people.len();
        self.pc.ensure(n);
        let budgets = if people.has_family_roster() { n } else { people.households.len() };
        self.income_used_for_premiums.resize(budgets, Money::ZERO);
        if self.backstop_funded.len() < n {
            self.backstop_funded.resize(n, false);
        }
    }

    // ------------------------------------------------------------------ begin of month

    pub(crate) fn begin_month_impl(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises) {
        let now = ctx.month;
        self.sync_policy(ctx);
        self.grow_tables(people);
        self.income_used_for_premiums.fill(Money::ZERO);
        self.paid_exchange = Default::default();
        for p in &mut self.products {
            p.opening_claims = p.exp.claims;
            p.risk_pool_lives = 0;
            p.risk_pool_score = 0.0;
        }
        self.gov = crate::state::Gov { debt: self.gov.debt, spend_ytd: self.gov.spend_ytd, taxes_ytd: self.gov.taxes_ytd, ..Default::default() };
        self.gov.deposit_month += std::mem::take(&mut self.guarantee_pending);
        self.pending_employer_cost = Money::ZERO;
        if matches!(self.pol.coverage, hs_core::policy::PublicCoverage::MandateSubsidy) {
            self.no_basic_plan = (0..self.n_regions).map(|r| !self.products.iter().any(|p| p.active && self.is_exchange_silver(p) && p.sold_in_region(r))).collect();
        }
        let m = *ctx.macro_state();
        self.last_spread = m.credit_spread;
        self.wealth *= 1.0 + m.equity_return / 12.0 * crate::state::EQUITY_BETA + m.house_price_return / 12.0 * (1.0 - crate::state::EQUITY_BETA);
        self.wealth = self.wealth.max(0.05);
        self.wealth_peak = self.wealth_peak.max(self.wealth);
        self.update_squeeze(ctx);
        if self.register_enterprises(ents, now) > 0 {
            if self.aca_on() {
                self.file_exchange_tiers(ctx, ents);
                self.compute_benchmark();
            }
            self.price_menus(people, now);
        }
        self.arrange_new_firms(ctx, people, ents);
        self.apply_shocks(ctx, people, ents);
        if (self.policy_dirty && ctx.policy_change_now().is_some()) || self.params_reloaded {
            self.policy_reopen(ctx, people, ents);
        }
        self.policy_dirty = false;
        self.params_reloaded = false;
        self.init_newborns(people, now);
        let ids = people.alive_id_vec();
        let mut wages = Money::ZERO;
        let mut worker_prem = Money::ZERO;
        let mut underinsured = 0u32;
        let mut uninsured = 0u32;
        let mut bearer_lives: std::collections::BTreeMap<EnterpriseId, f64> = std::collections::BTreeMap::new();
        for id in ids.iter().copied() {
            let i = id.idx();
            if people.employment[i].is_employed() {
                wages += people.wage_annual[i].mul_f64(1.0 / 12.0);
            }
            // 1. employment changes
            let (lost, gained) = self.employment_change(people, id);
            let was_offered = people.offered_esi[i];
            people.offered_esi[i] = self.has_current_offer(people, id) && !self.in_waiting_period(people, id);
            let became_eligible = people.offered_esi[i] && !was_offered && people.age_years(id, now) >= 18;
            if let Some(e) = lost {
                self.job_loss(ctx, people, ents, id, e);
            }
            if gained.is_some() && !matches!(self.pc.source[i], Source::Employer(_)) {
                // A new job may open (after the waiting period) a qualifying window.
                self.pc.sep_until[i] = self.pc.sep_until[i].max(now + 2);
            }
            // 2. public programs
            self.program_step(ctx, people, id, false);
            // 3. COBRA expiry
            if let (Source::Cobra(_), Some(until)) = (self.pc.source[i], people.cobra_until[i])
                && now >= until
            {
                if let Some(pid) = self.pc.prem[i].product {
                    self.drop_unit(people, id, pid, now);
                }
                people.cobra_until[i] = None;
                self.pc.sep_until[i] = now + 2;
            }
            // 4. dependents whose policyholder is gone or who aged out
            if let Source::Dependent(h) = self.pc.source[i] {
                let gone = !self.dependent_can_renew(people, h, id, now);
                if gone {
                    for hld in people.coverage[i].iter_mut().filter(|x| x.holder_role == HolderRole::Dependent) {
                        if hld.paid_through > now {
                            hld.paid_through = now;
                        }
                    }
                    self.pc.source[i] = Source::None;
                    self.pc.sep_until[i] = now + 2;
                }
            }
            if self.marketplace_review_due(ctx, people, id) {
                self.choose_for(ctx, people, ents, id, Occasion::Marketplace);
            }
            // 5. premiums and renewal (policyholders)
            if self.pc.prem[i].product.is_some() {
                worker_prem += self.collect_policy(ctx, people, id, &mut bearer_lives);
            }
            self.collect_addons(ctx, people, id);
            self.part_b(people, id, now);
            self.part_d_premium(people, id, now);
            if !self.pc.senior_decided[i] && self.holds_medicare(people, id, now) {
                self.senior_choose(ctx, people, id, Occasion::Special);
            }
            // 6a. the offer began (waiting period over, or hours reached): the plan's enrollment window opens
            if became_eligible && self.eligibility_window_applies(people, id, now) {
                self.choose_for(ctx, people, ents, id, Occasion::Eligible);
                if self.pc.prem[i].product.is_some() {
                    self.pc.sep_until[i] = Month::ZERO;
                }
            }
            // 6. special enrollment; under an individual mandate the window never closes (anyone without a plan is
            // enrolled in the first one on sale, which is how automatic enrollment enforces the mandate)
            let mandated = matches!(self.pol.coverage, hs_core::policy::PublicCoverage::MandateSubsidy) && self.p.public_mandate_auto_enroll >= 0.5;
            let adult = people.age_years(id, now) >= 18;
            let child_window = !adult && self.aca_on() && self.pc.sep_until[i] > now;
            if (self.pc.sep_until[i] > now || mandated) && (adult || child_window)
                && !matches!(self.pc.source[i], Source::Dependent(_)) {
                // Children can join a parent's plan following a qualifying loss or
                // have a guardian choose a child-only policy, as at annual enrollment.
                if child_window {
                    self.cover_children_of_insured_adults(people, &[id], now);
                }
                let uncovered = self.pc.prem[i].product.is_none() && !people.active_holdings(id, now).any(|h| self.products[h.product.idx()].segment == Segment::Public);
                if uncovered && !matches!(self.pc.source[i], Source::Dependent(_)) {
                    self.choose_for(ctx, people, ents, id, Occasion::Special);
                    if self.pc.prem[i].product.is_some() {
                        self.pc.sep_until[i] = Month::ZERO;
                    }
                }
            }
            // 7. exotic triggers
            self.triggers(ctx, people, id);
            // 8. bookkeeping
            let covered = people.is_insured(id, now);
            if covered {
                self.pc.uninsured_months[i] = 0;
                if let Some(h) = people.active_holdings(id, now).find(|h| self.products[h.product.idx()].segment != Segment::Public) {
                    if self.products[h.product.idx()].av < 0.6 && !matches!(self.products[h.product.idx()].kind, ProductKind::Wraparound) {
                        underinsured += 1;
                    }
                }
            } else {
                self.pc.uninsured_months[i] = self.pc.uninsured_months[i].saturating_add(1);
                uninsured += 1;
            }
        }
        // Capitation and the deaths of insured people.
        self.pay_death_benefits(ctx, people, ents);
        self.fund_backstop(ctx, people);
        self.debt_month(ctx, people);
        ctx.sink.add_money(keys::WAGES_TOTAL, wages);
        ctx.sink.add_money(keys::ESI_WORKER_PREMIUMS, worker_prem);
        ctx.sink.set_gauge(keys::UNDERINSURED, underinsured as f64);
        let _ = uninsured;
    }

    /// Does a worker whose employer offer just began get to enroll now? Not if already on the employer's plan, covered
    /// as someone's dependent, or in a public program they do not shop around.
    fn eligibility_window_applies(&self, people: &People, id: PersonId, now: Month) -> bool {
        let i = id.idx();
        if matches!(self.pc.source[i], Source::Employer(_)) {
            return false;
        }
        if matches!(self.pc.source[i], Source::Dependent(h) if self.dependent_can_renew(people, h, id, now)) {
            return false;
        }
        !(self.holds_public_primary(people, id, now) && self.primary_program(people, id, now).is_none())
    }

    /// Cover the babies born this month before their first care is resolved: they are born into their parents'
    /// coverage (`begin_month` has already run, so without this the delivery stay is billed to an uninsured infant).
    pub fn cover_newborns(&mut self, people: &mut People, now: Month) {
        self.grow_tables(people);
        self.init_newborns(people, now);
    }

    fn init_newborns(&mut self, people: &mut People, now: Month) {
        let n = people.len();
        for k in self.checked_births..n {
            let id = PersonId(k as u32);
            if !people.alive[k] {
                continue;
            }
            let head = self.policyholder(people, id, now);
            if head == id {
                continue;
            }
            // A newborn joins a parent's private policy (special enrollment on birth); public coverage follows eligibility.
            if let Some(pid) = self.pc.prem[head.idx()].product
                && self.products[pid.idx()].active
                && people.age_years(id, now) == 0
            {
                self.grant(people, id, pid, HolderRole::Dependent, now, now + 1);
                self.pc.source[k] = Source::Dependent(head);
                let lives = self.pc.prem[head.idx()].lives.saturating_add(1);
                self.pc.prem[head.idx()].lives = lives;
                self.refresh_group_tier(head, pid, usize::from(lives));
            } else if people.age_years(id, now) == 0 && !self.parent_holds_private(people, head, now) && self.medicaid_eligible(people, id, now) {
                // Babies of families with no private policy who qualify are covered from birth (deemed newborn eligibility).
                let mdp = self.program_product(PublicProgram::Medicaid);
                self.grant(people, id, mdp, HolderRole::Primary, now, now + 1);
                self.pc.source[k] = Source::Public;
            }
        }
        self.checked_births = n;
    }

    fn parent_holds_private(&self, people: &People, head: PersonId, now: Month) -> bool {
        people.active_holdings(head, now).any(|h| self.products[h.product.idx()].segment != crate::product::Segment::Public)
    }

    pub(crate) fn dependent_can_renew(&self, people: &People, head: PersonId, id: PersonId, now: Month) -> bool {
        people.is_alive(head) && self.pc.prem[head.idx()].product.is_some_and(|pid| {
            self.products[pid.idx()].active && self.renewable(people, id, pid, now)
                && (people.household[head.idx()] == people.household[id.idx()] || self.products[pid.idx()].segment == Segment::Group)
                && self.can_be_dependent(people, head, id, now)
        })
    }

    /// People currently assigned to this private policy, across addresses.
    fn policy_members(&self, people: &People, head: PersonId) -> smallvec::SmallVec<[PersonId; 6]> {
        let home = people.household[head.idx()];
        people.living_members(home).chain(people.children_of(head).iter().copied()
            .filter(|&id| people.is_alive(id) && people.household[id.idx()] != home))
            .filter(|&id| id == head || self.pc.source[id.idx()] == Source::Dependent(head)).collect()
    }

    /// End a unit's private policy: the person and dependents lose it effective now.
    pub(crate) fn drop_unit(&mut self, people: &mut People, head: PersonId, pid: ProductId, now: Month) {
        for m in self.policy_members(people, head) {
            self.revoke(people, m, pid, now);
            if m != head {
                self.pc.source[m.idx()] = Source::None;
                self.pc.sep_until[m.idx()] = self.pc.sep_until[m.idx()].max(now + 2);
            }
        }
        self.pc.source[head.idx()] = Source::None;
        self.pc.prem[head.idx()] = Default::default();
    }

    /// Collect one policy's monthly premium and renew its holdings; lapse it if the household cannot pay.
    fn collect_policy(&mut self, ctx: &mut Ctx, people: &mut People, head: PersonId, bearer_lives: &mut std::collections::BTreeMap<EnterpriseId, f64>) -> Money {
        let now = ctx.month;
        let i = head.idx();
        let Some(pid) = self.pc.prem[i].product else { return Money::ZERO };
        if !self.products[pid.idx()].active {
            self.drop_unit(people, head, pid, now);
            return Money::ZERO;
        }
        // The employer stopped offering, or the person left: employer plans end (job loss handles the latter).
        if let Source::Employer(e) = self.pc.source[i] {
            let still = people.employer(head) == Some(e) && self.employers.get(e.idx()).is_some_and(|r| r.e.offers_coverage());
            let ichra = matches!(self.employers.get(e.idx()).map(|r| &r.e.funding), Some(hs_core::employer::Funding::Ichra { .. }));
            if !still && !ichra {
                ctx.sink.incr("coverage.employer_plan_ended");
                self.drop_unit(people, head, pid, now);
                self.pc.sep_until[i] = now + 2;
                return Money::ZERO;
            }
        }
        let mut members = self.policy_members(people, head);
        members.retain(|&mut id| id == head || self.dependent_can_renew(people, head, id, now));
        if matches!(self.pc.source[i], Source::Employer(_)) {
            self.refresh_group_tier(head, pid, members.len());
        }
        let pf = self.pc.prem[i];
        let person_pay = pf.person;
        // Restricted account pays first, inside pay_from_household.
        let rebate = self.products[pid.idx()].rebate_rate;
        let _ = rebate;
        if !self.pay_premium(people, head, person_pay, now) {
            ctx.sink.incr("coverage.lapses_nonpayment");
            ctx.sink.life_event_with(head, now, LifeEventKind::CoverageChange, None, || "coverage lapsed for non-payment".into());
            self.drop_unit(people, head, pid, now);
            return Money::ZERO;
        }
        // Money to its recipients.
        let prod_owner = self.products[pid.idx()].owner;
        let emp_id = self.pc.source[i].employer_id();
        let self_funded = matches!(prod_owner, Owner::SelfFunded);
        let employer_pay = pf.employer;
        if self_funded {
            if let Some(eid) = emp_id.filter(|e| e.idx() < self.employers.len()) {
                let rec = &self.employers[eid.idx()];
                let rate = rec.rates.iter().find(|r| r.product == pid).copied().unwrap_or_else(||
                    self.workforce_quote(&self.products[pid.idx()], rec, &rec.e.funding));
                let e = &mut self.employers[eid.idx()];
                e.e.finances.cash += person_pay;
                let tpa = money(self.p.esi_tpa_fee_pmpm * self.cpi_level * pf.lives as f64);
                let (tpa_to, sl_to) = match e.e.funding {
                    hs_core::employer::Funding::SelfFunded { tpa, stop_loss, .. } => (tpa, stop_loss),
                    _ => (None, None),
                };
                let sl = if sl_to.is_some() { money(rate.stop_loss * pf.lives as f64 / 12.0) } else { Money::ZERO };
                e.funded_member_months += u64::from(pf.lives);
                e.retained_budget_ytd += (pf.gross - tpa - sl).non_negative();
                e.e.finances.health_cost_ytd += tpa + sl;
                self.pending_employer_cost += tpa + sl;
                self.ledger.external_in += tpa + sl;
                if let Some(t) = tpa_to {
                    self.credit_ent(t, tpa);
                } else {
                    self.ledger.external_out += tpa;
                }
                if let Some(s) = sl_to {
                    self.credit_ent(s, sl);
                }
            }
        } else {
            self.ledger.premiums_from_households += person_pay;
            self.ledger.premiums_from_employers += employer_pay;
            self.ledger.premiums_from_government += pf.subsidy;
            if employer_pay > Money::ZERO {
                if let Some(e) = emp_id.and_then(|e| self.employers.get_mut(e.idx())) {
                    e.e.finances.health_cost_ytd += employer_pay;
                    self.ledger.external_in += employer_pay;
                }
                self.pending_employer_cost += employer_pay;
            }
            self.gov.subsidy_month += pf.subsidy;
            let gross = person_pay + employer_pay + pf.subsidy;
            self.ledger.premiums_received += gross;
            ctx.sink.add_money(keys::PREMIUMS_COLLECTED, gross);
            match prod_owner {
                Owner::Bearer(b) => {
                    self.credit_ent(b, gross);
                    let ov = gross.mul_f64(self.overhead_load(&self.products[pid.idx()]));
                    if let Some(bear) = self.bearers.get_mut(&b) {
                        bear.premium_ytd += gross;
                        bear.overhead_target_m += ov;
                    }
                    *bearer_lives.entry(b).or_insert(0.0) += pf.lives as f64;
                    // Reinsurance premium for the bearer's share above the attachment point.
                    if let Some(r) = self.bearers.get(&b).and_then(|x| x.reinsurer)
                        && self.products[pid.idx()].segment != Segment::Public
                    {
                        let mean = self.p.cost_mean_annual_dollars * self.price_level;
                        let prem = money(self.p.rating_reinsurance_load * crate::actuarial::lognormal_excess(mean, self.p.cost_sigma_lognormal, self.p.rating_reinsurance_attachment * self.price_level) / 12.0 * pf.lives as f64);
                        self.credit_ent(b, -prem);
                        self.credit_ent(r, prem);
                        if let Some(bear) = self.bearers.get_mut(&b) {
                            bear.reins_paid_ytd += prem;
                        }
                    }
                }
                Owner::Pool(b) => {
                    self.credit_ent(b, gross);
                    if let Some(p) = self.pools.get_mut(&b) {
                        p.inflow_ytd += gross;
                        p.members += 0;
                    }
                }
                _ => {}
            }
        }
        // Experience and risk equalization bookkeeping.
        let prod = &mut self.products[pid.idx()];
        prod.exp.premium += (pf.person + pf.employer + pf.subsidy).dollars();
        prod.exp.member_months += pf.lives as f64;
        // Renew every covered life's holding.
        let mut risk = 0.0;
        let mut lives = 0;
        for m in members {
            if m == head {
                self.grant(people, m, pid, HolderRole::Primary, now, now + 1);
                lives += 1;
                risk += people.risk_score[m.idx()] as f64;
            } else if matches!(self.pc.source[m.idx()], Source::Dependent(x) if x == head) {
                self.grant(people, m, pid, HolderRole::Dependent, now, now + 1);
                lives += 1;
                risk += people.risk_score[m.idx()] as f64;
            }
        }
        let product = &self.products[pid.idx()];
        if self.exchange_open() && product.on_exchange && product.segment == Segment::Individual
            && (crate::product::exchange_medical(product.kind) || product.kind == crate::product::ProductKind::Catastrophic)
            && self.pc.source[i] == Source::Individual {
            let count = u64::from(lives);
            self.paid_exchange.lives += count;
            if pf.subsidy > Money::ZERO { self.paid_exchange.assisted_lives += count; }
            self.paid_exchange.gross += pf.person + pf.employer + pf.subsidy;
            self.paid_exchange.credits += pf.subsidy;
        }
        self.products[pid.idx()].risk_pool_lives += lives;
        self.products[pid.idx()].risk_pool_score += risk;
        pf.person
    }

    /// Premiums for add-on products; unpaid add-ons lapse.
    fn collect_addons(&mut self, ctx: &mut Ctx, people: &mut People, id: PersonId) {
        let now = ctx.month;
        let i = id.idx();
        if self.pc.addons[i].is_empty() {
            return;
        }
        let list = std::mem::take(&mut self.pc.addons[i]);
        let mut keep = smallvec::SmallVec::new();
        for (pid, annual) in list {
            let prod_active = self.products[pid.idx()].active;
            let monthly = annual.mul_f64(1.0 / 12.0);
            if !prod_active || !people.coverage[i].iter().any(|h| h.product == pid && h.paid_through >= now && h.paid_through > h.start) {
                self.revoke(people, id, pid, now);
                continue;
            }
            if !self.pay_premium(people, id, monthly, now) {
                self.revoke(people, id, pid, now);
                continue;
            }
            self.ledger.premiums_received += monthly;
            self.ledger.premiums_from_households += monthly;
            ctx.sink.add_money(keys::PREMIUMS_COLLECTED, monthly);
            let owner = self.products[pid.idx()].owner;
            // Retiree coverage: the former employer (outside the modelled employers) pays most of the premium.
            let employer_part = if self.products[pid.idx()].kind == ProductKind::RetireeSupplement {
                let share = self.p.seniors_retiree_employer_share;
                monthly.mul_f64(share / (1.0 - share).max(0.05))
            } else {
                Money::ZERO
            };
            if employer_part > Money::ZERO {
                self.ledger.external_in += employer_part;
                self.ledger.premiums_from_employers += employer_part;
                self.ledger.premiums_received += employer_part;
                if let Owner::Bearer(b) = owner {
                    self.credit_ent(b, employer_part);
                    if let Some(bear) = self.bearers.get_mut(&b) {
                        bear.premium_ytd += employer_part;
                    }
                }
                self.products[pid.idx()].exp.premium += employer_part.dollars();
            }
            if let Owner::Bearer(b) = owner {
                self.credit_ent(b, monthly);
                let ov = monthly.mul_f64(self.overhead_load(&self.products[pid.idx()]));
                if let Some(bear) = self.bearers.get_mut(&b) {
                    bear.premium_ytd += monthly;
                    bear.overhead_target_m += ov;
                }
                // Hanson bundles: the counterparty receives its share and carries the death benefit.
                if self.products[pid.idx()].kind == ProductKind::Lmo
                    && let Some(cp) = self.products[pid.idx()].counterparty
                {
                    let share = monthly.mul_f64(self.p.lmo_mdc_share);
                    self.credit_ent(b, -share);
                    self.credit_ent(cp, share);
                }
            }
            let prod = &mut self.products[pid.idx()];
            prod.exp.premium += monthly.dollars();
            // Medicare capitation counts all Advantage lives, including the same
            // people paying an additional household premium on this contract.
            if prod.kind != ProductKind::MedicareAdvantage {
                prod.exp.member_months += 1.0;
            }
            self.grant(people, id, pid, HolderRole::Primary, now, now + 1);
            keep.push((pid, annual));
        }
        self.pc.addons[i] = keep;
    }

    /// Medicare Part B premium, withheld from the beneficiary.
    fn part_b(&mut self, people: &mut People, id: PersonId, now: Month) {
        let mp = self.program_product(hs_market_api::PublicProgram::Medicare);
        if !people.coverage[id.idx()].iter().any(|h| h.product == mp && h.covers(now)) {
            return;
        }
        let prem = money(self.public_premium(&self.products[mp.idx()]) / 12.0);
        let i = id.idx();
        let pay = people.assets[i].non_negative().min(prem);
        people.assets[i] -= pay;
        let rest = prem - pay;
        if rest > Money::ZERO {
            // Withheld from benefits: what cannot be paid from savings is netted against income.
            let take = rest.min(people.income[i].non_negative());
            people.income[i] -= take;
        }
        self.gov.premium_rev_month += pay;
    }

    // ------------------------------------------------------------------ triggers and deaths

    fn triggers(&mut self, ctx: &mut Ctx, people: &mut People, id: PersonId) {
        let i = id.idx();
        if self.pc.addons[i].is_empty() {
            return;
        }
        let now = ctx.month;
        let class = people.risk_class[i];
        let list: smallvec::SmallVec<[(ProductId, Money); 2]> = self.pc.addons[i].clone();
        for (pid, _) in list {
            let (kind, trigger, payment, bearer) = {
                let p = &self.products[pid.idx()];
                (p.kind, p.spec.trigger.clone(), p.spec.payment.clone(), p.risk_bearer())
            };
            match (kind, trigger) {
                (ProductKind::HealthStatus, Trigger::RiskReclassification { min_class }) if class >= min_class && self.pol.insurance.health_status_insurance_legal => {
                    if self.pc.trigger_paid[i] {
                        continue;
                    }
                    let amount = match payment {
                        PaymentMode::CashIndemnity { amount } => amount,
                        _ => money(self.p.status_default_lump),
                    };
                    self.pc.trigger_paid[i] = true;
                    self.pay_lump(ctx, people, id, bearer, amount, true, "health-status payout on reclassification");
                    self.products[pid.idx()].exp.claims += amount.dollars();
                    self.pc.addons[i].retain(|(p, _)| *p != pid);
                    self.revoke(people, id, pid, now);
                }
                (ProductKind::Disability, Trigger::Disability { min_level }) if people.disability[i] >= min_level => {
                    let amount = match payment {
                        PaymentMode::CashIndemnity { amount } => amount.mul_f64(self.p.hanson_disability_payout_share / 12.0),
                        _ => Money::ZERO,
                    };
                    self.pay_lump(ctx, people, id, bearer, amount, false, "disability benefit");
                    self.products[pid.idx()].exp.claims += amount.dollars();
                }
                _ => {}
            }
        }
    }

    /// A lump sum from a bearer to a person: into the restricted account or into assets.
    fn pay_lump(&mut self, ctx: &mut Ctx, people: &mut People, id: PersonId, bearer: Option<EnterpriseId>, amount: Money, restricted: bool, why: &str) {
        if amount <= Money::ZERO {
            return;
        }
        if let Some(b) = bearer {
            self.credit_ent(b, -amount);
            if let Some(bear) = self.bearers.get_mut(&b) {
                bear.claims_ytd += amount;
            }
        }
        self.ledger.member_cash += amount;
        if restricted {
            self.pc.status_acct[id.idx()] += amount;
        } else {
            people.assets[id.idx()] += amount;
        }
        ctx.sink.life_event_with(id, ctx.month, LifeEventKind::CoverageChange, Some(amount), || why.to_string());
    }

    /// Death benefits (and Hanson bundles' counterparty obligations) for people who died.
    fn pay_death_benefits(&mut self, ctx: &mut Ctx, people: &mut People, ents: &Enterprises) {
        let now = ctx.month;
        for k in 0..people.len() {
            if people.alive[k] || self.pc.addons[k].is_empty() {
                continue;
            }
            let id = PersonId(k as u32);
            let list = std::mem::take(&mut self.pc.addons[k]);
            for (pid, _) in list {
                let (kind, bearer, cp) = {
                    let p = &self.products[pid.idx()];
                    (p.kind, p.risk_bearer(), p.counterparty)
                };
                let benefit = match kind {
                    ProductKind::DeathBenefit => self.products[pid.idx()].spec.payment.clone(),
                    ProductKind::Lmo => self.products[pid.idx()].spec.bundled.iter().find(|b| matches!(b.trigger, Trigger::Death)).map(|b| b.payment.clone()).unwrap_or(PaymentMode::FeeForService),
                    _ => continue,
                };
                let amount = match benefit {
                    PaymentMode::CashIndemnity { amount } => amount,
                    _ => money(self.p.lmo_death_benefit),
                };
                let payer = if kind == ProductKind::Lmo { cp.or(bearer) } else { bearer };
                let funds = payer.map_or(Money::MAX, |p| (ents.get(p).capital + self.pending_capital.get(&p).copied().unwrap_or(Money::ZERO)).non_negative());
                let pay = amount.min(funds);
                if let Some(p) = payer {
                    self.credit_ent(p, -pay);
                }
                self.products[pid.idx()].exp.claims += pay.dollars();
                // To the surviving household head, otherwise outside the modelled population.
                let h = people.household[k];
                let heir = people.living_members(h).next();
                match heir {
                    Some(m) => {
                        people.assets[m.idx()] += pay;
                        self.ledger.member_cash += pay;
                    }
                    None => self.ledger.external_out += pay,
                }
                let _ = (id, now);
            }
        }
    }

    // ------------------------------------------------------------------ end of month

    pub(crate) fn end_month_impl(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises) {
        let now = ctx.month;
        // Investment income, fixed costs; capitation.
        let bearers: Vec<EnterpriseId> = self.bearers.keys().copied().collect();
        for b in bearers.iter().copied().filter(|b| ents.get(*b).is_active()) {
            self.bearer_month(ctx, ents, b, 0.0);
        }
        self.capitation_month(ctx, people, now);
        self.ma_month(people, now);
        self.risk_equalize();
        // Taxes fund what programs spent beyond their premiums.
        self.collect_taxes(ctx, people);
        // Apply pending capital changes.
        let pending = std::mem::take(&mut self.pending_capital);
        for (e, d) in pending {
            let ent = ents.get_mut(e);
            ent.capital += d;
        }
        // Sink counters.
        ctx.sink.add_money(keys::EMPLOYER_HEALTH_COST, self.pending_employer_cost);
        self.pending_employer_cost = Money::ZERO;
        ctx.sink.add_money(keys::ADMIN_INSURER, self.gov.admin_month + self.private_admin_month);
        self.private_admin_month = Money::ZERO;
        ctx.sink.add("coverage.ssi_outlays", self.gov.ssi_month.dollars());
        ctx.sink.add_money(keys::GOVERNMENT_SPEND, self.gov.health_outlays());
        ctx.sink.set_gauge(keys::PRODUCTS, self.products.iter().filter(|p| p.active && p.segment != Segment::Public).count() as f64);
        self.refresh_counts(people, now);
        self.solvency_check(ctx, people, ents, ctx.is_annual_month());
    }

    /// Capitated products: the insurer's cost is the monthly capitation per covered member.
    fn capitation_month(&mut self, ctx: &mut Ctx, people: &People, now: Month) {
        let _ = ctx;
        let mut lives: std::collections::BTreeMap<ProductId, f64> = std::collections::BTreeMap::new();
        for id in people.alive_ids() {
            for h in people.active_holdings(id, now) {
                if self.products[h.product.idx()].kind == ProductKind::Capitated {
                    let cost = self.model().annual_cost(people, id, now);
                    *lives.entry(h.product).or_insert(0.0) += self.capitation_adjustment(cost);
                }
            }
        }
        for (pid, n) in lives {
            let (cap, owner) = {
                let p = &self.products[pid.idx()];
                (
                    match p.spec.payment {
                        PaymentMode::Capitation { per_member_month } => per_member_month,
                        _ => Money::ZERO,
                    },
                    p.owner,
                )
            };
            let total = cap.mul_f64(self.price_level * n);
            if let Owner::Bearer(b) = owner {
                self.credit_ent(b, -total);
                if let Some(bear) = self.bearers.get_mut(&b) {
                    bear.claims_ytd += total;
                }
                self.products[pid.idx()].exp.claims += total.dollars();
                self.ledger.private_claims += total;
            }
        }
    }

    /// Households fund the programs' net spending through taxes, weighted by income with a progressivity exponent.
    ///
    /// The current US system's general-revenue health spending (`public_baseline_general_revenue` per person and year
    /// in reference dollars, scaled with CPI and the living population) is already in households' take-home pay
    /// through the population model's income and payroll taxes, so it is not taken again. Every scenario is measured
    /// against that same amount: net spending above it (a new or expanded program) is levied, net spending below it
    /// (programs that a policy abolishes or replaces) is returned as lower taxes. Each adult's share
    /// (`income^(1+progressivity)`) is stored in `people.health_tax` and the life course deducts it from take-home pay
    /// next month, which lowers saving and, for those who cannot absorb it, builds debt. The levy is signed; the
    /// return is withheld during the start-up transient (the first spending year has no history). Only
    /// `public_deficit_share` of net spending is borrowed. `health_taxes` reports everything the taxes finance, the
    /// embedded part included, so scenarios can be compared on their full financing.
    pub(crate) fn collect_taxes(&mut self, ctx: &mut Ctx, people: &mut People) {
        let net = self.gov.health_outlays() - self.gov.premium_rev_month - self.gov.fines_month;
        self.gov.spend_ytd += net.non_negative();
        ctx.sink.add_money("coverage.gov_net_spending", net);
        for t in people.health_tax.iter_mut() {
            *t = Money::ZERO;
        }
        let net = net.non_negative();
        let fund = net.mul_f64(1.0 - self.p.public_deficit_share);
        self.gov.debt += net - fund;
        let living = people.alive_ids().count() as f64;
        let reference = money(self.p.public_baseline_general_revenue / 12.0 * self.cpi_level * living);
        let mut levy = fund - reference;
        if ctx.month.0 < TAX_RETURN_AFTER_MONTHS {
            levy = levy.non_negative();
        }
        let expo = 1.0 + self.p.public_tax_progressivity;
        let weight = |people: &People, id: PersonId| -> f64 {
            let i = id.idx();
            if people.income[i] > Money::ZERO && people.age_years(id, ctx.month) >= 18 { people.income[i].dollars().powf(expo) } else { 0.0 }
        };
        let total_w: f64 = people.alive_ids().map(|id| weight(people, id)).sum();
        let mut levied = Money::ZERO;
        if total_w > 0.0 && levy != Money::ZERO {
            let mut last = None;
            for id in people.alive_id_vec() {
                let w = weight(people, id);
                if w > 0.0 {
                    let share = levy.mul_f64(w / total_w);
                    people.health_tax[id.idx()] = share;
                    levied += share;
                    last = Some(id);
                }
            }
            // Rounding to cents leaves a few cents over or short: the last taxpayer carries them.
            if let Some(id) = last {
                people.health_tax[id.idx()] += levy - levied;
                levied = levy;
            }
        }
        // Nobody with income to tax: a positive levy is borrowed.
        if levy > Money::ZERO {
            self.gov.debt += levy - levied;
        }
        let collected = (fund - levy + levied).non_negative();
        self.gov.taxes_ytd += collected;
        self.ledger.taxes += collected;
        ctx.sink.add_money(keys::HEALTH_TAXES, collected);
        ctx.sink.add_money("coverage.health_tax_levied", levied);
    }

    /// Enrollment tables for the view and fragmentation by region.
    pub(crate) fn refresh_counts(&mut self, people: &People, now: Month) {
        let np = self.products.len();
        self.enroll_next = vec![vec![0u32; self.n_regions]; np];
        for p in self.products.iter_mut() {
            p.members = 0;
        }
        let mut unins = vec![0u32; self.n_regions];
        for id in people.alive_ids() {
            let r = people.region[id.idx()].idx().min(self.n_regions - 1);
            let mut any = false;
            for h in people.active_holdings(id, now) {
                self.enroll_next[h.product.idx()][r] += 1;
                self.products[h.product.idx()].members += 1;
                any = true;
            }
            if !any {
                unins[r] += 1;
            }
        }
        self.uninsured_by_region = unins;
        std::mem::swap(&mut self.enroll, &mut self.enroll_next);
        let mut payers = vec![0u32; self.n_regions];
        for r in 0..self.n_regions {
            let mut seen: std::collections::BTreeSet<u64> = std::collections::BTreeSet::new();
            for (k, p) in self.products.iter().enumerate() {
                if self.enroll[k][r] > 0 {
                    seen.insert(match p.owner {
                        Owner::Bearer(b) | Owner::Pool(b) => b.0 as u64,
                        Owner::Program(pr) => 1_000_000 + crate::program_index(pr) as u64,
                        Owner::SelfFunded => 2_000_000 + k as u64,
                    });
                }
            }
            payers[r] = seen.len().max(1) as u32;
        }
        self.payers_region = payers;
    }

    // ------------------------------------------------------------------ policy changes

    /// Give a household one review opportunity during a temporary marketplace window.
    /// Existing public or employer coverage continues through its normal renewal.
    pub(crate) fn marketplace_review_due(&self, ctx: &Ctx, people: &People, id: PersonId) -> bool {
        let Some(window) = &self.pol.insurance.marketplace_window else { return false; };
        let now = ctx.month;
        if now < window.first || now > window.last || self.last_open == Some(now)
            || !(18..65).contains(&people.age_years(id, now))
            || !matches!(self.pc.source[id.idx()], Source::None | Source::Individual)
            || self.holds_public_primary(people, id, now) {
            return false;
        }
        let household = people.household[id.idx()];
        if !window.states.is_empty() && !self.history.is_some_and(|h| window.states.iter().any(|s| s == h.postal(people.households.residence(household)))) {
            return false;
        }
        let draw = crate::util::u01(&ctx.seeds, hs_core::rng::StreamKind::Decision, household.raw(),
            window.first.0, crate::util::salt::MARKETPLACE_REVIEW);
        let offset = (draw * (f64::from(window.last.0 - window.first.0) + 1.0)) as u32;
        now == window.first + offset
    }

    /// Remove invalid offers before either employers or households choose.
    pub(crate) fn retire_illegal(&mut self, ctx: &mut Ctx, people: &mut People) {
        let now = ctx.month;
        let ids: Vec<ProductId> = self.products.iter().filter(|p| p.active && p.segment != Segment::Public && matches!(p.owner, Owner::Bearer(_))).map(|p| p.id).collect();
        for pid in ids {
            let spec = self.products[pid.idx()].spec.clone();
            if crate::product::spec_allowed(&self.pol, &spec, &self.p).is_err() {
                self.retire_product(ctx, people, pid, now, "product became illegal under the new policy");
            }
        }
    }

    pub(crate) fn policy_reopen(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises) {
        if self.last_open != Some(ctx.month) {
            self.retire_illegal(ctx, people);
            self.file_exchange_tiers(ctx, ents);
            self.compute_benchmark();
            self.open_enrollment(ctx, people, ents);
        }
    }
}
