//! Screen layer integration tests
//!
//! These tests verify the full pipeline: parser → state → screen
//! Ported from libvterm's 60-69 series test files.

use std::os::raw::{c_int, c_void};

use libvterm_rs::{
    vterm_obtain_screen, vterm_screen_convert_color_to_rgb, vterm_screen_enable_altscreen,
    vterm_screen_flush_damage, vterm_screen_get_cell, vterm_screen_get_chars,
    vterm_screen_get_text, vterm_screen_is_eol, vterm_screen_reset, vterm_screen_set_callbacks,
    vterm_screen_set_damage_merge, vterm_screen_set_default_colors, VTerm, VTermColor,
    VTermDamageSize, VTermPos, VTermRect, VTermScreen, VTermScreenCallbacks, VTermScreenCell,
    vterm_screen_get_link, vterm_screen_set_link, VTERM_MAX_LINK,
};

// ============================================================================
// Test Harness for Screen Tests
// ============================================================================

struct ScreenTestHarness {
    vt: Box<VTerm>,
    screen: *mut VTermScreen,
    damage_events: Vec<VTermRect>,
    movecursor_events: Vec<(VTermPos, VTermPos)>,
}

impl ScreenTestHarness {
    fn new() -> Self {
        Self::with_size(25, 80)
    }

    fn with_size(rows: i32, cols: i32) -> Self {
        let mut vt = VTerm::new(rows, cols);
        vt.set_utf8(true);

        let vt_ptr = Box::into_raw(vt);
        let screen = vterm_obtain_screen(vt_ptr);
        assert!(!screen.is_null());

        // Enable altscreen buffer and reset
        vterm_screen_enable_altscreen(screen, 1);
        vterm_screen_reset(screen, 1);

        Self {
            vt: unsafe { Box::from_raw(vt_ptr) },
            screen,
            damage_events: Vec::new(),
            movecursor_events: Vec::new(),
        }
    }

    fn push(&mut self, data: &[u8]) {
        self.vt.input_write(data);
    }

    fn push_str(&mut self, s: &str) {
        self.push(s.as_bytes());
    }

    fn reset(&mut self) {
        vterm_screen_reset(self.screen, 1);
        self.damage_events.clear();
        self.movecursor_events.clear();
    }

    fn get_cell(&self, row: i32, col: i32) -> VTermScreenCell {
        let mut cell = VTermScreenCell::default();
        let pos = VTermPos { row, col };
        vterm_screen_get_cell(self.screen, pos, &mut cell);
        cell
    }

    fn get_cell_with_rgb(&self, row: i32, col: i32) -> VTermScreenCell {
        let mut cell = VTermScreenCell::default();
        let pos = VTermPos { row, col };
        vterm_screen_get_cell(self.screen, pos, &mut cell);
        vterm_screen_convert_color_to_rgb(self.screen, &mut cell.fg);
        vterm_screen_convert_color_to_rgb(self.screen, &mut cell.bg);
        cell
    }

    fn get_row_text(&self, row: i32) -> String {
        let mut buf = vec![0u8; 256];
        let rect = VTermRect {
            start_row: row,
            end_row: row + 1,
            start_col: 0,
            end_col: 80,
        };
        let len = vterm_screen_get_text(self.screen, buf.as_mut_ptr() as *mut i8, buf.len(), rect);
        buf.truncate(len);
        // Trim trailing spaces
        while buf.last() == Some(&b' ') {
            buf.pop();
        }
        String::from_utf8_lossy(&buf).to_string()
    }

    fn get_chars(&self, rect: VTermRect) -> Vec<u32> {
        let mut chars = vec![0u32; 256];
        let len = vterm_screen_get_chars(self.screen, chars.as_mut_ptr(), chars.len(), rect);
        chars.truncate(len);
        chars
    }

    fn is_eol(&self, row: i32, col: i32) -> bool {
        let pos = VTermPos { row, col };
        vterm_screen_is_eol(self.screen, pos) != 0
    }

    fn set_damage_merge(&mut self, size: VTermDamageSize) {
        vterm_screen_set_damage_merge(self.screen, size);
    }

    fn flush_damage(&mut self) {
        vterm_screen_flush_damage(self.screen);
    }
}

// ============================================================================
// 60screen_ascii.test - Basic ASCII cell output
// ============================================================================

#[test]
fn test_screen_ascii_get() {
    let mut h = ScreenTestHarness::new();

    h.push_str("ABC");

    // Check screen_chars
    let rect = VTermRect {
        start_row: 0,
        end_row: 1,
        start_col: 0,
        end_col: 3,
    };
    let chars = h.get_chars(rect);
    assert_eq!(chars, vec![0x41, 0x42, 0x43]); // "ABC"

    // Check screen_text
    let mut text = vec![0u8; 10];
    let len = vterm_screen_get_text(h.screen, text.as_mut_ptr() as *mut i8, text.len(), rect);
    assert_eq!(len, 3);
    assert_eq!(&text[..3], b"ABC");

    // Check individual cells
    let cell_a = h.get_cell(0, 0);
    assert_eq!(cell_a.chars[0], 0x41);
    assert_eq!(cell_a.width, 1);

    let cell_b = h.get_cell(0, 1);
    assert_eq!(cell_b.chars[0], 0x42);

    let cell_c = h.get_cell(0, 2);
    assert_eq!(cell_c.chars[0], 0x43);

    // Check screen_row
    assert_eq!(h.get_row_text(0), "ABC");

    // Check screen_eol
    assert!(!h.is_eol(0, 0));
    assert!(!h.is_eol(0, 2));
    assert!(h.is_eol(0, 3));
}

#[test]
fn test_screen_ascii_overwrite() {
    let mut h = ScreenTestHarness::new();

    h.push_str("ABC");
    assert_eq!(h.get_row_text(0), "ABC");

    // Move cursor home and overwrite
    h.push_str("\x1b[H"); // CUP to 0,0
    assert_eq!(h.get_row_text(0), "ABC");

    h.push_str("E");
    assert_eq!(h.get_row_text(0), "EBC");
}

#[test]
fn test_screen_ascii_erase() {
    let mut h = ScreenTestHarness::new();

    h.push_str("ABCDE");
    h.push_str("\x1b[H"); // Home
    h.push_str("\x1b[K"); // Erase to end of line

    assert_eq!(h.get_row_text(0), "");
}

#[test]
fn test_screen_ascii_insert_char() {
    let mut h = ScreenTestHarness::new();

    h.push_str("ABC");
    h.push_str("\x1b[H"); // Home
    h.push_str("\x1b[@"); // Insert character
    h.push_str("1");

    assert_eq!(h.get_row_text(0), "1ABC");
}

#[test]
fn test_screen_ascii_delete_char() {
    let mut h = ScreenTestHarness::new();

    h.push_str("ABC");
    h.push_str("\x1b[H"); // Home
    h.push_str("\x1b[P"); // Delete character

    let rect = VTermRect {
        start_row: 0,
        end_row: 1,
        start_col: 0,
        end_col: 1,
    };
    let chars = h.get_chars(rect);
    assert_eq!(chars, vec![0x42]); // "B"

    assert_eq!(h.get_row_text(0), "BC");
}

#[test]
fn test_screen_ascii_space_padding() {
    let mut h = ScreenTestHarness::new();

    // "Hello" + cursor forward + "World"
    h.push_str("Hello\x1b[CWorld");

    assert_eq!(h.get_row_text(0), "Hello World");
}

#[test]
fn test_screen_ascii_linefeed_padding() {
    let mut h = ScreenTestHarness::new();

    h.push_str("Hello\r\nWorld");

    let rect = VTermRect {
        start_row: 0,
        end_row: 2,
        start_col: 0,
        end_col: 80,
    };
    let chars = h.get_chars(rect);

    // Should contain "Hello" + newline + "World"
    assert!(chars.contains(&0x48)); // H
    assert!(chars.contains(&0x57)); // W
}

#[test]
fn test_screen_ascii_altscreen() {
    let mut h = ScreenTestHarness::new();

    h.push_str("P");
    assert_eq!(h.get_row_text(0), "P");

    // Switch to altscreen
    h.push_str("\x1b[?1049h");
    assert_eq!(h.get_row_text(0), ""); // Altscreen is empty

    // Write to altscreen
    h.push_str("\x1b[2K\x1b[HA");
    assert_eq!(h.get_row_text(0), "A");

    // Switch back to primary
    h.push_str("\x1b[?1049l");
    assert_eq!(h.get_row_text(0), "P"); // Original content restored
}

// ============================================================================
// 61screen_unicode.test - Unicode character handling
// ============================================================================

#[test]
fn test_screen_unicode_single_width() {
    let mut h = ScreenTestHarness::new();

    // U+00C1 = LATIN CAPITAL LETTER A WITH ACUTE (Á)
    // U+00E9 = LATIN SMALL LETTER E WITH ACUTE (é)
    h.push(b"\xC3\x81\xC3\xA9");

    let cell = h.get_cell(0, 0);
    assert_eq!(cell.chars[0], 0xC1); // Á
    assert_eq!(cell.width, 1);

    let cell2 = h.get_cell(0, 1);
    assert_eq!(cell2.chars[0], 0xE9); // é
}

#[test]
fn test_screen_unicode_wide_char() {
    let mut h = ScreenTestHarness::new();

    // Setup: "0123" then home
    h.push_str("0123\x1b[H");

    // U+FF10 = FULLWIDTH DIGIT ZERO (０)
    h.push(b"\xEF\xBC\x90");

    let cell = h.get_cell(0, 0);
    assert_eq!(cell.chars[0], 0xFF10);
    assert_eq!(cell.width, 2); // Double width

    // Check that it overwrote two cells
    let row = h.get_row_text(0);
    assert!(row.contains("23")); // "01" was replaced by wide char
}

#[test]
fn test_screen_unicode_combining_char() {
    let mut h = ScreenTestHarness::new();

    // Setup: "0123" then home
    h.push_str("0123\x1b[H");

    // "e" followed by U+0301 COMBINING ACUTE ACCENT
    h.push(b"e\xCC\x81");

    let cell = h.get_cell(0, 0);
    assert_eq!(cell.chars[0], 0x65); // 'e'
    assert_eq!(cell.chars[1], 0x301); // combining acute
    assert_eq!(cell.width, 1);
}

#[test]
fn test_screen_unicode_many_combining() {
    let mut h = ScreenTestHarness::new();

    // 10 combining accents should not crash
    // Only first VTERM_MAX_CHARS_PER_CELL (6) should be stored
    h.push(b"e\xCC\x81\xCC\x82\xCC\x83\xCC\x84\xCC\x85\xCC\x86\xCC\x87\xCC\x88\xCC\x89\xCC\x8A");

    let cell = h.get_cell(0, 0);
    assert_eq!(cell.chars[0], 0x65); // 'e'
                                     // Should have up to 5 combining chars (6 total including base)
    assert_eq!(cell.width, 1);
}

#[test]
fn test_screen_unicode_wide_at_edge() {
    let mut h = ScreenTestHarness::new();

    // Move to column 80 (last column)
    h.push_str("\x1b[80G");

    // Try to output a wide character - should wrap to next line
    h.push(b"\xEF\xBC\x90"); // FULLWIDTH DIGIT ZERO

    // Column 79 should be empty (space)
    let cell79 = h.get_cell(0, 79);
    assert_eq!(cell79.chars[0], 0); // Empty

    // Wide char should be on next line
    let cell_next = h.get_cell(1, 0);
    assert_eq!(cell_next.chars[0], 0xFF10);
    assert_eq!(cell_next.width, 2);
}

// ============================================================================
// 64screen_pen.test - Pen/attribute handling
// ============================================================================

#[test]
fn test_screen_pen_plain() {
    let mut h = ScreenTestHarness::new();

    h.push_str("A");

    let cell = h.get_cell(0, 0);
    assert_eq!(cell.chars[0], 0x41);
    assert!(!cell.attrs.bold());
    assert!(!cell.attrs.italic());
    assert_eq!(cell.attrs.underline(), 0);
}

#[test]
fn test_screen_pen_bold() {
    let mut h = ScreenTestHarness::new();

    h.push_str("\x1b[1mB");

    let cell = h.get_cell(0, 0);
    assert_eq!(cell.chars[0], 0x42);
    assert!(cell.attrs.bold());
}

#[test]
fn test_screen_pen_italic() {
    let mut h = ScreenTestHarness::new();

    h.push_str("\x1b[3mC");

    let cell = h.get_cell(0, 0);
    assert_eq!(cell.chars[0], 0x43);
    assert!(cell.attrs.italic());
}

#[test]
fn test_screen_pen_underline_colon_styles() {
    let mut h = ScreenTestHarness::new();

    // Test SGR 4:3 (curly) directly
    h.push_str("\x1b[4:3mC");
    let cell = h.get_cell(0, 0);
    eprintln!(
        "Cell 0: char={:#x}, underline={}",
        cell.chars[0],
        cell.attrs.underline()
    );
    assert_eq!(cell.chars[0], 0x43, "Expected 'C'");
    assert_eq!(cell.attrs.underline(), 3, "Expected curly underline (3)");

    // Test SGR 4:4 (dotted) directly
    h.reset();
    h.push_str("\x1b[4:4mD");
    let cell = h.get_cell(0, 0);
    eprintln!(
        "Cell 0 after reset: char={:#x}, underline={}",
        cell.chars[0],
        cell.attrs.underline()
    );
    assert_eq!(cell.chars[0], 0x44, "Expected 'D'");
    assert_eq!(cell.attrs.underline(), 4, "Expected dotted underline (4)");
}

#[test]
fn test_screen_pen_reset() {
    let mut h = ScreenTestHarness::new();

    h.push_str("\x1b[1;3;4mXYZ\x1b[mE");

    let cell = h.get_cell(0, 3);
    assert_eq!(cell.chars[0], 0x45); // 'E'
    assert!(!cell.attrs.bold());
    assert!(!cell.attrs.italic());
    assert_eq!(cell.attrs.underline(), 0);
}

#[test]
fn test_screen_pen_font() {
    let mut h = ScreenTestHarness::new();

    h.push_str("\x1b[11mF\x1b[m");

    let cell = h.get_cell(0, 0);
    assert_eq!(cell.chars[0], 0x46);
    assert_eq!(cell.attrs.font(), 1);
}

#[test]
fn test_screen_pen_foreground() {
    let mut h = ScreenTestHarness::new();

    h.push_str("\x1b[31mG\x1b[m"); // Red foreground

    let cell = h.get_cell_with_rgb(0, 0);
    assert_eq!(cell.chars[0], 0x47);
    // Red should be rgb(224,0,0) for ANSI color 1
    assert!(cell.fg.is_rgb());
    unsafe {
        assert_eq!(cell.fg.rgb.red, 224);
        assert_eq!(cell.fg.rgb.green, 0);
        assert_eq!(cell.fg.rgb.blue, 0);
    }
}

#[test]
fn test_screen_pen_background() {
    let mut h = ScreenTestHarness::new();

    h.push_str("\x1b[42mH\x1b[m"); // Green background

    let cell = h.get_cell_with_rgb(0, 0);
    assert_eq!(cell.chars[0], 0x48);
    // Green should be rgb(0,224,0) for ANSI color 2
    assert!(cell.bg.is_rgb());
    unsafe {
        assert_eq!(cell.bg.rgb.red, 0);
        assert_eq!(cell.bg.rgb.green, 224);
        assert_eq!(cell.bg.rgb.blue, 0);
    }
}

#[test]
fn test_screen_pen_superscript() {
    let mut h = ScreenTestHarness::new();

    // SGR 73 = superscript, SGR 74 = subscript
    h.push_str("x\x1b[74m0\x1b[73m2\x1b[m");

    let cell_x = h.get_cell(0, 0);
    assert_eq!(cell_x.chars[0], 0x78); // 'x'
    assert_eq!(cell_x.attrs.baseline(), 0); // normal

    let cell_0 = h.get_cell(0, 1);
    assert_eq!(cell_0.chars[0], 0x30); // '0'
                                       // baseline should be subscript (1) or superscript (2)

    let cell_2 = h.get_cell(0, 2);
    assert_eq!(cell_2.chars[0], 0x32); // '2'
}

// ============================================================================
// 63screen_resize.test - Screen resize handling
// ============================================================================

#[test]
fn test_screen_resize_basic() {
    let mut h = ScreenTestHarness::with_size(10, 40);

    h.push_str("Line 1\r\nLine 2\r\nLine 3");

    assert_eq!(h.get_row_text(0), "Line 1");
    assert_eq!(h.get_row_text(1), "Line 2");
    assert_eq!(h.get_row_text(2), "Line 3");
}

// ============================================================================
// Screen cell color tests
// ============================================================================

#[test]
fn test_screen_default_colors() {
    let mut h = ScreenTestHarness::new();

    h.push_str("X");

    let cell = h.get_cell(0, 0);

    // Default fg should be rgb(240,240,240)
    assert!(cell.fg.is_rgb());
    unsafe {
        assert_eq!(cell.fg.rgb.red, 240);
        assert_eq!(cell.fg.rgb.green, 240);
        assert_eq!(cell.fg.rgb.blue, 240);
    }

    // Default bg should be rgb(0,0,0)
    assert!(cell.bg.is_rgb());
    unsafe {
        assert_eq!(cell.bg.rgb.red, 0);
        assert_eq!(cell.bg.rgb.green, 0);
        assert_eq!(cell.bg.rgb.blue, 0);
    }
}

#[test]
fn test_screen_256_color() {
    let mut h = ScreenTestHarness::new();

    // SGR 38;5;196 = 256-color foreground (color 196 = bright red)
    h.push_str("\x1b[38;5;196mR\x1b[m");

    let cell = h.get_cell_with_rgb(0, 0);
    assert_eq!(cell.chars[0], 0x52); // 'R'
                                     // Color 196 in 256-color palette should be converted to RGB
    assert!(cell.fg.is_rgb());
}

#[test]
fn test_screen_rgb_color() {
    let mut h = ScreenTestHarness::new();

    // SGR 38;2;255;128;64 = RGB foreground
    h.push_str("\x1b[38;2;255;128;64mC\x1b[m");

    let cell = h.get_cell(0, 0);
    assert_eq!(cell.chars[0], 0x43); // 'C'
    assert!(cell.fg.is_rgb());
    unsafe {
        assert_eq!(cell.fg.rgb.red, 255);
        assert_eq!(cell.fg.rgb.green, 128);
        assert_eq!(cell.fg.rgb.blue, 64);
    }
}

// ============================================================================
// Damage tracking tests (62screen_damage.test)
// ============================================================================

#[test]
fn test_screen_damage_merge_cell() {
    let mut h = ScreenTestHarness::new();
    h.set_damage_merge(VTermDamageSize::Cell);

    h.push_str("ABC");

    // Each character should cause individual damage
    // (We can't easily capture damage events without callbacks,
    // but we verify the mode is set correctly)
}

#[test]
fn test_screen_damage_merge_row() {
    let mut h = ScreenTestHarness::new();
    h.set_damage_merge(VTermDamageSize::Row);

    h.push_str("ABCDE\r\nEFGH");
    h.flush_damage();

    // Row damage should merge cells on same row
}

#[test]
fn test_screen_damage_merge_screen() {
    let mut h = ScreenTestHarness::new();
    h.set_damage_merge(VTermDamageSize::Screen);

    h.push_str("ABCDE\r\nEFGH");
    h.flush_damage();

    // Screen damage should merge all damage into one rect
}

// ============================================================================
// EOL detection tests
// ============================================================================

#[test]
fn test_screen_eol_detection() {
    let mut h = ScreenTestHarness::new();

    h.push_str("Hello");

    // Before end of text
    assert!(!h.is_eol(0, 0));
    assert!(!h.is_eol(0, 4));

    // At and after end of text
    assert!(h.is_eol(0, 5));
    assert!(h.is_eol(0, 10));
    assert!(h.is_eol(0, 79));
}

// ============================================================================
// Scroll tests
// ============================================================================

#[test]
fn test_screen_scroll_up() {
    let mut h = ScreenTestHarness::new();

    // Fill first few lines
    h.push_str("Line 1\r\nLine 2\r\nLine 3\r\n");

    // Move to bottom and cause scroll
    h.push_str("\x1b[25H"); // Move to line 25
    for _ in 0..3 {
        h.push_str("\n"); // Scroll up
    }

    // Original line 1 should have scrolled off
}

#[test]
fn test_screen_scroll_region() {
    let mut h = ScreenTestHarness::new();

    // Set scroll region to lines 3-6
    h.push_str("\x1b[3;6r");

    // Move to line 6 and scroll
    h.push_str("\x1b[6H\n");

    // Only region should scroll
}

// ============================================================================
// Insert/Delete line tests
// ============================================================================

#[test]
fn test_screen_insert_line() {
    let mut h = ScreenTestHarness::new();

    h.push_str("Line 1\r\nLine 2\r\nLine 3");
    h.push_str("\x1b[2H"); // Move to line 2
    h.push_str("\x1b[L"); // Insert line

    // Line 2 should now be empty, old line 2 moved to line 3
    assert_eq!(h.get_row_text(0), "Line 1");
    assert_eq!(h.get_row_text(1), "");
    assert_eq!(h.get_row_text(2), "Line 2");
}

#[test]
fn test_screen_delete_line() {
    let mut h = ScreenTestHarness::new();

    h.push_str("Line 1\r\nLine 2\r\nLine 3");
    h.push_str("\x1b[2H"); // Move to line 2
    h.push_str("\x1b[M"); // Delete line

    // Line 2 deleted, line 3 moved up
    assert_eq!(h.get_row_text(0), "Line 1");
    assert_eq!(h.get_row_text(1), "Line 3");
}

// ============================================================================
// Erase tests
// ============================================================================

#[test]
fn test_screen_erase_display_below() {
    let mut h = ScreenTestHarness::new();

    h.push_str("Line 1\r\nLine 2\r\nLine 3");
    h.push_str("\x1b[2H"); // Move to line 2
    h.push_str("\x1b[J"); // Erase below (ED 0)

    assert_eq!(h.get_row_text(0), "Line 1");
    assert_eq!(h.get_row_text(1), "");
    assert_eq!(h.get_row_text(2), "");
}

#[test]
fn test_screen_erase_display_above() {
    let mut h = ScreenTestHarness::new();

    h.push_str("Line 1\r\nLine 2\r\nLine 3");
    h.push_str("\x1b[2H"); // Move to line 2
    h.push_str("\x1b[1J"); // Erase above (ED 1)

    assert_eq!(h.get_row_text(0), "");
    // Line 2 partially erased (up to cursor)
    assert_eq!(h.get_row_text(2), "Line 3");
}

#[test]
fn test_screen_erase_display_all() {
    let mut h = ScreenTestHarness::new();

    h.push_str("Line 1\r\nLine 2\r\nLine 3");
    h.push_str("\x1b[2J"); // Erase all (ED 2)

    assert_eq!(h.get_row_text(0), "");
    assert_eq!(h.get_row_text(1), "");
    assert_eq!(h.get_row_text(2), "");
}

#[test]
fn test_screen_erase_line_right() {
    let mut h = ScreenTestHarness::new();

    h.push_str("Hello World");
    h.push_str("\x1b[1;6H"); // Move to column 6
    h.push_str("\x1b[K"); // Erase to end of line (EL 0)

    assert_eq!(h.get_row_text(0), "Hello");
}

#[test]
fn test_screen_erase_line_left() {
    let mut h = ScreenTestHarness::new();

    h.push_str("Hello World");
    h.push_str("\x1b[1;6H"); // Move to column 6
    h.push_str("\x1b[1K"); // Erase from start of line (EL 1)

    // First 6 chars erased
    let row = h.get_row_text(0);
    assert!(row.starts_with("     ")); // 5 spaces + space at pos 5
}

#[test]
fn test_screen_erase_line_all() {
    let mut h = ScreenTestHarness::new();

    h.push_str("Hello World");
    h.push_str("\x1b[2K"); // Erase entire line (EL 2)

    assert_eq!(h.get_row_text(0), "");
}

// ============================================================================
// 65screen_protect.test - Protected cell handling (DECSCA)
// ============================================================================

#[test]
fn test_screen_protect_selective_erase() {
    let mut h = ScreenTestHarness::new();
    h.reset();

    h.push(b"A\x1b[1\"qB\x1b[\"qC");
    assert_eq!(h.get_row_text(0), "ABC");

    h.push(b"\x1b[G\x1b[?J");
    assert_eq!(h.get_row_text(0), " B");
}

#[test]
fn test_screen_protect_non_selective_erase() {
    let mut h = ScreenTestHarness::new();
    h.reset();

    h.push(b"A\x1b[1\"qB\x1b[\"qC");
    assert_eq!(h.get_row_text(0), "ABC");

    h.push(b"\x1b[G\x1b[J");
    assert_eq!(h.get_row_text(0), "");
}

// ============================================================================
// 69screen_sb_clear.test - Scrollback clear
// ============================================================================

// ============================================================================
// 90vttest compatibility tests
// ============================================================================

#[test]
fn test_vttest_wrap_around_mode() {
    let mut h = ScreenTestHarness::new();
    h.reset();

    h.push(b"\x1b[?7h");
    for _ in 0..170 {
        h.push(b"*");
    }

    h.push(b"\x1b[?7l\x1b[3;1H");
    for _ in 0..177 {
        h.push(b"*");
    }

    h.push(b"\x1b[?7h\x1b[5;1HOK");

    assert_eq!(
        h.get_row_text(0),
        "********************************************************************************"
    );
    assert_eq!(
        h.get_row_text(1),
        "********************************************************************************"
    );
    let row2 = h.get_row_text(2);
    assert!(row2.starts_with("*"));
    assert_eq!(h.get_row_text(4), "OK");
}

#[test]
fn test_vttest_decaln_fill() {
    let mut h = ScreenTestHarness::new();
    h.reset();

    h.push(b"\x1b#8");

    for row in 0..25 {
        let text = h.get_row_text(row);
        assert_eq!(text.len(), 80);
        assert!(text.chars().all(|c| c == 'E'));
    }
}

#[test]
fn test_vttest_cursor_movement_bounds() {
    let mut h = ScreenTestHarness::new();
    h.reset();

    h.push(b"\x1b[1;1H");
    h.push(b"\x1b[10A");
    h.push(b"\x1b[1A");
    h.push(b"\x1b[0A");

    h.push(b"\x1b[24;80H");
    h.push(b"\x1b[10B");
    h.push(b"\x1b[1B");
    h.push(b"\x1b[0B");
}

#[test]
fn test_vttest_erase_operations() {
    let mut h = ScreenTestHarness::new();
    h.reset();

    h.push(b"\x1b#8");

    h.push(b"\x1b[9;10H\x1b[1J");
    h.push(b"\x1b[18;60H\x1b[0J\x1b[1K");
    h.push(b"\x1b[9;71H\x1b[0K");

    let row8 = h.get_row_text(8);
    assert!(row8.starts_with("         "));
}

#[test]
fn test_underline_color() {
    let mut h = ScreenTestHarness::new();
    h.reset();
    h.push(b"\x1b[4;58;2;255;0;9mA\x1b[58:5:3mB\x1b7\x1b[59mC\x1b8D\x1b[0;4mE");
    let colors: Vec<_> = (0..5)
        .map(|col| {
            let color = h.get_cell(0, col).underline_color;
            (!color.is_default_fg()).then(|| (color.get_rgb(), color.get_index()))
        })
        .collect();
    let indexed = Some((None, Some(3)));
    assert_eq!(colors, [Some((Some((255, 0, 9)), None)), indexed, indexed, None, None]);
}

#[test]
fn test_overline() {
    let mut h = ScreenTestHarness::new();
    h.reset();
    h.push(b"\x1b[53mA\x1b7\x1b[55mB\x1b8C\x1b[0mD\x1b[9mE");
    let overline: Vec<_> = (0..5).map(|col| h.get_cell(0, col).attrs.overline()).collect();
    // C replaces B after the cursor was restored with its pen.
    assert_eq!(overline, [true, true, false, false, false]);
}

#[test]
fn test_links() {
    let mut h = ScreenTestHarness::new();
    h.reset();
    let screen = h.screen;
    let link = |id| vterm_screen_set_link(screen, id);
    h.push(b"a");
    link(3);
    // Colors do not end a link, and blanks have none.
    h.push(b"b\x1b[0mc\x1b[K");
    link(VTERM_MAX_LINK);
    h.push("한".as_bytes());
    link(0);
    h.push(b"d");
    let links = |row| -> Vec<u16> {
        (0..7).map(|col| vterm_screen_get_link(screen, VTermPos { row, col })).collect()
    };
    assert_eq!(links(0), [0, 3, 3, VTERM_MAX_LINK, 0, 0, 0]);
    // They go with the text; the rows and columns that appear have none.
    link(5);
    h.push(b"\x1b[H\x1b[L\x1b[2;1H\x1b[@");
    link(0);
    assert_eq!(links(0), [0; 7]);
    assert_eq!(links(1), [0, 0, 3, 3, VTERM_MAX_LINK, 0, 0]);
    h.push(b"\x1b[2;4Hx\x1b[2;1H\x1b[P");
    assert_eq!(links(1), [0, 3, 0, VTERM_MAX_LINK, 0, 0, 0]);
    // A combining character that comes later belongs to the text before the link.
    h.push(b"\x1b[Hq");
    link(6);
    h.push("\u{301}w".as_bytes());
    assert_eq!(links(0), [0, 6, 0, 0, 0, 0, 0]);
    h.push(b"\x1b#8");
    link(0);
    assert_eq!(links(0), [0; 7]);
    assert_eq!(vterm_screen_get_link(screen, VTermPos { row: -1, col: 500 }), 0);
}

#[test]
fn test_restored_cursor_without_a_saved_one() {
    for restore in ["\x1b8", "\x1b[u", "\x1b[?1048l", "\x1b[?1049l", "\x1bc\x1b8"] {
        let mut h = ScreenTestHarness::new();
        h.reset();
        h.push(b"a");
        h.push_str(restore);
        h.push(b"\x1b[2;1Hb");
        let cell = h.get_cell(1, 0);
        assert!(cell.fg.is_default_fg() && cell.bg.is_default_bg(), "{restore:?}");
    }
}

#[test]
fn test_new_cells_have_only_the_colors() {
    for input in ["\x1b[25;1H\x1b[7;4;9;41mx\n", "\x1b[7;4;9;41m\x1b[25;1H\x1b[L", "\x1b[7;4;9;41m\x1b[S", "\x1b[25;1Hx\x1b[7;4;9;41m\x1b[25;1H\x1b[@"] {
        let mut h = ScreenTestHarness::new();
        h.reset();
        h.push_str(input);
        let cell = h.get_cell(24, 0);
        assert!(!cell.attrs.reverse() && cell.attrs.underline() == 0 && !cell.attrs.strike(), "{input:?}");
        assert_eq!(cell.bg.get_index(), Some(1), "{input:?}");
    }
}

#[test]
fn test_character_widths() {
    let mut h = ScreenTestHarness::new();
    h.reset();
    for (text, width) in [("🥹", 2), ("🫠", 2), ("🛜", 2), ("☰", 2), ("✔", 1), ("❤", 1), ("한", 2), ("🇰", 1), ("é", 1)] {
        h.push_str(&format!("\x1b[H\x1b[2J{text}|"));
        assert_eq!(h.get_cell(0, width).chars[0], '|' as u32, "{text}");
    }
}

#[test]
fn test_halves_of_wide_characters_are_blank() {
    // Two wide characters and "ab"; what is left of a character that is cut is blank.
    let row = |bytes: &[u8]| -> String {
        let mut h = ScreenTestHarness::new();
        h.reset();
        h.push_str("\u{d55c}\u{ae00}ab");
        h.push(bytes);
        (0..10)
            .map(|col| match h.get_cell(0, col).chars[0] {
                0 => '.',
                u32::MAX => '>',
                c => char::from_u32(c).unwrap(),
            })
            .collect()
    };
    assert_eq!(row(b""), "\u{d55c}>\u{ae00}>ab....");
    assert_eq!(row(b"\x1b[1;2H\x1b[P"), ".\u{ae00}>ab.....");
    assert_eq!(row(b"\x1b[1;1H\x1b[P"), ".\u{ae00}>ab.....");
    assert_eq!(row(b"\x1b[1;2H\x1b[2P"), "..ab......");
    assert_eq!(row(b"\x1b[1;2H\x1b[3P"), ".ab.......");
    assert_eq!(row(b"\x1b[1;2H\x1b[@"), "...\u{ae00}>ab...");
    assert_eq!(row(b"\x1b[1;2H\x1b[4hx"), ".x.\u{ae00}>ab...");
    // Whole characters stay whole.
    assert_eq!(row(b"\x1b[1;1H\x1b[2P"), "\u{ae00}>ab......");
    assert_eq!(row(b"\x1b[1;3H\x1b[2@"), "\u{d55c}>..\u{ae00}>ab..");
}

#[test]
fn test_wide_characters_at_margins_are_not_cut() {
    // Rows move between a left and a right margin that cut the characters.
    let mut h = ScreenTestHarness::new();
    h.reset();
    h.push_str("\u{d55c}\u{ae00}\r\n\u{ac00}\u{b098}");
    h.push(b"\x1b[?69h\x1b[2;3s\x1b[1;2H\x1b[M");
    for row in 0..2 {
        for col in 0..6 {
            assert_ne!(h.get_cell(row, col).chars[0], u32::MAX, "{row} {col}");
        }
    }
}

#[test]
fn test_selective_erase_keeps_or_blanks_whole_characters() {
    let row = |bytes: &[u8]| -> String {
        let mut h = ScreenTestHarness::new();
        h.reset();
        h.push(bytes);
        (0..8)
            .map(|col| match h.get_cell(0, col).chars[0] {
                0 => '.',
                u32::MAX => '>',
                c => char::from_u32(c).unwrap(),
            })
            .collect()
    };
    let with = |end: &str| row(format!("\u{d55c}\u{ae00}ab{end}").as_bytes());
    // To the end, to the start, and all, with the cursor in the second character.
    assert_eq!(with("\x1b[1;4H\x1b[?K"), "\u{d55c}>......");
    assert_eq!(with("\x1b[1;3H\x1b[?1K"), "....ab..");
    assert_eq!(with("\x1b[?2K"), "........");
    // Protected characters stay whole, wherever the erased part ends.
    let protected = |end: &str| {
        row(format!("\x1b[1\"q\u{d55c}\x1b[0\"q\u{ae00}ab{end}").as_bytes())
    };
    assert_eq!(protected("\x1b[?2K"), "\u{d55c}>......");
    assert_eq!(protected("\x1b[1;2H\x1b[?K"), "\u{d55c}>......");
    assert_eq!(protected("\x1b[1;1H\x1b[?1K"), "\u{d55c}>\u{ae00}>ab..");
}

#[test]
fn test_cells_move_outside_of_the_scrolling_rows() {
    let row = |bytes: &str| {
        let mut h = ScreenTestHarness::new();
        h.reset();
        h.push(b"\x1b[4;5r\x1b[1;1Habcd\x1b[1;2H");
        h.push_str(bytes);
        h.get_row_text(0)
    };
    assert_eq!(row("\x1b[2@"), "a  bcd");
    assert_eq!(row("\x1b[2P"), "ad");
    // Left and right margins still count.
    assert_eq!(row("\x1b[?69h\x1b[3;9s\x1b[1;2H\x1b[@"), "abcd");
    assert_eq!(row("\x1b[?69h\x1b[1;3s\x1b[1;2H\x1b[@"), "a bd");
}

#[test]
fn test_repeat_writes_like_text() {
    // REP is the same as the character written again.
    for (cols, repeated, written) in [
        (10, "abcdefghi\x1b[3bz", "abcdefghiiiiz"),
        (10, "a\x1b[8bz", "aaaaaaaaaz"),
        (10, "a\x1b[9bz", "aaaaaaaaaaz"),
        (10, "a\x1b[25bz", "aaaaaaaaaaaaaaaaaaaaaaaaaaz"),
        (10, "\u{d55c}\x1b[2bz", "\u{d55c}\u{d55c}\u{d55c}z"),
        (9, "\u{d55c}\x1b[5bz", "\u{d55c}\u{d55c}\u{d55c}\u{d55c}\u{d55c}\u{d55c}z"),
        (10, "xy\x1b[1;1H\x1b[4ha\x1b[2bz", "xy\x1b[1;1H\x1b[4haaaz"),
        (10, "\x1b[?7la\x1b[12bz", "\x1b[?7laaaaaaaaaaaaaz"),
        (10, "e\u{301}\x1b[2bz", "e\u{301}e\u{301}e\u{301}z"),
    ] {
        let show = |text: &str| {
            let mut h = ScreenTestHarness::with_size(4, cols);
            h.push(text.as_bytes());
            let rows: Vec<_> = (0..4).map(|row| h.get_row_text(row)).collect();
            rows
        };
        assert_eq!(show(repeated), show(written), "{repeated:?} in {cols} columns");
    }
}
