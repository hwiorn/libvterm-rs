//! CSI, OSC, and DCS sequence handlers for the state layer

use std::os::raw::c_int;

use crate::types::{VTermPos, VTermRect};
use crate::vterm::{CSI_ARG_MASK, CSI_ARG_MISSING};

use super::{MouseProtocol, SavedState, VTermGlyphInfo, VTermLineInfo, VTermProp, VTermState, VTermValue};

// ============================================================================
// Helper macros/functions
// ============================================================================

/// Get CSI argument value, masking off the MORE flag
#[inline]
pub fn csi_arg(arg: i64) -> i64 {
    arg & (CSI_ARG_MASK as i64)
}

/// Check if CSI argument is missing
#[inline]
pub fn csi_arg_is_missing(arg: i64) -> bool {
    csi_arg(arg) == CSI_ARG_MISSING
}

/// Get CSI argument or default value
#[inline]
pub fn csi_arg_or(arg: i64, default: i64) -> i64 {
    if csi_arg_is_missing(arg) {
        default
    } else {
        csi_arg(arg)
    }
}

/// Get CSI argument count (treat 0 or missing as 1)
#[inline]
pub fn csi_arg_count(arg: i64) -> i64 {
    let val = csi_arg(arg);
    if val == CSI_ARG_MISSING || val == 0 {
        1
    } else {
        val
    }
}

// ============================================================================
// Line info constants
// ============================================================================

const DWL_OFF: i32 = 0;
const DWL_ON: i32 = 1;
const DHL_OFF: i32 = 0;
const DHL_TOP: i32 = 1;
const DHL_BOTTOM: i32 = 2;

// ============================================================================
// VTermState handler methods
// ============================================================================

/// SIMD-accelerated scanner for contiguous printable ASCII bytes (`0x20..=0x7E`).
/// Uses ARM64 NEON (16 bytes/iter), x86_64 SSE2 (16 bytes/iter), or 8-byte SWAR fallback.
#[inline]
fn scan_ascii_printable_simd(bytes: &[u8]) -> usize {
    let len = bytes.len();
    let mut i = 0usize;

    #[cfg(target_arch = "aarch64")]
    unsafe {
        use std::arch::aarch64::*;
        let lo = vdupq_n_u8(0x20);
        let hi = vdupq_n_u8(0x7e);
        while i + 16 <= len {
            let v = vld1q_u8(bytes.as_ptr().add(i));
            let ge_lo = vcgeq_u8(v, lo);
            let le_hi = vcleq_u8(v, hi);
            let ok = vandq_u8(ge_lo, le_hi);
            // If all 16 lanes are 0xFF, vminvq_u8(ok) == 0xFF
            if vminvq_u8(ok) == 0xff {
                i += 16;
            } else {
                break;
            }
        }
    }

    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::*;
        // Printable ASCII 0x20..=0x7E: (b ^ 0x80) in signed i8 is in [-96..-2]
        // Equivalently: signed compare after bias: (b - 0x20) < 0x5F unsigned
        let bias = _mm_set1_epi8(-128i8);
        let lo_adj = _mm_set1_epi8((0x20u8.wrapping_sub(128)) as i8);
        let hi_adj = _mm_set1_epi8((0x7eu8.wrapping_sub(128)) as i8);
        while i + 16 <= len {
            let v = _mm_loadu_si128(bytes.as_ptr().add(i) as *const __m128i);
            let v_adj = _mm_add_epi8(v, bias);
            let lt_lo = _mm_cmplt_epi8(v_adj, lo_adj);
            let gt_hi = _mm_cmpgt_epi8(v_adj, hi_adj);
            let bad = _mm_or_si128(lt_lo, gt_hi);
            if _mm_movemask_epi8(bad) == 0 {
                i += 16;
            } else {
                break;
            }
        }
    }

    while i < len {
        let b = bytes[i];
        if b < 0x20 || b >= 0x7f {
            break;
        }
        i += 1;
    }
    i
}

/// The SGR parameter of a color; the first 16 have one of their own from `base` on
fn sgr_color(color: &crate::color::VTermColor, base: Option<u32>, extended: u32) -> Option<String> {
    if let Some((r, g, b)) = color.get_rgb() {
        return Some(format!("{extended}:2::{r}:{g}:{b}"));
    }
    if !color.is_indexed() {
        return None;
    }
    let index = u32::from(unsafe { color.indexed.idx });
    Some(match (base, index) {
        (Some(base), 0..=7) => (base + index).to_string(),
        (Some(base), 8..=15) => (base + 60 + index - 8).to_string(),
        _ => format!("{extended}:5:{index}"),
    })
}

impl VTermState {
    // ========================================================================
    // Internal helper methods
    // ========================================================================

    /// Check if cursor is within the scroll region
    #[inline]
    pub fn is_cursor_in_scrollregion(&self) -> bool {
        if self.pos.row < self.scrollregion_top || self.pos.row >= self.scrollregion_bottom() {
            return false;
        }
        if self.pos.col < self.scrollregion_left() || self.pos.col >= self.scrollregion_right() {
            return false;
        }
        true
    }

    /// Set a column tab stop
    pub fn set_col_tabstop(&mut self, col: c_int) {
        if col >= 0 && (col as usize) < self.cols as usize {
            let byte_idx = (col / 8) as usize;
            let bit_mask = 1u8 << (col & 7);
            if byte_idx < self.tabstops.len() {
                self.tabstops[byte_idx] |= bit_mask;
            }
        }
    }

    /// Clear a column tab stop
    pub fn clear_col_tabstop(&mut self, col: c_int) {
        if col >= 0 && (col as usize) < self.cols as usize {
            let byte_idx = (col / 8) as usize;
            let bit_mask = 1u8 << (col & 7);
            if byte_idx < self.tabstops.len() {
                self.tabstops[byte_idx] &= !bit_mask;
            }
        }
    }

    /// Check if column is a tab stop
    pub fn is_col_tabstop(&self, col: c_int) -> bool {
        if col >= 0 && (col as usize) < self.cols as usize {
            let byte_idx = (col / 8) as usize;
            let bit_mask = 1u8 << (col & 7);
            if byte_idx < self.tabstops.len() {
                return (self.tabstops[byte_idx] & bit_mask) != 0;
            }
        }
        false
    }

    /// Move to next/previous tab stop
    pub fn tab(&mut self, mut count: c_int, direction: c_int) {
        while count > 0 {
            if direction > 0 {
                if self.pos.col >= self.this_row_width() - 1 {
                    return;
                }
                self.pos.col += 1;
            } else if direction < 0 {
                if self.pos.col < 1 {
                    return;
                }
                self.pos.col -= 1;
            }

            if self.is_col_tabstop(self.pos.col) {
                count -= 1;
            }
        }
    }

    /// Perform a linefeed operation
    #[inline]
    pub fn linefeed(&mut self) {
        if self.pos.row == self.scrollregion_bottom() - 1 {
            let rect = VTermRect {
                start_row: self.scrollregion_top,
                end_row: self.scrollregion_bottom(),
                start_col: self.scrollregion_left(),
                end_col: self.scrollregion_right(),
            };
            self.scroll(rect, 1, 0);
        } else if self.pos.row < self.rows - 1 {
            self.pos.row += 1;
        }
    }

    /// Go to the next line because the text does not fit in this one
    fn wrap(&mut self) {
        let row = self.pos.row;
        self.wrapping = true;
        self.linefeed();
        self.wrapping = false;
        self.pos.col = 0;
        self.at_phantom = false;
        let new_row = self.pos.row;
        if new_row != row
            && let Some(line) = self.lineinfo_mut().and_then(|l| l.get_mut(new_row as usize))
        {
            line.continuation = 1;
        }
    }

    /// Scroll a rectangular region
    pub fn scroll(&mut self, rect: VTermRect, downward: c_int, rightward: c_int) {
        if downward == 0 && rightward == 0 {
            return;
        }

        let rows = rect.end_row - rect.start_row;
        let cols = rect.end_col - rect.start_col;

        let downward = downward.clamp(-rows, rows);
        let rightward = rightward.clamp(-cols, cols);

        // Update lineinfo if full line scroll
        if rect.start_col == 0 && rect.end_col == self.cols && rightward == 0 {
            let height = rows - downward.abs();

            if let Some(ref mut lineinfo) = self.lineinfos[self.lineinfo_idx] {
                if downward > 0 {
                    // Scroll up: move lines up, clear bottom
                    let src_start = (rect.start_row + downward) as usize;
                    let dst_start = rect.start_row as usize;
                    let count = height as usize;

                    if src_start < lineinfo.len() && dst_start + count <= lineinfo.len() {
                        lineinfo.copy_within(src_start..src_start + count, dst_start);
                    }

                    // Clear the new lines at bottom
                    for row in (rect.end_row - downward)..rect.end_row {
                        if (row as usize) < lineinfo.len() {
                            lineinfo[row as usize] = VTermLineInfo {
                                continuation: u8::from(self.wrapping),
                                ..Default::default()
                            };
                        }
                    }
                } else if downward < 0 {
                    // Scroll down: move lines down, clear top
                    let src_start = rect.start_row as usize;
                    let dst_start = (rect.start_row - downward) as usize;
                    let count = height as usize;

                    if dst_start < lineinfo.len() && src_start + count <= lineinfo.len() {
                        lineinfo.copy_within(src_start..src_start + count, dst_start);
                    }

                    // Clear the new lines at top
                    for row in rect.start_row..(rect.start_row - downward) {
                        if (row as usize) < lineinfo.len() {
                            lineinfo[row as usize] = VTermLineInfo::default();
                        }
                    }
                }
            }
        }

        // Call scrollrect callback
        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(scrollrect) = (*callbacks).scrollrect {
                    scrollrect(rect, downward, rightward, self.cbdata);
                }
            }
        }
    }

    /// Erase a rectangular region
    pub fn erase(&mut self, rect: VTermRect, selective: bool) {
        // If erasing to end of line, cancel continuation on next line
        if rect.end_col == self.cols
            && let Some(ref mut lineinfo) = self.lineinfos[self.lineinfo_idx]
        {
            for row in (rect.start_row + 1)..(rect.end_row + 1).min(self.rows) {
                if (row as usize) < lineinfo.len() {
                    lineinfo[row as usize].continuation = 0;
                }
            }
        }

        // Call erase callback
        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(erase_fn) = (*callbacks).erase {
                    erase_fn(rect, selective as c_int, self.cbdata);
                }
            }
        }
    }

    /// Update cursor position and notify callback
    pub fn update_cursor(&mut self, oldpos: &VTermPos, cancel_phantom: bool) {
        if self.pos.col == oldpos.col && self.pos.row == oldpos.row {
            return;
        }

        if cancel_phantom {
            self.at_phantom = false;
        }

        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(movecursor) = (*callbacks).movecursor {
                    movecursor(
                        self.pos,
                        *oldpos,
                        self.mode.cursor_visible as c_int,
                        self.cbdata,
                    );
                }
            }
        }
    }

#[inline]
fn dec_special_graphics(b: u8) -> u32 {
    match b {
        0x60 => 0x25C6, // ◆
        0x61 => 0x2592, // ▒
        0x62 => 0x2409, // ␉
        0x63 => 0x240C, // ␌
        0x64 => 0x240D, // ␍
        0x65 => 0x240A, // ␊
        0x66 => 0x00B0, // °
        0x67 => 0x00B1, // ±
        0x68 => 0x2424, // ␤
        0x69 => 0x240B, // ␋
        0x6A => 0x2518, // ┘
        0x6B => 0x2510, // ┐
        0x6C => 0x250C, // ┌
        0x6D => 0x2514, // └
        0x6E => 0x253C, // ┼
        0x6F => 0x23BA, // ⎺
        0x70 => 0x23BB, // ⎻
        0x71 => 0x2500, // ─
        0x72 => 0x23BC, // ⎼
        0x73 => 0x23BD, // ⎽
        0x74 => 0x251C, // ├
        0x75 => 0x2524, // ┤
        0x76 => 0x2534, // ┴
        0x77 => 0x252C, // ┬
        0x78 => 0x2502, // │
        0x79 => 0x2264, // ≤
        0x7A => 0x2265, // ≥
        0x7B => 0x03C0, // π
        0x7C => 0x2260, // ≠
        0x7D => 0x00A3, // £
        0x7E => 0x00B7, // ·
        _ => b as u32,
    }
}

    pub fn on_text(&mut self, bytes: &[u8]) -> usize {
        let oldpos = self.pos;
        let mut eaten = 0;

        while eaten < bytes.len() {
            let b = bytes[eaten];

            // Stop at control characters - let the parser handle them
            if b < 0x20 || b == 0x7f {
                self.utf8_len = 0;
                self.utf8_expected = 0;
                break;
            }

            // Complete any partial UTF-8 sequence carried over from a previous chunk
            let codepoint = if self.utf8_len > 0 {
                if (b & 0xC0) == 0x80 {
                    let idx = self.utf8_len as usize;
                    self.utf8_buf[idx] = b;
                    self.utf8_len += 1;
                    eaten += 1;
                    if self.utf8_len < self.utf8_expected {
                        continue;
                    }
                    let expected = self.utf8_expected;
                    let buf = self.utf8_buf;
                    self.utf8_len = 0;
                    self.utf8_expected = 0;
                    match expected {
                        2 => {
                            let cp = ((buf[0] as u32 & 0x1F) << 6) | (buf[1] as u32 & 0x3F);
                            if cp < 0x80 { 0xFFFD } else { cp }
                        }
                        3 => {
                            let cp = ((buf[0] as u32 & 0x0F) << 12)
                                | ((buf[1] as u32 & 0x3F) << 6)
                                | (buf[2] as u32 & 0x3F);
                            if cp < 0x800 || (0xD800..=0xDFFF).contains(&cp) {
                                0xFFFD
                            } else {
                                cp
                            }
                        }
                        4 => {
                            let cp = ((buf[0] as u32 & 0x07) << 18)
                                | ((buf[1] as u32 & 0x3F) << 12)
                                | ((buf[2] as u32 & 0x3F) << 6)
                                | (buf[3] as u32 & 0x3F);
                            if !(0x10000..=0x10FFFF).contains(&cp) {
                                0xFFFD
                            } else {
                                cp
                            }
                        }
                        _ => continue,
                    }
                } else {
                    // Broken UTF-8 prefix: discard buffered bytes and re-process current byte
                    self.utf8_len = 0;
                    self.utf8_expected = 0;
                    continue;
                }
            } else if b < 0x80 && !self.mode.insert {
                // SIMD ASCII fast path: scan contiguous printable ASCII (0x20..=0x7E)
                // and write directly without per-char Unicode width/combining lookups.
                let ascii_run = scan_ascii_printable_simd(&bytes[eaten..]);
                if ascii_run > 0 {
                    let mut run_pos = 0usize;
                    while run_pos < ascii_run {
                        let row_width = self.this_row_width();
                        if self.at_phantom || self.pos.col >= row_width {
                            self.wrap();
                        }
                        let avail = (row_width - self.pos.col).max(1) as usize;
                        let chunk_len = (ascii_run - run_pos).min(avail);
                        let chunk = &bytes[eaten + run_pos..eaten + run_pos + chunk_len];
                        let mut chars = [0u32; 6];
                        let row = self.pos.row;
                        let start_col = self.pos.col;
                        let dec_gfx = self.g_is_dec_graphics
                            .get(self.gl_set as usize)
                            .copied()
                            .unwrap_or(false);
                        for (idx, &ch) in chunk.iter().enumerate() {
                            chars[0] = if dec_gfx {
                                Self::dec_special_graphics(ch)
                            } else {
                                ch as u32
                            };
                            self.putglyph(
                                &chars,
                                1,
                                VTermPos {
                                    row,
                                    col: start_col + idx as c_int,
                                },
                            );
                        }
                        let last_ch = if dec_gfx {
                            Self::dec_special_graphics(chunk[chunk_len - 1])
                        } else {
                            chunk[chunk_len - 1] as u32
                        };
                        let last_col = start_col + (chunk_len as c_int) - 1;
                        self.combine_chars.clear();
                        self.combine_chars.push(last_ch);
                        self.combine_pos = VTermPos { row, col: last_col };
                        self.combine_width = 1;

                        let next_col = start_col + chunk_len as c_int;
                        if next_col >= row_width {
                            if self.mode.autowrap {
                                self.pos.col = row_width - 1;
                                self.at_phantom = true;
                            } else {
                                self.pos.col = row_width - 1;
                            }
                        } else {
                            self.pos.col = next_col;
                        }
                        run_pos += chunk_len;
                    }
                    eaten += ascii_run;
                    continue;
                }
                eaten += 1;
                b as u32
            } else if b < 0x80 {
                eaten += 1;
                b as u32
            } else if b < 0xC2 {
                // Invalid UTF-8 continuation byte (0x80..0xBF) or overlong 2-byte lead (0xC0..0xC1)
                eaten += 1;
                0xFFFD
            } else if b < 0xE0 {
                // 2-byte UTF-8
                if eaten + 1 >= bytes.len() {
                    self.utf8_buf[0] = b;
                    self.utf8_len = 1;
                    self.utf8_expected = 2;
                    eaten += 1;
                    continue;
                }
                let c1 = bytes[eaten + 1];
                if (c1 & 0xC0) != 0x80 {
                    eaten += 1;
                    0xFFFD
                } else {
                    eaten += 2;
                    ((b as u32 & 0x1F) << 6) | (c1 as u32 & 0x3F)
                }
            } else if b < 0xF0 {
                // 3-byte UTF-8
                let rem = bytes.len() - eaten;
                if rem < 3 {
                    self.utf8_buf[0] = b;
                    if rem == 2 {
                        let c1 = bytes[eaten + 1];
                        if (c1 & 0xC0) != 0x80 {
                            eaten += 1;
                            continue;
                        }
                        self.utf8_buf[1] = c1;
                    }
                    self.utf8_len = rem as u8;
                    self.utf8_expected = 3;
                    eaten += rem;
                    continue;
                }
                let c1 = bytes[eaten + 1];
                let c2 = bytes[eaten + 2];
                if (c1 & 0xC0) != 0x80 || (c2 & 0xC0) != 0x80 {
                    eaten += 1;
                    0xFFFD
                } else {
                    eaten += 3;
                    let cp =
                        ((b as u32 & 0x0F) << 12) | ((c1 as u32 & 0x3F) << 6) | (c2 as u32 & 0x3F);
                    if cp < 0x800 || (0xD800..=0xDFFF).contains(&cp) {
                        0xFFFD
                    } else {
                        cp
                    }
                }
            } else if b < 0xF5 {
                // 4-byte UTF-8
                let rem = bytes.len() - eaten;
                if rem < 4 {
                    self.utf8_buf[0] = b;
                    let mut valid = true;
                    for k in 1..rem {
                        if (bytes[eaten + k] & 0xC0) != 0x80 {
                            valid = false;
                            break;
                        }
                        self.utf8_buf[k] = bytes[eaten + k];
                    }
                    if !valid {
                        eaten += 1;
                        continue;
                    }
                    self.utf8_len = rem as u8;
                    self.utf8_expected = 4;
                    eaten += rem;
                    continue;
                }
                let c1 = bytes[eaten + 1];
                let c2 = bytes[eaten + 2];
                let c3 = bytes[eaten + 3];
                if (c1 & 0xC0) != 0x80 || (c2 & 0xC0) != 0x80 || (c3 & 0xC0) != 0x80 {
                    eaten += 1;
                    0xFFFD
                } else {
                    eaten += 4;
                    let cp = ((b as u32 & 0x07) << 18)
                        | ((c1 as u32 & 0x3F) << 12)
                        | ((c2 as u32 & 0x3F) << 6)
                        | (c3 as u32 & 0x3F);
                    if !(0x10000..=0x10FFFF).contains(&cp) {
                        0xFFFD
                    } else {
                        cp
                    }
                }
            } else {
                // Invalid UTF-8 (0xF5..0xFF)
                eaten += 1;
                0xFFFD
            };

            let width = crate::unicode::vterm_unicode_width(codepoint);
            if width < 0 {
                continue;
            }

            if crate::unicode::vterm_unicode_is_combining(codepoint) {
                if !self.combine_chars.is_empty() && self.combine_chars[0] != 0 {
                    let mut slot = 1;
                    while slot < crate::types::VTERM_MAX_CHARS_PER_CELL
                        && slot < self.combine_chars.len()
                        && self.combine_chars[slot] != 0
                    {
                        slot += 1;
                    }
                    if slot < crate::types::VTERM_MAX_CHARS_PER_CELL {
                        if slot >= self.combine_chars.len() {
                            self.combine_chars.resize(slot + 1, 0);
                        }
                        self.combine_chars[slot] = codepoint;
                        if slot + 1 < self.combine_chars.len() {
                            self.combine_chars[slot + 1] = 0;
                        }
                        let mut chars = [0u32; 16];
                        let len = self.combine_chars.len().min(16);
                        chars[..len].copy_from_slice(&self.combine_chars[..len]);
                        self.putglyph_with_link(
                            &chars[..len],
                            self.combine_width,
                            self.combine_pos,
                            super::VTermGlyphLink::Keep,
                        );
                    }
                }
                continue;
            }

            // Handle line wrapping
            if self.at_phantom || self.pos.col + width > self.this_row_width() {
                self.wrap();
            }

            // Insert mode handling
            if self.mode.insert {
                let rect = VTermRect {
                    start_row: self.pos.row,
                    end_row: self.pos.row + 1,
                    start_col: self.pos.col,
                    end_col: self.this_row_width(),
                };
                self.scroll(rect, 0, -width);
            }

            // Output the glyph
            let chars = [codepoint, 0, 0, 0, 0, 0];
            self.putglyph(&chars, width, self.pos);

            self.combine_chars.clear();
            self.combine_chars.push(codepoint);
            self.combine_width = width;
            self.combine_pos = self.pos;

            // Move cursor
            if self.pos.col + width >= self.this_row_width() {
                if self.mode.autowrap {
                    self.at_phantom = true;
                }
            } else {
                self.pos.col += width;
            }
        }

        self.update_cursor(&oldpos, false);
        eaten
    }

    #[inline]
    pub fn putglyph(&mut self, chars: &[u32], width: c_int, pos: VTermPos) {
        self.putglyph_with_link(chars, width, pos, super::VTermGlyphLink::Current);
    }

    pub(crate) fn putglyph_with_link(
        &mut self,
        chars: &[u32],
        width: c_int,
        pos: VTermPos,
        link: super::VTermGlyphLink,
    ) {
        let dwl = self.lineinfos[self.lineinfo_idx]
            .as_ref()
            .and_then(|li| li.get(pos.row as usize))
            .map(|info| info.doublewidth)
            .unwrap_or(0);

        let dhl = self.lineinfos[self.lineinfo_idx]
            .as_ref()
            .and_then(|li| li.get(pos.row as usize))
            .map(|info| info.doubleheight)
            .unwrap_or(0);

        let mut info = VTermGlyphInfo {
            chars: chars.as_ptr(),
            width,
            protected_cell: self.protected_cell as c_int,
            dwl: dwl as c_int,
            dhl: dhl as c_int,
            link,
        };

        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(putglyph) = (*callbacks).putglyph {
                    putglyph(&mut info, pos, self.cbdata);
                }
            }
        }
    }

    /// Set line info for a row
    pub fn set_lineinfo(&mut self, row: c_int, force: bool, dwl: i32, dhl: i32) {
        if let Some(ref mut lineinfo) = self.lineinfos[self.lineinfo_idx] {
            if (row as usize) >= lineinfo.len() {
                return;
            }

            let mut info = lineinfo[row as usize];
            let oldinfo = info;

            if dwl == DWL_OFF {
                info.doublewidth = 0;
            } else if dwl == DWL_ON {
                info.doublewidth = 1;
            }

            if dhl == DHL_OFF {
                info.doubleheight = 0;
            } else if dhl == DHL_TOP {
                info.doubleheight = 1;
            } else if dhl == DHL_BOTTOM {
                info.doubleheight = 2;
            }

            let mut should_update = force;

            if let Some(callbacks) = self.callbacks {
                unsafe {
                    if let Some(setlineinfo) = (*callbacks).setlineinfo
                        && setlineinfo(row, &info, &oldinfo, self.cbdata) != 0
                    {
                        should_update = true;
                    }
                }
            }

            if should_update {
                lineinfo[row as usize] = info;
            }
        }
    }

    /// Set a terminal property (bool)
    pub(crate) fn settermprop_bool(&mut self, prop: VTermProp, val: bool) -> c_int {
        let mut value = VTermValue {
            boolean: val as c_int,
        };
        self.set_termprop_internal(prop, &mut value)
    }

    /// Set a terminal property (int)
    fn settermprop_int(&mut self, prop: VTermProp, val: c_int) -> c_int {
        let mut value = VTermValue { number: val };
        self.set_termprop_internal(prop, &mut value)
    }

    /// Internal termprop setter
    fn set_termprop_internal(&mut self, prop: VTermProp, val: &mut VTermValue) -> c_int {
        // Call callback FIRST (screen switches buffer_idx)
        // This matches C libvterm behavior where callback is called before internal state update
        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(settermprop) = (*callbacks).settermprop {
                    if settermprop(prop, val, self.cbdata) == 0 {
                        return 0;
                    }
                }
            }
        }

        // Update internal state AFTER callback
        unsafe {
            match prop {
                VTermProp::CursorVisible => {
                    self.mode.cursor_visible = val.boolean != 0;
                }
                VTermProp::CursorBlink => {
                    self.mode.cursor_blink = val.boolean != 0;
                }
                VTermProp::AltScreen => {
                    let alt = val.boolean != 0;
                    if alt && self.lineinfo_idx == super::BUFIDX_PRIMARY {
                        self.primary_pos = self.pos;
                        if self.at_phantom {
                            self.primary_pos.col = self.cols;
                        }
                    }
                    self.mode.alt_screen = alt;
                    self.lineinfo_idx = if alt {
                        super::BUFIDX_ALTSCREEN
                    } else {
                        super::BUFIDX_PRIMARY
                    };
                    if alt {
                        let rect = VTermRect {
                            start_row: 0,
                            start_col: 0,
                            end_row: self.rows,
                            end_col: self.cols,
                        };
                        self.erase(rect, false);
                    }
                }
                VTermProp::Reverse => {
                    self.mode.screen = val.boolean != 0;
                }
                VTermProp::CursorShape => {
                    self.mode.cursor_shape = val.number as u8;
                }
                VTermProp::Mouse => {
                    let mouse = val.number;
                    self.mouse_flags = match mouse {
                        super::VTERM_PROP_MOUSE_CLICK => super::MOUSE_WANT_CLICK,
                        super::VTERM_PROP_MOUSE_DRAG => {
                            super::MOUSE_WANT_CLICK | super::MOUSE_WANT_DRAG
                        }
                        super::VTERM_PROP_MOUSE_MOVE => {
                            super::MOUSE_WANT_CLICK
                                | super::MOUSE_WANT_DRAG
                                | super::MOUSE_WANT_MOVE
                        }
                        _ => 0,
                    };
                }
                VTermProp::FocusReport => {
                    self.mode.report_focus = val.boolean != 0;
                }
                VTermProp::Title | VTermProp::IconName => {}
            }
        }

        1
    }

    /// Save or restore cursor state
    pub fn savecursor(&mut self, save: bool) {
        if save {
            self.saved[self.lineinfo_idx] = SavedState {
                pos: self.pos,
                at_phantom: self.at_phantom,
                pen: self.pen.clone(),
                cursor_visible: self.mode.cursor_visible,
                cursor_blink: self.mode.cursor_blink,
                cursor_shape: self.mode.cursor_shape,
            };
        } else {
            let oldpos = self.pos;
            let saved = self.saved[self.lineinfo_idx].clone();
            self.pos = saved.pos;

            self.settermprop_bool(VTermProp::CursorVisible, saved.cursor_visible);
            self.settermprop_bool(VTermProp::CursorBlink, saved.cursor_blink);
            self.settermprop_int(VTermProp::CursorShape, saved.cursor_shape as c_int);

            self.pen = saved.pen;
            // Propagate restored SGR pen attributes to screen callbacks
            self.setpenattr_bool(crate::pen::VTermAttr::Bold, self.pen.bold);
            self.setpenattr_bool(crate::pen::VTermAttr::Small, self.pen.small);
            self.setpenattr_int(crate::pen::VTermAttr::Underline, self.pen.underline as c_int);
            self.setpenattr_bool(crate::pen::VTermAttr::Italic, self.pen.italic);
            self.setpenattr_bool(crate::pen::VTermAttr::Blink, self.pen.blink);
            self.setpenattr_bool(crate::pen::VTermAttr::Reverse, self.pen.reverse);
            self.setpenattr_bool(crate::pen::VTermAttr::Conceal, self.pen.conceal);
            self.setpenattr_bool(crate::pen::VTermAttr::Strike, self.pen.strike);
            self.setpenattr_bool(crate::pen::VTermAttr::Overline, self.pen.overline);
            self.setpenattr_int(crate::pen::VTermAttr::Font, self.pen.font as c_int);
            self.setpenattr_int(crate::pen::VTermAttr::Baseline, self.pen.baseline as c_int);
            self.setpenattr_col(crate::pen::VTermAttr::Foreground, self.pen.fg);
            self.setpenattr_col(crate::pen::VTermAttr::Background, self.pen.bg);
            self.setpenattr_col(crate::pen::VTermAttr::UnderlineColor, self.pen.underline_color_value());

            self.update_cursor(&oldpos, true);
            self.at_phantom = saved.at_phantom && self.mode.autowrap;
        }
    }

    // ========================================================================
    // Control character handler
    // ========================================================================

    /// Handle a control character
    pub fn on_control(&mut self, control: u8) -> bool {
        let oldpos = self.pos;

        match control {
            0x07 => {
                // BEL
                if let Some(callbacks) = self.callbacks {
                    unsafe {
                        if let Some(bell) = (*callbacks).bell {
                            bell(self.cbdata);
                        }
                    }
                }
            }
            0x08 => {
                // BS - Backspace
                if self.pos.col > 0 {
                    self.pos.col -= 1;
                }
            }
            0x09 => {
                // HT - Horizontal Tab
                self.tab(1, 1);
            }
            0x0a..=0x0c => {
                // LF, VT, FF - Line Feed
                self.linefeed();
                if self.mode.newline {
                    self.pos.col = 0;
                }
            }
            0x0d => {
                // CR - Carriage Return
                self.pos.col = 0;
            }
            0x0e => {
                // LS1 - Locking Shift 1
                self.gl_set = 1;
            }
            0x0f => {
                // LS0 - Locking Shift 0
                self.gl_set = 0;
            }
            0x84 => {
                // IND - Index (deprecated)
                self.linefeed();
            }
            0x85 => {
                // NEL - Next Line
                self.linefeed();
                self.pos.col = 0;
            }
            0x88 => {
                // HTS - Horizontal Tab Set
                self.set_col_tabstop(self.pos.col);
            }
            0x8d => {
                // RI - Reverse Index
                if self.pos.row == self.scrollregion_top {
                    let rect = VTermRect {
                        start_row: self.scrollregion_top,
                        end_row: self.scrollregion_bottom(),
                        start_col: self.scrollregion_left(),
                        end_col: self.scrollregion_right(),
                    };
                    self.scroll(rect, -1, 0);
                } else if self.pos.row > 0 {
                    self.pos.row -= 1;
                }
            }
            0x8e => {
                // SS2 - Single Shift 2
                self.gsingle_set = 2;
            }
            0x8f => {
                // SS3 - Single Shift 3
                self.gsingle_set = 3;
            }
            _ => {
                // Unknown control - try fallback
                if let Some(fallbacks) = self.fallbacks {
                    unsafe {
                        if let Some(control_fn) = (*fallbacks).control
                            && control_fn(control, self.fbdata) != 0
                        {
                            return true;
                        }
                    }
                }
                return false;
            }
        }

        self.update_cursor(&oldpos, true);

        // Bounds check
        self.pos.row = self.pos.row.clamp(0, self.rows - 1);
        self.pos.col = self.pos.col.clamp(0, self.cols - 1);

        true
    }

    // ========================================================================
    // Mode setting
    // ========================================================================

    /// Set ANSI mode
    pub fn set_mode(&mut self, num: c_int, val: bool) {
        match num {
            4 => {
                // IRM - Insert/Replace Mode
                self.mode.insert = val;
            }
            20 => {
                // LNM - Line Feed/New Line Mode
                self.mode.newline = val;
            }
            _ => {}
        }
    }

    /// Set DEC private mode
    pub fn set_dec_mode(&mut self, num: c_int, val: bool) {
        match num {
            1 => {
                // DECCKM - Cursor Keys Mode
                self.mode.cursor = val;
            }
            5 => {
                // DECSCNM - Screen Mode (reverse video)
                self.settermprop_bool(VTermProp::Reverse, val);
            }
            6 => {
                // DECOM - Origin Mode
                let oldpos = self.pos;
                self.mode.origin = val;
                self.pos.row = if self.mode.origin {
                    self.scrollregion_top
                } else {
                    0
                };
                self.pos.col = if self.mode.origin {
                    self.scrollregion_left()
                } else {
                    0
                };
                self.at_phantom = false;
                self.update_cursor(&oldpos, true);
            }
            7 => {
                // DECAWM - Auto Wrap Mode
                self.mode.autowrap = val;
                self.at_phantom &= val;
            }
            12 => {
                // Cursor blink
                self.settermprop_bool(VTermProp::CursorBlink, val);
            }
            25 => {
                // DECTCEM - Text Cursor Enable Mode
                self.settermprop_bool(VTermProp::CursorVisible, val);
            }
            69 => {
                // DECLRMM - Left Right Margin Mode
                self.mode.leftrightmargin = val;
                if val {
                    // Clear double width/height on all lines
                    for row in 0..self.rows {
                        self.set_lineinfo(row, true, DWL_OFF, DHL_OFF);
                    }
                }
            }
            1000 | 1002 | 1003 => {
                // Mouse tracking modes
                let mouse_mode = if !val {
                    super::VTERM_PROP_MOUSE_NONE
                } else if num == 1000 {
                    super::VTERM_PROP_MOUSE_CLICK
                } else if num == 1002 {
                    super::VTERM_PROP_MOUSE_DRAG
                } else {
                    super::VTERM_PROP_MOUSE_MOVE
                };
                self.settermprop_int(VTermProp::Mouse, mouse_mode);
            }
            1004 => {
                // Focus reporting
                self.settermprop_bool(VTermProp::FocusReport, val);
                self.mode.report_focus = val;
            }
            1005 => {
                // UTF-8 mouse encoding
                self.mouse_protocol = if val {
                    MouseProtocol::Utf8
                } else {
                    MouseProtocol::X10
                };
            }
            1006 => {
                // SGR mouse encoding
                self.mouse_protocol = if val {
                    MouseProtocol::Sgr
                } else {
                    MouseProtocol::X10
                };
            }
            1015 => {
                // RXVT mouse encoding
                self.mouse_protocol = if val {
                    MouseProtocol::Rxvt
                } else {
                    MouseProtocol::X10
                };
            }
            47 | 1047 => {
                // Alternate screen buffer
                self.settermprop_bool(VTermProp::AltScreen, val);
            }
            1048 => {
                // Save/restore cursor
                self.savecursor(val);
            }
            1049 => {
                // Alternate screen + save/restore cursor of the primary one
                if val {
                    self.savecursor(true);
                }
                self.settermprop_bool(VTermProp::AltScreen, val);
                if !val {
                    self.savecursor(false);
                }
            }
            2004 => {
                // Bracketed paste mode
                self.mode.bracketpaste = val;
            }
            _ => {}
        }
    }

    /// The value of an ANSI mode, or `None` if there is no such mode
    fn ansi_mode(&self, num: c_int) -> Option<bool> {
        match num {
            4 => Some(self.mode.insert),
            20 => Some(self.mode.newline),
            _ => None,
        }
    }

    /// The value of a DEC private mode, or `None` if there is no such mode
    fn dec_mode(&self, num: c_int) -> Option<bool> {
        use super::{MOUSE_WANT_CLICK, MOUSE_WANT_DRAG, MOUSE_WANT_MOVE};
        Some(match num {
            1 => self.mode.cursor,
            5 => self.mode.screen,
            6 => self.mode.origin,
            7 => self.mode.autowrap,
            12 => self.mode.cursor_blink,
            25 => self.mode.cursor_visible,
            47 | 1047 | 1049 => self.mode.alt_screen,
            69 => self.mode.leftrightmargin,
            1000 => self.mouse_flags == MOUSE_WANT_CLICK,
            1002 => self.mouse_flags == MOUSE_WANT_CLICK | MOUSE_WANT_DRAG,
            1003 => self.mouse_flags == MOUSE_WANT_CLICK | MOUSE_WANT_DRAG | MOUSE_WANT_MOVE,
            1004 => self.mode.report_focus,
            1005 => self.mouse_protocol == MouseProtocol::Utf8,
            1006 => self.mouse_protocol == MouseProtocol::Sgr,
            1015 => self.mouse_protocol == MouseProtocol::Rxvt,
            2004 => self.mode.bracketpaste,
            _ => return None,
        })
    }

    fn reply(&mut self, bytes: &[u8]) {
        if !self.vt.is_null() {
            unsafe { (*self.vt).push_output_bytes(bytes) };
        }
    }

    /// Collect the name of a setting (DECRQSS), and answer once it is complete
    pub(crate) fn on_request_setting(&mut self, data: &[u8], initial: bool, last: bool) {
        if initial {
            self.tmp.decrqss = [0; 4];
        }
        let used = self.tmp.decrqss.iter().take_while(|&&b| b != 0).count();
        // A name that does not fit is none of those known.
        let mut rest = data.iter();
        for slot in &mut self.tmp.decrqss[used..] {
            *slot = rest.next().copied().unwrap_or(0);
        }
        if !last {
            return;
        }
        let setting = match &self.tmp.decrqss {
            b"m\0\0\0" => Some(self.pen_sgr()),
            b"r\0\0\0" => Some(format!("{};{}r", self.scrollregion_top + 1, self.scrollregion_bottom())),
            b"s\0\0\0" if self.mode.leftrightmargin => {
                Some(format!("{};{}s", self.scrollregion_left() + 1, self.scrollregion_right()))
            }
            b" q\0\0" => {
                let steady = match c_int::from(self.mode.cursor_shape) {
                    super::VTERM_PROP_CURSORSHAPE_UNDERLINE => 4,
                    super::VTERM_PROP_CURSORSHAPE_BAR_LEFT => 6,
                    _ => 2,
                };
                Some(format!("{} q", steady - c_int::from(self.mode.cursor_blink)))
            }
            b"\"q\0\0" => Some(format!("{}\"q", c_int::from(self.protected_cell))),
            _ => None,
        };
        let reply = match setting {
            Some(setting) => format!("\x1bP1$r{setting}\x1b\\"),
            None => "\x1bP0$r\x1b\\".to_string(),
        };
        self.reply(reply.as_bytes());
    }

    /// The SGR sequence of the current rendition
    fn pen_sgr(&self) -> String {
        let pen = &self.pen;
        let mut params = vec!["0".to_string()];
        for (on, code) in [(pen.bold, "1"), (pen.small, "2"), (pen.italic, "3")] {
            if on {
                params.push(code.to_string());
            }
        }
        match pen.underline {
            0 => {}
            1 => params.push("4".to_string()),
            style => params.push(format!("4:{style}")),
        }
        for (on, code) in [
            (pen.blink, "5"),
            (pen.reverse, "7"),
            (pen.conceal, "8"),
            (pen.strike, "9"),
            (pen.overline, "53"),
        ] {
            if on {
                params.push(code.to_string());
            }
        }
        if !pen.fg.is_default_fg() {
            params.extend(sgr_color(&pen.fg, Some(30), 38));
        }
        if !pen.bg.is_default_bg() {
            params.extend(sgr_color(&pen.bg, Some(40), 48));
        }
        if let Some(color) = pen.underline_color {
            params.extend(sgr_color(&color, None, 58));
        }
        params.join(";") + "m"
    }

    // ========================================================================
    // CSI handler
    // ========================================================================

    /// Handle a CSI sequence
    pub fn on_csi(
        &mut self,
        leader: &[u8],
        args: &[i64],
        _argcount: c_int,
        intermed: &[u8],
        command: u8,
    ) -> bool {
        let leader_byte = leader.first().copied().unwrap_or(0);
        let intermed_byte = intermed.first().copied().unwrap_or(0);

        // Validate leader
        if leader.len() > 1 {
            return false;
        }
        if leader_byte != 0 && leader_byte != b'?' && leader_byte != b'>' {
            return false;
        }

        // Validate intermed
        if intermed.len() > 1 {
            return false;
        }
        if intermed_byte != 0
            && intermed_byte != b' '
            && intermed_byte != b'!'
            && intermed_byte != b'"'
            && intermed_byte != b'$'
            && intermed_byte != b'\''
        {
            return false;
        }

        let oldpos = self.pos;
        // Only moving the cursor and changing text end a pending wrap: not modes, reports,
        // rendition, or saving and restoring the cursor.
        let mut cancel_phantom = !matches!(command, b'c' | b'g' | b'h' | b'l' | b'm' | b'n' | b'q' | b's' | b't' | b'u');

        // Combined command byte
        let cmd = ((intermed_byte as u32) << 16) | ((leader_byte as u32) << 8) | (command as u32);

        match cmd {
            0x40 => {
                // ICH - Insert Character
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                if self.is_cursor_in_scrollregion() {
                    let rect = VTermRect {
                        start_row: self.pos.row,
                        end_row: self.pos.row + 1,
                        start_col: self.pos.col,
                        end_col: if self.mode.leftrightmargin {
                            self.scrollregion_right()
                        } else {
                            self.this_row_width()
                        },
                    };
                    self.scroll(rect, 0, -(count as c_int));
                }
            }
            0x41 => {
                // CUU - Cursor Up (stops at scrollregion_top if cursor started inside margins)
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                let top = self.scrollregion_top;
                if self.pos.row >= top {
                    self.pos.row = (self.pos.row - count as c_int).max(top);
                } else {
                    self.pos.row = (self.pos.row - count as c_int).max(0);
                }
                self.at_phantom = false;
            }
            0x42 => {
                // CUD - Cursor Down (stops at scrollregion_bottom - 1 if cursor started inside margins)
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                let bottom = self.scrollregion_bottom();
                if self.pos.row < bottom {
                    self.pos.row = (self.pos.row + count as c_int).min(bottom - 1);
                } else {
                    self.pos.row = (self.pos.row + count as c_int).min(self.rows - 1);
                }
                self.at_phantom = false;
            }
            0x43 => {
                // CUF - Cursor Forward
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                self.pos.col += count as c_int;
                self.at_phantom = false;
            }
            0x44 => {
                // CUB - Cursor Back
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                self.pos.col -= count as c_int;
                self.at_phantom = false;
            }
            0x45 => {
                // CNL - Cursor Next Line
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                self.pos.col = 0;
                self.pos.row += count as c_int;
                self.at_phantom = false;
            }
            0x46 => {
                // CPL - Cursor Previous Line
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                self.pos.col = 0;
                self.pos.row -= count as c_int;
                self.at_phantom = false;
            }
            0x47 => {
                // CHA - Cursor Horizontal Absolute
                let col = csi_arg_or(args.first().copied().unwrap_or(CSI_ARG_MISSING), 1);
                self.pos.col = (col - 1) as c_int;
                self.at_phantom = false;
            }
            0x48 => {
                // CUP - Cursor Position
                let row = csi_arg_or(args.first().copied().unwrap_or(CSI_ARG_MISSING), 1);
                let col = csi_arg_or(args.get(1).copied().unwrap_or(CSI_ARG_MISSING), 1);
                self.pos.row = (row - 1) as c_int;
                self.pos.col = (col - 1) as c_int;
                if self.mode.origin {
                    self.pos.row += self.scrollregion_top;
                    self.pos.col += self.scrollregion_left();
                    let max_row = (self.scrollregion_bottom() - 1).max(self.scrollregion_top);
                    let max_col = (self.scrollregion_right() - 1).max(self.scrollregion_left());
                    self.pos.row = self.pos.row.min(max_row);
                    self.pos.col = self.pos.col.min(max_col);
                }
                self.at_phantom = false;
            }
            0x49 => {
                // CHT - Cursor Horizontal Tab
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                self.tab(count as c_int, 1);
            }
            0x4a => {
                // ED - Erase in Display
                self.handle_ed(args, false);
            }
            0x3f4a => {
                // DECSED - Selective Erase in Display
                self.handle_ed(args, true);
            }
            0x4b => {
                // EL - Erase in Line
                self.handle_el(args, false);
            }
            0x3f4b => {
                // DECSEL - Selective Erase in Line
                self.handle_el(args, true);
            }
            0x4c => {
                // IL - Insert Line
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                if self.is_cursor_in_scrollregion() {
                    let rect = VTermRect {
                        start_row: self.pos.row,
                        end_row: self.scrollregion_bottom(),
                        start_col: self.scrollregion_left(),
                        end_col: self.scrollregion_right(),
                    };
                    self.scroll(rect, -(count as c_int), 0);
                }
            }
            0x4d => {
                // DL - Delete Line
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                if self.is_cursor_in_scrollregion() {
                    let rect = VTermRect {
                        start_row: self.pos.row,
                        end_row: self.scrollregion_bottom(),
                        start_col: self.scrollregion_left(),
                        end_col: self.scrollregion_right(),
                    };
                    self.scroll(rect, count as c_int, 0);
                }
            }
            0x50 => {
                // DCH - Delete Character
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                if self.is_cursor_in_scrollregion() {
                    let rect = VTermRect {
                        start_row: self.pos.row,
                        end_row: self.pos.row + 1,
                        start_col: self.pos.col,
                        end_col: if self.mode.leftrightmargin {
                            self.scrollregion_right()
                        } else {
                            self.this_row_width()
                        },
                    };
                    self.scroll(rect, 0, count as c_int);
                }
            }
            0x53 => {
                // SU - Scroll Up
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                let rect = VTermRect {
                    start_row: self.scrollregion_top,
                    end_row: self.scrollregion_bottom(),
                    start_col: self.scrollregion_left(),
                    end_col: self.scrollregion_right(),
                };
                self.scroll(rect, count as c_int, 0);
            }
            0x54 => {
                // SD - Scroll Down
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                let rect = VTermRect {
                    start_row: self.scrollregion_top,
                    end_row: self.scrollregion_bottom(),
                    start_col: self.scrollregion_left(),
                    end_col: self.scrollregion_right(),
                };
                self.scroll(rect, -(count as c_int), 0);
            }
            0x58 => {
                // ECH - Erase Character
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                let rect = VTermRect {
                    start_row: self.pos.row,
                    end_row: self.pos.row + 1,
                    start_col: self.pos.col,
                    end_col: (self.pos.col + count as c_int).min(self.this_row_width()),
                };
                self.erase(rect, false);
            }
            0x5a => {
                // CBT - Cursor Backward Tabulation
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                self.tab(count as c_int, -1);
            }
            0x60 => {
                // HPA - Horizontal Position Absolute
                let col = csi_arg_or(args.first().copied().unwrap_or(CSI_ARG_MISSING), 1);
                self.pos.col = (col - 1) as c_int;
                self.at_phantom = false;
            }
            0x61 => {
                // HPR - Horizontal Position Relative
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                self.pos.col += count as c_int;
                self.at_phantom = false;
            }
            0x62 => {
                // REP - Repeat
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                let row_width = self.this_row_width();
                let len = self.combine_chars.len().min(16);
                let width = self.combine_width;

                // Guard against combine_width <= 0 (e.g. REP before any printable char or after
                // RIS / zero-width char), which would otherwise spin forever in `pos.col += 0`.
                if len > 0 && width > 0 {
                    let target_col = self.pos.col.saturating_add(count as c_int).min(row_width);
                    let mut chars = [0u32; 16];
                    chars[..len].copy_from_slice(&self.combine_chars[..len]);

                    while self.pos.col < target_col {
                        self.putglyph(&chars[..len], width, self.pos);
                        self.pos.col += width;
                    }

                    if self.pos.col + width >= row_width && self.mode.autowrap {
                        self.at_phantom = true;
                        cancel_phantom = false;
                    }
                }
            }
            0x63 => {
                // DA1 - Primary Device Attributes
                let arg = csi_arg_or(args.first().copied().unwrap_or(CSI_ARG_MISSING), 0);
                if arg == 0 && !self.vt.is_null() {
                    unsafe {
                        (*self.vt).push_output_bytes(b"\x1b[?1;2;4c");
                    }
                }
            }
            0x3e63 => {
                // DA2 - Secondary Device Attributes
                if !self.vt.is_null() {
                    unsafe {
                        (*self.vt).push_output_bytes(b"\x1b[>0;100;0c");
                    }
                }
            }
            0x64 => {
                // VPA - Vertical Position Absolute
                let row = csi_arg_or(args.first().copied().unwrap_or(CSI_ARG_MISSING), 1);
                self.pos.row = (row - 1) as c_int;
                if self.mode.origin {
                    self.pos.row += self.scrollregion_top;
                }
                self.at_phantom = false;
            }
            0x65 => {
                // VPR - Vertical Position Relative
                let count = csi_arg_count(args.first().copied().unwrap_or(CSI_ARG_MISSING));
                self.pos.row += count as c_int;
                self.at_phantom = false;
            }
            0x66 => {
                // HVP - Horizontal and Vertical Position
                let row = csi_arg_or(args.first().copied().unwrap_or(CSI_ARG_MISSING), 1);
                let col = csi_arg_or(args.get(1).copied().unwrap_or(CSI_ARG_MISSING), 1);
                self.pos.row = (row - 1) as c_int;
                self.pos.col = (col - 1) as c_int;
                if self.mode.origin {
                    self.pos.row += self.scrollregion_top;
                    self.pos.col += self.scrollregion_left();
                    let max_row = (self.scrollregion_bottom() - 1).max(self.scrollregion_top);
                    let max_col = (self.scrollregion_right() - 1).max(self.scrollregion_left());
                    self.pos.row = self.pos.row.min(max_row);
                    self.pos.col = self.pos.col.min(max_col);
                }
                self.at_phantom = false;
            }
            0x67 => {
                // TBC - Tab Clear
                let val = csi_arg_or(args.first().copied().unwrap_or(CSI_ARG_MISSING), 0);
                match val {
                    0 => self.clear_col_tabstop(self.pos.col),
                    3 | 5 => {
                        // O(1) clear all tabstops
                        self.tabstops.fill(0);
                    }
                    _ => {}
                }
            }
            0x68 => {
                // SM - Set Mode
                for arg in args {
                    let mode = csi_arg(*arg) as c_int;
                    self.set_mode(mode, true);
                }
            }
            0x3f68 => {
                // DECSET - DEC Private Mode Set
                for arg in args {
                    let mode = csi_arg(*arg) as c_int;
                    self.set_dec_mode(mode, true);
                }
            }
            0x6c => {
                // RM - Reset Mode
                for arg in args {
                    let mode = csi_arg(*arg) as c_int;
                    self.set_mode(mode, false);
                }
            }
            0x3f6c => {
                // DECRST - DEC Private Mode Reset
                for arg in args {
                    let mode = csi_arg(*arg) as c_int;
                    self.set_dec_mode(mode, false);
                }
            }
            0x6d => {
                // SGR - Select Graphic Rendition
                self.handle_sgr(args);
            }
            0x6e => {
                // DSR - Device Status Report / CPR - Cursor Position Report
                let arg = csi_arg_or(args.first().copied().unwrap_or(CSI_ARG_MISSING), 0);
                if !self.vt.is_null() {
                    match arg {
                        5 => unsafe {
                            (*self.vt).push_output_bytes(b"\x1b[0n");
                        },
                        6 => {
                            let row = if self.mode.origin {
                                (self.pos.row - self.scrollregion_top).max(0) + 1
                            } else {
                                self.pos.row + 1
                            };
                            let col = self.pos.col + 1;
                            let resp = format!("\x1b[{};{}R", row, col);
                            unsafe {
                                (*self.vt).push_output_bytes(resp.as_bytes());
                            }
                        }
                        _ => {}
                    }
                }
            }
            0x72 => {
                // DECSTBM - Set Top and Bottom Margins
                let top = csi_arg_or(args.first().copied().unwrap_or(CSI_ARG_MISSING), 1);
                let bottom = csi_arg_or(
                    args.get(1).copied().unwrap_or(CSI_ARG_MISSING),
                    self.rows as i64,
                );
                // An empty region is ignored; scrolling one would panic.
                if top < 1 || top >= bottom.min(self.rows as i64) {
                    return true;
                }

                self.scrollregion_top = (top - 1) as c_int;
                self.scrollregion_bottom = if bottom as c_int >= self.rows {
                    -1
                } else {
                    bottom as c_int
                };

                if self.mode.origin {
                    let oldpos = self.pos;
                    self.pos.row = self.scrollregion_top;
                    self.pos.col = self.scrollregion_left();
                    self.update_cursor(&oldpos, true);
                }
            }
            0x73 => {
                // DECSLRM - Set Left and Right Margins (or ANSI.SYS save cursor)
                if self.mode.leftrightmargin {
                    let left = csi_arg_or(args.first().copied().unwrap_or(CSI_ARG_MISSING), 1);
                    let right = csi_arg_or(
                        args.get(1).copied().unwrap_or(CSI_ARG_MISSING),
                        self.cols as i64,
                    );
                    if left < 1 || left >= right.min(self.cols as i64) {
                        return true;
                    }

                    self.scrollregion_left = (left - 1) as c_int;
                    self.scrollregion_right = if right as c_int >= self.cols {
                        -1
                    } else {
                        right as c_int
                    };

                    if self.mode.origin {
                        let oldpos = self.pos;
                        self.pos.row = self.scrollregion_top;
                        self.pos.col = self.scrollregion_left();
                        self.update_cursor(&oldpos, true);
                    }
                } else {
                    // ANSI.SYS save cursor
                    self.savecursor(true);
                }
            }
            0x75 => {
                // ANSI.SYS restore cursor
                self.savecursor(false);
            }
            0x240070 | 0x243f70 => {
                // DECRQM - Request mode: 1 is set, 2 is reset, 0 is a mode that does not exist
                cancel_phantom = false;
                let num = csi_arg_or(args.first().copied().unwrap_or(CSI_ARG_MISSING), 0) as c_int;
                let dec = leader_byte == b'?';
                let mode = if dec { self.dec_mode(num) } else { self.ansi_mode(num) };
                let value = match mode {
                    Some(true) => 1,
                    Some(false) => 2,
                    None => 0,
                };
                self.reply(format!("\x1b[{}{};{}$y", if dec { "?" } else { "" }, num, value).as_bytes());
            }
            0x210070 => {
                // DECSTR - DEC soft terminal reset
                self.reset(false);
            }
            0x200071 => {
                // DECSCUSR - Set cursor style; odd ones blink, and 0 is 1
                let style = csi_arg_or(args.first().copied().unwrap_or(CSI_ARG_MISSING), 1).max(1) as c_int;
                if style <= 6 {
                    self.settermprop_bool(VTermProp::CursorBlink, style % 2 == 1);
                    self.settermprop_int(VTermProp::CursorShape, (style + 1) / 2);
                }
            }
            0x220071 => {
                // DECSCA - DEC select character protection attribute
                let val = csi_arg_or(args.first().copied().unwrap_or(CSI_ARG_MISSING), 0);
                match val {
                    0 | 2 => self.protected_cell = false,
                    1 => self.protected_cell = true,
                    _ => {}
                }
            }
            _ => {
                // Unknown CSI - try fallback
                if let Some(fallbacks) = self.fallbacks {
                    unsafe {
                        if let Some(csi_fn) = (*fallbacks).csi {
                            let leader_ptr = if leader.is_empty() {
                                std::ptr::null()
                            } else {
                                leader.as_ptr() as *const std::os::raw::c_char
                            };
                            let intermed_ptr = if intermed.is_empty() {
                                std::ptr::null()
                            } else {
                                intermed.as_ptr() as *const std::os::raw::c_char
                            };
                            if csi_fn(
                                leader_ptr,
                                args.as_ptr(),
                                args.len() as c_int,
                                intermed_ptr,
                                command as std::os::raw::c_char,
                                self.fbdata,
                            ) != 0
                            {
                                return true;
                            }
                        }
                    }
                }
                return false;
            }
        }

        if cancel_phantom {
            self.at_phantom = false;
        }

        self.update_cursor(&oldpos, cancel_phantom);

        // Bounds check
        self.pos.row = self.pos.row.clamp(0, self.rows - 1);
        self.pos.col = self.pos.col.clamp(0, self.cols - 1);

        true
    }

    /// Handle ED (Erase in Display)
    fn handle_ed(&mut self, args: &[i64], selective: bool) {
        let mode = csi_arg(args.first().copied().unwrap_or(CSI_ARG_MISSING));

        match mode {
            i if i == CSI_ARG_MISSING || i == 0 => {
                // Erase from cursor to end of display
                let mut rect = VTermRect {
                    start_row: self.pos.row,
                    end_row: self.pos.row + 1,
                    start_col: self.pos.col,
                    end_col: self.cols,
                };
                if rect.end_col > rect.start_col {
                    self.erase(rect, selective);
                }

                rect.start_row = self.pos.row + 1;
                rect.end_row = self.rows;
                rect.start_col = 0;
                for row in rect.start_row..rect.end_row {
                    self.set_lineinfo(row, true, DWL_OFF, DHL_OFF);
                }
                if rect.end_row > rect.start_row {
                    self.erase(rect, selective);
                }
            }
            1 => {
                // Erase from start of display to cursor
                let mut rect = VTermRect {
                    start_row: 0,
                    end_row: self.pos.row,
                    start_col: 0,
                    end_col: self.cols,
                };
                for row in rect.start_row..rect.end_row {
                    self.set_lineinfo(row, true, DWL_OFF, DHL_OFF);
                }
                if rect.end_col > rect.start_col {
                    self.erase(rect, selective);
                }

                rect.start_row = self.pos.row;
                rect.end_row = self.pos.row + 1;
                rect.end_col = self.pos.col + 1;
                if rect.end_row > rect.start_row {
                    self.erase(rect, selective);
                }
            }
            2 => {
                // Erase entire display
                let rect = VTermRect {
                    start_row: 0,
                    end_row: self.rows,
                    start_col: 0,
                    end_col: self.cols,
                };
                for row in 0..self.rows {
                    self.set_lineinfo(row, true, DWL_OFF, DHL_OFF);
                }
                self.erase(rect, selective);
            }
            3 => {
                // Erase scrollback
                if let Some(callbacks) = self.callbacks {
                    unsafe {
                        if let Some(sb_clear) = (*callbacks).sb_clear {
                            sb_clear(self.cbdata);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Handle EL (Erase in Line)
    fn handle_el(&mut self, args: &[i64], selective: bool) {
        let mode = csi_arg(args.first().copied().unwrap_or(CSI_ARG_MISSING));

        let mut rect = VTermRect {
            start_row: self.pos.row,
            end_row: self.pos.row + 1,
            start_col: 0,
            end_col: 0,
        };

        match mode {
            i if i == CSI_ARG_MISSING || i == 0 => {
                // Erase from cursor to end of line
                rect.start_col = self.pos.col;
                rect.end_col = self.this_row_width();
            }
            1 => {
                // Erase from start of line to cursor
                rect.start_col = 0;
                rect.end_col = self.pos.col + 1;
            }
            2 => {
                // Erase entire line
                rect.start_col = 0;
                rect.end_col = self.this_row_width();
            }
            _ => return,
        }

        if rect.end_col > rect.start_col {
            self.erase(rect, selective);
        }
    }

    /// Handle SGR (Select Graphic Rendition)
    fn handle_sgr(&mut self, args: &[i64]) {
        if args.is_empty() {
            // Reset all attributes (same as SGR 0)
            self.pen = crate::pen::VTermPen::default();
            self.pen.fg = self.default_fg;
            self.pen.bg = self.default_bg;
            self.setpenattr_bool(crate::pen::VTermAttr::Bold, false);
            self.setpenattr_int(crate::pen::VTermAttr::Underline, 0);
            self.setpenattr_bool(crate::pen::VTermAttr::Italic, false);
            self.setpenattr_bool(crate::pen::VTermAttr::Blink, false);
            self.setpenattr_bool(crate::pen::VTermAttr::Reverse, false);
            self.setpenattr_bool(crate::pen::VTermAttr::Conceal, false);
            self.setpenattr_bool(crate::pen::VTermAttr::Strike, false);
            self.setpenattr_bool(crate::pen::VTermAttr::Overline, false);
            self.setpenattr_int(crate::pen::VTermAttr::Font, 0);
            self.setpenattr_bool(crate::pen::VTermAttr::Small, false);
            self.setpenattr_int(crate::pen::VTermAttr::Baseline, 0);
            self.setpenattr_col(crate::pen::VTermAttr::Foreground, self.default_fg);
            self.setpenattr_col(crate::pen::VTermAttr::Background, self.default_bg);
            self.setpenattr_col(crate::pen::VTermAttr::UnderlineColor, self.pen.underline_color_value());
            return;
        }

        let mut i = 0;
        while i < args.len() {
            let arg = csi_arg(args[i]);

            match arg {
                i if i == CSI_ARG_MISSING || i == 0 => {
                    // Reset all attributes
                    self.pen = crate::pen::VTermPen::default();
                    self.pen.fg = self.default_fg;
                    self.pen.bg = self.default_bg;
                    self.setpenattr_bool(crate::pen::VTermAttr::Bold, false);
                    self.setpenattr_int(crate::pen::VTermAttr::Underline, 0);
                    self.setpenattr_bool(crate::pen::VTermAttr::Italic, false);
                    self.setpenattr_bool(crate::pen::VTermAttr::Blink, false);
                    self.setpenattr_bool(crate::pen::VTermAttr::Reverse, false);
                    self.setpenattr_bool(crate::pen::VTermAttr::Conceal, false);
                    self.setpenattr_bool(crate::pen::VTermAttr::Strike, false);
                    self.setpenattr_bool(crate::pen::VTermAttr::Overline, false);
                    self.setpenattr_int(crate::pen::VTermAttr::Font, 0);
                    self.setpenattr_bool(crate::pen::VTermAttr::Small, false);
                    self.setpenattr_int(crate::pen::VTermAttr::Baseline, 0);
                    self.setpenattr_col(crate::pen::VTermAttr::Foreground, self.default_fg);
                    self.setpenattr_col(crate::pen::VTermAttr::Background, self.default_bg);
                    self.setpenattr_col(crate::pen::VTermAttr::UnderlineColor, self.pen.underline_color_value());
                }
                1 => {
                    self.pen.bold = true;
                    self.setpenattr_bool(crate::pen::VTermAttr::Bold, true);
                }
                2 => {
                    self.pen.small = true;
                    self.setpenattr_bool(crate::pen::VTermAttr::Small, true);
                }
                3 => {
                    self.pen.italic = true;
                    self.setpenattr_bool(crate::pen::VTermAttr::Italic, true);
                }
                4 => {
                    // SGR 4:X (colon sub-param): 0=none, 1=single, 2=double, 3=curly, 4=dotted, 5=dashed
                    let has_subparam =
                        (args[i] as u32 & crate::vterm::CSI_ARG_FLAG_MORE) != 0 && i + 1 < args.len();
                    let style = if has_subparam {
                        i += 1;
                        csi_arg(args[i]) as u32
                    } else {
                        1
                    };
                    self.pen.underline = style;
                    self.setpenattr_int(crate::pen::VTermAttr::Underline, style as c_int);
                }
                5 | 6 => {
                    self.pen.blink = true;
                    self.setpenattr_bool(crate::pen::VTermAttr::Blink, true);
                }
                7 => {
                    self.pen.reverse = true;
                    self.setpenattr_bool(crate::pen::VTermAttr::Reverse, true);
                }
                8 => {
                    self.pen.conceal = true;
                    self.setpenattr_bool(crate::pen::VTermAttr::Conceal, true);
                }
                9 => {
                    self.pen.strike = true;
                    self.setpenattr_bool(crate::pen::VTermAttr::Strike, true);
                }
                10..=19 => {
                    self.pen.font = (arg - 10) as u32;
                    self.setpenattr_int(crate::pen::VTermAttr::Font, (arg - 10) as c_int);
                }
                21 => {
                    self.pen.underline = 2;
                    self.setpenattr_int(crate::pen::VTermAttr::Underline, 2);
                }
                22 => {
                    self.pen.bold = false;
                    self.pen.small = false;
                    self.setpenattr_bool(crate::pen::VTermAttr::Bold, false);
                    self.setpenattr_bool(crate::pen::VTermAttr::Small, false);
                }
                23 => {
                    self.pen.italic = false;
                    self.setpenattr_bool(crate::pen::VTermAttr::Italic, false);
                }
                24 => {
                    self.pen.underline = 0;
                    self.setpenattr_int(crate::pen::VTermAttr::Underline, 0);
                }
                25 => {
                    self.pen.blink = false;
                    self.setpenattr_bool(crate::pen::VTermAttr::Blink, false);
                }
                27 => {
                    self.pen.reverse = false;
                    self.setpenattr_bool(crate::pen::VTermAttr::Reverse, false);
                }
                28 => {
                    self.pen.conceal = false;
                    self.setpenattr_bool(crate::pen::VTermAttr::Conceal, false);
                }
                29 => {
                    self.pen.strike = false;
                    self.setpenattr_bool(crate::pen::VTermAttr::Strike, false);
                }
                30..=37 => {
                    // Set foreground color (ANSI)
                    let idx = (arg - 30) as u8;
                    self.pen.fg = crate::color::VTermColor::indexed(idx);
                    self.setpenattr_col(crate::pen::VTermAttr::Foreground, self.pen.fg);
                }
                38 => {
                    // Extended foreground color (supports both semicolon 38;2;R;G;B / 38;5;N
                    // and ITU T.416 colon 38:2:cs:R:G:B / 38:2::R:G:B / 38:5:N)
                    if let Some(color) = Self::parse_sgr_extended_color(args, &mut i) {
                        self.pen.fg = color;
                        self.setpenattr_col(crate::pen::VTermAttr::Foreground, self.pen.fg);
                    }
                }
                39 => {
                    // Default foreground
                    self.pen.fg = self.default_fg;
                    self.setpenattr_col(crate::pen::VTermAttr::Foreground, self.pen.fg);
                }
                40..=47 => {
                    // Set background color (ANSI)
                    let idx = (arg - 40) as u8;
                    self.pen.bg = crate::color::VTermColor::indexed(idx);
                    self.setpenattr_col(crate::pen::VTermAttr::Background, self.pen.bg);
                }
                48 => {
                    // Extended background color (semicolon & ITU T.416 colon forms)
                    if let Some(color) = Self::parse_sgr_extended_color(args, &mut i) {
                        self.pen.bg = color;
                        self.setpenattr_col(crate::pen::VTermAttr::Background, self.pen.bg);
                    }
                }
                49 => {
                    // Default background
                    self.pen.bg = self.default_bg;
                    self.setpenattr_col(crate::pen::VTermAttr::Background, self.pen.bg);
                }
                53 | 55 => {
                    self.pen.overline = arg == 53;
                    self.setpenattr_bool(crate::pen::VTermAttr::Overline, self.pen.overline);
                }
                58 => {
                    // Extended underline color
                    if let Some(color) = Self::parse_sgr_extended_color(args, &mut i) {
                        self.pen.underline_color = Some(color);
                        self.setpenattr_col(crate::pen::VTermAttr::UnderlineColor, self.pen.underline_color_value());
                    }
                }
                59 => {
                    // Underlines in the color of the text
                    self.pen.underline_color = None;
                    self.setpenattr_col(crate::pen::VTermAttr::UnderlineColor, self.pen.underline_color_value());
                }
                73 => {
                    // Superscript
                    self.pen.baseline = 1; // VTERM_BASELINE_RAISE
                    self.setpenattr_int(crate::pen::VTermAttr::Baseline, 1);
                }
                74 => {
                    // Subscript
                    self.pen.baseline = 2; // VTERM_BASELINE_LOWER
                    self.setpenattr_int(crate::pen::VTermAttr::Baseline, 2);
                }
                75 => {
                    // Normal baseline
                    self.pen.baseline = 0;
                    self.setpenattr_int(crate::pen::VTermAttr::Baseline, 0);
                }
                90..=97 => {
                    // Set bright foreground color
                    let idx = (arg - 90 + 8) as u8;
                    self.pen.fg = crate::color::VTermColor::indexed(idx);
                    self.setpenattr_col(crate::pen::VTermAttr::Foreground, self.pen.fg);
                }
                100..=107 => {
                    // Set bright background color
                    let idx = (arg - 100 + 8) as u8;
                    self.pen.bg = crate::color::VTermColor::indexed(idx);
                    self.setpenattr_col(crate::pen::VTermAttr::Background, self.pen.bg);
                }
                _ => {}
            }

            i += 1;
        }
    }

    /// Parse SGR 38/48/58 extended color parameters in both semicolon (`38;2;R;G;B`, `38;5;N`)
    /// and ITU T.416 colon (`38:2:cs:R:G:B`, `38:2::R:G:B`, `38:2:R:G:B`, `38:5:N`) formats.
    /// Advances `*i` to the last consumed argument index.
    fn parse_sgr_extended_color(args: &[i64], i: &mut usize) -> Option<crate::color::VTermColor> {
        let is_colon_form = (args[*i] as u32 & crate::vterm::CSI_ARG_FLAG_MORE) != 0;
        if is_colon_form {
            // Collect the full colon-chained subparameter group starting after args[*i]
            let start = *i + 1;
            let mut end = start;
            while end < args.len() {
                let more = (args[end] as u32 & crate::vterm::CSI_ARG_FLAG_MORE) != 0;
                end += 1;
                if !more {
                    break;
                }
            }
            if end > start {
                *i = end - 1;
            }
            let sub = &args[start..end];
            if sub.is_empty() {
                return None;
            }
            match csi_arg(sub[0]) {
                2 => {
                    // ITU T.416: 2:cs:R:G:B (len >= 5) or shorthand 2:R:G:B (len == 4)
                    if sub.len() >= 5 {
                        let r = csi_arg(sub[2]) as u8;
                        let g = csi_arg(sub[3]) as u8;
                        let b = csi_arg(sub[4]) as u8;
                        return Some(crate::color::VTermColor::rgb(r, g, b));
                    } else if sub.len() == 4 {
                        let r = csi_arg(sub[1]) as u8;
                        let g = csi_arg(sub[2]) as u8;
                        let b = csi_arg(sub[3]) as u8;
                        return Some(crate::color::VTermColor::rgb(r, g, b));
                    }
                    None
                }
                5 => {
                    if sub.len() >= 2 {
                        let idx = csi_arg(sub[1]) as u8;
                        return Some(crate::color::VTermColor::indexed(idx));
                    }
                    None
                }
                _ => None,
            }
        } else {
            // Legacy semicolon form: 38;2;R;G;B or 38;5;N
            if *i + 1 >= args.len() {
                return None;
            }
            *i += 1;
            let subarg = csi_arg(args[*i]);
            match subarg {
                2 => {
                    if *i + 3 < args.len() {
                        let r = csi_arg(args[*i + 1]) as u8;
                        let g = csi_arg(args[*i + 2]) as u8;
                        let b = csi_arg(args[*i + 3]) as u8;
                        *i += 3;
                        return Some(crate::color::VTermColor::rgb(r, g, b));
                    }
                    None
                }
                5 => {
                    if *i + 1 < args.len() {
                        let idx = csi_arg(args[*i + 1]) as u8;
                        *i += 1;
                        return Some(crate::color::VTermColor::indexed(idx));
                    }
                    None
                }
                _ => None,
            }
        }
    }

    /// Helper to call setpenattr callback with boolean value
    fn setpenattr_bool(&self, attr: crate::pen::VTermAttr, val: bool) {
        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(setpenattr) = (*callbacks).setpenattr {
                    let mut value = super::VTermValue {
                        boolean: val as c_int,
                    };
                    setpenattr(attr, &mut value, self.cbdata);
                }
            }
        }
    }

    /// Helper to call setpenattr callback with integer value
    fn setpenattr_int(&self, attr: crate::pen::VTermAttr, val: c_int) {
        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(setpenattr) = (*callbacks).setpenattr {
                    let mut value = super::VTermValue { number: val };
                    setpenattr(attr, &mut value, self.cbdata);
                }
            }
        }
    }

    /// Helper to call setpenattr callback with color value
    fn setpenattr_col(&self, attr: crate::pen::VTermAttr, col: crate::color::VTermColor) {
        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(setpenattr) = (*callbacks).setpenattr {
                    let mut value = super::VTermValue { color: col };
                    setpenattr(attr, &mut value, self.cbdata);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_csi_arg_helpers() {
        assert!(csi_arg_is_missing(CSI_ARG_MISSING));
        assert!(!csi_arg_is_missing(5));

        assert_eq!(csi_arg_or(CSI_ARG_MISSING, 10), 10);
        assert_eq!(csi_arg_or(5, 10), 5);

        assert_eq!(csi_arg_count(CSI_ARG_MISSING), 1);
        assert_eq!(csi_arg_count(0), 1);
        assert_eq!(csi_arg_count(5), 5);
    }

    #[test]
    fn test_tabstops() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);

        // Default tab stops at every 8 columns
        assert!(state.is_col_tabstop(0));
        assert!(state.is_col_tabstop(8));
        assert!(state.is_col_tabstop(16));
        assert!(!state.is_col_tabstop(1));
        assert!(!state.is_col_tabstop(7));

        // Clear a tab stop
        state.clear_col_tabstop(8);
        assert!(!state.is_col_tabstop(8));

        // Set a new tab stop
        state.set_col_tabstop(5);
        assert!(state.is_col_tabstop(5));
    }

    #[test]
    fn test_cursor_movement() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);

        // Test CUU (cursor up)
        state.pos.row = 10;
        state.on_csi(b"", &[3], 1, b"", b'A');
        assert_eq!(state.pos.row, 7);

        // Test CUD (cursor down)
        state.on_csi(b"", &[2], 1, b"", b'B');
        assert_eq!(state.pos.row, 9);

        // Test CUF (cursor forward)
        state.pos.col = 10;
        state.on_csi(b"", &[5], 1, b"", b'C');
        assert_eq!(state.pos.col, 15);

        // Test CUB (cursor back)
        state.on_csi(b"", &[3], 1, b"", b'D');
        assert_eq!(state.pos.col, 12);
    }

    #[test]
    fn test_cursor_position() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);

        // Test CUP (cursor position)
        state.on_csi(b"", &[10, 20], 2, b"", b'H');
        assert_eq!(state.pos.row, 9); // 1-based to 0-based
        assert_eq!(state.pos.col, 19);

        // Test with defaults
        state.on_csi(b"", &[CSI_ARG_MISSING, CSI_ARG_MISSING], 2, b"", b'H');
        assert_eq!(state.pos.row, 0);
        assert_eq!(state.pos.col, 0);
    }

    #[test]
    fn test_control_characters() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);

        // Test BS (backspace)
        state.pos.col = 5;
        state.on_control(0x08);
        assert_eq!(state.pos.col, 4);

        // Test CR (carriage return)
        state.pos.col = 10;
        state.on_control(0x0d);
        assert_eq!(state.pos.col, 0);

        // Test LF (line feed)
        state.pos.row = 5;
        state.on_control(0x0a);
        assert_eq!(state.pos.row, 6);
    }

    #[test]
    fn test_scroll_region() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);

        // Set scroll region
        state.on_csi(b"", &[5, 20], 2, b"", b'r');
        assert_eq!(state.scrollregion_top, 4); // 1-based to 0-based
        assert_eq!(state.scrollregion_bottom, 20);
    }

    #[test]
    fn test_sgr() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);

        // Test bold
        state.on_csi(b"", &[1], 1, b"", b'm');
        assert!(state.pen.bold);

        // Test italic
        state.on_csi(b"", &[3], 1, b"", b'm');
        assert!(state.pen.italic);

        // Test reset
        state.on_csi(b"", &[0], 1, b"", b'm');
        assert!(!state.pen.bold);
        assert!(!state.pen.italic);

        // Test foreground color
        state.on_csi(b"", &[31], 1, b"", b'm'); // Red
        assert!(state.pen.fg.is_indexed());
    }

    #[test]
    fn test_sgr_keeps_pending_wrap() {
        let mut state = VTermState::new(std::ptr::null_mut(), 4, 5);
        state.on_text(b"abcde");
        assert!(state.at_phantom);
        state.on_csi(b"", &[31], 1, b"", b'm');
        assert!(state.at_phantom);
        state.on_text(b"f");
        assert_eq!((state.pos.row, state.pos.col), (1, 1));
    }

    #[test]
    fn test_empty_margins_are_ignored() {
        let mut state = VTermState::new(std::ptr::null_mut(), 5, 20);
        for args in [[10, 20], [3, 3], [4, 2]] {
            state.on_csi(b"", &args, 2, b"", b'r');
            assert_eq!((state.scrollregion_top, state.scrollregion_bottom), (0, -1));
        }
        state.mode.leftrightmargin = true;
        state.on_csi(b"", &[30, 40], 2, b"", b's');
        assert_eq!((state.scrollregion_left, state.scrollregion_right), (0, -1));
        state.on_csi(b"", &[2, 4], 2, b"", b'r');
        assert_eq!((state.scrollregion_top, state.scrollregion_bottom), (1, 4));
    }

    #[test]
    fn test_erase_in_display() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);
        state.pos.row = 10;
        state.pos.col = 40;

        // ED 0 - erase from cursor to end of screen
        state.on_csi(b"", &[0], 1, b"", b'J');

        // ED 1 - erase from start of screen to cursor
        state.on_csi(b"", &[1], 1, b"", b'J');

        // ED 2 - erase entire screen
        state.on_csi(b"", &[2], 1, b"", b'J');
    }

    #[test]
    fn test_erase_in_line() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);
        state.pos.row = 10;
        state.pos.col = 40;

        // EL 0 - erase from cursor to end of line
        state.on_csi(b"", &[0], 1, b"", b'K');

        // EL 1 - erase from start of line to cursor
        state.on_csi(b"", &[1], 1, b"", b'K');

        // EL 2 - erase entire line
        state.on_csi(b"", &[2], 1, b"", b'K');
    }

    #[test]
    fn test_insert_delete_lines() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);
        state.pos.row = 10;

        // IL - insert lines
        state.on_csi(b"", &[3], 1, b"", b'L');

        // DL - delete lines
        state.on_csi(b"", &[2], 1, b"", b'M');
    }

    #[test]
    fn test_insert_delete_chars() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);
        state.pos.col = 10;

        // ICH - insert characters
        state.on_csi(b"", &[5], 1, b"", b'@');

        // DCH - delete characters
        state.on_csi(b"", &[3], 1, b"", b'P');
    }

    #[test]
    fn test_dec_modes() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);

        // DECSET 25 - show cursor
        state.on_csi(b"?", &[25], 1, b"", b'h');
        assert!(state.mode.cursor_visible);

        // DECRST 25 - hide cursor
        state.on_csi(b"?", &[25], 1, b"", b'l');
        assert!(!state.mode.cursor_visible);

        // DECSET 1 - application cursor keys
        state.on_csi(b"?", &[1], 1, b"", b'h');
        assert!(state.mode.cursor);

        // DECRST 1 - normal cursor keys
        state.on_csi(b"?", &[1], 1, b"", b'l');
        assert!(!state.mode.cursor);
    }

    #[test]
    fn test_line_position() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);

        // VPA - vertical position absolute
        state.on_csi(b"", &[15], 1, b"", b'd');
        assert_eq!(state.pos.row, 14); // 1-based to 0-based

        // HPA - horizontal position absolute
        state.on_csi(b"", &[25], 1, b"", b'`');
        assert_eq!(state.pos.col, 24); // 1-based to 0-based
    }

    #[test]
    fn test_cnl_cpl() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);
        state.pos.row = 10;
        state.pos.col = 30;

        // CNL - cursor next line
        state.on_csi(b"", &[3], 1, b"", b'E');
        assert_eq!(state.pos.row, 13);
        assert_eq!(state.pos.col, 0);

        // CPL - cursor previous line
        state.pos.col = 20;
        state.on_csi(b"", &[2], 1, b"", b'F');
        assert_eq!(state.pos.row, 11);
        assert_eq!(state.pos.col, 0);
    }

    #[test]
    fn test_cha_cht() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);

        // CHA - cursor horizontal absolute
        state.on_csi(b"", &[35], 1, b"", b'G');
        assert_eq!(state.pos.col, 34); // 1-based to 0-based

        // CHT - cursor horizontal tab
        state.pos.col = 5;
        state.on_csi(b"", &[2], 1, b"", b'I');
        // Should move to next tab stop (8), then next (16)
        assert_eq!(state.pos.col, 16);
    }

    #[test]
    fn test_sgr_underline_styles() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);

        // Single underline
        state.on_csi(b"", &[4], 1, b"", b'm');
        assert_eq!(state.pen.underline, 1);

        // Double underline (SGR 21)
        state.on_csi(b"", &[21], 1, b"", b'm');
        assert_eq!(state.pen.underline, 2);

        // No underline
        state.on_csi(b"", &[24], 1, b"", b'm');
        assert_eq!(state.pen.underline, 0);
    }

    #[test]
    fn test_sgr_underline_colon_subparam() {
        use crate::vterm::CSI_ARG_FLAG_MORE;
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);

        // SGR 4:0 = no underline
        state.on_csi(b"", &[4 | CSI_ARG_FLAG_MORE as i64, 0], 2, b"", b'm');
        assert_eq!(state.pen.underline, 0);

        // SGR 4:1 = single underline
        state.on_csi(b"", &[4 | CSI_ARG_FLAG_MORE as i64, 1], 2, b"", b'm');
        assert_eq!(state.pen.underline, 1);

        // SGR 4:2 = double underline
        state.on_csi(b"", &[4 | CSI_ARG_FLAG_MORE as i64, 2], 2, b"", b'm');
        assert_eq!(state.pen.underline, 2);

        // SGR 4:3 = curly underline
        state.on_csi(b"", &[4 | CSI_ARG_FLAG_MORE as i64, 3], 2, b"", b'm');
        assert_eq!(state.pen.underline, 3);

        // SGR 4:4 = dotted underline
        state.on_csi(b"", &[4 | CSI_ARG_FLAG_MORE as i64, 4], 2, b"", b'm');
        assert_eq!(state.pen.underline, 4);

        // SGR 4:5 = dashed underline
        state.on_csi(b"", &[4 | CSI_ARG_FLAG_MORE as i64, 5], 2, b"", b'm');
        assert_eq!(state.pen.underline, 5);
    }

    #[test]
    fn test_sgr_colors_256() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);

        // 256-color foreground: SGR 38;5;123
        state.on_csi(b"", &[38, 5, 123], 3, b"", b'm');
        assert!(state.pen.fg.is_indexed());
        assert_eq!(state.pen.fg.get_index(), Some(123));

        // 256-color background: SGR 48;5;200
        state.on_csi(b"", &[48, 5, 200], 3, b"", b'm');
        assert!(state.pen.bg.is_indexed());
        assert_eq!(state.pen.bg.get_index(), Some(200));
    }

    #[test]
    fn test_sgr_colors_rgb() {
        let mut state = VTermState::new(std::ptr::null_mut(), 24, 80);

        // RGB foreground: SGR 38;2;100;150;200
        state.on_csi(b"", &[38, 2, 100, 150, 200], 5, b"", b'm');
        assert!(state.pen.fg.is_rgb());
        assert_eq!(state.pen.fg.get_rgb(), Some((100, 150, 200)));

        // RGB background: SGR 48;2;50;75;100
        state.on_csi(b"", &[48, 2, 50, 75, 100], 5, b"", b'm');
        assert!(state.pen.bg.is_rgb());
        assert_eq!(state.pen.bg.get_rgb(), Some((50, 75, 100)));
    }
}
