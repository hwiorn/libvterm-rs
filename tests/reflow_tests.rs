//! Rewrapping of the primary screen when its size changes.

use libvterm_rs::*;
use std::os::raw::{c_char, c_int, c_void};

/// What the callbacks saw.
struct Seen {
    state: *mut VTermState,
    /// The lines that left the screen.
    history: Vec<String>,
    /// Whether each of them goes on in the next one.
    wrapped: Vec<bool>,
    /// The width of the screen that each of them left.
    widths: Vec<c_int>,
    cursor: VTermPos,
}

struct Terminal {
    vt: *mut VTerm,
    screen: *mut VTermScreen,
    seen: Box<Seen>,
}

fn cell_text(cell: &VTermScreenCell) -> String {
    match cell.chars[0] {
        _ if cell.width == 0 => String::new(),
        0 => " ".to_string(),
        c => char::from_u32(c).unwrap().to_string(),
    }
}

unsafe extern "C" fn push_line(
    cols: c_int,
    cells: *const VTermScreenCell,
    user: *mut c_void,
) -> c_int {
    let seen = unsafe { &mut *(user as *mut Seen) };
    let cells = unsafe { std::slice::from_raw_parts(cells, cols as usize) };
    let line: String = cells.iter().map(cell_text).collect();
    seen.history.push(line.trim_end().to_string());
    let next = unsafe { vterm_state_get_lineinfo(seen.state, 0).as_ref() };
    seen.widths.push(cols);
    seen.wrapped.push(next.is_some_and(|line| line.continuation != 0));
    1
}

unsafe extern "C" fn pop_line(cols: c_int, cells: *mut VTermScreenCell, user: *mut c_void) -> c_int {
    let seen = unsafe { &mut *(user as *mut Seen) };
    let cells = unsafe { std::slice::from_raw_parts_mut(cells, cols as usize) };
    // This history is not wrapped again for other widths.
    if seen.widths.pop_if(|width| *width == cols).is_none() {
        return 0;
    }
    let line = seen.history.pop().unwrap();
    seen.wrapped.pop();
    cells.fill(VTermScreenCell { width: 0, ..Default::default() });
    let mut col = 0;
    for c in line.chars() {
        cells[col].chars[0] = c as u32;
        cells[col].attrs.set_bold(true);
        cells[col].width = 1;
        if c > '\u{1100}' {
            cells[col].width = 2;
            cells[col + 1].width = 0;
            col += 1;
        }
        col += 1;
    }
    if seen.wrapped.last() == Some(&true) { 2 } else { 1 }
}

unsafe extern "C" fn move_cursor(
    pos: VTermPos,
    _old: VTermPos,
    _visible: c_int,
    user: *mut c_void,
) -> c_int {
    unsafe { (*(user as *mut Seen)).cursor = pos };
    1
}

static CALLBACKS: VTermScreenCallbacks = VTermScreenCallbacks {
    damage: None,
    moverect: None,
    movecursor: Some(move_cursor),
    settermprop: None,
    bell: None,
    resize: None,
    sb_pushline: Some(push_line),
    sb_popline: Some(pop_line),
    sb_clear: None,
};

impl Terminal {
    fn new(rows: c_int, cols: c_int) -> Self {
        let vt = vterm_new(rows, cols);
        vterm_set_utf8(vt, 1);
        let screen = vterm_obtain_screen(vt);
        let mut seen = Box::new(Seen {
            state: vterm_obtain_state(vt),
            history: Vec::new(),
            wrapped: Vec::new(),
            widths: Vec::new(),
            cursor: VTermPos::default(),
        });
        let user = seen.as_mut() as *mut Seen as *mut c_void;
        vterm_screen_set_callbacks(screen, &CALLBACKS, user);
        vterm_screen_enable_altscreen(screen, 1);
        vterm_screen_enable_reflow(screen, true);
        vterm_screen_reset(screen, 1);
        Self { vt, screen, seen }
    }

    fn write(&mut self, text: &str) -> &mut Self {
        vterm_input_write(self.vt, text.as_ptr() as *const c_char, text.len());
        self
    }

    fn resize(&mut self, rows: c_int, cols: c_int) -> &mut Self {
        vterm_set_size(self.vt, rows, cols);
        self
    }

    fn rows(&self) -> Vec<String> {
        let (mut rows, mut cols) = (0, 0);
        vterm_get_size(self.vt, &mut rows, &mut cols);
        (0..rows)
            .map(|row| {
                let line: String = (0..cols)
                    .map(|col| {
                        let mut cell = VTermScreenCell::default();
                        vterm_screen_get_cell(self.screen, VTermPos { row, col }, &mut cell);
                        cell_text(&cell)
                    })
                    .collect();
                line.trim_end().to_string()
            })
            .collect()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        vterm_free(self.vt);
    }
}

#[test]
fn narrowing_wraps_and_widening_joins() {
    let mut t = Terminal::new(4, 10);
    t.write("0123456789ab\r\n$ ").resize(4, 6);
    assert_eq!(t.rows(), ["012345", "6789ab", "$", ""]);
    t.resize(4, 20).write("x");
    assert_eq!(t.rows(), ["0123456789ab", "$ x", "", ""]);
    assert!(t.seen.history.is_empty());
}

#[test]
fn overflowing_rows_go_to_the_history() {
    let mut t = Terminal::new(3, 8);
    t.write("aaaabbbb\r\nccccdddd\r\n>").resize(3, 4).write("!");
    assert_eq!(*t.seen.history, ["aaaa", "bbbb"]);
    assert_eq!(t.rows(), ["cccc", "dddd", ">!"]);
}

#[test]
fn fewer_rows_keep_the_cursor_and_drop_blank_rows_first() {
    let mut t = Terminal::new(5, 8);
    t.write("a\r\nb\r\n>").resize(3, 8).write("1");
    assert!(t.seen.history.is_empty());
    assert_eq!(t.rows(), ["a", "b", ">1"]);
    t.resize(1, 8).write("2");
    assert_eq!(*t.seen.history, ["a", "b"]);
    assert_eq!(t.rows(), [">12"]);
    // With the cursor on top, rows below it are cut.
    let mut t = Terminal::new(3, 8);
    t.write("a\r\nb\r\nc\x1b[H").resize(1, 8).write("A");
    assert_eq!(t.rows(), ["A"]);
}

#[test]
fn pending_wrap_survives_a_resize() {
    let mut t = Terminal::new(4, 8);
    t.write("01234567").resize(3, 8).write("X");
    assert_eq!(t.rows(), ["01234567", "X", ""]);
    let mut t = Terminal::new(4, 10);
    t.write("01234567").resize(4, 8).write("X");
    assert_eq!(t.rows(), ["01234567", "X", "", ""]);
}

#[test]
fn wide_characters_are_not_split() {
    let mut t = Terminal::new(5, 8);
    t.write("한글한글").resize(5, 5);
    assert_eq!(t.rows(), ["한글", "한글", "", "", ""]);
    t.resize(5, 7);
    assert_eq!(t.rows(), ["한글한", "글", "", "", ""]);
    t.resize(5, 9).write("x");
    assert_eq!(t.rows(), ["한글한글x", "", "", "", ""]);
    t.resize(5, 1).resize(5, 9);
}

#[test]
fn main_screen_is_rewrapped_behind_the_alternate_one() {
    let mut t = Terminal::new(4, 10);
    t.write("0123456789ab\r\n$ \x1b[?1049h\x1b[Hvim").resize(4, 6);
    assert_eq!(t.rows()[0], "vim");
    t.write("\x1b[?1049lx");
    assert_eq!(t.rows(), ["012345", "6789ab", "$ x", ""]);
}

#[test]
fn no_text_is_lost_by_any_sequence_of_sizes() {
    let mut seed = 7u32;
    let mut random = |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % n
    };
    for _ in 0..300 {
        let mut t = Terminal::new(6, 20);
        let lines: Vec<String> = (0..1 + random(9))
            .map(|i| {
                let unit = if random(3) == 0 { "가나다" } else { "abcdef" };
                format!("{i}:{}", unit.repeat(random(9) as usize))
            })
            .collect();
        t.write(&lines.join("\r\n"));
        for _ in 0..4 {
            t.resize(1 + random(9) as c_int, 2 + random(40) as c_int);
        }
        let text = t.seen.history.concat() + &t.rows().concat();
        assert_eq!(text, lines.concat());
        t.write("!");
        let text = t.seen.history.concat() + &t.rows().concat();
        assert_eq!(text, lines.concat() + "!");
    }
}

#[test]
fn cursor_is_reported_after_a_resize() {
    let mut t = Terminal::new(6, 40);
    let line = "x".repeat(38);
    t.write(&format!("{line}\r\n{line}\r\n$ ls")).resize(6, 20);
    assert_eq!((t.seen.cursor.row, t.seen.cursor.col), (4, 4));
}

#[test]
fn main_screen_keeps_its_cursor_while_the_alternate_one_saves_another() {
    for (enter, leave) in [
        ("\x1b[?1049h", "\x1b[?1049l"),
        ("\x1b7\x1b[?47h", "\x1b[?47l\x1b8"),
        ("\x1b7\x1b[?1047h", "\x1b[?1047l\x1b8"),
    ] {
        for save in ["\x1b7", "\x1b[s", ""] {
            for (rows, cols) in [(3, 40), (3, 30), (5, 40)] {
                let mut t = Terminal::new(5, 40);
                t.write("l1\r\nl2\r\nl3\r\nl4\r\n$ ");
                t.write(enter).write("\x1b[H").write(save).write("ALT");
                t.resize(rows, cols).write(leave).write("x");
                let text = t.seen.history.concat() + &t.rows().concat();
                assert_eq!(text, "l1l2l3l4$ x", "{enter:?} {save:?} {rows}x{cols}");
            }
        }
    }
}

#[test]
fn main_screen_loses_no_text_behind_one_shown_without_saving_the_cursor() {
    let mut t = Terminal::new(5, 40);
    t.write("l1\r\nl2\r\nl3\r\nl4\r\nl5\x1b[?47h\x1b[Hx");
    t.resize(3, 40).write("\x1b[?47l");
    assert_eq!(t.seen.history.concat() + &t.rows().concat(), "l1l2l3l4l5");
}

#[test]
fn restored_cursor_still_wraps() {
    let mut t = Terminal::new(3, 8);
    t.write("01234567\x1b[?1049hvim\x1b[?1049lX");
    assert_eq!(t.rows(), ["01234567", "X", ""]);
    for text in ["01234567", "012345한"] {
        for rows in [3, 4] {
            let mut t = Terminal::new(3, 8);
            t.write(text).write("\x1b[?1049hvim").resize(rows, 8).write("\x1b[?1049lX");
            assert_eq!(t.rows()[..2], [text, "X"], "{rows} rows");
        }
    }
    let mut t = Terminal::new(3, 8);
    t.write("01234567\x1b[?1049hvim").resize(3, 6).write("\x1b[?1049lX");
    assert_eq!(t.rows(), ["012345", "67X", ""]);
}

#[test]
fn narrower_rows_below_the_cursor_are_kept() {
    let mut t = Terminal::new(5, 40);
    let long = "a".repeat(40);
    t.write(&format!("l1\r\n{long}\r\nl3\r\nl4\r\nl5\x1b[H"));
    t.resize(5, 20);
    assert_eq!(t.seen.history, ["l1"]);
    let half = "a".repeat(20);
    assert_eq!(t.rows(), [&half, &half, "l3", "l4", "l5"]);
    assert_eq!((t.seen.cursor.row, t.seen.cursor.col), (0, 0));
}

#[test]
fn history_knows_which_lines_go_on() {
    // Rewrapped behind the alternate screen.
    let mut t = Terminal::new(2, 8);
    t.write("aaaabbbb\r\nc\x1b[?1049h").resize(2, 4);
    assert_eq!(t.seen.history, ["aaaa"]);
    assert_eq!(t.seen.wrapped, [true]);
    // The next line is not there yet when the only row leaves.
    let mut t = Terminal::new(1, 4);
    t.write("aaaabbbbc\r\nd");
    assert_eq!(t.seen.history, ["aaaa", "bbbb", "c"]);
    assert_eq!(t.seen.wrapped, [true, true, false]);
    let mut t = Terminal::new(1, 4);
    t.write("한글한글");
    assert_eq!(t.seen.wrapped, [true]);
}

#[test]
fn pending_wrap_survives_what_does_not_move_the_cursor() {
    for sequence in ["\x1b[?25l", "\x1b[4l", "\x1b[6n", "\x1b[5 q", "\x1b[c", "\x1b[s", "\x1b7\x1b8"] {
        let mut t = Terminal::new(2, 4);
        t.write("0123").write(sequence).write("X");
        assert_eq!(t.rows(), ["0123", "X"], "{sequence:?}");
    }
    for sequence in ["\x1b[?6h", "\x1b[?7l", "\x1b7\x1b[?7l\x1b8", "\x1b[D\x1b[C"] {
        let mut t = Terminal::new(2, 4);
        t.write("0123").write(sequence).write("X");
        assert_eq!(t.rows()[1], "", "{sequence:?}");
    }
}

#[test]
fn full_reset_on_the_alternate_screen_clears_the_primary_one() {
    let mut t = Terminal::new(3, 8);
    t.write("old\x1b[?1049hvim\x1bcnew");
    assert_eq!(t.rows(), ["new", "", ""]);
    t.write("\x1b[?1049hvim\x1b[?1049l");
    assert_eq!(t.rows(), ["new", "", ""]);
}

/// A screen of 4 rows and 8 columns that is full, with four lines above it.
fn full() -> Terminal {
    let mut t = Terminal::new(4, 8);
    t.write("l0\r\n\u{d55c}1\r\nl2-wraps-\r\nl4\r\nl5\r\nl6\r\n$ ");
    assert_eq!(t.seen.history, ["l0", "\u{d55c}1", "l2-wraps", "-"]);
    t
}

#[test]
fn a_full_screen_that_grows_takes_lines_back() {
    let mut t = full();
    t.resize(7, 8);
    assert_eq!(t.rows(), ["\u{d55c}1", "l2-wraps", "-", "l4", "l5", "l6", "$"]);
    assert_eq!(t.seen.history, ["l0"]);
    t.write("x");
    assert_eq!(t.rows()[6], "$ x");
    let mut cell = VTermScreenCell::default();
    vterm_screen_get_cell(t.screen, VTermPos { row: 0, col: 0 }, &mut cell);
    assert_eq!((i32::from(cell.width), i32::from(cell.attrs.bold())), (2, 1));
    // The rows know where a line goes on.
    t.resize(7, 10);
    assert_eq!(t.rows()[..3], ["\u{d55c}1", "l2-wraps-", "l4"]);
}

#[test]
fn there_can_be_fewer_lines_than_new_rows() {
    let mut t = full();
    t.resize(12, 8);
    assert_eq!(t.rows()[..8], ["l0", "\u{d55c}1", "l2-wraps", "-", "l4", "l5", "l6", "$"]);
    assert_eq!(t.rows()[8..], ["", "", "", ""]);
    assert!(t.seen.history.is_empty());
}

#[test]
fn a_screen_with_free_rows_takes_no_lines() {
    let mut t = full();
    t.write("\x1b[H\x1b[2J$ ").resize(7, 8);
    assert_eq!(t.rows(), ["$", "", "", "", "", "", ""]);
    assert_eq!(t.seen.history.len(), 4);
}

#[test]
fn a_smaller_and_larger_screen_is_the_same_again() {
    let mut t = full();
    let before = t.rows();
    t.resize(2, 8).resize(4, 8);
    assert_eq!(t.rows(), before);
    assert_eq!(t.seen.history.len(), 4);
    // Also behind another screen.
    t.write("\x1b[?1049h").resize(2, 8).resize(4, 8).write("\x1b[?1049l");
    assert_eq!(t.rows(), before);
    t.write("x");
    assert_eq!(t.rows()[3], "$ x");
}

#[test]
fn the_start_of_a_line_joins_its_rest_when_it_comes_back() {
    let mut t = Terminal::new(4, 8);
    t.write("a\r\nabcdefghij\r\nb\r\nc\r\n$ ");
    assert_eq!(t.seen.history, ["a", "abcdefgh"]);
    // The owner of the history wraps it for the new width, where the start of
    // the line does not fill its row.
    t.seen.widths = vec![12, 12];
    t.resize(4, 12).resize(6, 12);
    assert_eq!(t.rows(), ["a", "abcdefghij", "b", "c", "$", ""]);
    assert!(t.seen.history.is_empty());
    t.write("x");
    assert_eq!(t.rows()[4], "$ x");
}

#[test]
fn a_line_in_parts_joins_when_it_comes_back() {
    let mut t = Terminal::new(4, 10);
    t.write("0123456789AB\r\nx\r\ny\r\nz");
    assert_eq!(t.seen.history, ["0123456789"]);
    // The start does not fill its row at the new width, and the rest follows it.
    t.seen.widths = vec![14];
    t.resize(3, 14);
    assert_eq!(t.seen.history, ["0123456789", "AB"]);
    t.resize(8, 14);
    assert_eq!(t.rows(), ["0123456789AB", "x", "y", "z", "", "", "", ""]);
}
