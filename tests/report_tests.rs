//! Replies to programs that ask for modes, settings and the size.

use libvterm_rs::*;
use std::os::raw::c_char;

struct Term(*mut VTerm);

impl Term {
    fn new() -> Self {
        let vt = vterm_new(5, 20);
        vterm_set_utf8(vt, 1);
        let screen = vterm_obtain_screen(vt);
        vterm_screen_enable_altscreen(screen, 1);
        vterm_screen_reset(screen, 1);
        Term(vt)
    }

    fn write(&self, text: &str) -> &Self {
        vterm_input_write(self.0, text.as_ptr() as *const c_char, text.len());
        self
    }

    fn reply(&self, text: &str) -> String {
        self.write(text);
        let mut buf = [0u8; 256];
        let n = vterm_output_read(self.0, buf.as_mut_ptr() as *mut c_char, buf.len());
        String::from_utf8(buf[..n].to_vec()).unwrap()
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        vterm_free(self.0);
    }
}

#[test]
fn private_modes_follow_what_was_set() {
    let term = Term::new();
    for (mode, start) in [
        (1, 2), (5, 2), (6, 2), (7, 1), (25, 1), (47, 2), (69, 2), (1000, 2), (1002, 2), (1003, 2),
        (1004, 2), (1005, 2), (1006, 2), (1015, 2), (1047, 2), (1049, 2), (2004, 2),
    ] {
        let ask = format!("\x1b[?{mode}$p");
        let is = |value: i32| format!("\x1b[?{mode};{value}$y");
        assert_eq!(term.reply(&ask), is(start));
        assert_eq!(term.reply(&format!("\x1b[?{mode}h{ask}")), is(1));
        assert_eq!(term.reply(&format!("\x1b[?{mode}l{ask}")), is(2));
        term.write("\x1b[!p\x1b[?7h\x1b[?25h");
    }
}

#[test]
fn unknown_modes_are_answered_as_such() {
    let term = Term::new();
    assert_eq!(term.reply("\x1b[?9999$p"), "\x1b[?9999;0$y");
    assert_eq!(term.reply("\x1b[99$p"), "\x1b[99;0$y");
    // No mode at all is mode 0, which does not exist.
    assert_eq!(term.reply("\x1b[?$p"), "\x1b[?0;0$y");
}

#[test]
fn ansi_modes() {
    let term = Term::new();
    assert_eq!(term.reply("\x1b[4$p\x1b[20$p"), "\x1b[4;2$y\x1b[20;2$y");
    assert_eq!(term.reply("\x1b[4h\x1b[20h\x1b[4$p\x1b[20$p"), "\x1b[4;1$y\x1b[20;1$y");
}

#[test]
fn settings() {
    let term = Term::new();
    let ask = |what: &str| format!("\x1bP$q{what}\x1b\\");
    let is = |what: &str| format!("\x1bP1$r{what}\x1b\\");
    assert_eq!(term.reply(&ask("m")), is("0m"));
    term.write("\x1b[1;2;3;4:3;5;7;8;9;53;31;102m");
    assert_eq!(term.reply(&ask("m")), is("0;1;2;3;4:3;5;7;8;9;53;31;102m"));
    term.write("\x1b[0;4;38;2;1;2;3;48;5;200;58;2;7;8;9m");
    assert_eq!(term.reply(&ask("m")), is("0;4;38:2::1:2:3;48:5:200;58:2::7:8:9m"));
    assert_eq!(term.reply(&ask("r")), is("1;5r"));
    assert_eq!(term.reply(&format!("\x1b[2;4r{}", ask("r"))), is("2;4r"));
    for shape in 1..=6 {
        assert_eq!(term.reply(&format!("\x1b[{shape} q{}", ask(" q"))), is(&format!("{shape} q")));
    }
    assert_eq!(term.reply(&format!("\x1b[7 q{}", ask(" q"))), is("6 q"));
    assert_eq!(term.reply(&format!("\x1b[0 q{}", ask(" q"))), is("1 q"));
    assert_eq!(term.reply(&ask("\"q")), is("0\"q"));
    assert_eq!(term.reply(&format!("\x1b[1\"q{}", ask("\"q"))), is("1\"q"));
    // Not known, too long, or empty.
    for what in ["z", "mmmmmmmmmmmm", ""] {
        assert_eq!(term.reply(&ask(what)), "\x1bP0$r\x1b\\", "{what:?}");
    }
}

#[test]
fn settings_in_pieces() {
    let term = Term::new();
    for piece in ["\x1b", "P", "$", "q", " ", "q", "\x1b"] {
        assert_eq!(term.reply(piece), "");
    }
    assert!(term.reply("\\").starts_with("\x1bP1$r"));
}

#[test]
fn attributes_name_sixel() {
    assert_eq!(Term::new().reply("\x1b[c"), "\x1b[?1;2;4c");
}

#[test]
fn asking_does_not_end_a_pending_wrap() {
    let term = Term::new();
    for ask in ["\x1b[?7$p", "\x1b[4$p", "\x1bP$qm\x1b\\"] {
        term.write("\x1b[2J\x1b[H01234567890123456789");
        term.reply(ask);
        term.write("X");
        assert_eq!(term.reply("\x1b[6n"), "\x1b[2;2R", "{ask:?}");
    }
}
