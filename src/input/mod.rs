//! Input handling for keyboard and mouse events
//!
//! This module provides functions for converting keyboard and mouse input
//! into terminal escape sequences.

#![allow(clippy::not_unsafe_ptr_arg_deref)]

pub mod keyboard;
pub mod mouse;

pub use keyboard::*;
pub use mouse::*;

use std::os::raw::c_int;

// ============================================================================
// VTermModifier
// ============================================================================

/// Keyboard modifier flags
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VTermModifier(pub c_int);

impl VTermModifier {
    pub const NONE: VTermModifier = VTermModifier(0x00);
    pub const SHIFT: VTermModifier = VTermModifier(0x01);
    pub const ALT: VTermModifier = VTermModifier(0x02);
    pub const CTRL: VTermModifier = VTermModifier(0x04);
    pub const ALL_MODS_MASK: VTermModifier = VTermModifier(0x07);
}

impl std::ops::BitOr for VTermModifier {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        VTermModifier(self.0 | rhs.0)
    }
}

impl std::ops::BitAnd for VTermModifier {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self {
        VTermModifier(self.0 & rhs.0)
    }
}

impl std::ops::BitAndAssign for VTermModifier {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl std::ops::Not for VTermModifier {
    type Output = Self;
    fn not(self) -> Self {
        VTermModifier(!self.0)
    }
}

// ============================================================================
// VTermKey
// ============================================================================

/// Special key codes
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VTermKey {
    #[default]
    None = 0,

    Enter = 1,
    Tab = 2,
    Backspace = 3,
    Escape = 4,

    Up = 5,
    Down = 6,
    Left = 7,
    Right = 8,

    Ins = 9,
    Del = 10,
    Home = 11,
    End = 12,
    PageUp = 13,
    PageDown = 14,

    // Function keys start at 256
    Function0 = 256,
    // FunctionMax = 511 (Function0 + 255)

    // Keypad keys start at 512
    Kp0 = 512,
    Kp1 = 513,
    Kp2 = 514,
    Kp3 = 515,
    Kp4 = 516,
    Kp5 = 517,
    Kp6 = 518,
    Kp7 = 519,
    Kp8 = 520,
    Kp9 = 521,
    KpMult = 522,
    KpPlus = 523,
    KpComma = 524,
    KpMinus = 525,
    KpPeriod = 526,
    KpDivide = 527,
    KpEnter = 528,
    KpEqual = 529,

    Max = 530,
}

impl VTermKey {
    pub const FUNCTION_0: c_int = 256;
    pub const FUNCTION_MAX: c_int = 511;
    pub const KP_0: c_int = 512;
}

/// Get function key code
#[inline]
pub const fn vterm_key_function(n: c_int) -> c_int {
    VTermKey::FUNCTION_0 + n
}

// ============================================================================
// C1 Control Codes
// ============================================================================

pub const C1_SS3: u8 = 0x8f;
pub const C1_CSI: u8 = 0x9b;
pub const ESC: u8 = 0x1b;

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_modifier_ops() {
        let shift_ctrl = VTermModifier::SHIFT | VTermModifier::CTRL;
        assert_eq!(shift_ctrl.0, 0x05);

        let just_shift = shift_ctrl & VTermModifier::SHIFT;
        assert_eq!(just_shift, VTermModifier::SHIFT);

        let mut m = VTermModifier::SHIFT | VTermModifier::ALT;
        m &= !VTermModifier::SHIFT;
        assert_eq!(m, VTermModifier::ALT);
    }

    #[test]
    fn test_vterm_key_function() {
        assert_eq!(vterm_key_function(1), 257);
        assert_eq!(vterm_key_function(12), 268);
    }
}
