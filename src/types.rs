//! Basic types for libvterm-rs
//!
//! This module contains the fundamental types used throughout the library:
//! - `VTermPos` - A position (row, col) in the terminal
//! - `VTermRect` - A rectangular region in the terminal

use std::os::raw::c_int;

/// Maximum number of characters per cell (including combining characters)
pub const VTERM_MAX_CHARS_PER_CELL: usize = 6;

/// Version information
pub const VTERM_VERSION_MAJOR: c_int = 0;
pub const VTERM_VERSION_MINOR: c_int = 3;
pub const VTERM_VERSION_PATCH: c_int = 3;

/// A position in the terminal (row, column)
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct VTermPos {
    pub row: c_int,
    pub col: c_int,
}

impl VTermPos {
    /// Create a new position
    #[inline]
    pub const fn new(row: c_int, col: c_int) -> Self {
        Self { row, col }
    }

    /// Compare two positions by on-screen flow order
    /// Returns negative if self < other, positive if self > other, 0 if equal
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn cmp(&self, other: &VTermPos) -> c_int {
        if self.row == other.row {
            self.col - other.col
        } else {
            self.row - other.row
        }
    }
}

impl std::cmp::Ord for VTermPos {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match self.row.cmp(&other.row) {
            std::cmp::Ordering::Equal => self.col.cmp(&other.col),
            ord => ord,
        }
    }
}

impl std::cmp::PartialOrd for VTermPos {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(Ord::cmp(self, other))
    }
}

/// A rectangular region in the terminal
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VTermRect {
    pub start_row: c_int,
    pub end_row: c_int,
    pub start_col: c_int,
    pub end_col: c_int,
}

impl VTermRect {
    /// Create a new rectangle
    #[inline]
    pub const fn new(start_row: c_int, end_row: c_int, start_col: c_int, end_col: c_int) -> Self {
        Self {
            start_row,
            end_row,
            start_col,
            end_col,
        }
    }

    /// Check if the rectangle contains a position
    #[inline]
    pub fn contains(&self, pos: VTermPos) -> bool {
        pos.row >= self.start_row
            && pos.row < self.end_row
            && pos.col >= self.start_col
            && pos.col < self.end_col
    }

    /// Move the rectangle by the given deltas
    #[inline]
    pub fn move_by(&mut self, row_delta: c_int, col_delta: c_int) {
        self.start_row += row_delta;
        self.end_row += row_delta;
        self.start_col += col_delta;
        self.end_col += col_delta;
    }

    /// Get the width of the rectangle
    #[inline]
    pub fn width(&self) -> c_int {
        self.end_col - self.start_col
    }

    /// Get the height of the rectangle
    #[inline]
    pub fn height(&self) -> c_int {
        self.end_row - self.start_row
    }

    /// Check if this rectangle intersects with another
    #[inline]
    pub fn intersects(&self, other: &VTermRect) -> bool {
        self.start_row < other.end_row
            && self.end_row > other.start_row
            && self.start_col < other.end_col
            && self.end_col > other.start_col
    }

    #[inline]
    pub fn equal(&self, other: &VTermRect) -> bool {
        self.start_row == other.start_row
            && self.end_row == other.end_row
            && self.start_col == other.start_col
            && self.end_col == other.end_col
    }

    #[inline]
    pub fn equals(&self, other: &VTermRect) -> bool {
        self.equal(other)
    }

    /// Expand this rectangle to include another rectangle
    #[inline]
    pub fn expand(&mut self, other: &VTermRect) {
        if other.start_row < self.start_row {
            self.start_row = other.start_row;
        }
        if other.start_col < self.start_col {
            self.start_col = other.start_col;
        }
        if other.end_row > self.end_row {
            self.end_row = other.end_row;
        }
        if other.end_col > self.end_col {
            self.end_col = other.end_col;
        }
    }

    /// Create an invalid rect (used as sentinel)
    #[inline]
    pub const fn invalid() -> Self {
        Self {
            start_row: -1,
            end_row: -1,
            start_col: -1,
            end_col: -1,
        }
    }

    /// Check if rect is valid (not a sentinel value)
    #[inline]
    pub const fn is_valid(&self) -> bool {
        self.start_row != -1
    }

    /// Clip this rectangle to fit within another rectangle
    #[inline]
    pub fn clip(&mut self, bounds: &VTermRect) {
        if self.start_row < bounds.start_row {
            self.start_row = bounds.start_row;
        }
        if self.start_col < bounds.start_col {
            self.start_col = bounds.start_col;
        }
        if self.end_row > bounds.end_row {
            self.end_row = bounds.end_row;
        }
        if self.end_col > bounds.end_col {
            self.end_col = bounds.end_col;
        }
    }
}

/// String fragment for OSC/DCS sequences
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VTermStringFragment {
    pub str_: *const std::os::raw::c_char,
    pub len: usize,
    pub initial: bool,
    pub final_: bool,
}

impl Default for VTermStringFragment {
    fn default() -> Self {
        Self {
            str_: std::ptr::null(),
            len: 0,
            initial: false,
            final_: false,
        }
    }
}

// FFI-compatible inline functions

/// Compare two positions (C-compatible)
#[inline]
pub fn vterm_pos_cmp(a: VTermPos, b: VTermPos) -> c_int {
    a.cmp(&b)
}

/// Check if rect contains pos (C-compatible)
#[inline]
pub fn vterm_rect_contains(r: VTermRect, p: VTermPos) -> bool {
    r.contains(p)
}

/// Move rect by delta (C-compatible)
#[inline]
pub fn vterm_rect_move(rect: &mut VTermRect, row_delta: c_int, col_delta: c_int) {
    rect.move_by(row_delta, col_delta);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pos_new() {
        let pos = VTermPos::new(5, 10);
        assert_eq!(pos.row, 5);
        assert_eq!(pos.col, 10);
    }

    #[test]
    fn test_pos_cmp() {
        let a = VTermPos::new(0, 5);
        let b = VTermPos::new(0, 10);
        let c = VTermPos::new(1, 0);

        assert!(a.cmp(&b) < 0);
        assert!(b.cmp(&a) > 0);
        assert!(a.cmp(&c) < 0);
        assert!(c.cmp(&a) > 0);
        assert_eq!(a.cmp(&a), 0);
    }

    #[test]
    fn test_pos_ordering() {
        let a = VTermPos::new(0, 5);
        let b = VTermPos::new(0, 10);
        let c = VTermPos::new(1, 0);

        assert!(a < b);
        assert!(b > a);
        assert!(a < c);
        assert!(c > a);
        assert!(b < c);
    }

    #[test]
    fn test_rect_new() {
        let rect = VTermRect::new(0, 10, 0, 80);
        assert_eq!(rect.start_row, 0);
        assert_eq!(rect.end_row, 10);
        assert_eq!(rect.start_col, 0);
        assert_eq!(rect.end_col, 80);
    }

    #[test]
    fn test_rect_contains() {
        let rect = VTermRect::new(0, 10, 0, 80);

        assert!(rect.contains(VTermPos::new(0, 0)));
        assert!(rect.contains(VTermPos::new(5, 40)));
        assert!(rect.contains(VTermPos::new(9, 79)));

        // Boundary cases (end is exclusive)
        assert!(!rect.contains(VTermPos::new(10, 0)));
        assert!(!rect.contains(VTermPos::new(0, 80)));
        assert!(!rect.contains(VTermPos::new(-1, 0)));
        assert!(!rect.contains(VTermPos::new(0, -1)));
    }

    #[test]
    fn test_rect_move() {
        let mut rect = VTermRect::new(0, 10, 0, 80);
        rect.move_by(5, 10);

        assert_eq!(rect.start_row, 5);
        assert_eq!(rect.end_row, 15);
        assert_eq!(rect.start_col, 10);
        assert_eq!(rect.end_col, 90);
    }

    #[test]
    fn test_rect_dimensions() {
        let rect = VTermRect::new(5, 15, 10, 90);
        assert_eq!(rect.width(), 80);
        assert_eq!(rect.height(), 10);
    }

    #[test]
    fn test_rect_intersects() {
        let a = VTermRect::new(0, 10, 0, 80);
        let b = VTermRect::new(5, 15, 40, 120);
        let c = VTermRect::new(20, 30, 0, 80);

        assert!(a.intersects(&b));
        assert!(b.intersects(&a));
        assert!(!a.intersects(&c));
        assert!(!c.intersects(&a));
    }

    #[test]
    fn test_rect_expand() {
        let mut rect = VTermRect::new(5, 10, 20, 60);
        let other = VTermRect::new(0, 15, 10, 80);
        rect.expand(&other);

        assert_eq!(rect.start_row, 0);
        assert_eq!(rect.end_row, 15);
        assert_eq!(rect.start_col, 10);
        assert_eq!(rect.end_col, 80);
    }

    #[test]
    fn test_rect_clip() {
        let mut rect = VTermRect::new(0, 30, 0, 100);
        let bounds = VTermRect::new(5, 25, 10, 80);
        rect.clip(&bounds);

        assert_eq!(rect.start_row, 5);
        assert_eq!(rect.end_row, 25);
        assert_eq!(rect.start_col, 10);
        assert_eq!(rect.end_col, 80);
    }
}
