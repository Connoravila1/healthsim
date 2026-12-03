//! Household finance after the bill.
//!
//! The patient share is settled in a fixed order: hospital financial assistance by income, then liquid assets
//! (above a floor, and limited by the erosion of asset values in downturns), charity pools, crowdfunding (success
//! grows with the person's network), credit (a medical lender if one exists, otherwise cards, tighter when credit
//! spreads widen), and what remains becomes medical debt that the provider either carries or sells to a collector.
//! Debt ages, is serviced from surplus cash, goes to collections, and can end in bankruptcy, a rational filing
//! decision against discharged debt, seized non-exempt assets, filing cost and lasting credit damage.

use crate::Coverage;
use crate::util::{money, salt, u01};
use hs_core::ctx::Ctx;
use hs_core::ids::{EnterpriseId, PersonId};
use hs_core::metrics::LifeEventKind;
use hs_core::people::People;
use hs_core::rng::{StreamKind, sample};
use hs_core::sink::keys;
use hs_core::units::{Money, Month};
use hs_market_api::{Collection, Enterprises};

/// The provider applies its assistance schedule once to the original eligible balance.
fn remaining_assistance(outstanding: Money, prior_discount: Money, fraction: f64) -> Money {
    ((outstanding + prior_discount).mul_f64(fraction.clamp(0.0, 1.0)) - prior_discount)
        .non_negative().min(outstanding)
}

impl Coverage {
    /// The adult who bears a person's bills and debts: the person if an adult, otherwise the household head
    /// (or the oldest living adult).
    pub(crate) fn responsible(&self, people: &People, person: PersonId, now: Month) -> PersonId {
        if people.age_years(person, now) >= 18 {
            return person;
        }
        let h = people.household[person.idx()];
        let head = people.household_head(h);
        if people.is_alive(head) && people.age_years(head, now) >= 18 {
            return head;
        }
        people.living_members(h).filter(|m| people.age_years(*m, now) >= 18).min_by_key(|m| (people.birth_month[m.idx()], m.0)).unwrap_or(person)
    }

    /// Household assets that can be put toward a bill now, after the floor and the erosion of asset values.
    pub(crate) fn usable_assets(&self, people: &People, resp: PersonId) -> Money {
        let h = people.household[resp.idx()];
        let nominal: Money = people.living_members(h).map(|m| people.assets[m.idx()].non_negative()).sum();
        let ratio = (self.wealth / self.wealth_peak.max(1e-9)).clamp(0.0, 1.0);
        let eroded = nominal.mul_f64(1.0 - self.p.fin_equity_share_of_assets * (1.0 - ratio));
        (eroded - money(self.p.fin_liquid_floor)).non_negative().min(nominal)
    }

    /// Card or lender room for new borrowing by this person, dollars as cents.
    pub(crate) fn credit_room(&self, people: &People, resp: PersonId, now: Month, spread: f64) -> Money {
        if now < self.pc.credit_barred_until[resp.idx()] {
            return Money::ZERO;
        }
        let tight = (1.0 - self.p.fin_credit_spread_sensitivity * (spread - self.p.fin_credit_spread_normal)).clamp(0.0, 1.0);
        let limit = people.income[resp.idx()].non_negative().mul_f64(self.p.fin_credit_limit_income_share * tight);
        (limit.mul_f64(self.p.fin_credit_max_use) - people.debt_unsecured[resp.idx()]).non_negative()
    }

    /// Liquid resources a household could put toward a bill now (usable assets plus credit room).
    pub(crate) fn liquidity(&self, people: &People, person: PersonId, now: Month) -> Money {
        let resp = self.responsible(people, person, now);
        self.usable_assets(people, resp) + self.credit_room(people, resp, now, self.last_spread)
    }

    /// Does hospital financial assistance or a charity pool plausibly apply to this person's income?
    pub(crate) fn charity_eligible(&self, people: &People, person: PersonId) -> bool {
        let r = self.fpl_ratio(people, person);
        r <= self.p.charity_fap_max_fpl.max(self.p.charity_pool_income_fpl)
    }

    /// Take `amount` from the household's liquid assets, the responsible adult first; returns the amount taken.
    pub(crate) fn draw_assets(&self, people: &mut People, resp: PersonId, amount: Money) -> Money {
        let h = people.household[resp.idx()];
        let mut order: smallvec::SmallVec<[PersonId; 6]> = smallvec::SmallVec::new();
        order.push(resp);
        order.extend(people.living_members(h).filter(|m| *m != resp));
        let mut left = amount;
        for m in order {
            if left <= Money::ZERO {
                break;
            }
            let take = people.assets[m.idx()].non_negative().min(left);
            people.assets[m.idx()] -= take;
            left -= take;
        }
        amount - left
    }

    fn debtor_note(&mut self, person: PersonId) {
        if !self.pc.in_debt_list[person.idx()] {
            self.pc.in_debt_list[person.idx()] = true;
            self.debtors.push(person);
        }
    }

    // ------------------------------------------------------------------ settlement

    /// Collect the patient share of one bill (see the module docs).
    pub(crate) fn collect_impl(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises, person: PersonId, amount: Money, hospital: bool, prior_discount: Money) -> Collection {
        let now = ctx.month;
        let i = person.idx();
        self.pc.ensure(people.len());
        let mut col = Collection::default();
        let tv = self.hot_time_value();
        // Cash the person is owed (indemnity payouts) arrives first.
        let cash = std::mem::take(&mut self.pc.cash_pending[i]);
        if cash > Money::ZERO {
            people.assets[i] += cash;
        }
        col.consumer_time = std::mem::take(&mut self.pc.time_pending[i]);
        if amount <= Money::ZERO {
            return col;
        }
        let resp = self.responsible(people, person, now);
        let ri = resp.idx();
        let ratio = self.fpl_ratio(people, person);
        let mut left = amount;
        // Medicaid nursing-home patient liability comes out of the resident's income, not savings or credit.
        let liab = std::mem::take(&mut self.pc.ltc_liab[i]).min(left);
        if liab > Money::ZERO {
            col.paid += liab;
            left -= liab;
            self.ledger.patient_paid += liab;
        }
        let key = person.raw() ^ now.0 as u64;
        let u = |k: u32| u01(&ctx.seeds, StreamKind::Social, key, now.0, k);

        // 1. Hospital financial assistance, by income.
        if hospital && ratio < self.p.charity_fap_max_fpl && left + prior_discount >= money(self.p.charity_fap_min_bill) {
            let lit = people.health_literacy[ri] as f64;
            let takeup = (self.p.charity_fap_takeup * (0.6 + 0.8 * lit)).clamp(0.0, 0.98);
            if u(salt::FAP) < takeup {
                let d = if ratio <= self.p.charity_fap_free_fpl { 1.0 } else { (self.p.charity_fap_max_fpl - ratio) / (self.p.charity_fap_max_fpl - self.p.charity_fap_free_fpl).max(1e-6) };
                let aid = remaining_assistance(left, prior_discount, d);
                if aid > Money::ZERO {
                    col.charity += aid;
                    col.provider_charity += aid;
                    left -= aid;
                    self.ledger.fap += aid;
                    // The delivery settlement records this write-off once.
                    col.consumer_time += tv.mul_f64(self.p.fin_financing_hours);
                    ctx.sink.life_event_with(person, now, LifeEventKind::CharityAid, Some(aid), || "hospital financial assistance".to_string());
                }
            }
        }

        // 2a. Current income: bills within the household's monthly budget displace consumption (not tracked), not savings.
        if left > Money::ZERO {
            let hh = people.household[resp.idx()];
            let budget = people.household_income(hh).non_negative().mul_f64(self.p.fin_oop_income_share / 12.0);
            let (m, used) = self.pc.cons_used[resp.idx()];
            let used = if m == now.0 { used } else { Money::ZERO };
            let pay = left.min((budget - used).non_negative());
            if pay > Money::ZERO {
                self.pc.cons_used[resp.idx()] = (now.0, used + pay);
                col.paid += pay;
                left -= pay;
                self.ledger.patient_paid += pay;
            }
        }

        // 2. Liquid assets.
        if left > Money::ZERO {
            let avail = self.usable_assets(people, resp);
            let pay = left.min(avail);
            if pay > Money::ZERO {
                let taken = self.draw_assets(people, resp, pay);
                col.paid += taken;
                left -= taken;
                self.ledger.patient_paid += taken;
            }
        }

        // 3. Charity pools.
        if left >= money(self.p.charity_pool_min_bill) && ratio <= self.p.charity_pool_income_fpl && u(salt::POOL_APPLY) < self.p.charity_pool_apply {
            col.consumer_time += tv.mul_f64(self.p.fin_financing_hours);
            let pools: Vec<EnterpriseId> = self
                .pools
                .iter()
                .filter(|(id, p)| matches!(p.kind, hs_core::enterprise::PoolKind::Charity | hs_core::enterprise::PoolKind::MutualAid) && ents.get(**id).is_active())
                .map(|(id, _)| *id)
                .collect();
            if !pools.is_empty() {
                let pick = pools[(u(salt::POOL_APPLY + 1000) * pools.len() as f64) as usize % pools.len()];
                if let Some(p) = self.pools.get_mut(&pick) {
                    p.requests_ytd += 1;
                }
                let funds = (ents.get(pick).capital + self.pending_capital.get(&pick).copied().unwrap_or(Money::ZERO)).non_negative();
                if u(salt::POOL_APPROVE) < self.p.charity_pool_approval && funds > Money::ZERO {
                    let cap = money(self.p.charity_pool_max_grant).min(self.pools[&pick].rules.max_grant.unwrap_or(Money::MAX));
                    let grant = left.min(cap).min(funds);
                    self.credit_ent(pick, -grant);
                    if let Some(p) = self.pools.get_mut(&pick) {
                        p.paid_ytd += grant;
                    }
                    col.charity += grant;
                    left -= grant;
                    self.ledger.charity += grant;
                    ctx.sink.add_money(keys::CHARITY_SPEND, grant);
                    ctx.sink.life_event_with(person, now, LifeEventKind::CharityAid, Some(grant), || "grant from a charity pool".to_string());
                } else if let Some(p) = self.pools.get_mut(&pick) {
                    p.denied_ytd += 1;
                }
            }
        }

        // 4. Crowdfunding.
        if left >= money(self.p.cf_min_bill) && self.pc.cf_year[i] != now.year().0 + 1 {
            let attempt = self.p.cf_attempt_prob * (0.4 + people.care_seeking[ri] as f64);
            if u(salt::CROWDFUND) < attempt {
                self.pc.cf_year[i] = now.year().0 + 1;
                let macro_u = ctx.macro_state().unemployment_rate;
                let slump = (1.0 - self.p.cf_recession_gift_penalty * (macro_u - self.p.charity_normal_unemployment)).clamp(0.2, 1.0);
                let mut rng = ctx.rng(StreamKind::Social, person.raw(), salt::CROWDFUND_DONORS);
                let donors = sample::poisson(&mut rng, (people.network_size[ri] as f64 * self.p.cf_donor_rate * slump).max(0.0));
                let mut gross = Money::ZERO;
                for _ in 0..donors {
                    let gift = sample::lognormal(&mut rng, (self.p.cf_mean_gift * slump).max(1.0).ln() - 0.32, 0.8);
                    gross += money(gift);
                }
                let fees = gross.mul_f64(self.p.cf_platform_fee) + money(self.p.cf_platform_fixed * donors as f64);
                let net = (gross - fees).non_negative();
                col.consumer_time += tv.mul_f64(self.p.cf_hours);
                ctx.sink.add_money(keys::CROWDFUNDING_RAISED, gross);
                ctx.sink.life_event_with(person, now, LifeEventKind::CrowdfundingAttempt, Some(net), || format!("crowdfunding appeal with {donors} donors"));
                self.ledger.external_in += gross;
                let applied = net.min(left);
                if applied > Money::ZERO {
                    col.crowdfunded += applied;
                    left -= applied;
                    self.ledger.crowdfunded += applied;
                }
                // Money raised beyond the bill stays with the household.
                if net > applied {
                    people.assets[ri] += net - applied;
                }
                self.ledger.platform_fees += fees;
            }
        }

        // 5. Credit.
        if left > Money::ZERO {
            let room = self.credit_room(people, resp, now, self.last_spread);
            let borrow = left.min(room);
            if borrow > Money::ZERO {
                people.debt_unsecured[ri] += borrow;
                col.financed += borrow;
                left -= borrow;
                self.ledger.financed += borrow;
                col.consumer_time += tv.mul_f64(self.p.fin_financing_hours);
                self.debtor_note(resp);
                if let Some(l) = self.pick_lender(ents) {
                    // A loan swaps cash for a receivable: the lender's capital does not move until interest or a loss.
                    if let Some(ls) = self.lenders.get_mut(&l) {
                        ls.outstanding += borrow;
                        ls.lent_ytd += borrow;
                    }
                }
            }
        }

        // 6. Medical debt: the provider first writes off part (financial assistance and bad debt), then carries the rest on
        // a payment plan or sells it.
        let written = if left < money(self.p.fin_min_pursued) { left } else { left.mul_f64(self.p.fin_writeoff_share) };
        if written > Money::ZERO {
            col.uncollected += written;
            self.ledger.uncollected += written;
            left -= written;
        }
        if left > Money::ZERO {
            people.debt_medical[ri] += left;
            if self.pc.debt_age[ri] == 0 {
                self.pc.debt_age[ri] = 1;
            }
            self.debtor_note(resp);
            let sold = left.mul_f64(self.p.fin_sold_share);
            let carried = left - sold;
            let proceeds = sold.mul_f64(self.p.fin_sale_price_ratio) + carried.mul_f64(self.p.fin_carry_recovery);
            col.financed += proceeds;
            col.uncollected += left - proceeds;
            self.ledger.financed += proceeds;
            self.ledger.uncollected += left - proceeds;
            col.consumer_time += tv.mul_f64(self.p.fin_collections_hours * 0.3);
            ctx.sink.life_event_with(person, now, LifeEventKind::MedicalDebt, Some(left), || "unpaid bill became medical debt".to_string());
        }

        // 7. Bankruptcy.
        if self.consider_bankruptcy(ctx, people, resp) {
            col.bankruptcy = true;
        }
        debug_assert_eq!(col.paid + col.charity + col.crowdfunded + col.financed + col.uncollected, amount, "collection must partition the amount");
        col
    }

    fn pick_lender(&self, ents: &Enterprises) -> Option<EnterpriseId> {
        self.lenders.keys().copied().find(|id| ents.get(*id).is_active())
    }

    // ------------------------------------------------------------------ bankruptcy

    /// The rational filing decision for a household's responsible adult. Returns `true` if they filed.
    pub(crate) fn consider_bankruptcy(&mut self, ctx: &mut Ctx, people: &mut People, resp: PersonId) -> bool {
        let now = ctx.month;
        let i = resp.idx();
        if let Some(last) = people.last_bankruptcy[i]
            && (now.since(last) as f64) < self.p.bk_bar_months
        {
            return false;
        }
        let unsecured = people.debt_unsecured[i];
        let medical = people.debt_medical[i];
        let total = unsecured + medical;
        let income = people.income[i].non_negative();
        if total < money(self.p.bk_min_debt) || total < income.mul_f64(self.p.bk_min_debt_to_income) {
            return false;
        }
        let assets = people.assets[i].non_negative();
        let exemption = money(self.p.bk_asset_exemption);
        let nonexempt = (assets - exemption).non_negative();
        // Filing saves what creditors could actually collect: income above the poverty line over a repayment plan plus
        // assets beyond the exemption, never more than the debt. A household with no income and no assets is
        // judgment-proof and gains nothing; the discharge costs lasting credit damage in proportion to what it wipes out.
        let capacity = (people.income[i] - money(self.p.fpl_single_dollars)).non_negative().mul_f64(self.p.fin_paydown_income_share * self.p.bk_repay_horizon_years);
        let collectible = total.min(capacity + nonexempt);
        let benefit = collectible.mul_f64(1.0 - self.p.bk_credit_penalty_share) - nonexempt;
        let cost = money(self.p.bk_filing_cost + self.p.bk_stigma);
        let hassle = 0.5 + u01(&ctx.seeds, StreamKind::Decision, resp.raw(), now.0, salt::JOB + 77);
        if benefit <= cost.mul_f64(hassle) {
            return false;
        }
        // File: debts are discharged, non-exempt assets are seized and credit is barred for a while.
        let medical_attributable = medical.dollars() >= self.p.bk_medical_share * total.dollars();
        people.debt_unsecured[i] = Money::ZERO;
        people.debt_medical[i] = Money::ZERO;
        people.assets[i] -= nonexempt;
        let fee = money(self.p.bk_filing_cost).min(people.assets[i].non_negative());
        people.assets[i] -= fee;
        people.last_bankruptcy[i] = Some(now);
        self.pc.credit_barred_until[i] = now + self.p.bk_credit_barred_months as u32;
        self.pc.debt_age[i] = 0;
        self.ledger.discharged += total;
        // The lender gets its share of what the court seizes and writes off the rest.
        if total > Money::ZERO {
            let recovered = nonexempt.min(total).mul_f64(unsecured.dollars() / total.dollars());
            self.lender_settle(unsecured, recovered);
        }
        ctx.sink.life_event_with(resp, now, LifeEventKind::Bankruptcy, Some(total), || format!("filed for bankruptcy discharging debt{}", if medical_attributable { " (mostly medical)" } else { "" }));
        if medical_attributable {
            ctx.sink.incr(keys::BANKRUPTCIES_MEDICAL);
            self.stat_year.bankruptcies += 1;
        }
        true
    }

    // ------------------------------------------------------------------ medical credit

    /// The lender that carries financed household debt, if any is still in business.
    pub(crate) fn lender_id(&self) -> Option<EnterpriseId> {
        self.lenders.keys().next().copied()
    }

    /// Cash repaid by households (interest first in effect: the receivable includes accrued interest).
    pub(crate) fn lender_repaid(&mut self, pay: Money) {
        if let Some(l) = self.lender_id() {
            if let Some(ls) = self.lenders.get_mut(&l) {
                ls.outstanding = (ls.outstanding - pay).non_negative();
            }
        }
    }

    /// Interest accrues on the receivable and counts as income to the lender.
    pub(crate) fn lender_accrue(&mut self, interest: Money) {
        if let Some(l) = self.lender_id() {
            self.credit_ent(l, interest);
            if let Some(ls) = self.lenders.get_mut(&l) {
                ls.outstanding += interest;
            }
        }
    }

    /// A receivable of `face` ends (discharge or death) and `recovered` of it is collected; the rest is a loss to the lender's capital.
    pub(crate) fn lender_settle(&mut self, face: Money, recovered: Money) {
        if let Some(l) = self.lender_id() {
            let loss = (face - recovered).non_negative();
            self.credit_ent(l, -loss);
            if let Some(ls) = self.lenders.get_mut(&l) {
                ls.outstanding = (ls.outstanding - face).non_negative();
                ls.losses_ytd += loss;
            }
        }
    }

    // ------------------------------------------------------------------ monthly debt dynamics

    /// Service, age and (when it is worth it) discharge the debts of every household that carries medical or financed debt.
    pub(crate) fn debt_month(&mut self, ctx: &mut Ctx, people: &mut People) {
        let now = ctx.month;
        let tv = self.hot_time_value();
        let spread = ctx.macro_state().credit_spread;
        let lender_apr = ctx.macro_state().policy_rate + spread + self.p.fin_lender_margin;
        let apr = if self.lenders.is_empty() { self.p.fin_card_apr } else { self.p.fin_card_apr.min(lender_apr.max(0.0)) };
        let list = std::mem::take(&mut self.debtors);
        let mut keep = Vec::with_capacity(list.len());
        for id in list {
            let i = id.idx();
            if !people.alive[i] {
                // Debts of the dead are written off against the estate; the lender takes the loss.
                self.lender_settle(people.debt_unsecured[i], Money::ZERO);
                people.debt_medical[i] = Money::ZERO;
                people.debt_unsecured[i] = Money::ZERO;
                self.pc.in_debt_list[i] = false;
                continue;
            }
            // Interest.
            let interest = people.debt_unsecured[i].mul_f64(apr / 12.0);
            people.debt_unsecured[i] += interest;
            self.lender_accrue(interest);
            let med_interest = people.debt_medical[i].mul_f64(self.p.fin_interest_medical / 12.0);
            people.debt_medical[i] += med_interest;
            // Payments from surplus cash, limited by income.
            let budget = people.income[i].non_negative().mul_f64(self.p.fin_paydown_income_share / 12.0);
            let surplus = (people.assets[i] - money(self.p.fin_liquid_floor)).non_negative();
            let mut cap = budget.min(surplus);
            if cap > Money::ZERO && people.debt_unsecured[i] > Money::ZERO {
                let want = people.debt_unsecured[i].mul_f64(0.03).max(interest).min(people.debt_unsecured[i]);
                let pay = want.min(cap);
                people.debt_unsecured[i] -= pay;
                people.assets[i] -= pay;
                cap -= pay;
                self.ledger.debt_repaid += pay;
                self.lender_repaid(pay);
            }
            if cap > Money::ZERO && people.debt_medical[i] > Money::ZERO {
                let want = people.debt_medical[i].mul_f64(self.p.fin_paydown_share).min(people.debt_medical[i]);
                let pay = want.min(cap);
                people.debt_medical[i] -= pay;
                people.assets[i] -= pay;
                self.ledger.debt_repaid += pay;
            }
            // Aging and collections.
            if people.debt_medical[i] > Money::ZERO {
                self.pc.debt_age[i] = self.pc.debt_age[i].saturating_add(1);
                if self.pc.debt_age[i] as f64 >= self.p.fin_aging_off_months {
                    // Past the statute of limitations: uncollectible, off the person's books.
                    people.debt_medical[i] = Money::ZERO;
                    self.pc.debt_age[i] = 0;
                } else if self.pc.debt_age[i] as f64 >= self.p.fin_collections_after_months {
                    self.pc.time_pending[i] += tv.mul_f64(self.p.fin_collections_hours / 12.0);
                    let until = now + 6;
                    // Since 2023 small collections are no longer reported to the bureaus.
                    let reported = now.year().0 < 2023 || people.debt_medical[i].dollars() >= self.p.fin_report_min_2023;
                    if reported && self.pc.credit_barred_until[i] < until {
                        self.pc.credit_barred_until[i] = until;
                    }
                }
            } else {
                self.pc.debt_age[i] = 0;
            }
            self.consider_bankruptcy(ctx, people, id);
            if people.debt_medical[i] > Money::ZERO || people.debt_unsecured[i] > Money::ZERO {
                keep.push(id);
            } else {
                self.pc.in_debt_list[i] = false;
            }
        }
        self.debtors = keep;
    }
}

#[cfg(test)]
mod assistance_tests {
    use super::*;
    #[test]
    fn advance_discounts_count_towards_the_total_assistance_award() {
        let dollars = Money::from_whole_dollars;
        assert_eq!(remaining_assistance(dollars(70), dollars(30), 0.5), dollars(20));
        assert_eq!(remaining_assistance(dollars(70), dollars(30), 0.2), Money::ZERO);
        assert_eq!(remaining_assistance(dollars(70), dollars(30), 1.0), dollars(70));
        assert_eq!(remaining_assistance(dollars(100), Money::ZERO, 0.5), dollars(50));
    }
}
