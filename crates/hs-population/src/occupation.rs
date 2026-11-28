//! Coding of `People::occupation_class` (a `u8`; 0 = none).
//!
//! Bits 0-2 hold the Census ACS occupation group (1 management/business/science/arts,
//! 2 service, 3 sales and office, 4 natural resources/construction/maintenance,
//! 5 production/transport/material moving). Bit 7 ([`SELF_EMPLOYED`]) marks a self-employed
//! worker (an owner-operator whose firm has only the owner on payroll). Use the helpers rather
//! than comparing the raw value.

/// Flag bit: the worker is self-employed.
pub const SELF_EMPLOYED: u8 = 0x80;

/// Occupation group 1..=5 (0 if none).
#[inline]
pub const fn group(code: u8) -> u8 {
    code & 0x07
}

/// `true` if the self-employed flag is set.
#[inline]
pub const fn is_self_employed(code: u8) -> bool {
    code & SELF_EMPLOYED != 0
}

/// Build a code from a group and the self-employed flag.
#[inline]
pub const fn code(group: u8, self_employed: bool) -> u8 {
    (group & 0x07) | if self_employed { SELF_EMPLOYED } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let c = code(4, true);
        assert_eq!((group(c), is_self_employed(c)), (4, true));
        assert_eq!((group(code(2, false)), is_self_employed(code(2, false))), (2, false));
        assert_eq!(group(0), 0);
    }
}
