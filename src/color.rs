//! Color types for libvterm-rs

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::os::raw::c_int;

/// Color type flags
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VTermColorType {
    /// 24-bit RGB color
    Rgb = 0x00,
    /// Indexed color (0-255)
    Indexed = 0x01,
}

/// Mask for extracting RGB/Indexed bit
pub const VTERM_COLOR_TYPE_MASK: u8 = 0x01;
/// Flag indicating default foreground color
pub const VTERM_COLOR_DEFAULT_FG: u8 = 0x02;
/// Flag indicating default background color
pub const VTERM_COLOR_DEFAULT_BG: u8 = 0x04;
/// Mask for default fg/bg flags
pub const VTERM_COLOR_DEFAULT_MASK: u8 = 0x06;

/// RGB color component
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VTermColorRGB {
    pub type_: u8,
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

/// Indexed color
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VTermColorIndexed {
    pub type_: u8,
    pub idx: u8,
}

/// Color representation (tagged union for C compatibility)
#[repr(C)]
#[derive(Clone, Copy)]
pub union VTermColor {
    pub type_: u8,
    pub rgb: VTermColorRGB,
    pub indexed: VTermColorIndexed,
}

impl Default for VTermColor {
    fn default() -> Self {
        Self {
            rgb: VTermColorRGB::default(),
        }
    }
}

impl std::fmt::Debug for VTermColor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        unsafe {
            if self.is_rgb() {
                write!(
                    f,
                    "VTermColor::RGB({}, {}, {})",
                    self.rgb.red, self.rgb.green, self.rgb.blue
                )
            } else {
                write!(f, "VTermColor::Indexed({})", self.indexed.idx)
            }
        }
    }
}

impl VTermColor {
    /// Create a new RGB color
    #[inline]
    pub fn rgb(red: u8, green: u8, blue: u8) -> Self {
        Self {
            rgb: VTermColorRGB {
                type_: VTermColorType::Rgb as u8,
                red,
                green,
                blue,
            },
        }
    }

    /// Create a new indexed color
    #[inline]
    pub fn indexed(idx: u8) -> Self {
        Self {
            indexed: VTermColorIndexed {
                type_: VTermColorType::Indexed as u8,
                idx,
            },
        }
    }

    /// Check if this is an RGB color
    #[inline]
    pub fn is_rgb(&self) -> bool {
        unsafe { (self.type_ & VTERM_COLOR_TYPE_MASK) == VTermColorType::Rgb as u8 }
    }

    /// Check if this is an indexed color
    #[inline]
    pub fn is_indexed(&self) -> bool {
        unsafe { (self.type_ & VTERM_COLOR_TYPE_MASK) == VTermColorType::Indexed as u8 }
    }

    /// Check if this is the default foreground color
    #[inline]
    pub fn is_default_fg(&self) -> bool {
        unsafe { (self.type_ & VTERM_COLOR_DEFAULT_FG) != 0 }
    }

    /// Check if this is the default background color
    #[inline]
    pub fn is_default_bg(&self) -> bool {
        unsafe { (self.type_ & VTERM_COLOR_DEFAULT_BG) != 0 }
    }

    /// Set the default foreground flag
    #[inline]
    pub fn set_default_fg(&mut self) {
        unsafe {
            self.type_ = (self.type_ & !VTERM_COLOR_DEFAULT_MASK) | VTERM_COLOR_DEFAULT_FG;
        }
    }

    /// Set the default background flag
    #[inline]
    pub fn set_default_bg(&mut self) {
        unsafe {
            self.type_ = (self.type_ & !VTERM_COLOR_DEFAULT_MASK) | VTERM_COLOR_DEFAULT_BG;
        }
    }

    /// Get RGB values (returns None if indexed)
    #[inline]
    pub fn get_rgb(&self) -> Option<(u8, u8, u8)> {
        if self.is_rgb() {
            unsafe { Some((self.rgb.red, self.rgb.green, self.rgb.blue)) }
        } else {
            None
        }
    }

    /// Get index value (returns None if RGB)
    #[inline]
    pub fn get_index(&self) -> Option<u8> {
        if self.is_indexed() {
            unsafe { Some(self.indexed.idx) }
        } else {
            None
        }
    }

    /// Compare two colors for equality
    #[inline]
    pub fn is_equal(&self, other: &VTermColor) -> bool {
        unsafe {
            if self.type_ != other.type_ {
                return false;
            }

            if self.is_indexed() {
                self.indexed.idx == other.indexed.idx
            } else if self.is_rgb() {
                self.rgb.red == other.rgb.red
                    && self.rgb.green == other.rgb.green
                    && self.rgb.blue == other.rgb.blue
            } else {
                false
            }
        }
    }
}

impl PartialEq for VTermColor {
    fn eq(&self, other: &Self) -> bool {
        self.is_equal(other)
    }
}

impl Eq for VTermColor {}

// C-compatible helper functions

/// Create an RGB color (C-compatible)
#[inline]
pub fn vterm_color_rgb(col: &mut VTermColor, red: u8, green: u8, blue: u8) {
    *col = VTermColor::rgb(red, green, blue);
}

/// Create an indexed color (C-compatible)
#[inline]
pub fn vterm_color_indexed(col: &mut VTermColor, idx: u8) {
    *col = VTermColor::indexed(idx);
}

// FFI exports

/// Compare two colors for equality (FFI)
#[unsafe(no_mangle)]
pub extern "C" fn vterm_color_is_equal(a: *const VTermColor, b: *const VTermColor) -> c_int {
    if a.is_null() || b.is_null() {
        return 0;
    }
    unsafe { if (*a).is_equal(&*b) { 1 } else { 0 } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rgb_color() {
        let col = VTermColor::rgb(255, 128, 64);
        assert!(col.is_rgb());
        assert!(!col.is_indexed());
        assert_eq!(col.get_rgb(), Some((255, 128, 64)));
        assert_eq!(col.get_index(), None);
    }

    #[test]
    fn test_indexed_color() {
        let col = VTermColor::indexed(42);
        assert!(!col.is_rgb());
        assert!(col.is_indexed());
        assert_eq!(col.get_index(), Some(42));
        assert_eq!(col.get_rgb(), None);
    }

    #[test]
    fn test_color_equality() {
        let a = VTermColor::rgb(100, 150, 200);
        let b = VTermColor::rgb(100, 150, 200);
        let c = VTermColor::rgb(100, 150, 201);
        let d = VTermColor::indexed(5);
        let e = VTermColor::indexed(5);
        let f = VTermColor::indexed(6);

        assert!(a.is_equal(&b));
        assert!(!a.is_equal(&c));
        assert!(!a.is_equal(&d));
        assert!(d.is_equal(&e));
        assert!(!d.is_equal(&f));
    }

    #[test]
    fn test_default_flags() {
        let mut col = VTermColor::rgb(240, 240, 240);
        assert!(!col.is_default_fg());
        assert!(!col.is_default_bg());

        col.set_default_fg();
        assert!(col.is_default_fg());
        assert!(!col.is_default_bg());

        let mut col2 = VTermColor::rgb(0, 0, 0);
        col2.set_default_bg();
        assert!(!col2.is_default_fg());
        assert!(col2.is_default_bg());
    }

    #[test]
    fn test_c_helper_functions() {
        let mut col = VTermColor::default();
        vterm_color_rgb(&mut col, 10, 20, 30);
        assert!(col.is_rgb());
        assert_eq!(col.get_rgb(), Some((10, 20, 30)));

        vterm_color_indexed(&mut col, 100);
        assert!(col.is_indexed());
        assert_eq!(col.get_index(), Some(100));
    }

    #[test]
    fn test_ffi_color_is_equal() {
        let a = VTermColor::rgb(50, 100, 150);
        let b = VTermColor::rgb(50, 100, 150);
        let c = VTermColor::indexed(10);

        assert_eq!(vterm_color_is_equal(&a, &b), 1);
        assert_eq!(vterm_color_is_equal(&a, &c), 0);
        assert_eq!(vterm_color_is_equal(std::ptr::null(), &a), 0);
    }
}
