//! Approximate filing families from living, co-resident relations. The survey interview
//! uses its own definition of income. It must not change when an eligibility rule changes.
use hs_core::ids::PersonId;
use hs_core::people::{EmploymentStatus, People};
use hs_core::units::{Money, Month};
use smallvec::SmallVec;

/// Reported parent, or the resident spouse of a reported parent (stepparent).
pub(crate) fn parent_of(people: &People, parent: PersonId, child: PersonId) -> bool {
    people.children_of(parent).contains(&child)
        || people.resident_spouse(parent).is_some_and(|spouse| people.children_of(spouse).contains(&child))
}

fn claimant(people: &People, person: PersonId, now: Month) -> PersonId {
    let h = people.household[person.idx()];
    let age = people.age_years(person, now);
    if (age < 19 || age < 24 && people.employment[person.idx()] == EmploymentStatus::Student)
        && people.resident_spouse(person).is_none()
        && !people.children_of(person).iter().any(|&c| people.is_alive(c) && people.household[c.idx()] == h)
    {
        // Filing intentions are unavailable. Prefer the reference parent when recorded,
        // then the lowest-ID living parent. A dependent can be claimed only once.
        if let Some(parent) = people.living_members(h)
            .filter(|&p| people.children_of(p).contains(&person))
            .min_by_key(|&p| (p != people.household_head(h), p)) {
            return parent;
        }
    }
    person
}

pub(crate) fn filer(people: &People, person: PersonId, now: Month) -> PersonId {
    let adult = claimant(people, person, now);
    people.resident_spouse(adult).map_or(adult, |spouse| spouse.min(adult))
}

pub(crate) struct Resources {
    pub size: usize,
    pub income: Money,
    pub assets: Money,
}

pub(crate) fn resources(people: &People, person: PersonId, now: Month, medicaid: bool) -> Resources {
    let h = people.household[person.idx()];
    if !people.has_family_roster() {
        return Resources { size: people.living_members(h).count(), income: people.household_income(h),
            assets: people.household_assets(h) };
    }
    if people.households.members[h.idx()].len() == 1 {
        return Resources { size: 1, income: people.income[person.idx()], assets: people.assets[person.idx()] };
    }
    let unit = filer(people, person, now);
    let parents: SmallVec<[PersonId; 2]> = if medicaid && people.age_years(person, now) < 19 {
        people.living_members(h).filter(|&p| people.children_of(p).contains(&person)).collect()
    } else { SmallVec::new() };
    let separate_parents = parents.len() >= 2 && !parents.iter().any(|&p|
        people.resident_spouse(p).is_some_and(|s| parents.contains(&s)));
    let mut r = Resources { size: 0, income: Money::ZERO, assets: Money::ZERO };
    for member in people.living_members(h) {
        let included = if separate_parents {
            parents.contains(&member) || member == person || people.age_years(member, now) < 19
                && parents.iter().any(|&p| people.children_of(p).contains(&member))
        } else { filer(people, member, now) == unit };
        if included {
            r.size += 1;
            r.income += people.income[member.idx()];
            r.assets += people.assets[member.idx()];
        }
    }
    r
}
