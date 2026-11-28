//! Two small helpers around actions: a neutral default answer for every
//! request type, and a check that an action is a legal answer to a request.

use hs_core::decide::{
    Action, BenefitsOffer, CareChoice, Decider, DecisionPoint, DecisionRequest, DecisionResponse, PayDecision, ProductAction,
};
use hs_core::employer::{Contribution, Eligibility, Funding};
use hs_core::rng::StreamRng;
use hs_core::units::Money;

/// The answer given when nothing better is configured. It is a **placeholder**
/// that keeps a run going, not a model of behaviour: callers that care should
/// pass their native rule-based decider as the fallback instead.
///
/// Coverage: the current option, else the first. Care: the first option, else
/// forgo. Debt: pay nothing. Price: unchanged. Product: keep. Benefits: repeat
/// the current benefits, or offer nothing. Job: stay. Found: do not found.
/// Custom: the first option.
pub fn default_response(req: &DecisionRequest) -> DecisionResponse {
    let action = match req {
        DecisionRequest::ChooseCoverage { options, .. } | DecisionRequest::ChooseEmployerPlan { options, .. } => {
            let pick = options.iter().find(|o| o.is_current).or_else(|| options.first());
            Action::Coverage { option: pick.map_or(0, |o| o.id) }
        }
        DecisionRequest::SeekCare { options, .. } => match options.first() {
            Some(o) => Action::Care(CareChoice::Go { option: o.id }),
            None => Action::Care(CareChoice::Forgo),
        },
        DecisionRequest::PayOrDefault { .. } => {
            Action::Pay(PayDecision { pay: Money::ZERO, file_bankruptcy: false, seek_charity: false, crowdfund: false })
        }
        DecisionRequest::SetPrice { current_price, .. } => Action::Price { price: *current_price },
        DecisionRequest::DesignProduct { .. } => Action::Product(ProductAction::Keep),
        DecisionRequest::OfferBenefits { employer, .. } => Action::Benefits(match &employer.current {
            Some(c) => BenefitsOffer {
                offer: c.funding.offers_coverage(),
                funding: c.funding.clone(),
                plan_menu: c.plan_menu.clone(),
                contribution: c.contribution,
                eligibility: c.eligibility,
                waiting_period_days: c.waiting_period_days,
                wage_adjustment: 0.0,
            },
            None => BenefitsOffer {
                offer: false,
                funding: Funding::None,
                plan_menu: Vec::new(),
                contribution: Contribution { single_share: 0.0, family_share: 0.0, flat_amounts: None },
                eligibility: Eligibility { min_hours: 30, covers_part_time: false, covers_spouses: true, covers_retirees: false },
                waiting_period_days: 0,
                wage_adjustment: 0.0,
            },
        }),
        DecisionRequest::ConsiderJobChange { .. } => Action::Job { accept: false },
        DecisionRequest::FoundEnterprise { .. } => Action::Found { enterprise: None },
        DecisionRequest::Custom { .. } => Action::Choice { index: 0 },
    };
    DecisionResponse { action, reason: Some("neutral default".into()) }
}

/// A [`Decider`] that always answers [`default_response`].
#[derive(Clone, Copy, Debug, Default)]
pub struct NeutralDecider;

impl Decider for NeutralDecider {
    fn decide(&self, _at: &DecisionPoint, req: &DecisionRequest, _rng: &mut StreamRng) -> DecisionResponse {
        default_response(req)
    }
}

/// Check that `action` answers `req`: the right variant, option ids that exist,
/// sane numbers. The service validates too; this is the guard on the Rust side
/// so a corrupt or out-of-date service can never put an impossible decision
/// into a run.
pub fn validate_action(req: &DecisionRequest, action: &Action) -> Result<(), String> {
    fn finite(x: f32, what: &str) -> Result<(), String> {
        if x.is_finite() { Ok(()) } else { Err(format!("{what} is not finite")) }
    }
    match (req, action) {
        (DecisionRequest::ChooseCoverage { options, .. } | DecisionRequest::ChooseEmployerPlan { options, .. }, Action::Coverage { option }) => {
            if options.iter().any(|o| o.id == *option) { Ok(()) } else { Err(format!("coverage option {option} does not exist")) }
        }
        (DecisionRequest::SeekCare { options, .. }, Action::Care(c)) => match c {
            CareChoice::Go { option } if !options.iter().any(|o| o.id == *option) => Err(format!("care option {option} does not exist")),
            _ => Ok(()),
        },
        (DecisionRequest::PayOrDefault { can_file_bankruptcy, can_seek_charity, can_crowdfund, .. }, Action::Pay(p)) => {
            if p.pay.0 < 0 {
                Err("negative payment".into())
            } else if p.file_bankruptcy && !can_file_bankruptcy {
                Err("bankruptcy is not available".into())
            } else if p.seek_charity && !can_seek_charity {
                Err("charity is not available".into())
            } else if p.crowdfund && !can_crowdfund {
                Err("crowdfunding is not available".into())
            } else {
                Ok(())
            }
        }
        (DecisionRequest::SetPrice { constraints, .. }, Action::Price { price }) => {
            if price.0 <= 0 {
                Err("price must be positive".into())
            } else if constraints.max_price.is_some_and(|m| price.0 > m.0) {
                Err("price above the allowed maximum".into())
            } else {
                Ok(())
            }
        }
        (DecisionRequest::DesignProduct { firm, .. }, Action::Product(p)) => match p {
            ProductAction::Keep => Ok(()),
            ProductAction::Launch { annual_premium, .. } => {
                if annual_premium.0 > 0 { Ok(()) } else { Err("launch premium must be positive".into()) }
            }
            ProductAction::Retire { product } => {
                if firm.products.iter().any(|p| p.id == *product) { Ok(()) } else { Err("retiring an unknown product".into()) }
            }
            ProductAction::Reprice { product, annual_premium } => {
                if !firm.products.iter().any(|p| p.id == *product) {
                    Err("re-pricing an unknown product".into())
                } else if annual_premium.0 <= 0 {
                    Err("premium must be positive".into())
                } else {
                    Ok(())
                }
            }
        },
        (DecisionRequest::OfferBenefits { ichra_allowed, .. }, Action::Benefits(b)) => {
            finite(b.wage_adjustment, "wage adjustment")?;
            finite(b.contribution.single_share, "single share")?;
            finite(b.contribution.family_share, "family share")?;
            if !(0.0..=1.0).contains(&b.contribution.single_share) || !(0.0..=1.0).contains(&b.contribution.family_share) {
                return Err("contribution shares must be within 0..=1".into());
            }
            if !(-0.5..=0.5).contains(&b.wage_adjustment) {
                return Err("wage adjustment outside -50%..+50%".into());
            }
            if matches!(b.funding, Funding::Ichra { .. }) && !ichra_allowed {
                return Err("ICHRA is not allowed".into());
            }
            if b.offer != b.funding.offers_coverage() {
                return Err("offer flag and funding disagree".into());
            }
            Ok(())
        }
        (DecisionRequest::ConsiderJobChange { .. }, Action::Job { .. }) => Ok(()),
        (DecisionRequest::FoundEnterprise { founder_capital, .. }, Action::Found { enterprise: f }) => match f {
            Some(e) if e.capital.0 < 0 || e.capital.0 > founder_capital.0 => Err("founding capital outside what the founders have".into()),
            Some(e) if e.model.capabilities.is_empty() => Err("a business needs at least one capability".into()),
            _ => Ok(()),
        },
        (DecisionRequest::Custom { options, .. }, Action::Choice { index }) => {
            if *index < options.len() { Ok(()) } else { Err(format!("choice {index} out of range")) }
        }
        (r, a) => Err(format!("action {} does not answer request {}", action_name(a), request_name(r))),
    }
}

fn action_name(a: &Action) -> &'static str {
    match a {
        Action::Coverage { .. } => "coverage",
        Action::Care(_) => "care",
        Action::Pay(_) => "pay",
        Action::Price { .. } => "price",
        Action::Product(_) => "product",
        Action::Benefits(_) => "benefits",
        Action::Job { .. } => "job",
        Action::Found { .. } => "found",
        Action::Choice { .. } => "choice",
    }
}

/// Short snake_case name of a request variant (as in its JSON `type`).
pub fn request_name(r: &DecisionRequest) -> &'static str {
    match r {
        DecisionRequest::ChooseCoverage { .. } => "choose_coverage",
        DecisionRequest::SeekCare { .. } => "seek_care",
        DecisionRequest::PayOrDefault { .. } => "pay_or_default",
        DecisionRequest::SetPrice { .. } => "set_price",
        DecisionRequest::DesignProduct { .. } => "design_product",
        DecisionRequest::OfferBenefits { .. } => "offer_benefits",
        DecisionRequest::ChooseEmployerPlan { .. } => "choose_employer_plan",
        DecisionRequest::ConsiderJobChange { .. } => "consider_job_change",
        DecisionRequest::FoundEnterprise { .. } => "found_enterprise",
        DecisionRequest::Custom { .. } => "custom",
    }
}
