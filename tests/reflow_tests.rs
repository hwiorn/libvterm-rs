//! Rewrapping of the primary screen when its size changes.

use libvterm_rs::*;
use std::os::raw::{c_char, c_int, c_void};

/// A terminal and the lines that left its screen.
struct Terminal {
    vt: *mut VTerm,
    screen: *mut VTermScreen,
    history: Box<Vec<String>>,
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
    let history = unsafe { &mut *(user as *mut Vec<String>) };
    let cells = unsafe { std::slice::from_raw_parts(cells, cols as usize) };
    let line: String = cells.iter().map(cell_text).collect();
    history.push(line.trim_end().to_string());
    1
}

static CALLBACKS: VTermScreenCallbacks = VTermScreenCallbacks {
    damage: None,
    moverect: None,
    movecursor: None,
    settermprop: None,
    bell: None,
    resize: None,
    sb_pushline: Some(push_line),
    sb_popline: None,
    sb_clear: None,
};

impl Terminal {
    fn new(rows: c_int, cols: c_int) -> Self {
        let vt = vterm_new(rows, cols);
        vterm_set_utf8(vt, 1);
        let screen = vterm_obtain_screen(vt);
        let mut history = Box::<Vec<String>>::default();
        let user = history.as_mut() as *mut Vec<String> as *mut c_void;
        vterm_screen_set_callbacks(screen, &CALLBACKS, user);
        vterm_screen_enable_altscreen(screen, 1);
        vterm_screen_enable_reflow(screen, true);
        vterm_screen_reset(screen, 1);
        Self { vt, screen, history }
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
    assert!(t.history.is_empty());
}

#[test]
fn overflowing_rows_go_to_the_history() {
    let mut t = Terminal::new(3, 8);
    t.write("aaaabbbb\r\nccccdddd\r\n>").resize(3, 4).write("!");
    assert_eq!(*t.history, ["aaaa", "bbbb"]);
    assert_eq!(t.rows(), ["cccc", "dddd", ">!"]);
}

#[test]
fn fewer_rows_keep_the_cursor_and_drop_blank_rows_first() {
    let mut t = Terminal::new(5, 8);
    t.write("a\r\nb\r\n>").resize(3, 8).write("1");
    assert!(t.history.is_empty());
    assert_eq!(t.rows(), ["a", "b", ">1"]);
    t.resize(1, 8).write("2");
    assert_eq!(*t.history, ["a", "b"]);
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
        let text = t.history.concat() + &t.rows().concat();
        assert_eq!(text, lines.concat());
        t.write("!");
        let text = t.history.concat() + &t.rows().concat();
        assert_eq!(text, lines.concat() + "!");
    }
}
