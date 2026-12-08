//! `SessionFlags` decoding and flag priority (W11).
//!
//! Priority, highest first, when several bits are set:
//!
//! 1. Disqualified
//! 2. Black
//! 3. Meatball (repair required)
//! 4. Red
//! 5. Chequered
//! 6. Full-course caution (caution or caution waving)
//! 7. Local yellow (yellow or yellow waving without a caution)
//! 8. Debris
//! 9. Blue
//! 10. White
//! 11. Green (green, or green held)
//! 12. None
//!
//! Penalties outrank everything because they need immediate action;
//! session-ending flags follow, then safety flags, then informational ones.

/// irsdk_Flags bits.
pub mod bits {
    pub const CHECKERED: u32 = 0x0000_0001;
    pub const WHITE: u32 = 0x0000_0002;
    pub const GREEN: u32 = 0x0000_0004;
    pub const YELLOW: u32 = 0x0000_0008;
    pub const RED: u32 = 0x0000_0010;
    pub const BLUE: u32 = 0x0000_0020;
    pub const DEBRIS: u32 = 0x0000_0040;
    pub const CROSSED: u32 = 0x0000_0080;
    pub const YELLOW_WAVING: u32 = 0x0000_0100;
    pub const ONE_LAP_TO_GREEN: u32 = 0x0000_0200;
    pub const GREEN_HELD: u32 = 0x0000_0400;
    pub const TEN_TO_GO: u32 = 0x0000_0800;
    pub const FIVE_TO_GO: u32 = 0x0000_1000;
    pub const RANDOM_WAVING: u32 = 0x0000_2000;
    pub const CAUTION: u32 = 0x0000_4000;
    pub const CAUTION_WAVING: u32 = 0x0000_8000;
    pub const BLACK: u32 = 0x0001_0000;
    pub const DISQUALIFY: u32 = 0x0002_0000;
    pub const SERVICIBLE: u32 = 0x0004_0000;
    pub const FURLED: u32 = 0x0008_0000;
    pub const REPAIR: u32 = 0x0010_0000;
    pub const START_HIDDEN: u32 = 0x1000_0000;
    pub const START_READY: u32 = 0x2000_0000;
    pub const START_SET: u32 = 0x4000_0000;
    pub const START_GO: u32 = 0x8000_0000;

    /// Bits that mark a lap as run under caution for the fuel model.
    pub const ANY_CAUTION: u32 = CAUTION | CAUTION_WAVING | YELLOW | YELLOW_WAVING;
}

/// The single flag a panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord, serde::Serialize)]
pub enum Flag {
    // Declared lowest priority first, so `Ord` follows priority.
    #[default]
    None,
    Green,
    White,
    Blue,
    Debris,
    LocalYellow,
    Caution,
    Checkered,
    Red,
    Meatball,
    Black,
    Disqualified,
}

impl Flag {
    /// Text shown with the colour: colour is never the only signal (NFR-30).
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Green => "GREEN",
            Self::White => "LAST LAP",
            Self::Blue => "BLUE",
            Self::Debris => "DEBRIS",
            Self::LocalYellow => "YELLOW",
            Self::Caution => "CAUTION",
            Self::Checkered => "FINISH",
            Self::Red => "RED",
            Self::Meatball => "REPAIR",
            Self::Black => "BLACK",
            Self::Disqualified => "DQ",
        }
    }
}

/// Highest-priority flag for a `SessionFlags` value.
pub fn primary_flag(flags: u32) -> Flag {
    active_flags(flags).into_iter().max().unwrap_or_default()
}

/// Every flag set in `flags`, in no particular order.
pub fn active_flags(flags: u32) -> Vec<Flag> {
    use bits::*;
    let mut out = Vec::new();
    let has = |mask: u32| flags & mask != 0;
    if has(DISQUALIFY) {
        out.push(Flag::Disqualified);
    }
    if has(BLACK) {
        out.push(Flag::Black);
    }
    if has(REPAIR) {
        out.push(Flag::Meatball);
    }
    if has(RED) {
        out.push(Flag::Red);
    }
    if has(CHECKERED) {
        out.push(Flag::Checkered);
    }
    if has(CAUTION | CAUTION_WAVING) {
        out.push(Flag::Caution);
    } else if has(YELLOW | YELLOW_WAVING) {
        out.push(Flag::LocalYellow);
    }
    if has(DEBRIS) {
        out.push(Flag::Debris);
    }
    if has(BLUE) {
        out.push(Flag::Blue);
    }
    if has(WHITE) {
        out.push(Flag::White);
    }
    if has(GREEN | GREEN_HELD) {
        out.push(Flag::Green);
    }
    out
}

/// Whether a lap at these flags counts as run under caution.
pub fn is_caution(flags: u32) -> bool {
    flags & bits::ANY_CAUTION != 0
}

#[cfg(test)]
mod tests {
    use super::bits::*;
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn single_bits() {
        assert_eq!(primary_flag(0), Flag::None);
        assert_eq!(primary_flag(GREEN), Flag::Green);
        assert_eq!(primary_flag(GREEN_HELD), Flag::Green);
        assert_eq!(primary_flag(WHITE), Flag::White);
        assert_eq!(primary_flag(BLUE), Flag::Blue);
        assert_eq!(primary_flag(DEBRIS), Flag::Debris);
        assert_eq!(primary_flag(YELLOW), Flag::LocalYellow);
        assert_eq!(primary_flag(YELLOW_WAVING), Flag::LocalYellow);
        assert_eq!(primary_flag(CAUTION), Flag::Caution);
        assert_eq!(primary_flag(CAUTION_WAVING), Flag::Caution);
        assert_eq!(primary_flag(CHECKERED), Flag::Checkered);
        assert_eq!(primary_flag(RED), Flag::Red);
        assert_eq!(primary_flag(REPAIR), Flag::Meatball);
        assert_eq!(primary_flag(BLACK), Flag::Black);
        assert_eq!(primary_flag(DISQUALIFY), Flag::Disqualified);
    }

    #[test]
    fn documented_priority_order() {
        let ordered = [
            (DISQUALIFY, Flag::Disqualified),
            (BLACK, Flag::Black),
            (REPAIR, Flag::Meatball),
            (RED, Flag::Red),
            (CHECKERED, Flag::Checkered),
            (CAUTION, Flag::Caution),
            (YELLOW, Flag::LocalYellow),
            (DEBRIS, Flag::Debris),
            (BLUE, Flag::Blue),
            (WHITE, Flag::White),
            (GREEN, Flag::Green),
        ];
        // Each flag beats every flag listed after it.
        for (i, (high_bit, high_flag)) in ordered.iter().enumerate() {
            for (low_bit, _) in &ordered[i + 1..] {
                assert_eq!(primary_flag(high_bit | low_bit), *high_flag);
            }
        }
    }

    #[test]
    fn yellow_with_caution_is_full_course() {
        assert_eq!(primary_flag(YELLOW | CAUTION), Flag::Caution);
        assert!(!active_flags(YELLOW | CAUTION).contains(&Flag::LocalYellow));
    }

    #[test]
    fn start_lights_alone_are_no_flag() {
        assert_eq!(
            primary_flag(START_READY | START_SET | START_HIDDEN),
            Flag::None
        );
    }

    proptest! {
        /// The primary flag is always one of the active flags (or None when
        /// none are active), for every bit combination.
        #[test]
        fn primary_is_max_of_active(flags in any::<u32>()) {
            let active = active_flags(flags);
            let primary = primary_flag(flags);
            if active.is_empty() {
                prop_assert_eq!(primary, Flag::None);
            } else {
                prop_assert!(active.contains(&primary));
                prop_assert!(active.iter().all(|f| *f <= primary));
            }
        }
    }
}
