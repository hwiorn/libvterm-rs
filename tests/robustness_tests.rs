//! Input that no program should send must not end the process: a panic in a
//! function for C aborts it.

use libvterm_rs::*;
use std::os::raw::c_char;

struct Term(*mut VTerm);

impl Term {
    fn new(rows: i32, cols: i32) -> Self {
        let vt = vterm_new(rows, cols);
        vterm_set_utf8(vt, 1);
        let screen = vterm_obtain_screen(vt);
        vterm_screen_enable_altscreen(screen, 1);
        vterm_screen_enable_reflow(screen, true);
        vterm_screen_reset(screen, 1);
        Term(vt)
    }

    fn write(&self, bytes: &[u8]) {
        vterm_input_write(self.0, bytes.as_ptr() as *const c_char, bytes.len());
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        vterm_free(self.0);
    }
}

#[test]
fn many_or_huge_parameters() {
    let term = Term::new(5, 20);
    for count in [16, 17, 31, 32, 33, 500] {
        for final_byte in "mHhlrJqtp".chars() {
            for intro in ["\x1b[", "\x1b[?", "\x1b[>"] {
                for separator in [";", ":", "99999999999999999999999999;"] {
                    term.write(format!("{intro}{}1{final_byte}", separator.repeat(count)).as_bytes());
                }
            }
        }
    }
    // Colors for text, background and underline take 17 parameters with two others.
    term.write(b"\x1b[!p\x1b[H\x1b[0;1;38;2;1;2;3;48;2;4;5;6;58;2;7;8;9mA");
    let mut cell = VTermScreenCell::default();
    vterm_screen_get_cell(vterm_obtain_screen(term.0), VTermPos { row: 0, col: 0 }, &mut cell);
    assert_eq!(cell.fg.get_rgb(), Some((1, 2, 3)));
    assert_eq!(cell.bg.get_rgb(), Some((4, 5, 6)));
    assert_eq!(cell.underline_color.get_rgb(), Some((7, 8, 9)));
}

#[test]
fn random_input() {
    let pieces: &[&[u8]] = &[
        b"\x1b[", b"\x1b[?", b"\x1b]", b"\x1bP", b"\x1b_", b"\x1b", b"\x07", b"\x1b\\", b"\x9b", b"\x18",
        b";", b":", b"0", b"1", b"2", b"5", b"9", b"38", b"999", b"4294967296", b"2147483647",
        b"m", b"H", b"r", b"s", b"J", b"K", b"L", b"M", b"P", b"@", b"X", b"S", b"T", b"A", b"B", b"C", b"D",
        b"G", b"d", b"h", b"l", b"q", b"t", b"p", b"n", b"c", b"g", b"Z", b"I", b"b", b"'", b" ", b"$", b"!",
        b"$p", b"P$q", b" q", b"\"q", b"69h", b"47h", b"1049h", b"1049l", b"6h", b"7l", b"\t", b"\r", b"\n", b"\x08", b"\x0e", b"\x0f",
        b"(0", b"#8", b"7", b"8", b"abc", "한글".as_bytes(), "e\u{301}".as_bytes(), "👨‍👩‍👧".as_bytes(),
        b"\xff", b"\xf0\x9f", b"\xc3",
    ];
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    for _ in 0..60 {
        let term = Term::new(1 + next(8) as i32, 1 + next(30) as i32);
        for _ in 0..400 {
            let bytes: Vec<u8> = (0..1 + next(12)).flat_map(|_| pieces[next(pieces.len())].to_vec()).collect();
            term.write(&bytes);
            if next(20) == 0 {
                vterm_set_size(term.0, 1 + next(10) as i32, 1 + next(40) as i32);
            }
        }
    }
}
