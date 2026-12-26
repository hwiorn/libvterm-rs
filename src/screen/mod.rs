//! Screen layer for terminal emulation
//!
//! This module implements the VTermScreen layer which manages:
//! - Screen cell buffers (primary and alternate)
//! - Damage tracking for efficient rendering
//! - Scrollback buffer integration
//! - Cell access and text extraction

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::os::raw::{c_char, c_int, c_void};
use std::ptr;

use crate::color::VTermColor;
use crate::state::{
    BUFIDX_ALTSCREEN, BUFIDX_PRIMARY, VTermProp, VTermState, VTermStateFallbacks, VTermValue,
};
use crate::types::{VTERM_MAX_CHARS_PER_CELL, VTermPos, VTermRect};
use crate::vterm::VTerm;

// ============================================================================
// Constants
// ============================================================================

const UNICODE_SPACE: u32 = 0x20;

// ============================================================================
// Damage Size
// ============================================================================

/// Damage merge modes
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VTermDamageSize {
    #[default]
    Cell = 0,
    Row = 1,
    Screen = 2,
    Scroll = 3,
}

// ============================================================================
// Attribute Mask
// ============================================================================

/// Attribute mask for extent queries
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VTermAttrMask {
    Bold = 1 << 0,
    Underline = 1 << 1,
    Italic = 1 << 2,
    Blink = 1 << 3,
    Reverse = 1 << 4,
    Strike = 1 << 5,
    Font = 1 << 6,
    Foreground = 1 << 7,
    Background = 1 << 8,
    Conceal = 1 << 9,
    Small = 1 << 10,
    Baseline = 1 << 11,
    UnderlineColor = 1 << 12,
    Overline = 1 << 13,
}

pub const VTERM_ALL_ATTRS_MASK: u32 = (1 << 14) - 1;

// ============================================================================
// Screen Cell Attributes
// ============================================================================

/// Screen cell attributes (bitfield)
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct VTermScreenCellAttrs {
    flags: u32,
}

impl VTermScreenCellAttrs {
    // Bit layout (total 20 bits used of 32):
    // Bit 0:     bold (1 bit)
    // Bits 1-3:  underline (3 bits) - supports 0-7, need 0-5 for none/single/double/curly/dotted/dashed
    // Bit 4:     italic (1 bit)
    // Bit 5:     blink (1 bit)
    // Bit 6:     reverse (1 bit)
    // Bit 7:     conceal (1 bit)
    // Bit 8:     strike (1 bit)
    // Bits 9-12: font (4 bits)
    // Bit 13:    dwl (1 bit)
    // Bits 14-15: dhl (2 bits)
    // Bit 16:    small (1 bit)
    // Bits 17-18: baseline (2 bits)
    // Bit 19:    overline (1 bit)

    pub fn bold(&self) -> bool {
        (self.flags & 0x01) != 0
    }
    pub fn set_bold(&mut self, v: bool) {
        if v {
            self.flags |= 0x01;
        } else {
            self.flags &= !0x01;
        }
    }

    pub fn underline(&self) -> u8 {
        ((self.flags >> 1) & 0x07) as u8
    }
    pub fn set_underline(&mut self, v: u8) {
        self.flags = (self.flags & !(0x07 << 1)) | (((v & 0x07) as u32) << 1);
    }

    pub fn italic(&self) -> bool {
        (self.flags & (1 << 4)) != 0
    }
    pub fn set_italic(&mut self, v: bool) {
        if v {
            self.flags |= 1 << 4;
        } else {
            self.flags &= !(1 << 4);
        }
    }

    pub fn blink(&self) -> bool {
        (self.flags & (1 << 5)) != 0
    }
    pub fn set_blink(&mut self, v: bool) {
        if v {
            self.flags |= 1 << 5;
        } else {
            self.flags &= !(1 << 5);
        }
    }

    pub fn reverse(&self) -> bool {
        (self.flags & (1 << 6)) != 0
    }
    pub fn set_reverse(&mut self, v: bool) {
        if v {
            self.flags |= 1 << 6;
        } else {
            self.flags &= !(1 << 6);
        }
    }

    pub fn conceal(&self) -> bool {
        (self.flags & (1 << 7)) != 0
    }
    pub fn set_conceal(&mut self, v: bool) {
        if v {
            self.flags |= 1 << 7;
        } else {
            self.flags &= !(1 << 7);
        }
    }

    pub fn strike(&self) -> bool {
        (self.flags & (1 << 8)) != 0
    }
    pub fn set_strike(&mut self, v: bool) {
        if v {
            self.flags |= 1 << 8;
        } else {
            self.flags &= !(1 << 8);
        }
    }

    pub fn font(&self) -> u8 {
        ((self.flags >> 9) & 0x0F) as u8
    }
    pub fn set_font(&mut self, v: u8) {
        self.flags = (self.flags & !(0x0F << 9)) | (((v & 0x0F) as u32) << 9);
    }

    pub fn dwl(&self) -> bool {
        (self.flags & (1 << 13)) != 0
    }
    pub fn set_dwl(&mut self, v: bool) {
        if v {
            self.flags |= 1 << 13;
        } else {
            self.flags &= !(1 << 13);
        }
    }

    pub fn dhl(&self) -> u8 {
        ((self.flags >> 14) & 0x03) as u8
    }
    pub fn set_dhl(&mut self, v: u8) {
        self.flags = (self.flags & !(0x03 << 14)) | (((v & 0x03) as u32) << 14);
    }

    pub fn small(&self) -> bool {
        (self.flags & (1 << 16)) != 0
    }
    pub fn set_small(&mut self, v: bool) {
        if v {
            self.flags |= 1 << 16;
        } else {
            self.flags &= !(1 << 16);
        }
    }

    pub fn baseline(&self) -> u8 {
        ((self.flags >> 17) & 0x03) as u8
    }
    pub fn set_baseline(&mut self, v: u8) {
        self.flags = (self.flags & !(0x03 << 17)) | (((v & 0x03) as u32) << 17);
    }

    pub fn overline(&self) -> bool {
        (self.flags & (1 << 19)) != 0
    }
    pub fn set_overline(&mut self, v: bool) {
        self.flags = (self.flags & !(1 << 19)) | ((v as u32) << 19);
    }
}

// ============================================================================
// Screen Cell (Public FFI type)
// ============================================================================

/// Public screen cell type for FFI
#[repr(C)]
#[derive(Clone)]
pub struct VTermScreenCell {
    pub chars: [u32; VTERM_MAX_CHARS_PER_CELL],
    pub width: c_char,
    pub attrs: VTermScreenCellAttrs,
    pub fg: VTermColor,
    pub bg: VTermColor,
    /// A default color if underlines have the color of the text.
    pub underline_color: VTermColor,
}

impl Default for VTermScreenCell {
    fn default() -> Self {
        let mut fg = VTermColor::default();
        fg.set_default_fg();
        let mut bg = VTermColor::default();
        bg.set_default_bg();
        Self {
            chars: [0; VTERM_MAX_CHARS_PER_CELL],
            width: 1,
            attrs: VTermScreenCellAttrs::default(),
            fg,
            bg,
            underline_color: fg,
        }
    }
}

// ============================================================================
// Internal Screen Pen - Optimized with bitfield packing
// ============================================================================

/// Packed pen attributes in a single u32 for cache efficiency.
/// 
/// Bit layout (21 bits used):
/// - Bits 0:     bold (1 bit)
/// - Bits 1-3:   underline (3 bits, 0-5)
/// - Bit 4:      italic (1 bit)
/// - Bit 5:      blink (1 bit)
/// - Bit 6:      reverse (1 bit)
/// - Bit 7:      conceal (1 bit)
/// - Bit 8:      strike (1 bit)
/// - Bits 9-12:  font (4 bits, 0-15)
/// - Bit 13:     small (1 bit)
/// - Bits 14-15: baseline (2 bits, 0-3)
/// - Bit 16:     protected_cell (1 bit)
/// - Bit 17:     dwl (1 bit)
/// - Bits 18-19: dhl (2 bits, 0-3)
/// - Bit 20:     overline (1 bit)
/// - Bits 21-31: number of a link (11 bits, 0 for none)
#[derive(Debug, Clone, Copy)]
struct ScreenPen {
    fg: VTermColor,
    bg: VTermColor,
    underline_color: VTermColor,
    attrs: u32,
}

impl Default for ScreenPen {
    fn default() -> Self {
        let mut fg = VTermColor::default();
        fg.set_default_fg();
        let mut bg = VTermColor::default();
        bg.set_default_bg();
        Self { fg, bg, underline_color: fg, attrs: 0 }
    }
}

impl ScreenPen {
    // Attribute bit positions and masks
    const BOLD_BIT: u32 = 0;
    const UNDERLINE_SHIFT: u32 = 1;
    const UNDERLINE_MASK: u32 = 0x07;
    const ITALIC_BIT: u32 = 4;
    const BLINK_BIT: u32 = 5;
    const REVERSE_BIT: u32 = 6;
    const CONCEAL_BIT: u32 = 7;
    const STRIKE_BIT: u32 = 8;
    const FONT_SHIFT: u32 = 9;
    const FONT_MASK: u32 = 0x0F;
    const SMALL_BIT: u32 = 13;
    const BASELINE_SHIFT: u32 = 14;
    const BASELINE_MASK: u32 = 0x03;
    const PROTECTED_BIT: u32 = 16;
    const DWL_BIT: u32 = 17;
    const DHL_SHIFT: u32 = 18;
    const DHL_MASK: u32 = 0x03;
    const OVERLINE_BIT: u32 = 20;
    const LINK_SHIFT: u32 = 21;

    #[inline(always)]
    fn bold(&self) -> bool {
        (self.attrs & (1 << Self::BOLD_BIT)) != 0
    }
    #[inline(always)]
    fn set_bold(&mut self, v: bool) {
        if v { self.attrs |= 1 << Self::BOLD_BIT; } 
        else { self.attrs &= !(1 << Self::BOLD_BIT); }
    }

    #[inline(always)]
    fn underline(&self) -> u8 {
        ((self.attrs >> Self::UNDERLINE_SHIFT) & Self::UNDERLINE_MASK) as u8
    }
    #[inline(always)]
    fn set_underline(&mut self, v: u8) {
        self.attrs = (self.attrs & !(Self::UNDERLINE_MASK << Self::UNDERLINE_SHIFT)) 
            | (((v as u32) & Self::UNDERLINE_MASK) << Self::UNDERLINE_SHIFT);
    }

    #[inline(always)]
    fn italic(&self) -> bool {
        (self.attrs & (1 << Self::ITALIC_BIT)) != 0
    }
    #[inline(always)]
    fn set_italic(&mut self, v: bool) {
        if v { self.attrs |= 1 << Self::ITALIC_BIT; } 
        else { self.attrs &= !(1 << Self::ITALIC_BIT); }
    }

    #[inline(always)]
    fn blink(&self) -> bool {
        (self.attrs & (1 << Self::BLINK_BIT)) != 0
    }
    #[inline(always)]
    fn set_blink(&mut self, v: bool) {
        if v { self.attrs |= 1 << Self::BLINK_BIT; } 
        else { self.attrs &= !(1 << Self::BLINK_BIT); }
    }

    #[inline(always)]
    fn reverse(&self) -> bool {
        (self.attrs & (1 << Self::REVERSE_BIT)) != 0
    }
    #[inline(always)]
    fn set_reverse(&mut self, v: bool) {
        if v { self.attrs |= 1 << Self::REVERSE_BIT; } 
        else { self.attrs &= !(1 << Self::REVERSE_BIT); }
    }

    #[inline(always)]
    fn conceal(&self) -> bool {
        (self.attrs & (1 << Self::CONCEAL_BIT)) != 0
    }
    #[inline(always)]
    fn set_conceal(&mut self, v: bool) {
        if v { self.attrs |= 1 << Self::CONCEAL_BIT; } 
        else { self.attrs &= !(1 << Self::CONCEAL_BIT); }
    }

    #[inline(always)]
    fn overline(&self) -> bool {
        (self.attrs & (1 << Self::OVERLINE_BIT)) != 0
    }

    #[inline(always)]
    fn set_overline(&mut self, v: bool) {
        self.attrs = (self.attrs & !(1 << Self::OVERLINE_BIT)) | ((v as u32) << Self::OVERLINE_BIT);
    }

    #[inline(always)]
    fn link(&self) -> u16 {
        (self.attrs >> Self::LINK_SHIFT) as u16
    }

    #[inline(always)]
    fn set_link(&mut self, link: u16) {
        self.attrs = (self.attrs & ((1 << Self::LINK_SHIFT) - 1)) | (u32::from(link) << Self::LINK_SHIFT);
    }

    /// The pen of cells without text: only the colors stay.
    #[inline(always)]
    fn blank(self) -> Self {
        Self { fg: self.fg, bg: self.bg, ..Default::default() }
    }

    #[inline(always)]
    fn strike(&self) -> bool {
        (self.attrs & (1 << Self::STRIKE_BIT)) != 0
    }
    #[inline(always)]
    fn set_strike(&mut self, v: bool) {
        if v { self.attrs |= 1 << Self::STRIKE_BIT; } 
        else { self.attrs &= !(1 << Self::STRIKE_BIT); }
    }

    #[inline(always)]
    fn font(&self) -> u8 {
        ((self.attrs >> Self::FONT_SHIFT) & Self::FONT_MASK) as u8
    }
    #[inline(always)]
    fn set_font(&mut self, v: u8) {
        self.attrs = (self.attrs & !(Self::FONT_MASK << Self::FONT_SHIFT)) 
            | (((v as u32) & Self::FONT_MASK) << Self::FONT_SHIFT);
    }

    #[inline(always)]
    fn small(&self) -> bool {
        (self.attrs & (1 << Self::SMALL_BIT)) != 0
    }
    #[inline(always)]
    fn set_small(&mut self, v: bool) {
        if v { self.attrs |= 1 << Self::SMALL_BIT; } 
        else { self.attrs &= !(1 << Self::SMALL_BIT); }
    }

    #[inline(always)]
    fn baseline(&self) -> u8 {
        ((self.attrs >> Self::BASELINE_SHIFT) & Self::BASELINE_MASK) as u8
    }
    #[inline(always)]
    fn set_baseline(&mut self, v: u8) {
        self.attrs = (self.attrs & !(Self::BASELINE_MASK << Self::BASELINE_SHIFT)) 
            | (((v as u32) & Self::BASELINE_MASK) << Self::BASELINE_SHIFT);
    }

    #[inline(always)]
    fn protected_cell(&self) -> bool {
        (self.attrs & (1 << Self::PROTECTED_BIT)) != 0
    }
    #[inline(always)]
    fn set_protected_cell(&mut self, v: bool) {
        if v { self.attrs |= 1 << Self::PROTECTED_BIT; } 
        else { self.attrs &= !(1 << Self::PROTECTED_BIT); }
    }

    #[inline(always)]
    fn dwl(&self) -> bool {
        (self.attrs & (1 << Self::DWL_BIT)) != 0
    }
    #[inline(always)]
    fn set_dwl(&mut self, v: bool) {
        if v { self.attrs |= 1 << Self::DWL_BIT; } 
        else { self.attrs &= !(1 << Self::DWL_BIT); }
    }

    #[inline(always)]
    fn dhl(&self) -> u8 {
        ((self.attrs >> Self::DHL_SHIFT) & Self::DHL_MASK) as u8
    }
    #[inline(always)]
    fn set_dhl(&mut self, v: u8) {
        self.attrs = (self.attrs & !(Self::DHL_MASK << Self::DHL_SHIFT)) 
            | (((v as u32) & Self::DHL_MASK) << Self::DHL_SHIFT);
    }
}

// ============================================================================
// Internal Screen Cell
// ============================================================================

mod reflow;

/// Internal screen cell representation
#[derive(Clone, Copy)]
struct ScreenCell {
    chars: [u32; VTERM_MAX_CHARS_PER_CELL],
    pen: ScreenPen,
}

impl Default for ScreenCell {
    fn default() -> Self {
        Self {
            chars: [0; VTERM_MAX_CHARS_PER_CELL],
            pen: ScreenPen::default(),
        }
    }
}

// ============================================================================
// Screen Callbacks
// ============================================================================

/// Screen layer callbacks
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct VTermScreenCallbacks {
    pub damage: Option<unsafe extern "C" fn(VTermRect, *mut c_void) -> c_int>,
    pub moverect: Option<unsafe extern "C" fn(VTermRect, VTermRect, *mut c_void) -> c_int>,
    pub movecursor: Option<unsafe extern "C" fn(VTermPos, VTermPos, c_int, *mut c_void) -> c_int>,
    pub settermprop: Option<unsafe extern "C" fn(VTermProp, *mut VTermValue, *mut c_void) -> c_int>,
    pub bell: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
    pub resize: Option<unsafe extern "C" fn(c_int, c_int, *mut c_void) -> c_int>,
    pub sb_pushline:
        Option<unsafe extern "C" fn(c_int, *const VTermScreenCell, *mut c_void) -> c_int>,
    /// Takes the newest line back to the screen. It returns 0 if there is none,
    /// 2 if the line goes on with the text of the line before, and else 1.
    /// During a resize it is asked for lines that are wrapped for the new width.
    /// Cells after the end of the line have no character and the width 0.
    pub sb_popline: Option<unsafe extern "C" fn(c_int, *mut VTermScreenCell, *mut c_void) -> c_int>,
    pub sb_clear: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
}

// ============================================================================
// ScreenBuffer - Row pointer array for O(1) scroll
// ============================================================================

/// Screen buffer with row indirection for O(1) vertical scrolling.
/// 
/// Instead of storing cells in a flat Vec and copying on scroll,
/// we store row indices that can be rotated in O(rows) time.
/// Cell access is O(1) with no modulo operation.
struct ScreenBuffer {
    /// Actual cell storage (rows * cols)
    cells: Vec<ScreenCell>,
    /// Row indirection: row_indices[logical_row] = physical_row
    row_indices: Vec<usize>,
    /// Number of rows
    rows: usize,
    /// Number of columns
    cols: usize,
}

impl ScreenBuffer {
    fn new(rows: usize, cols: usize) -> Self {
        let cells = vec![ScreenCell::default(); rows * cols];
        let row_indices: Vec<usize> = (0..rows).collect();
        Self {
            cells,
            row_indices,
            rows,
            cols,
        }
    }

    /// Get cell at logical (row, col) - O(1)
    #[inline(always)]
    fn get(&self, row: usize, col: usize) -> &ScreenCell {
        debug_assert!(row < self.rows && col < self.cols);
        let phys_row = unsafe { *self.row_indices.get_unchecked(row) };
        unsafe { self.cells.get_unchecked(phys_row * self.cols + col) }
    }

    /// Get mutable cell at logical (row, col) - O(1)
    #[inline(always)]
    fn get_mut(&mut self, row: usize, col: usize) -> &mut ScreenCell {
        debug_assert!(row < self.rows && col < self.cols);
        let phys_row = unsafe { *self.row_indices.get_unchecked(row) };
        unsafe { self.cells.get_unchecked_mut(phys_row * self.cols + col) }
    }

    /// Get row slice for bulk operations - O(1)
    #[inline(always)]
    fn get_row(&self, row: usize) -> &[ScreenCell] {
        debug_assert!(row < self.rows);
        let phys_row = unsafe { *self.row_indices.get_unchecked(row) };
        let start = phys_row * self.cols;
        unsafe { self.cells.get_unchecked(start..start + self.cols) }
    }

    /// Get mutable row slice - O(1)
    #[inline(always)]
    fn get_row_mut(&mut self, row: usize) -> &mut [ScreenCell] {
        debug_assert!(row < self.rows);
        let phys_row = unsafe { *self.row_indices.get_unchecked(row) };
        let start = phys_row * self.cols;
        unsafe { self.cells.get_unchecked_mut(start..start + self.cols) }
    }

    /// Scroll up by n rows within [start_row, end_row) - O(rows) pointer rotation
    /// Content moves up, new blank rows appear at bottom
    #[inline]
    fn scroll_up(&mut self, start_row: usize, end_row: usize, n: usize) {
        if n == 0 || start_row >= end_row || n >= end_row - start_row {
            return;
        }
        // Rotate row indices: [0,1,2,3,4] scroll_up(1) -> [1,2,3,4,0]
        self.row_indices[start_row..end_row].rotate_left(n);
    }

    /// Scroll down by n rows within [start_row, end_row) - O(rows) pointer rotation
    /// Content moves down, new blank rows appear at top
    #[inline]
    fn scroll_down(&mut self, start_row: usize, end_row: usize, n: usize) {
        if n == 0 || start_row >= end_row || n >= end_row - start_row {
            return;
        }
        // Rotate row indices: [0,1,2,3,4] scroll_down(1) -> [4,0,1,2,3]
        self.row_indices[start_row..end_row].rotate_right(n);
    }

    /// Clear a row using bulk fill - O(cols) memset-like operation
    #[inline]
    fn clear_row(&mut self, row: usize, pen: &ScreenPen) {
        let template = ScreenCell {
            chars: [0; VTERM_MAX_CHARS_PER_CELL],
            pen: *pen,
        };
        let row_slice = self.get_row_mut(row);
        row_slice.fill(template);
    }

    /// Clear cells in a row range [start_col, end_col) using bulk fill
    #[inline]
    fn clear_row_range(&mut self, row: usize, start_col: usize, end_col: usize, pen: &ScreenPen) {
        let template = ScreenCell {
            chars: [0; VTERM_MAX_CHARS_PER_CELL],
            pen: *pen,
        };
        let phys_row = self.row_indices[row];
        let start = phys_row * self.cols + start_col;
        let end = phys_row * self.cols + end_col;
        self.cells[start..end].fill(template);
    }

    #[inline]
    fn copy_row_range(&mut self, dst_row: usize, src_row: usize, start_col: usize, end_col: usize) {
        let dst_phys = self.row_indices[dst_row];
        let src_phys = self.row_indices[src_row];
        let dst_start = dst_phys * self.cols + start_col;
        let src_start = src_phys * self.cols + start_col;
        let len = end_col - start_col;
        
        if dst_phys == src_phys {
            return;
        }
        
        self.cells.copy_within(src_start..src_start + len, dst_start);
    }

    #[inline]
    fn shift_row_left(&mut self, row: usize, start_col: usize, end_col: usize, n: usize) {
        let phys_row = self.row_indices[row];
        let row_start = phys_row * self.cols;
        let src_start = row_start + start_col + n;
        let dst_start = row_start + start_col;
        let len = end_col - start_col - n;
        self.cells.copy_within(src_start..src_start + len, dst_start);
    }

    #[inline]
    fn shift_row_right(&mut self, row: usize, start_col: usize, end_col: usize, n: usize) {
        let phys_row = self.row_indices[row];
        let row_start = phys_row * self.cols;
        let src_start = row_start + start_col;
        let dst_start = row_start + start_col + n;
        let len = end_col - start_col - n;
        self.cells.copy_within(src_start..src_start + len, dst_start);
    }

    fn resize(&mut self, new_rows: usize, new_cols: usize) {
        if new_rows == self.rows && new_cols == self.cols {
            return;
        }

        let mut new_cells = vec![ScreenCell::default(); new_rows * new_cols];
        let copy_rows = self.rows.min(new_rows);
        let copy_cols = self.cols.min(new_cols);

        for logical_row in 0..copy_rows {
            let old_phys_row = self.row_indices[logical_row];
            let old_start = old_phys_row * self.cols;
            let new_start = logical_row * new_cols;
            new_cells[new_start..new_start + copy_cols]
                .copy_from_slice(&self.cells[old_start..old_start + copy_cols]);
        }

        self.cells = new_cells;
        self.row_indices = (0..new_rows).collect();
        self.rows = new_rows;
        self.cols = new_cols;
    }
}

// ============================================================================
// VTermScreen
// ============================================================================

/// Screen layer structure
pub struct VTermScreen {
    vt: *mut VTerm,
    state: *mut VTermState,

    callbacks: Option<*const VTermScreenCallbacks>,
    cbdata: *mut c_void,

    damage_merge: VTermDamageSize,
    damaged: VTermRect,
    pending_scrollrect: VTermRect,
    pending_scroll_downward: c_int,
    pending_scroll_rightward: c_int,

    rows: c_int,
    cols: c_int,

    global_reverse: bool,
    reflow: bool,

    /// Screen buffers with row indirection (primary and altscreen)
    buffers: [Option<ScreenBuffer>; 2],
    buffer_idx: usize,

    sb_buffer: Vec<VTermScreenCell>,

    pen: ScreenPen,
}

/// A line that came back from the scrollback.
struct PoppedLine {
    cells: Vec<ScreenCell>,
    /// The number of cells that belong to it.
    len: usize,
    /// Whether it goes on with the text of the line before.
    continues: bool,
}

impl VTermScreen {
    pub fn new(vt: *mut VTerm, state: *mut VTermState, rows: c_int, cols: c_int) -> Self {
        let primary_buffer = ScreenBuffer::new(rows as usize, cols as usize);

        Self {
            vt,
            state,
            callbacks: None,
            cbdata: ptr::null_mut(),
            damage_merge: VTermDamageSize::Cell,
            damaged: VTermRect::invalid(),
            pending_scrollrect: VTermRect::invalid(),
            pending_scroll_downward: 0,
            pending_scroll_rightward: 0,
            rows,
            cols,
            global_reverse: false,
            reflow: false,
            buffers: [Some(primary_buffer), None],
            buffer_idx: BUFIDX_PRIMARY,
            sb_buffer: vec![VTermScreenCell::default(); cols as usize],
            pen: ScreenPen::default(),
        }
    }

    #[inline(always)]
    fn get_cell_internal(&self, row: c_int, col: c_int) -> Option<&ScreenCell> {
        if row < 0 || row >= self.rows || col < 0 || col >= self.cols {
            return None;
        }
        self.buffers[self.buffer_idx]
            .as_ref()
            .map(|buf| buf.get(row as usize, col as usize))
    }

    #[inline(always)]
    fn get_cell_internal_mut(&mut self, row: c_int, col: c_int) -> Option<&mut ScreenCell> {
        if row < 0 || row >= self.rows || col < 0 || col >= self.cols {
            return None;
        }
        self.buffers[self.buffer_idx]
            .as_mut()
            .map(|buf| buf.get_mut(row as usize, col as usize))
    }

    #[inline]
    fn clear_cell(&mut self, row: c_int, col: c_int) {
        let pen = self.pen.blank();
        if let Some(cell) = self.get_cell_internal_mut(row, col) {
            cell.chars[0] = 0;
            cell.pen = pen;
        }
    }

    /// Damage a rectangle
    #[inline]
    fn damage_rect(&mut self, rect: VTermRect) {
        let emit = match self.damage_merge {
            VTermDamageSize::Cell => Some(rect),
            VTermDamageSize::Row => {
                if rect.end_row > rect.start_row + 1 {
                    self.flush_damage();
                    Some(rect)
                } else if !self.damaged.is_valid() {
                    self.damaged = rect;
                    None
                } else if rect.start_row == self.damaged.start_row {
                    if self.damaged.start_col > rect.start_col {
                        self.damaged.start_col = rect.start_col;
                    }
                    if self.damaged.end_col < rect.end_col {
                        self.damaged.end_col = rect.end_col;
                    }
                    None
                } else {
                    let emit = self.damaged;
                    self.damaged = rect;
                    Some(emit)
                }
            }
            VTermDamageSize::Screen | VTermDamageSize::Scroll => {
                if !self.damaged.is_valid() {
                    self.damaged = rect;
                } else {
                    self.damaged.expand(&rect);
                }
                None
            }
        };

        if let Some(emit_rect) = emit
            && let Some(callbacks) = self.callbacks
        {
            unsafe {
                if let Some(damage) = (*callbacks).damage {
                    damage(emit_rect, self.cbdata);
                }
            }
        }
    }

    /// Damage the entire screen
    fn damage_screen(&mut self) {
        let rect = VTermRect {
            start_row: 0,
            end_row: self.rows,
            start_col: 0,
            end_col: self.cols,
        };
        self.damage_rect(rect);
    }

    /// Flush pending damage
    pub fn flush_damage(&mut self) {
        if self.pending_scrollrect.is_valid() {
            let rect = self.pending_scrollrect;
            let downward = self.pending_scroll_downward;
            let rightward = self.pending_scroll_rightward;

            self.pending_scrollrect = VTermRect::invalid();
            self.pending_scroll_downward = 0;
            self.pending_scroll_rightward = 0;

            if downward != 0 || rightward != 0 {
                self.scroll_rect_internal(rect, downward, rightward);
            }
        }

        if self.damaged.is_valid() {
            let rect = self.damaged;
            self.damaged = VTermRect::invalid();

            if let Some(callbacks) = self.callbacks {
                unsafe {
                    if let Some(damage) = (*callbacks).damage {
                        damage(rect, self.cbdata);
                    }
                }
            }
        }
    }

    /// Blank the wide characters that moving the cells of RECT cuts in half.
    fn blank_cut_characters(&mut self, rect: VTermRect, rightward: c_int) {
        let mut edges = [rect.start_col, rect.end_col, -1];
        if rightward > 0 {
            edges[2] = rect.start_col + rightward;
        } else if rightward < 0 {
            edges[2] = rect.end_col + rightward;
        }
        for row in rect.start_row..rect.end_row {
            for edge in edges {
                let is_half = |screen: &Self, col: c_int| {
                    screen.get_cell_internal(row, col).is_some_and(|c| c.chars[0] == u32::MAX)
                };
                if edge <= 0 || edge >= self.cols || !is_half(self, edge) {
                    continue;
                }
                let (mut start, mut end) = (edge - 1, edge + 1);
                while start > 0 && is_half(self, start) {
                    start -= 1;
                }
                while end < self.cols && is_half(self, end) {
                    end += 1;
                }
                for col in start..end {
                    if let Some(cell) = self.get_cell_internal_mut(row, col) {
                        cell.chars[0] = 0;
                    }
                }
                // What is outside of RECT does not count as moved.
                self.damage_rect(VTermRect {
                    start_row: row,
                    end_row: row + 1,
                    start_col: start,
                    end_col: end,
                });
            }
        }
    }

    fn scroll_rect_internal(&mut self, rect: VTermRect, downward: c_int, rightward: c_int) {
        if downward == 0 && rightward == 0 {
            return;
        }

        let start_row = rect.start_row as usize;
        let end_row = rect.end_row as usize;
        let start_col = rect.start_col as usize;
        let end_col = rect.end_col as usize;
        let is_full_width = start_col == 0 && end_col == self.cols as usize;
        let pen = self.pen.blank();

        if let Some(buffer) = self.buffers[self.buffer_idx].as_mut() {
            if downward > 0 {
                let n = downward as usize;
                if is_full_width {
                    // O(rows) row pointer rotation for full-width scroll
                    buffer.scroll_up(start_row, end_row, n);
                    for row in (end_row - n)..end_row {
                        buffer.clear_row(row, &pen);
                    }
                } else {
                    // Partial width: copy_within for each row
                    for row in start_row..(end_row - n) {
                        buffer.copy_row_range(row, row + n, start_col, end_col);
                    }
                    for row in (end_row - n)..end_row {
                        buffer.clear_row_range(row, start_col, end_col, &pen);
                    }
                }
            } else if downward < 0 {
                let n = (-downward) as usize;
                if is_full_width {
                    // O(rows) row pointer rotation for full-width scroll
                    buffer.scroll_down(start_row, end_row, n);
                    for row in start_row..(start_row + n) {
                        buffer.clear_row(row, &pen);
                    }
                } else {
                    // Partial width: copy_within for each row (reverse order)
                    for row in ((start_row + n)..end_row).rev() {
                        buffer.copy_row_range(row, row - n, start_col, end_col);
                    }
                    for row in start_row..(start_row + n) {
                        buffer.clear_row_range(row, start_col, end_col, &pen);
                    }
                }
            }

            // Horizontal scroll using copy_within
            if rightward > 0 {
                let n = rightward as usize;
                for row in start_row..end_row {
                    buffer.shift_row_left(row, start_col, end_col, n);
                    buffer.clear_row_range(row, end_col - n, end_col, &pen);
                }
            } else if rightward < 0 {
                let n = (-rightward) as usize;
                for row in start_row..end_row {
                    buffer.shift_row_right(row, start_col, end_col, n);
                    buffer.clear_row_range(row, start_col, start_col + n, &pen);
                }
            }
        }
    }

    pub fn reset(&mut self, hard: bool) {
        self.damaged = VTermRect::invalid();
        self.pending_scrollrect = VTermRect::invalid();
        self.pending_scroll_downward = 0;
        self.pending_scroll_rightward = 0;

        if !self.state.is_null() {
            crate::state::vterm_state_reset(self.state, if hard { 1 } else { 0 });
        }

        self.flush_damage();
    }

    pub fn enable_altscreen(&mut self, enable: bool) {
        if enable && self.buffers[BUFIDX_ALTSCREEN].is_none() {
            self.buffers[BUFIDX_ALTSCREEN] =
                Some(ScreenBuffer::new(self.rows as usize, self.cols as usize));
        }
    }

    /// Enable/disable reflow
    pub fn enable_reflow(&mut self, enable: bool) {
        self.reflow = enable;
    }

    /// Set damage merge mode
    pub fn set_damage_merge(&mut self, size: VTermDamageSize) {
        self.damage_merge = size;
    }

    /// Get a cell (public API)
    #[inline]
    pub fn get_cell(&self, pos: VTermPos, cell: &mut VTermScreenCell) -> bool {
        let internal = match self.get_cell_internal(pos.row, pos.col) {
            Some(c) => c,
            None => return false,
        };

        let next = self.get_cell_internal(pos.row, pos.col + 1);
        self.export_cell(internal, next, cell);
        true
    }

    /// Convert INTERNAL, followed by NEXT in its row, for a caller.
    fn export_cell(
        &self,
        internal: &ScreenCell,
        next: Option<&ScreenCell>,
        cell: &mut VTermScreenCell,
    ) {
        cell.chars = internal.chars;
        cell.width = if internal.chars[0] == u32::MAX {
            0 // Continuation cell
        } else if next.is_some_and(|next| next.chars[0] == u32::MAX) {
            2
        } else {
            1
        };

        // Copy attributes
        cell.attrs = VTermScreenCellAttrs::default();
        cell.attrs.set_bold(internal.pen.bold());
        cell.attrs.set_underline(internal.pen.underline());
        cell.attrs.set_italic(internal.pen.italic());
        cell.attrs.set_blink(internal.pen.blink());
        cell.attrs.set_reverse(internal.pen.reverse());
        cell.attrs.set_conceal(internal.pen.conceal());
        cell.attrs.set_strike(internal.pen.strike());
        cell.attrs.set_overline(internal.pen.overline());
        cell.attrs.set_font(internal.pen.font());
        cell.attrs.set_small(internal.pen.small());
        cell.attrs.set_baseline(internal.pen.baseline());
        cell.attrs.set_dwl(internal.pen.dwl());
        cell.attrs.set_dhl(internal.pen.dhl());

        // Copy colors
        cell.fg = internal.pen.fg;
        cell.bg = internal.pen.bg;
        cell.underline_color = internal.pen.underline_color;

        // Apply global reverse if needed
        if self.global_reverse {
            std::mem::swap(&mut cell.fg, &mut cell.bg);
        }
    }

    /// The cell of the screen for CELL, which a caller filled.
    fn import_cell(cell: &VTermScreenCell) -> ScreenCell {
        let mut internal = ScreenCell::default();
        internal.chars = cell.chars;
        if cell.width == 0 {
            internal.chars[0] = u32::MAX;
        }
        internal.pen.set_bold(cell.attrs.bold());
        internal.pen.set_underline(cell.attrs.underline());
        internal.pen.set_italic(cell.attrs.italic());
        internal.pen.set_blink(cell.attrs.blink());
        internal.pen.set_reverse(cell.attrs.reverse());
        internal.pen.set_conceal(cell.attrs.conceal());
        internal.pen.set_strike(cell.attrs.strike());
        internal.pen.set_overline(cell.attrs.overline());
        internal.pen.set_font(cell.attrs.font());
        internal.pen.set_small(cell.attrs.small());
        internal.pen.set_baseline(cell.attrs.baseline());
        internal.pen.fg = cell.fg;
        internal.pen.bg = cell.bg;
        internal.pen.underline_color = cell.underline_color;
        internal
    }

    /// Take lines back from the scrollback, at most COUNT, for rows of COLS
    /// columns. Return them, oldest first.
    fn pop_lines(&mut self, count: usize, cols: usize) -> Vec<PoppedLine> {
        let popline = self
            .callbacks
            .and_then(|callbacks| unsafe { (*callbacks).sb_popline });
        let mut lines = Vec::new();
        if let Some(popline) = popline {
            let mut cells = vec![VTermScreenCell::default(); cols];
            while lines.len() < count {
                let found = unsafe { popline(cols as c_int, cells.as_mut_ptr(), self.cbdata) };
                if found == 0 {
                    break;
                }
                let len = cells
                    .iter()
                    .rposition(|cell| cell.width != 0)
                    .map_or(0, |last| (last + cells[last].width as usize).min(cols));
                let mut row: Vec<_> = cells.iter().map(Self::import_cell).collect();
                row[len..].fill(ScreenCell::default());
                lines.push(PoppedLine {
                    cells: row,
                    len,
                    continues: found == 2,
                });
            }
        }
        lines.reverse();
        lines
    }

    /// Get characters from a rectangle
    pub fn get_chars(&self, chars: &mut [u32], rect: VTermRect) -> usize {
        let mut outpos = 0;

        for row in rect.start_row..rect.end_row {
            for col in rect.start_col..rect.end_col {
                if let Some(cell) = self.get_cell_internal(row, col) {
                    if cell.chars[0] == 0 {
                        if outpos < chars.len() {
                            chars[outpos] = UNICODE_SPACE;
                            outpos += 1;
                        }
                    } else if cell.chars[0] != u32::MAX {
                        for &ch in &cell.chars {
                            if ch == 0 {
                                break;
                            }
                            if outpos < chars.len() {
                                chars[outpos] = ch;
                                outpos += 1;
                            }
                        }
                    }
                }
            }
        }

        outpos
    }

    /// Get text from a rectangle (UTF-8 encoded)
    pub fn get_text(&self, text: &mut [u8], rect: VTermRect) -> usize {
        let mut outpos = 0;

        for row in rect.start_row..rect.end_row {
            for col in rect.start_col..rect.end_col {
                if let Some(cell) = self.get_cell_internal(row, col) {
                    if cell.chars[0] == 0 {
                        if outpos < text.len() {
                            text[outpos] = b' ';
                            outpos += 1;
                        }
                    } else if cell.chars[0] != u32::MAX {
                        for &ch in &cell.chars {
                            if ch == 0 {
                                break;
                            }
                            // Encode as UTF-8
                            if ch < 0x80 {
                                if outpos < text.len() {
                                    text[outpos] = ch as u8;
                                    outpos += 1;
                                }
                            } else if ch < 0x800 {
                                if outpos + 1 < text.len() {
                                    text[outpos] = (0xC0 | (ch >> 6)) as u8;
                                    text[outpos + 1] = (0x80 | (ch & 0x3F)) as u8;
                                    outpos += 2;
                                }
                            } else if ch < 0x10000 {
                                if outpos + 2 < text.len() {
                                    text[outpos] = (0xE0 | (ch >> 12)) as u8;
                                    text[outpos + 1] = (0x80 | ((ch >> 6) & 0x3F)) as u8;
                                    text[outpos + 2] = (0x80 | (ch & 0x3F)) as u8;
                                    outpos += 3;
                                }
                            } else if outpos + 3 < text.len() {
                                text[outpos] = (0xF0 | (ch >> 18)) as u8;
                                text[outpos + 1] = (0x80 | ((ch >> 12) & 0x3F)) as u8;
                                text[outpos + 2] = (0x80 | ((ch >> 6) & 0x3F)) as u8;
                                text[outpos + 3] = (0x80 | (ch & 0x3F)) as u8;
                                outpos += 4;
                            }
                        }
                    }
                }
            }
        }

        outpos
    }

    pub fn is_eol(&self, pos: VTermPos) -> bool {
        for col in pos.col..self.cols {
            if let Some(cell) = self.get_cell_internal(pos.row, col)
                && cell.chars[0] != 0
            {
                return false;
            }
        }
        true
    }

    /// Set callbacks
    pub fn set_callbacks(&mut self, callbacks: *const VTermScreenCallbacks, user: *mut c_void) {
        self.callbacks = if callbacks.is_null() {
            None
        } else {
            Some(callbacks)
        };
        self.cbdata = user;
    }

    /// Get callback data
    pub fn get_cbdata(&self) -> *mut c_void {
        self.cbdata
    }

    /// Convert color to RGB
    pub fn convert_color_to_rgb(&self, color: &mut VTermColor) {
        if !self.state.is_null() {
            unsafe {
                (*self.state).convert_color_to_rgb(color);
            }
        }
    }

    #[inline]
    pub fn putglyph(&mut self, info: &crate::state::VTermGlyphInfo, pos: VTermPos) -> bool {
        let pen = self.pen;
        let width = info.width;
        let protected = info.protected_cell != 0;
        let dwl = info.dwl != 0;
        let dhl = info.dhl as u8;

        let mut damage_start_col = pos.col;
        let mut damage_end_col = (pos.col + width).min(self.cols);

        // If overwriting a continuation cell of an existing wide character,
        // clear the leading cell (and any intermediate continuation cells) to blank.
        let overwriting_cont = self
            .get_cell_internal(pos.row, pos.col)
            .is_some_and(|c| c.chars[0] == u32::MAX);
        if overwriting_cont && pos.col > 0 {
            let mut clear_col = pos.col - 1;
            loop {
                let is_cont = self
                    .get_cell_internal(pos.row, clear_col)
                    .is_some_and(|c| c.chars[0] == u32::MAX);
                if let Some(c) = self.get_cell_internal_mut(pos.row, clear_col) {
                    c.chars[0] = 0;
                }
                damage_start_col = clear_col;
                if !is_cont || clear_col == 0 {
                    break;
                }
                clear_col -= 1;
            }
        }

        if let Some(cell) = self.get_cell_internal_mut(pos.row, pos.col) {
            let mut i = 0;
            while i < VTERM_MAX_CHARS_PER_CELL {
                let ch = unsafe { *info.chars.add(i) };
                if ch == 0 {
                    break;
                }
                cell.chars[i] = ch;
                i += 1;
            }
            if i < VTERM_MAX_CHARS_PER_CELL {
                cell.chars[i] = 0;
            }

            let old_link = cell.pen.link();
            cell.pen = pen;
            match info.link {
                crate::state::VTermGlyphLink::Current => {}
                crate::state::VTermGlyphLink::Keep => cell.pen.set_link(old_link),
                crate::state::VTermGlyphLink::None => cell.pen.set_link(0),
            }
            cell.pen.set_protected_cell(protected);
            cell.pen.set_dwl(dwl);
            cell.pen.set_dhl(dhl);
        } else {
            return false;
        }

        for col_offset in 1..width {
            if let Some(cont_cell) = self.get_cell_internal_mut(pos.row, pos.col + col_offset) {
                cont_cell.chars[0] = u32::MAX;
            }
        }

        // If the newly written glyph was narrower than a previous wide character at this
        // position, clear any orphaned trailing continuation cells (`u32::MAX`) to blank.
        let mut trail_col = pos.col + width;
        while trail_col < self.cols {
            let is_cont = self
                .get_cell_internal(pos.row, trail_col)
                .is_some_and(|c| c.chars[0] == u32::MAX);
            if !is_cont {
                break;
            }
            if let Some(c) = self.get_cell_internal_mut(pos.row, trail_col) {
                c.chars[0] = 0;
            }
            trail_col += 1;
            damage_end_col = trail_col;
        }

        let rect = VTermRect {
            start_row: pos.row,
            end_row: pos.row + 1,
            start_col: damage_start_col,
            end_col: damage_end_col,
        };
        self.damage_rect(rect);

        true
    }

    /// Handle movecursor callback from state layer
    pub fn movecursor(&mut self, pos: VTermPos, oldpos: VTermPos, visible: bool) -> bool {
        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(movecursor) = (*callbacks).movecursor {
                    return movecursor(pos, oldpos, visible as c_int, self.cbdata) != 0;
                }
            }
        }
        false
    }

    /// Handle scrollrect callback from state layer
    pub fn scrollrect(&mut self, rect: VTermRect, downward: c_int, rightward: c_int) -> bool {
        // Emit scrollback push callbacks for upward scrolls from the top of the primary screen,
        // also above a bottom margin (e.g. a status line), like xterm does,
        // BEFORE scroll_rect_internal rotates/clears the evicted rows.
        if self.buffer_idx == 0
            && rect.start_row == 0
            && rect.start_col == 0
            && rect.end_col == self.cols
            && downward > 0
            && rightward == 0
        {
            if let Some(callbacks) = self.callbacks {
                let sb_pushline = unsafe { (*callbacks).sb_pushline };
                if let Some(pushline_fn) = sb_pushline {
                    let count = downward.min(rect.end_row);
                    let cols = self.cols as usize;
                    if cols <= 256 {
                        let mut stack_cells: [VTermScreenCell; 256] =
                            std::array::from_fn(|_| VTermScreenCell::default());
                        for row in 0..count {
                            for col in 0..self.cols {
                                let mut cell = VTermScreenCell::default();
                                self.get_cell(VTermPos { row, col }, &mut cell);
                                stack_cells[col as usize] = cell;
                            }
                            unsafe {
                                pushline_fn(self.cols, stack_cells.as_ptr(), self.cbdata);
                            }
                        }
                    } else {
                        let mut row_cells = vec![VTermScreenCell::default(); cols];
                        for row in 0..count {
                            for col in 0..self.cols {
                                let mut cell = VTermScreenCell::default();
                                self.get_cell(VTermPos { row, col }, &mut cell);
                                row_cells[col as usize] = cell;
                            }
                            unsafe {
                                pushline_fn(self.cols, row_cells.as_ptr(), self.cbdata);
                            }
                        }
                    }
                }
            }
        }

        if rightward != 0 || rect.start_col > 0 || rect.end_col < self.cols {
            self.blank_cut_characters(rect, rightward);
        }

        if self.damage_merge != VTermDamageSize::Scroll {
            // Perform internal scroll
            self.scroll_rect_internal(rect, downward, rightward);
            self.flush_damage();

            // Notify user callback
            if let Some(callbacks) = self.callbacks {
                unsafe {
                    if let Some(moverect) = (*callbacks).moverect {
                        let dest = VTermRect {
                            start_row: rect.start_row,
                            end_row: rect.end_row - downward.abs(),
                            start_col: rect.start_col,
                            end_col: rect.end_col - rightward.abs(),
                        };
                        let src = VTermRect {
                            start_row: rect.start_row + downward.max(0),
                            end_row: rect.end_row - (-downward).max(0),
                            start_col: rect.start_col + rightward.max(0),
                            end_col: rect.end_col - (-rightward).max(0),
                        };
                        moverect(dest, src, self.cbdata);
                    }
                }
            }

            // Damage the erased area
            if downward != 0 || rightward != 0 {
                self.damage_rect(rect);
            }

            return true;
        }

        // SCROLL damage mode - defer the scroll
        if self.pending_scrollrect.is_valid() && !self.pending_scrollrect.equals(&rect) {
            self.flush_damage();
        }

        if !self.pending_scrollrect.is_valid() {
            self.pending_scrollrect = rect;
            self.pending_scroll_downward = downward;
            self.pending_scroll_rightward = rightward;
        } else if self.pending_scrollrect.equals(&rect) {
            self.pending_scroll_downward += downward;
            self.pending_scroll_rightward += rightward;
        }

        // Perform internal scroll
        self.scroll_rect_internal(rect, downward, rightward);

        true
    }

    pub fn erase(&mut self, rect: VTermRect, selective: bool) -> bool {
        let erase_pen = self.pen.blank();

        let start_row = rect.start_row.max(0) as usize;
        let end_row = rect.end_row.min(self.rows) as usize;
        let start_col = rect.start_col.max(0) as usize;
        let end_col = rect.end_col.min(self.cols) as usize;

        if start_row >= end_row || start_col >= end_col {
            return true;
        }

        let is_full_width = start_col == 0 && end_col == self.cols as usize;

        if let Some(buffer) = self.buffers[self.buffer_idx].as_mut() {
            if selective {
                for row in start_row..end_row {
                    // Wide characters go or stay as a whole, as their first cell says.
                    let is_rest = |buffer: &ScreenBuffer, col: usize| {
                        col < self.cols as usize && buffer.get(row, col).chars[0] == u32::MAX
                    };
                    let mut col = start_col;
                    while col > 0 && is_rest(buffer, col) {
                        col -= 1;
                    }
                    while col < end_col {
                        let mut next = col + 1;
                        while is_rest(buffer, next) {
                            next += 1;
                        }
                        let erased = !buffer.get(row, col).pen.protected_cell();
                        for col in (col..next).filter(|_| erased) {
                            let cell = buffer.get_mut(row, col);
                            cell.chars[0] = 0;
                            if (start_col..end_col).contains(&col) {
                                cell.pen = erase_pen;
                            }
                        }
                        col = next;
                    }
                }
            } else if is_full_width {
                for row in start_row..end_row {
                    buffer.clear_row(row, &erase_pen);
                }
            } else {
                for row in start_row..end_row {
                    // Clear leading half of a wide char split at start_col
                    if start_col > 0 && buffer.get(row, start_col).chars[0] == u32::MAX {
                        let mut c = start_col - 1;
                        loop {
                            let is_cont = buffer.get(row, c).chars[0] == u32::MAX;
                            buffer.get_mut(row, c).chars[0] = 0;
                            if !is_cont || c == 0 {
                                break;
                            }
                            c -= 1;
                        }
                    }
                    buffer.clear_row_range(row, start_col, end_col, &erase_pen);
                    // Clear orphaned trailing continuation cells after end_col
                    let mut c = end_col;
                    while c < self.cols as usize && buffer.get(row, c).chars[0] == u32::MAX {
                        buffer.get_mut(row, c).chars[0] = 0;
                        c += 1;
                    }
                }
            }
        }

        self.damage_rect(rect);
        true
    }

    pub fn setpenattr(
        &mut self,
        attr: crate::pen::VTermAttr,
        val: &crate::state::VTermValue,
    ) -> bool {
        unsafe {
            match attr {
                crate::pen::VTermAttr::Bold => self.pen.set_bold(val.boolean != 0),
                crate::pen::VTermAttr::Underline => self.pen.set_underline(val.number as u8),
                crate::pen::VTermAttr::Italic => self.pen.set_italic(val.boolean != 0),
                crate::pen::VTermAttr::Blink => self.pen.set_blink(val.boolean != 0),
                crate::pen::VTermAttr::Reverse => self.pen.set_reverse(val.boolean != 0),
                crate::pen::VTermAttr::Conceal => self.pen.set_conceal(val.boolean != 0),
                crate::pen::VTermAttr::Strike => self.pen.set_strike(val.boolean != 0),
                crate::pen::VTermAttr::Overline => self.pen.set_overline(val.boolean != 0),
                crate::pen::VTermAttr::Font => self.pen.set_font(val.number as u8),
                crate::pen::VTermAttr::Foreground => self.pen.fg = val.color,
                crate::pen::VTermAttr::Background => self.pen.bg = val.color,
                crate::pen::VTermAttr::UnderlineColor => self.pen.underline_color = val.color,
                crate::pen::VTermAttr::Small => self.pen.set_small(val.boolean != 0),
                crate::pen::VTermAttr::Baseline => self.pen.set_baseline(val.number as u8),
            }
        }
        true
    }

    /// Handle settermprop callback from state layer
    pub fn settermprop(&mut self, prop: VTermProp, val: &crate::state::VTermValue) -> bool {
        unsafe {
            match prop {
                VTermProp::AltScreen => {
                    let enable = val.boolean != 0;
                    if enable && self.buffers[BUFIDX_ALTSCREEN].is_none() {
                        return false;
                    }
                    self.buffer_idx = if enable {
                        BUFIDX_ALTSCREEN
                    } else {
                        BUFIDX_PRIMARY
                    };
                    if !enable {
                        self.damage_screen();
                    }
                }
                VTermProp::Reverse => {
                    self.global_reverse = val.boolean != 0;
                    self.damage_screen();
                }
                _ => {}
            }
        }

        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(settermprop) = (*callbacks).settermprop {
                    return settermprop(prop, val as *const _ as *mut _, self.cbdata) != 0;
                }
            }
        }
        true
    }

    /// Handle bell callback from state layer
    pub fn bell(&mut self) -> bool {
        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(bell) = (*callbacks).bell {
                    return bell(self.cbdata) != 0;
                }
            }
        }
        false
    }

    /// Rewrap the primary screen for its new size. FIELDS holds the cursor of
    /// that screen and its line information for the old and the new rows.
    fn reflow_primary(
        &mut self,
        new_rows: c_int,
        new_cols: c_int,
        fields: &mut crate::state::VTermStateFields,
    ) {
        let lineinfo = fields.lineinfos[BUFIDX_PRIMARY];
        let Some(buffer) = self.buffers[BUFIDX_PRIMARY].as_ref() else {
            return;
        };
        if lineinfo.is_null() {
            return;
        }
        let (new_rows, new_cols) = (new_rows as usize, new_cols as usize);
        // Safety: the state layer passes as many lines as both sizes need.
        let lines = unsafe { std::slice::from_raw_parts_mut(lineinfo, buffer.rows.max(new_rows)) };
        let continues: Vec<bool> = lines[..buffer.rows]
            .iter()
            .map(|line| line.continuation != 0)
            .collect();
        let cursor = (fields.pos.row.max(0) as usize, fields.pos.col.max(0) as usize);
        let mut new = reflow::reflow(buffer, &continues, cursor, &[], new_rows, new_cols);

        // Rows that were free before stay free, as after the screen was cleared.
        while new.full && new.rows.len() < new_rows {
            let lines = self.pop_lines(new_rows - new.rows.len(), new_cols);
            if lines.is_empty() {
                break;
            }
            // A line that the old width cut in parts may not fill its rows. Joining
            // the parts can make room for another line.
            let mut joined = ScreenBuffer::new(lines.len() + new.rows.len(), new_cols);
            let rows = lines.iter().map(|line| &line.cells).chain(&new.rows);
            for (index, row) in rows.enumerate() {
                joined.get_row_mut(index).copy_from_slice(row);
            }
            let continues: Vec<bool> = (lines.iter().map(|line| line.continues))
                .chain(new.continues)
                .collect();
            let lengths: Vec<usize> = lines.iter().map(|line| line.len).collect();
            let cursor = (new.cursor.0 + lines.len(), new.cursor.1);
            new = reflow::reflow(&joined, &continues, cursor, &lengths, new_rows, new_cols);
        }

        let pushline = self
            .callbacks
            .and_then(|callbacks| unsafe { (*callbacks).sb_pushline });
        if let Some(pushline) = pushline {
            let mut cells = vec![VTermScreenCell::default(); new_cols];
            for (index, row) in new.rows[..new.top].iter().enumerate() {
                for (col, cell) in cells.iter_mut().enumerate() {
                    self.export_cell(&row[col], row.get(col + 1), cell);
                }
                // As after scrolling, the first line tells whether it goes on.
                lines[0].continuation = u8::from(new.continues[index + 1]);
                unsafe { pushline(new_cols as c_int, cells.as_ptr(), self.cbdata) };
            }
        }

        let mut buffer = ScreenBuffer::new(new_rows, new_cols);
        lines.fill(crate::state::VTermLineInfo::default());
        for (index, row) in new.rows[new.top..].iter().take(new_rows).enumerate() {
            buffer.get_row_mut(index).copy_from_slice(row);
            lines[index].continuation = u8::from(new.continues[new.top + index]);
        }
        self.buffers[BUFIDX_PRIMARY] = Some(buffer);
        fields.pos.row = (new.cursor.0 - new.top) as c_int;
        fields.pos.col = new.cursor.1 as c_int;
        fields.reflowed = 1;
    }

    pub fn resize_internal(
        &mut self,
        new_rows: c_int,
        new_cols: c_int,
        fields: Option<&mut crate::state::VTermStateFields>,
    ) -> bool {
        if new_rows == self.rows && new_cols == self.cols {
            return true;
        }

        if let Some(fields) = fields.filter(|_| self.reflow) {
            self.reflow_primary(new_rows, new_cols, fields);
        }
        if let Some(ref mut buffer) = self.buffers[BUFIDX_PRIMARY] {
            buffer.resize(new_rows as usize, new_cols as usize);
        }

        if let Some(ref mut buffer) = self.buffers[BUFIDX_ALTSCREEN] {
            buffer.resize(new_rows as usize, new_cols as usize);
        }

        self.rows = new_rows;
        self.cols = new_cols;
        self.sb_buffer = vec![VTermScreenCell::default(); new_cols as usize];

        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(resize) = (*callbacks).resize {
                    resize(new_rows, new_cols, self.cbdata);
                }
            }
        }

        true
    }
}

// ============================================================================
// State Callbacks for Screen Layer
// ============================================================================

unsafe extern "C" fn screen_putglyph(
    info: *mut crate::state::VTermGlyphInfo,
    pos: VTermPos,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let screen = &mut *(user as *mut VTermScreen);
        screen.putglyph(&*info, pos) as c_int
    }
}

unsafe extern "C" fn screen_movecursor(
    pos: VTermPos,
    oldpos: VTermPos,
    visible: c_int,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let screen = &mut *(user as *mut VTermScreen);
        screen.movecursor(pos, oldpos, visible != 0) as c_int
    }
}

unsafe extern "C" fn screen_scrollrect(
    rect: VTermRect,
    downward: c_int,
    rightward: c_int,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let screen = &mut *(user as *mut VTermScreen);
        screen.scrollrect(rect, downward, rightward) as c_int
    }
}

unsafe extern "C" fn screen_erase(rect: VTermRect, selective: c_int, user: *mut c_void) -> c_int {
    unsafe {
        let screen = &mut *(user as *mut VTermScreen);
        screen.erase(rect, selective != 0) as c_int
    }
}

unsafe extern "C" fn screen_setpenattr(
    attr: crate::pen::VTermAttr,
    val: *mut crate::state::VTermValue,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let screen = &mut *(user as *mut VTermScreen);
        screen.setpenattr(attr, &*val) as c_int
    }
}

unsafe extern "C" fn screen_settermprop(
    prop: VTermProp,
    val: *mut crate::state::VTermValue,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let screen = &mut *(user as *mut VTermScreen);
        screen.settermprop(prop, &*val) as c_int
    }
}

unsafe extern "C" fn screen_bell(user: *mut c_void) -> c_int {
    unsafe {
        let screen = &mut *(user as *mut VTermScreen);
        screen.bell() as c_int
    }
}

unsafe extern "C" fn screen_resize(
    rows: c_int,
    cols: c_int,
    fields: *mut crate::state::VTermStateFields,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let screen = &mut *(user as *mut VTermScreen);
        screen.resize_internal(rows, cols, fields.as_mut()) as c_int
    }
}

/// State callbacks that the screen registers with the state layer
static SCREEN_STATE_CALLBACKS: crate::state::VTermStateCallbacks =
    crate::state::VTermStateCallbacks {
        putglyph: Some(screen_putglyph),
        movecursor: Some(screen_movecursor),
        scrollrect: Some(screen_scrollrect),
        moverect: None,
        erase: Some(screen_erase),
        initpen: None,
        setpenattr: Some(screen_setpenattr),
        settermprop: Some(screen_settermprop),
        bell: Some(screen_bell),
        resize: Some(screen_resize),
        setlineinfo: None,
        sb_clear: None,
    };

// ============================================================================
// FFI Functions
// ============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn vterm_obtain_screen(vt: *mut VTerm) -> *mut VTermScreen {
    if vt.is_null() {
        return ptr::null_mut();
    }

    unsafe {
        let vt_ref = &mut *vt;

        if let Some(ref mut screen) = vt_ref.screen {
            return screen.as_mut() as *mut VTermScreen;
        }

        let state = crate::state::vterm_obtain_state(vt);
        if state.is_null() {
            return ptr::null_mut();
        }

        let screen = Box::new(VTermScreen::new(vt, state, vt_ref.rows, vt_ref.cols));
        vt_ref.screen = Some(screen);

        if let Some(ref mut screen) = vt_ref.screen {
            let screen_ptr = screen.as_mut() as *mut VTermScreen;

            crate::state::vterm_state_set_callbacks(
                state,
                &SCREEN_STATE_CALLBACKS as *const _,
                screen_ptr as *mut c_void,
            );

            screen_ptr
        } else {
            ptr::null_mut()
        }
    }
}

/// Reset the screen
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_reset(screen: *mut VTermScreen, hard: c_int) {
    if screen.is_null() {
        return;
    }
    unsafe {
        (*screen).reset(hard != 0);
    }
}

/// Set screen callbacks
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_set_callbacks(
    screen: *mut VTermScreen,
    callbacks: *const VTermScreenCallbacks,
    user: *mut c_void,
) {
    if screen.is_null() {
        return;
    }
    unsafe {
        (*screen).set_callbacks(callbacks, user);
    }
}

/// Get callback data
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_get_cbdata(screen: *mut VTermScreen) -> *mut c_void {
    if screen.is_null() {
        return ptr::null_mut();
    }
    unsafe { (*screen).get_cbdata() }
}

/// Set unrecognized fallbacks
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_set_unrecognised_fallbacks(
    screen: *mut VTermScreen,
    fallbacks: *const VTermStateFallbacks,
    user: *mut c_void,
) {
    if screen.is_null() {
        return;
    }
    unsafe {
        if !(*screen).state.is_null() {
            crate::state::vterm_state_set_unrecognised_fallbacks((*screen).state, fallbacks, user);
        }
    }
}

/// Get unrecognized fallback data
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_get_unrecognised_fbdata(screen: *mut VTermScreen) -> *mut c_void {
    if screen.is_null() {
        return ptr::null_mut();
    }
    unsafe {
        if !(*screen).state.is_null() {
            crate::state::vterm_state_get_unrecognised_fbdata((*screen).state)
        } else {
            ptr::null_mut()
        }
    }
}

/// Enable altscreen
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_enable_altscreen(screen: *mut VTermScreen, altscreen: c_int) {
    if screen.is_null() {
        return;
    }
    unsafe {
        (*screen).enable_altscreen(altscreen != 0);
    }
}

/// The largest number of a link.
pub const VTERM_MAX_LINK: u16 = (1 << 11) - 1;

/// Give the text that is written from now on the link LINK, at most
/// `VTERM_MAX_LINK`, or none with 0. What the numbers mean is up to the caller.
pub fn vterm_screen_set_link(screen: *mut VTermScreen, link: u16) {
    if screen.is_null() {
        return;
    }
    // SAFETY: the caller passes a screen that exists.
    unsafe { (*screen).pen.set_link(link.min(VTERM_MAX_LINK)) };
}

/// The link of the cell at POS, or 0.
pub fn vterm_screen_get_link(screen: *const VTermScreen, pos: VTermPos) -> u16 {
    if screen.is_null() {
        return 0;
    }
    // SAFETY: the caller passes a screen that exists.
    let screen = unsafe { &*screen };
    screen.get_cell_internal(pos.row, pos.col).map_or(0, |cell| cell.pen.link())
}

/// Enable reflow
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_enable_reflow(screen: *mut VTermScreen, reflow: bool) {
    if screen.is_null() {
        return;
    }
    unsafe {
        (*screen).enable_reflow(reflow);
    }
}

/// Flush damage
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_flush_damage(screen: *mut VTermScreen) {
    if screen.is_null() {
        return;
    }
    unsafe {
        (*screen).flush_damage();
    }
}

/// Set damage merge mode
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_set_damage_merge(screen: *mut VTermScreen, size: VTermDamageSize) {
    if screen.is_null() {
        return;
    }
    unsafe {
        (*screen).set_damage_merge(size);
    }
}

/// Get cell
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_get_cell(
    screen: *const VTermScreen,
    pos: VTermPos,
    cell: *mut VTermScreenCell,
) -> c_int {
    if screen.is_null() || cell.is_null() {
        return 0;
    }
    unsafe { (*screen).get_cell(pos, &mut *cell) as c_int }
}

/// Get characters from rectangle
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_get_chars(
    screen: *const VTermScreen,
    chars: *mut u32,
    len: usize,
    rect: VTermRect,
) -> usize {
    if screen.is_null() || chars.is_null() || len == 0 {
        return 0;
    }
    unsafe {
        let slice = std::slice::from_raw_parts_mut(chars, len);
        (*screen).get_chars(slice, rect)
    }
}

/// Get text from rectangle
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_get_text(
    screen: *const VTermScreen,
    str_: *mut c_char,
    len: usize,
    rect: VTermRect,
) -> usize {
    if screen.is_null() || str_.is_null() || len == 0 {
        return 0;
    }
    unsafe {
        let slice = std::slice::from_raw_parts_mut(str_ as *mut u8, len);
        (*screen).get_text(slice, rect)
    }
}

/// Check if position is at end of line
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_is_eol(screen: *const VTermScreen, pos: VTermPos) -> c_int {
    if screen.is_null() {
        return 0;
    }
    unsafe { (*screen).is_eol(pos) as c_int }
}

/// Convert color to RGB
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_convert_color_to_rgb(
    screen: *const VTermScreen,
    col: *mut VTermColor,
) {
    if screen.is_null() || col.is_null() {
        return;
    }
    unsafe {
        (*screen).convert_color_to_rgb(&mut *col);
    }
}

/// Set default colors
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_set_default_colors(
    screen: *mut VTermScreen,
    default_fg: *const VTermColor,
    default_bg: *const VTermColor,
) {
    if screen.is_null() {
        return;
    }
    unsafe {
        let screen_ref = &mut *screen;

        // Update state default colors
        if !screen_ref.state.is_null() {
            crate::state::vterm_state_set_default_colors(screen_ref.state, default_fg, default_bg);
        }

        // Update pen
        if !default_fg.is_null() {
            screen_ref.pen.fg = *default_fg;
        }
        if !default_bg.is_null() {
            screen_ref.pen.bg = *default_bg;
        }
    }
}

/// Get attrs extent (stub)
#[unsafe(no_mangle)]
pub extern "C" fn vterm_screen_get_attrs_extent(
    _screen: *const VTermScreen,
    _extent: *mut VTermRect,
    _pos: VTermPos,
    _attrs: VTermAttrMask,
) -> c_int {
    // TODO: Implement attrs extent calculation
    0
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_screen_cell_attrs() {
        let mut attrs = VTermScreenCellAttrs::default();

        attrs.set_bold(true);
        assert!(attrs.bold());

        attrs.set_underline(2);
        assert_eq!(attrs.underline(), 2);

        attrs.set_italic(true);
        assert!(attrs.italic());

        attrs.set_font(5);
        assert_eq!(attrs.font(), 5);
    }

    #[test]
    fn test_vterm_rect_invalid() {
        let rect = VTermRect::invalid();
        assert!(!rect.is_valid());

        let valid = VTermRect {
            start_row: 0,
            end_row: 10,
            start_col: 0,
            end_col: 80,
        };
        assert!(valid.is_valid());
    }

    #[test]
    fn test_vterm_rect_expand() {
        let mut rect = VTermRect {
            start_row: 5,
            end_row: 10,
            start_col: 10,
            end_col: 20,
        };

        let other = VTermRect {
            start_row: 3,
            end_row: 15,
            start_col: 5,
            end_col: 25,
        };

        rect.expand(&other);

        assert_eq!(rect.start_row, 3);
        assert_eq!(rect.end_row, 15);
        assert_eq!(rect.start_col, 5);
        assert_eq!(rect.end_col, 25);
    }

    #[test]
    fn test_screen_new() {
        let screen = VTermScreen::new(ptr::null_mut(), ptr::null_mut(), 24, 80);
        assert_eq!(screen.rows, 24);
        assert_eq!(screen.cols, 80);
        assert!(screen.buffers[BUFIDX_PRIMARY].is_some());
        assert!(screen.buffers[BUFIDX_ALTSCREEN].is_none());
    }

    #[test]
    fn test_screen_enable_altscreen() {
        let mut screen = VTermScreen::new(ptr::null_mut(), ptr::null_mut(), 24, 80);

        // enable_altscreen only allocates the buffer, doesn't switch to it
        screen.enable_altscreen(true);
        assert!(screen.buffers[BUFIDX_ALTSCREEN].is_some());
        assert_eq!(screen.buffer_idx, BUFIDX_PRIMARY);
    }

    #[test]
    fn test_altscreen_switching_via_ffi() {
        use crate::parser::vterm_input_write;
        use crate::vterm::{vterm_free, vterm_new};

        unsafe {
            let vt = vterm_new(24, 80);
            assert!(!vt.is_null());

            let screen = vterm_obtain_screen(vt);
            assert!(!screen.is_null());

            vterm_screen_enable_altscreen(screen, 1);
            vterm_screen_reset(screen, 1);

            let pos0 = VTermPos { row: 0, col: 0 };
            let pos7 = VTermPos { row: 0, col: 7 };
            let mut cell = VTermScreenCell::default();

            vterm_input_write(vt, b"Primary".as_ptr() as *const std::os::raw::c_char, 7);
            vterm_screen_get_cell(screen, pos0, &mut cell);
            assert_eq!(cell.chars[0], b'P' as u32);

            vterm_input_write(vt, b"\x1b[?1049h".as_ptr() as *const std::os::raw::c_char, 8);
            vterm_screen_get_cell(screen, pos0, &mut cell);
            assert_eq!(cell.chars[0], 0);

            vterm_input_write(vt, b"Alt".as_ptr() as *const std::os::raw::c_char, 3);
            vterm_screen_get_cell(screen, pos7, &mut cell);
            assert_eq!(cell.chars[0], b'A' as u32);

            vterm_input_write(vt, b"\x1b[?1049l".as_ptr() as *const std::os::raw::c_char, 8);
            vterm_screen_get_cell(screen, pos0, &mut cell);
            assert_eq!(cell.chars[0], b'P' as u32);

            vterm_free(vt);
        }
    }

    #[test]
    fn test_screen_damage_merge() {
        let mut screen = VTermScreen::new(ptr::null_mut(), ptr::null_mut(), 24, 80);

        screen.set_damage_merge(VTermDamageSize::Row);
        assert_eq!(screen.damage_merge, VTermDamageSize::Row);

        screen.set_damage_merge(VTermDamageSize::Screen);
        assert_eq!(screen.damage_merge, VTermDamageSize::Screen);
    }

    #[test]
    fn test_ffi_null_safety() {
        unsafe {
            assert!(vterm_obtain_screen(ptr::null_mut()).is_null());
            vterm_screen_reset(ptr::null_mut(), 1);
            vterm_screen_set_callbacks(ptr::null_mut(), ptr::null(), ptr::null_mut());
            assert!(vterm_screen_get_cbdata(ptr::null_mut()).is_null());
            vterm_screen_enable_altscreen(ptr::null_mut(), 1);
            vterm_screen_enable_reflow(ptr::null_mut(), true);
            vterm_screen_flush_damage(ptr::null_mut());
            assert_eq!(
                vterm_screen_get_cell(ptr::null(), VTermPos::default(), ptr::null_mut()),
                0
            );
            assert_eq!(
                vterm_screen_get_chars(ptr::null(), ptr::null_mut(), 0, VTermRect::default()),
                0
            );
            assert_eq!(
                vterm_screen_get_text(ptr::null(), ptr::null_mut(), 0, VTermRect::default()),
                0
            );
            assert_eq!(vterm_screen_is_eol(ptr::null(), VTermPos::default()), 0);
        }
    }

    #[test]
    fn test_screen_buffer_scroll_up() {
        let mut buffer = ScreenBuffer::new(5, 10);
        
        // Write distinct values to each row
        for row in 0..5 {
            buffer.get_mut(row, 0).chars[0] = (row as u32) + 'A' as u32;
        }
        
        // Verify initial state: A, B, C, D, E
        assert_eq!(buffer.get(0, 0).chars[0], 'A' as u32);
        assert_eq!(buffer.get(4, 0).chars[0], 'E' as u32);
        
        // Scroll up by 2: B, C, D, E, A (A gets rotated to bottom)
        buffer.scroll_up(0, 5, 2);
        
        assert_eq!(buffer.get(0, 0).chars[0], 'C' as u32);
        assert_eq!(buffer.get(1, 0).chars[0], 'D' as u32);
        assert_eq!(buffer.get(2, 0).chars[0], 'E' as u32);
        // Rows 3,4 now point to old rows 0,1 (A, B) - would be cleared in real use
        assert_eq!(buffer.get(3, 0).chars[0], 'A' as u32);
        assert_eq!(buffer.get(4, 0).chars[0], 'B' as u32);
    }

    #[test]
    fn test_screen_buffer_scroll_down() {
        let mut buffer = ScreenBuffer::new(5, 10);
        
        for row in 0..5 {
            buffer.get_mut(row, 0).chars[0] = (row as u32) + 'A' as u32;
        }
        
        // Scroll down by 1: E, A, B, C, D
        buffer.scroll_down(0, 5, 1);
        
        assert_eq!(buffer.get(0, 0).chars[0], 'E' as u32);
        assert_eq!(buffer.get(1, 0).chars[0], 'A' as u32);
        assert_eq!(buffer.get(4, 0).chars[0], 'D' as u32);
    }

    #[test]
    fn test_screen_buffer_partial_scroll() {
        let mut buffer = ScreenBuffer::new(5, 10);
        
        for row in 0..5 {
            buffer.get_mut(row, 0).chars[0] = (row as u32) + 'A' as u32;
        }
        
        // Scroll only rows 1-4 up by 1: A, C, D, E, B
        buffer.scroll_up(1, 4, 1);
        
        assert_eq!(buffer.get(0, 0).chars[0], 'A' as u32); // unchanged
        assert_eq!(buffer.get(1, 0).chars[0], 'C' as u32);
        assert_eq!(buffer.get(2, 0).chars[0], 'D' as u32);
        assert_eq!(buffer.get(3, 0).chars[0], 'B' as u32); // rotated
        assert_eq!(buffer.get(4, 0).chars[0], 'E' as u32); // unchanged
    }

    #[test]
    fn test_screen_buffer_resize() {
        let mut buffer = ScreenBuffer::new(3, 4);
        
        buffer.get_mut(0, 0).chars[0] = 'X' as u32;
        buffer.get_mut(2, 3).chars[0] = 'Y' as u32;
        
        buffer.resize(5, 6);
        
        assert_eq!(buffer.rows, 5);
        assert_eq!(buffer.cols, 6);
        assert_eq!(buffer.get(0, 0).chars[0], 'X' as u32);
        // (2,3) should be preserved
        assert_eq!(buffer.get(2, 3).chars[0], 'Y' as u32);
        // New cells should be default
        assert_eq!(buffer.get(4, 5).chars[0], 0);
    }

    #[test]
    fn test_screen_pen_bitfield() {
        let mut pen = ScreenPen::default();
        
        pen.set_bold(true);
        assert!(pen.bold());
        
        pen.set_underline(3);
        assert_eq!(pen.underline(), 3);
        
        pen.set_italic(true);
        assert!(pen.italic());
        
        pen.set_font(10);
        assert_eq!(pen.font(), 10);
        
        pen.set_protected_cell(true);
        assert!(pen.protected_cell());
        
        pen.set_dwl(true);
        assert!(pen.dwl());
        
        pen.set_dhl(2);
        assert_eq!(pen.dhl(), 2);
        
        assert!(pen.bold());
        assert_eq!(pen.underline(), 3);
        assert!(pen.italic());
    }

    #[test]
    fn test_screen_buffer_clear_row_bulk() {
        let mut buffer = ScreenBuffer::new(3, 10);
        
        for col in 0..10 {
            buffer.get_mut(1, col).chars[0] = 'X' as u32;
        }
        
        let pen = ScreenPen::default();
        buffer.clear_row(1, &pen);
        
        for col in 0..10 {
            assert_eq!(buffer.get(1, col).chars[0], 0);
        }
    }

    #[test]
    fn test_screen_buffer_clear_row_range_bulk() {
        let mut buffer = ScreenBuffer::new(3, 10);
        
        for col in 0..10 {
            buffer.get_mut(1, col).chars[0] = 'X' as u32;
        }
        
        let pen = ScreenPen::default();
        buffer.clear_row_range(1, 3, 7, &pen);
        
        assert_eq!(buffer.get(1, 2).chars[0], 'X' as u32);
        assert_eq!(buffer.get(1, 3).chars[0], 0);
        assert_eq!(buffer.get(1, 6).chars[0], 0);
        assert_eq!(buffer.get(1, 7).chars[0], 'X' as u32);
    }

    #[test]
    fn test_screen_cell_is_copy() {
        let cell = ScreenCell::default();
        let cell2 = cell;
        assert_eq!(cell.chars[0], cell2.chars[0]);
    }
}
