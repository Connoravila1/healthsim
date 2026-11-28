//! Typed identifiers. All are dense indices (`u32`, or `u8` for regions) so
//! they can index `Vec`s directly via [`idx`](PersonId::idx).

use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! id_type {
    ($(#[$m:meta])* $name:ident($inner:ty), $prefix:literal) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub $inner);

        impl $name {
            /// Index form, for addressing parallel `Vec`s.
            #[inline]
            pub const fn idx(self) -> usize {
                self.0 as usize
            }
            /// Build from a `usize` index. Panics if it does not fit.
            #[inline]
            pub fn from_idx(i: usize) -> Self {
                Self(<$inner>::try_from(i).expect(concat!(stringify!($name), " index out of range")))
            }
            /// Raw value widened to `u64` (used as the `entity` of random streams).
            #[inline]
            pub const fn raw(self) -> u64 {
                self.0 as u64
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!($prefix, "{}"), self.0)
            }
        }
    };
}

id_type!(
    /// Index of a person in [`People`](crate::people::People). Never reused; the dead keep their id.
    PersonId(u32), "P");
id_type!(
    /// Index of a household in [`Households`](crate::people::Households).
    HouseholdId(u32), "H");
id_type!(
    /// An employer (a firm that hires people and may offer benefits).
    EmployerId(u32), "E");
id_type!(
    /// An enterprise: the canonical market actor, defined by its business model
    /// ([`enterprise`](crate::enterprise)). `ProviderId`, `FirmId` and `CharityId` are
    /// role-specific indices the market crate may keep for enterprises holding
    /// the corresponding capability; they are not separate actor kinds.
    EnterpriseId(u32), "EN");
id_type!(
    /// A care provider (clinic, hospital, telehealth outfit, ...).
    ProviderId(u32), "PR");
id_type!(
    /// A firm that designs and sells insurance-like products.
    FirmId(u32), "F");
id_type!(
    /// A product (a contract that may cover or pay for care), including public programs.
    ProductId(u32), "PD");
id_type!(
    /// A charity or mutual-aid organisation.
    CharityId(u32), "C");
id_type!(
    /// A synthetic region (about 20 per scenario); a local market for providers and prices.
    RegionId(u8), "R");
